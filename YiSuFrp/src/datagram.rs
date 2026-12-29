//! One framed STCP stream per UDP source or SOCKS5 association.
use crate::lan::Scope;
use std::{
    collections::HashMap,
    io,
    net::{Ipv4Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    sync::mpsc,
    task::JoinSet,
    time::timeout,
};

const IDLE: Duration = Duration::from_secs(90);
const HANDSHAKE: Duration = Duration::from_secs(12);
const MAX_PACKET: usize = u16::MAX as usize;

async fn connect(target: u16) -> io::Result<TcpStream> {
    let stream = timeout(HANDSHAKE, TcpStream::connect((Ipv4Addr::LOCALHOST, target))).await??;
    stream.set_nodelay(true)?;
    Ok(stream)
}

async fn pump(
    stream: TcpStream,
    socket: Arc<UdpSocket>,
    peer: SocketAddr,
    mut queue: Option<mpsc::Receiver<Vec<u8>>>,
) -> io::Result<()> {
    let connected = queue.is_none();
    let (mut read, mut write) = stream.into_split();
    // Never cancel a partially read frame when another outgoing packet arrives.
    let upload = async {
        let mut buf = if connected {
            vec![0; MAX_PACKET]
        } else {
            Vec::new()
        };
        loop {
            let queued;
            let packet = if let Some(rx) = queue.as_mut() {
                let Some(data) = timeout(IDLE, rx.recv()).await? else {
                    return Ok(());
                };
                queued = data;
                queued.as_slice()
            } else {
                let n = timeout(IDLE, socket.recv(&mut buf)).await??;
                &buf[..n]
            };
            write.write_u16(packet.len() as u16).await?;
            write.write_all(packet).await?;
        }
    };
    let download = async {
        let mut buf = vec![0; MAX_PACKET];
        loop {
            let n = read.read_u16().await? as usize;
            read.read_exact(&mut buf[..n]).await?;
            if connected {
                socket.send(&buf[..n]).await?;
            } else {
                socket.send_to(&buf[..n], peer).await?;
            }
        }
    };
    tokio::select! {
        result = upload => result,
        result = download => result,
    }
}

pub(crate) async fn serve(socket: UdpSocket, target: u16, scope: Option<Scope>) -> io::Result<()> {
    let socket = Arc::new(socket);
    let local = socket.local_addr()?.ip();
    let mut peers = HashMap::<SocketAddr, mpsc::Sender<Vec<u8>>>::new();
    let mut tasks = JoinSet::new();
    let mut buf = vec![0; MAX_PACKET];
    loop {
        let (n, peer) = tokio::select! {
            Some(_) = tasks.join_next(), if !tasks.is_empty() => {
                peers.retain(|_, tx| !tx.is_closed());
                continue;
            }
            packet = socket.recv_from(&mut buf) => packet?,
        };
        if !scope
            .as_ref()
            .map_or_else(|| peer.ip().is_loopback(), |s| s.allows(local, peer.ip()))
        {
            continue;
        }
        if let Some(tx) = peers.get(&peer)
            && !tx.is_closed()
        {
            let _ = tx.try_send(buf[..n].to_vec());
            continue;
        }
        if tasks.len() >= 128 {
            continue;
        }
        let (tx, rx) = mpsc::channel(16);
        let _ = tx.try_send(buf[..n].to_vec());
        peers.insert(peer, tx);
        let sock = socket.clone();
        tasks.spawn(async move {
            if let Ok(stream) = connect(target).await {
                let _ = pump(stream, sock, peer, Some(rx)).await;
            }
        });
    }
}

async fn request(client: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut hello = [0; 2];
    client.read_exact(&mut hello).await?;
    let mut methods = vec![0; hello[1] as usize];
    client.read_exact(&mut methods).await?;
    if hello[0] != 5 || !methods.contains(&0) {
        client.write_all(&[5, 255]).await?;
        return Err(io::ErrorKind::InvalidData.into());
    }
    client.write_all(&[5, 0]).await?;
    let mut req = vec![0; 4];
    client.read_exact(&mut req).await?;
    if req[0] != 5 || req[2] != 0 || !matches!(req[1], 1 | 3) {
        client.write_all(&[5, 7, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Err(io::ErrorKind::InvalidData.into());
    }
    let size = match req[3] {
        1 => 4,
        4 => 16,
        3 => {
            let n = client.read_u8().await?;
            req.push(n);
            n as usize
        }
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let start = req.len();
    req.resize(start + size + 2, 0);
    client.read_exact(&mut req[start..]).await?;
    Ok(req)
}

pub(crate) async fn socks(mut client: TcpStream, target: u16) -> io::Result<()> {
    let req = timeout(HANDSHAKE, request(&mut client)).await??;
    let mut tunnel = connect(target).await?;
    tunnel.write_u8(req[1]).await?;
    if req[1] == 1 {
        tunnel.write_all(&req).await?;
        tokio::io::copy_bidirectional(&mut client, &mut tunnel).await?;
        return Ok(());
    }
    if !matches!(timeout(HANDSHAKE, tunnel.read_u8()).await, Ok(Ok(0))) {
        return client.write_all(&[5, 1, 0, 1, 0, 0, 0, 0, 0, 0]).await;
    }
    // Advertise a local endpoint, never the remote SOCKS server's address.
    // The association is pinned to this TCP peer and its first UDP source port.
    let local = client.local_addr()?;
    let peer = client.peer_addr()?;
    let socket = UdpSocket::bind((local.ip(), 0)).await?;
    let SocketAddr::V4(bound) = socket.local_addr()? else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let mut reply = vec![5, 0, 0, 1];
    reply.extend(bound.ip().octets());
    reply.extend(bound.port().to_be_bytes());
    client.write_all(&reply).await?;
    let relay = async {
        let mut buf = vec![0; MAX_PACKET];
        let (n, source) = timeout(IDLE, async {
            loop {
                let (n, source) = socket.recv_from(&mut buf).await?;
                if source.ip() == peer.ip() {
                    return Ok::<_, io::Error>((n, source));
                }
            }
        })
        .await??;
        socket.connect(source).await?;
        tunnel.write_u16(n as u16).await?;
        tunnel.write_all(&buf[..n]).await?;
        pump(tunnel, Arc::new(socket), source, None).await
    };
    tokio::select! {
        result = relay => result,
        _ = client.read_u8() => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lan::Forwarder;
    use std::{
        io::{Read, Write},
        net::{TcpListener, UdpSocket},
    };

    #[tokio::test]
    async fn socks_udp_replies_with_local_address_and_preserves_header() {
        let local = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let relay = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .unwrap();
        let port = relay.local_addr().unwrap().port();
        let mut client = TcpStream::connect(local.local_addr().unwrap())
            .await
            .unwrap();
        let (peer, _) = local.accept().await.unwrap();
        let proxy = tokio::spawn(socks(peer, port));
        timeout(Duration::from_secs(3), async {
            client.write_all(&[5, 1, 0]).await.unwrap();
            assert_eq!(client.read_u16().await.unwrap(), 0x0500);
            client
                .write_all(&[5, 3, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .unwrap();
            let (mut channel, _) = relay.accept().await.unwrap();
            assert_eq!(channel.read_u8().await.unwrap(), 3);
            channel.write_u8(0).await.unwrap();
            let mut reply = [0; 10];
            client.read_exact(&mut reply).await.unwrap();
            assert_eq!(&reply[..8], &[5, 0, 0, 1, 127, 0, 0, 1]);
            let socket = tokio::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
                .await
                .unwrap();
            let dest = (
                Ipv4Addr::LOCALHOST,
                u16::from_be_bytes([reply[8], reply[9]]),
            );
            for n in [42, 43] {
                let data = [0, 0, 0, 1, 127, 0, 0, 1, 0, 53, n];
                socket.send_to(&data, dest).await.unwrap();
                assert_eq!(channel.read_u16().await.unwrap(), 11);
                let mut got = [0; 11];
                channel.read_exact(&mut got).await.unwrap();
                assert_eq!(data, got);
                channel.write_u16(11).await.unwrap();
                channel.write_all(&data).await.unwrap();
                got.fill(0);
                assert_eq!(socket.recv(&mut got).await.unwrap(), 11);
                assert_eq!(got, data);
            }
            drop(client);
            proxy.await.unwrap().unwrap();
            assert!(channel.read_u8().await.is_err());
        })
        .await
        .unwrap();
    }

    #[test]
    fn datagram_sources_have_distinct_streams_and_keep_packet_boundaries() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let target = listener.local_addr().unwrap().port();
        let port = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let fwd = Forwarder::start(port, target, "UDP").unwrap();
        assert!(Forwarder::start(port, target, "UDP").is_err());
        let clients = [0, 1].map(|_| {
            let client = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            client
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            client.connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            client
        });
        let echo = std::thread::spawn(move || {
            for _ in 0..2 {
                let (mut s, _) = listener.accept().unwrap();
                s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                let mut frame = [0; 6];
                s.read_exact(&mut frame).unwrap();
                assert_eq!(&frame[..2], &[0, 4]);
                s.write_all(&frame[..1]).unwrap();
                s.write_all(&frame[1..]).unwrap();
            }
        });
        for (i, c) in clients.iter().enumerate() {
            c.send(&[i as u8; 4]).unwrap();
        }
        for (i, c) in clients.iter().enumerate() {
            let mut buf = [0; 8];
            assert_eq!(c.recv(&mut buf).unwrap(), 4);
            assert_eq!(&buf[..4], &[i as u8; 4]);
        }
        echo.join().unwrap();
        drop(fwd);
        assert!(UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
}
