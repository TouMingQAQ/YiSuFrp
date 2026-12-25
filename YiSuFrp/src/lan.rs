//! Switchable IPv4 listeners for loopback-only FRP visitors.
use if_addrs::IfAddr;
use std::{
    io,
    net::{IpAddr, Ipv4Addr, TcpListener},
    thread,
    time::Duration,
};
use tokio::{
    net::{TcpListener as AsyncListener, TcpStream},
    sync::mpsc,
    task::JoinSet,
};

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

/// The wildcard listener includes loopback. Its concrete LAN addresses are
/// also the destination allowlist and the addresses shown to other devices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Scope {
    One(Network),
    All(Vec<Network>),
}

impl Scope {
    pub fn networks(&self) -> &[Network] {
        match self {
            Self::One(net) => std::slice::from_ref(net),
            Self::All(nets) => nets,
        }
    }

    pub fn bind_ip(&self) -> Ipv4Addr {
        match self {
            Self::One(net) => net.ip,
            Self::All(_) => Ipv4Addr::UNSPECIFIED,
        }
    }

    pub fn title(&self) -> String {
        match self {
            Self::One(net) => net.ip.to_string(),
            Self::All(nets) => format!("所有网卡（{} 个地址）", nets.len()),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::One(net) => net.label(),
            Self::All(_) => "所有网卡  ·  0.0.0.0".into(),
        }
    }

    pub fn refresh(&mut self) -> Result<(), &'static str> {
        let current = networks()?;
        match self {
            Self::One(net) if !current.contains(net) => return Err("所选网卡已不可用"),
            Self::One(_) => {}
            Self::All(nets) => *nets = current,
        }
        Ok(())
    }

    fn allows(&self, destination: IpAddr, peer: IpAddr) -> bool {
        self.networks()
            .iter()
            .any(|n| destination == n.ip && n.allows(peer))
    }

    pub fn port_available(&self, port: u16) -> bool {
        TcpListener::bind((self.bind_ip(), port)).is_ok()
    }
}

pub fn choices() -> Result<Vec<Scope>, &'static str> {
    let nets = networks()?;
    let mut scopes: Vec<_> = nets.iter().cloned().map(Scope::One).collect();
    scopes.push(Scope::All(nets));
    Ok(scopes)
}

struct Change {
    scope: Option<Scope>,
    result: std::sync::mpsc::Sender<bool>,
}

/// Own the public-facing port separately from frpc. Rebinding between a
/// loopback listener and INADDR_ANY must not drop established local streams.
pub(crate) struct Forwarder {
    scope: Option<Scope>,
    changes: Option<mpsc::UnboundedSender<Change>>,
    worker: Option<thread::JoinHandle<()>>,
}

fn bind(ip: Ipv4Addr, port: u16) -> io::Result<AsyncListener> {
    let socket = TcpListener::bind((ip, port))?;
    socket.set_nonblocking(true)?;
    AsyncListener::from_std(socket)
}

async fn bridge(mut peer: TcpStream, target: u16) {
    let connect = TcpStream::connect((Ipv4Addr::LOCALHOST, target));
    if let Ok(Ok(mut local)) = tokio::time::timeout(Duration::from_secs(4), connect).await {
        let _ = tokio::io::copy_bidirectional(&mut peer, &mut local).await;
    }
}

async fn serve(
    mut primary: AsyncListener,
    port: u16,
    target: u16,
    mut changes: mpsc::UnboundedReceiver<Change>,
) -> io::Result<()> {
    let mut scope: Option<Scope> = None;
    let mut secondary: Option<AsyncListener> = None;
    let mut local = JoinSet::new();
    let mut remote = JoinSet::new();
    loop {
        let accepted = tokio::select! {
            change = changes.recv() => {
                let Some(change) = change else { return Ok(()) };
                remote.shutdown().await;
                secondary = None;
                let was_all = matches!(scope, Some(Scope::All(_)));
                let all = matches!(change.scope, Some(Scope::All(_)));
                let mut ok = true;
                if was_all != all {
                    drop(primary);
                    primary = if all {
                        bind(Ipv4Addr::UNSPECIFIED, port).or_else(|_| {
                            ok = false;
                            bind(Ipv4Addr::LOCALHOST, port)
                        })?
                    } else {
                        bind(Ipv4Addr::LOCALHOST, port)?
                    };
                }
                if let Some(Scope::One(net)) = &change.scope {
                    secondary = bind(net.ip, port).ok();
                    ok = secondary.is_some();
                }
                scope = if ok { change.scope } else { None };
                let _ = change.result.send(ok);
                continue;
            }
            Some(_) = local.join_next(), if !local.is_empty() => continue,
            Some(_) = remote.join_next(), if !remote.is_empty() => continue,
            result = primary.accept() => result,
            result = async { secondary.as_ref().unwrap().accept().await }, if secondary.is_some() => result,
        };
        let (stream, peer) = match accepted {
            Ok(pair) => pair,
            Err(e) if e.kind() == io::ErrorKind::ConnectionAborted => continue,
            Err(e) => return Err(e),
        };
        let Ok(addr) = stream.local_addr() else {
            continue;
        };
        if addr.ip() == Ipv4Addr::LOCALHOST && peer.ip().is_loopback() {
            local.spawn(bridge(stream, target));
        } else if remote.len() < 128
            && scope
                .as_ref()
                .is_some_and(|s| s.allows(addr.ip(), peer.ip()))
        {
            remote.spawn(bridge(stream, target));
        }
    }
}

