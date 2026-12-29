//! Account-scoped loopback subscription. It contains only local SOCKS endpoints.
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::digest::{SHA256, digest};
use std::{
    fmt::Write,
    io,
    net::{Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    sync::watch,
    task::JoinSet,
    time::timeout,
};

type Nodes = Vec<(String, u16)>;

fn encode(nodes: &Nodes) -> String {
    let mut links = String::new();
    for (name, port) in nodes {
        let _ = write!(links, "socks://127.0.0.1:{port}#");
        for b in name.bytes() {
            if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
                links.push(b as char);
            } else {
                let _ = write!(links, "%{b:02X}");
            }
        }
        links.push('\n');
    }
    STANDARD.encode(links)
}

async fn reply(mut stream: TcpStream, path: &str, body: watch::Receiver<String>) -> io::Result<()> {
    let mut req = [0; 8192];
    let mut used = 0;
    while !req[..used].windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut req[used..]).await?;
        if n == 0 {
            return Ok(());
        }
        used += n;
    }
    let mut lines = std::str::from_utf8(&req[..used])
        .unwrap_or_default()
        .lines();
    let request = lines.next().unwrap_or_default();
    let host = stream.local_addr()?.to_string();
    let host_ok = lines.take_while(|s| !s.is_empty()).any(|line| {
        line.split_once(':')
            .is_some_and(|(key, value)| key.eq_ignore_ascii_case("host") && value.trim() == host)
    });
    let (status, data) = if host_ok
        && (request == format!("GET {path} HTTP/1.1") || request == format!("GET {path} HTTP/1.0"))
    {
        ("200 OK", body.borrow().clone())
    } else {
        ("404 Not Found", String::new())
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain; charset=utf-8\r\n\
         Cache-Control: no-store\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{data}",
        data.len()
    );
    stream.write_all(response.as_bytes()).await
}

async fn serve(listener: tokio::net::TcpListener, path: String, mut rx: watch::Receiver<String>) {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            changed = rx.changed() => if changed.is_err() { break },
            Some(_) = clients.join_next(), if !clients.is_empty() => {},
            result = listener.accept(), if clients.len() < 16 => {
                let Ok((stream, _)) = result else { break };
                let path = path.clone();
                let body = rx.clone();
                clients.spawn(async move {
                    let _ = timeout(Duration::from_secs(3), reply(stream, &path, body)).await;
                });
            }
        }
    }
}

pub(crate) struct Subscription {
    pub url: String,
    nodes: Nodes,
    body: Option<watch::Sender<String>>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Subscription {
    pub fn start(account: &str, nodes: Nodes, reserved: &[u16]) -> io::Result<Self> {
        // A stable address survives reconnects and restarts. No login secret or
        // server address appears in the URL or subscription.
        let hash = digest(&SHA256, format!("YiSuFrp/sub/{account}").as_bytes());
        let bytes = hash.as_ref();
        let base = 32000 + u16::from_be_bytes([bytes[0], bytes[1]]) % 12000;
        let listener = (base..base + 64)
            .filter(|p| !reserved.contains(p))
            .find_map(|p| TcpListener::bind((Ipv4Addr::LOCALHOST, p)).ok())
            .ok_or(io::ErrorKind::AddrInUse)?;
        listener.set_nonblocking(true)?;
        let path = format!("/sub/{}", URL_SAFE_NO_PAD.encode(&bytes[2..18]));
        let url = format!("http://{}{path}", listener.local_addr()?);
        let (tx, rx) = watch::channel(encode(&nodes));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = runtime.enter();
            tokio::net::TcpListener::from_std(listener)?
        };
        let worker = thread::Builder::new()
            .name("subscription".into())
            .spawn(move || runtime.block_on(serve(listener, path, rx)))?;
        Ok(Self {
            url,
            nodes,
            body: Some(tx),
            worker: Some(worker),
        })
    }

    pub fn update(&mut self, nodes: Nodes) -> bool {
        if self.worker.as_ref().is_none_or(|w| w.is_finished()) {
            return false;
        }
        if self.nodes != nodes {
            self.body.as_ref().unwrap().send_replace(encode(&nodes));
            self.nodes = nodes;
        }
        true
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.body.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;

    #[test]
    fn subscription_is_local_filtered_and_refreshable() {
        let mut sub = Subscription::start("test", vec![("中文 #1".into(), 20001)], &[]).unwrap();
        let url = sub.url.clone();
        let (addr, path) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        assert!(addr.starts_with("127.0.0.1:"));
        let get = |host: &str, path: &str| {
            let mut stream = TcpStream::connect(addr).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(stream, "GET /{path} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        assert!(get("other.test", path).starts_with("HTTP/1.1 404"));
        assert!(get(addr, "").starts_with("HTTP/1.1 404"));
        let read = || {
            let response = get(addr, path);
            assert!(response.starts_with("HTTP/1.1 200"));
            String::from_utf8(
                STANDARD
                    .decode(response.split_once("\r\n\r\n").unwrap().1)
                    .unwrap(),
            )
            .unwrap()
        };
        assert_eq!(
            read(),
            "socks://127.0.0.1:20001#%E4%B8%AD%E6%96%87%20%231\n"
        );
        assert!(sub.update(vec![("new".into(), 20002), ("other".into(), 20003)]));
        assert_eq!(
            read(),
            "socks://127.0.0.1:20002#new\nsocks://127.0.0.1:20003#other\n"
        );
        drop(sub);
        assert!(TcpListener::bind(addr).is_ok());
    }
}
