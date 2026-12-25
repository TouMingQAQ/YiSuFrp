//! Optional LAN access to an already-listening loopback visitor.
use if_addrs::IfAddr;
use std::{
    io,
    net::{IpAddr, Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};
use tokio::{net::TcpStream, sync::oneshot, task::JoinSet};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Network {
    pub ip: Ipv4Addr,
    pub name: String,
    mask: Ipv4Addr,
    index: Option<u32>,
}

impl Network {
    pub fn label(&self) -> String {
        format!(
            "{}/{}  ·  {}",
            self.ip,
            self.mask.to_bits().count_ones(),
            self.name
        )
    }

    fn allows(&self, peer: IpAddr) -> bool {
        matches!(peer, IpAddr::V4(ip) if ip.is_private()
            && (ip & self.mask) == (self.ip & self.mask))
    }
}

pub fn networks() -> Result<Vec<Network>, &'static str> {
    let mut result = Vec::new();
    for nic in if_addrs::get_if_addrs().map_err(|_| "无法读取网络接口")? {
        if !nic.is_oper_up() || nic.is_p2p {
            continue;
        }
        let IfAddr::V4(v4) = nic.addr else { continue };
        if !v4.ip.is_private()
            || !(1..=31).contains(&v4.prefixlen)
            || v4.netmask.to_bits() != u32::MAX << (32 - v4.prefixlen)
        {
            continue;
        }
        result.push(Network {
            ip: v4.ip,
            name: nic.name.chars().filter(|c| !c.is_control()).collect(),
            mask: v4.netmask,
            index: nic.index,
        });
    }
    result.sort_by_key(|n| n.ip);
    if result.is_empty() {
        return Err("未找到可用的局域网 IPv4 地址，请检查网络连接");
    }
    Ok(result)
}

/// Each shared port owns its listener and all accepted streams. Stopping the
/// worker closes both ends before the corresponding frpc process is released.
pub(crate) struct Forwarder {
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Forwarder {
    pub fn start(net: &Network, port: u16) -> io::Result<Self> {
        let socket = TcpListener::bind((net.ip, port))?;
        socket.set_nonblocking(true)?;
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = rt.enter();
            tokio::net::TcpListener::from_std(socket)?
        };
        let net = net.clone();
        let (stop, mut stopped) = oneshot::channel();
        let worker = thread::Builder::new().name(format!("lan-{port}")).spawn(move || {
            rt.block_on(async move {
                let mut clients = JoinSet::new();
                loop {
                    tokio::select! {
                        biased;
                        _ = &mut stopped => break,
                        Some(_) = clients.join_next(), if !clients.is_empty() => {}
                        accepted = listener.accept() => {
                            let (mut peer, addr) = match accepted {
                                Ok(pair) => pair,
                                Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => continue,
                                Err(_) => break,
                            };
                            if !net.allows(addr.ip()) || clients.len() >= 128 {
                                continue;
                            }
                            clients.spawn(async move {
                                let connect = TcpStream::connect((Ipv4Addr::LOCALHOST, port));
                                if let Ok(Ok(mut local)) = tokio::time::timeout(Duration::from_secs(4), connect).await {
                                    let _ = tokio::io::copy_bidirectional(&mut peer, &mut local).await;
                                }
                            });
                        }
                    }
                }
            });
        })?;
        Ok(Self {
            stop: Some(stop),
            worker: Some(worker),
        })
    }

    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }
}

impl Drop for Forwarder {
    fn drop(&mut self) {
        self.stop.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_private_ipv4_peers_in_the_selected_subnet() {
        let n = Network {
            ip: Ipv4Addr::new(192, 168, 1, 15),
            mask: Ipv4Addr::new(255, 255, 255, 128),
            name: "test".into(),
            index: None,
        };
        assert!(n.allows("192.168.1.42".parse().unwrap()));
        for peer in ["192.168.1.129", "192.168.2.2", "10.0.0.1", "8.8.8.8", "::1"] {
            assert!(!n.allows(peer.parse().unwrap()));
        }
    }

    #[test]
    fn busy_listener_is_rejected_and_drop_releases_port() {
        // Keep this test isolated from the machine's real LAN.
        let n = Network {
            ip: Ipv4Addr::LOCALHOST,
            mask: Ipv4Addr::new(255, 0, 0, 0),
            name: "test".into(),
            index: None,
        };
        let busy = TcpListener::bind((n.ip, 0)).unwrap();
        let port = busy.local_addr().unwrap().port();
        assert!(Forwarder::start(&n, port).is_err());
        drop(busy);
        let listener = Forwarder::start(&n, port).unwrap();
        assert!(listener.running());
        assert!(TcpListener::bind((n.ip, port)).is_err());
        drop(listener);
        assert!(TcpListener::bind((n.ip, port)).is_ok());
    }
}