impl Forwarder {
    pub fn start(port: u16, target: u16) -> io::Result<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let listener = {
            let _guard = rt.enter();
            bind(Ipv4Addr::LOCALHOST, port)?
        };
        let (changes, rx) = mpsc::unbounded_channel();
        let worker = thread::Builder::new()
            .name(format!("listener-{port}"))
            .spawn(move || {
                let _ = rt.block_on(serve(listener, port, target, rx));
            })?;
        Ok(Self {
            scope: None,
            changes: Some(changes),
            worker: Some(worker),
        })
    }

    pub fn set(&mut self, scope: Option<&Scope>) -> bool {
        if self.scope.as_ref() == scope {
            return self.running();
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let change = Change {
            scope: scope.cloned(),
            result: tx,
        };
        let ok = self.changes.as_ref().unwrap().send(change).is_ok() && rx.recv() == Ok(true);
        self.scope = if ok { scope.cloned() } else { None };
        ok
    }

    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| !w.is_finished())
    }

    pub fn shared(&self) -> bool {
        self.scope.is_some() && self.running()
    }
}

impl Drop for Forwarder {
    fn drop(&mut self) {
        self.changes.take();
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
    fn wildcard_checks_the_destination_and_its_own_subnet() {
        let a = Network {
            ip: Ipv4Addr::new(192, 168, 5, 2),
            name: "a".into(),
            mask: Ipv4Addr::new(255, 255, 255, 0),
            index: None,
        };
        let b = Network {
            ip: Ipv4Addr::new(10, 0, 3, 2),
            name: "b".into(),
            ..a.clone()
        };
        let single = Scope::One(a.clone());
        let all = Scope::All(vec![a.clone(), b.clone()]);
        assert_eq!(all.bind_ip(), Ipv4Addr::UNSPECIFIED);
        assert_eq!(single.bind_ip(), a.ip);
        assert!(all.allows(a.ip.into(), "192.168.5.7".parse().unwrap()));
        assert!(all.allows(b.ip.into(), "10.0.3.10".parse().unwrap()));
        assert!(!single.allows(b.ip.into(), "10.0.3.10".parse().unwrap()));
        assert!(!all.allows(a.ip.into(), "10.0.3.10".parse().unwrap()));
        assert!(!all.allows("8.8.8.8".parse().unwrap(), "10.0.3.10".parse().unwrap()));
        assert!(!all.allows(a.ip.into(), "8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn local_stream_survives_wildcard_transitions() {
        use std::io::{Read, Write};
        use std::net::TcpStream;
        let target = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let mut forwarder = Forwarder::start(port, target.local_addr().unwrap().port()).unwrap();
        let connect = || {
            let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
        };
        let mut client = connect();
        let (mut service, _) = target.accept().unwrap();
        service
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        // No eligible remote addresses are granted access in this test.
        let all = Scope::All(vec![]);
        for scope in [Some(&all), None, Some(&all), None] {
            assert!(forwarder.set(scope));
            assert_eq!(forwarder.shared(), scope.is_some());
            client.write_all(b"test").unwrap();
            let mut buf = [0; 4];
            service.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, b"test");
            let mut other = connect();
            let (mut other_service, _) = target.accept().unwrap();
            other_service.write_all(b"back").unwrap();
            other.read_exact(&mut buf).unwrap();
            assert_eq!(&buf, b"back");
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
        assert!(Forwarder::start(port, 1).is_err());
        drop(busy);
        let listener = Forwarder::start(port, 1).unwrap();
        assert!(listener.running());
        assert!(TcpListener::bind((n.ip, port)).is_err());
        drop(listener);
        assert!(TcpListener::bind((n.ip, port)).is_ok());
    }
}
