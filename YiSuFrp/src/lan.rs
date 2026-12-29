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

#[derive(Clone, Debug, Eq, PartialEq)]
struct Subnet {
    base: Ipv4Addr,
    mask: Ipv4Addr,
}

impl Subnet {
    fn parse(cidr: &str) -> Result<Self, &'static str> {
        const INVALID: &str = "--lan-from 需要私有 IPv4 网段，如 192.168.1.0/24 或 172.18.0.1/32";
        let (addr, prefix) = cidr.trim().split_once('/').ok_or(INVALID)?;
        let base = addr.parse::<Ipv4Addr>().map_err(|_| INVALID)?;
        let prefix = prefix.parse::<u8>().map_err(|_| INVALID)?;
        if !(1..=32).contains(&prefix) {
            return Err(INVALID);
        }
        let mask = Ipv4Addr::from_bits(u32::MAX << (32 - prefix));
        if base & mask != base || !base.is_private() || !(base | !mask).is_private() {
            return Err(INVALID);
        }
        Ok(Self { base, mask })
    }

    fn contains(&self, ip: Ipv4Addr) -> bool {
        ip & self.mask == self.base
    }
}

/// The wildcard listener includes loopback. Its concrete LAN addresses are
/// also the destination allowlist and the addresses shown to other devices.
#[derive(Clone, Debug, Eq, PartialEq)]
enum Binding {
    One(Network),
    All(Vec<Network>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Scope {
    binding: Binding,
    // Docker DNAT may retain a LAN address outside the container's subnet.
    // Explicit sources replace the implicit subnet, including on refresh.
    sources: Vec<Subnet>,
}

impl Scope {
    fn new(binding: Binding) -> Self {
        Self {
            binding,
            sources: vec![],
        }
    }

    pub fn with_sources(mut self, cidrs: &str) -> Result<Self, &'static str> {
        self.sources = cidrs
            .split(',')
            .map(Subnet::parse)
            .collect::<Result<_, _>>()?;
        Ok(self)
    }

    pub fn networks(&self) -> &[Network] {
        match &self.binding {
            Binding::One(net) => std::slice::from_ref(net),
            Binding::All(nets) => nets,
        }
    }

    pub fn bind_ip(&self) -> Ipv4Addr {
        match &self.binding {
            Binding::One(net) => net.ip,
            Binding::All(_) => Ipv4Addr::UNSPECIFIED,
        }
    }

    pub fn title(&self) -> String {
        match &self.binding {
            Binding::One(net) => net.ip.to_string(),
            Binding::All(nets) => format!("所有网卡（{} 个地址）", nets.len()),
        }
    }

    pub fn label(&self) -> String {
        match &self.binding {
            Binding::One(net) => net.label(),
            Binding::All(_) => "所有网卡  ·  0.0.0.0".into(),
        }
    }

    pub fn refresh(&mut self) -> Result<(), &'static str> {
        let current = networks()?;
        match &mut self.binding {
            Binding::One(net) if !current.contains(net) => return Err("所选网卡已不可用"),
            Binding::One(_) => {}
            Binding::All(nets) => *nets = current,
        }
        Ok(())
    }

    pub(crate) fn allows(&self, destination: IpAddr, peer: IpAddr) -> bool {
        let IpAddr::V4(ip) = peer else { return false };
        self.networks().iter().any(|net| {
            destination == net.ip
                && if self.sources.is_empty() {
                    net.allows(peer)
                } else {
                    self.sources.iter().any(|source| source.contains(ip))
                }
        })
    }

    pub fn port_available(&self, port: u16, kind: &str) -> bool {
        if kind == "UDP" {
            return self
                .networks()
                .iter()
                .all(|n| std::net::UdpSocket::bind((n.ip, port)).is_ok());
        }
        TcpListener::bind((self.bind_ip(), port)).is_ok()
    }
}

pub fn choices() -> Result<Vec<Scope>, &'static str> {
    let nets = networks()?;
    let mut scopes: Vec<_> = nets
        .iter()
        .cloned()
        .map(|net| Scope::new(Binding::One(net)))
        .collect();
    scopes.push(Scope::new(Binding::All(nets)));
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

async fn bridge(mut peer: TcpStream, target: u16, socks: bool) {
    if socks {
        let _ = crate::datagram::socks(peer, target).await;
        return;
    }
    let connect = TcpStream::connect((Ipv4Addr::LOCALHOST, target));
    if let Ok(Ok(mut local)) = tokio::time::timeout(Duration::from_secs(4), connect).await {
        let _ = tokio::io::copy_bidirectional(&mut peer, &mut local).await;
    }
}

async fn serve(
    mut primary: AsyncListener,
    socks: bool,
    port: u16,
    target: u16,
    mut changes: mpsc::UnboundedReceiver<Change>,
) -> io::Result<()> {
    let mut scope: Option<Scope> = None;
    let mut secondary: Option<AsyncListener> = None;
    let mut local = JoinSet::new();
    let mut remote = JoinSet::new();
    let mut reported_denial = false;
    loop {
        let accepted = tokio::select! {
            change = changes.recv() => {
                let Some(change) = change else { return Ok(()) };
                remote.shutdown().await;
                reported_denial = false;
                secondary = None;
                let was_all = scope.as_ref().is_some_and(|s| s.bind_ip().is_unspecified());
                let all = change.scope.as_ref().is_some_and(|s| s.bind_ip().is_unspecified());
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
                if let Some(next) = &change.scope && !all {
                    secondary = bind(next.bind_ip(), port).ok();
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
            local.spawn(bridge(stream, target, socks));
        } else if let Some(scope) = &scope
            && remote.len() < 128
        {
            if scope.allows(addr.ip(), peer.ip()) {
                remote.spawn(bridge(stream, target, socks));
            } else if !scope.sources.is_empty() && !reported_denial {
                // Report once per listener so a Docker proxy is diagnosable without flooding logs.
                reported_denial = true;
                eprintln!(
                    "端口 {port} 拒绝来源 {}，请检查 --lan-from 和 Docker 的来源地址转换",
                    peer.ip()
                );
            }
        }
    }
}

fn bind_udp(ip: Ipv4Addr, port: u16) -> io::Result<tokio::net::UdpSocket> {
    let socket = std::net::UdpSocket::bind((ip, port))?;
    socket.set_nonblocking(true)?;
    tokio::net::UdpSocket::from_std(socket)
}

async fn serve_udp(
    primary: tokio::net::UdpSocket,
    port: u16,
    target: u16,
    mut changes: mpsc::UnboundedReceiver<Change>,
) {
    let local = crate::datagram::serve(primary, target, None);
    tokio::pin!(local);
    let mut remote = JoinSet::new();
    loop {
        tokio::select! {
            _ = &mut local => return,
            Some(_) = remote.join_next(), if !remote.is_empty() => return,
            change = changes.recv() => {
                let Some(change) = change else { return };
                remote.shutdown().await;
                let mut ok = true;
                if let Some(scope) = change.scope {
                    // Binding each interface keeps the destination IP available for ACL checks.
                    for net in scope.networks() {
                        let Ok(socket) = bind_udp(net.ip, port) else {
                            remote.shutdown().await;
                            ok = false;
                            break;
                        };
                        remote.spawn(crate::datagram::serve(socket, target, Some(scope.clone())));
                    }
                }
                let _ = change.result.send(ok);
            }
        }
    }
}

impl Forwarder {
    pub fn start(port: u16, target: u16, kind: &str) -> io::Result<Self> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        let guard = rt.enter();
        let (tcp, udp) = if kind == "UDP" {
            (None, Some(bind_udp(Ipv4Addr::LOCALHOST, port)?))
        } else {
            (Some(bind(Ipv4Addr::LOCALHOST, port)?), None)
        };
        drop(guard);
        let socks = kind == "V2RAY";
        let (changes, rx) = mpsc::unbounded_channel();
        let worker = thread::Builder::new()
            .name(format!("listener-{port}"))
            .spawn(move || {
                if let Some(listener) = tcp {
                    let _ = rt.block_on(serve(listener, socks, port, target, rx));
                } else if let Some(socket) = udp {
                    rt.block_on(serve_udp(socket, port, target, rx));
                }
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
        let single = Scope::new(Binding::One(a.clone()));
        let all = Scope::new(Binding::All(vec![a.clone(), b.clone()]));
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
    fn published_port_only_accepts_configured_lan_sources() {
        let bridge = Network {
            ip: Ipv4Addr::new(172, 18, 0, 2),
            mask: Ipv4Addr::new(255, 255, 0, 0),
            name: "eth0".into(),
            index: None,
        };
        let dst = bridge.ip.into();
        let client = "192.168.5.27".parse().unwrap();
        for binding in [
            Binding::One(bridge.clone()),
            Binding::All(vec![bridge.clone()]),
        ] {
            let scope = Scope::new(binding);
            assert!(!scope.allows(dst, client));
            let scope = scope.with_sources("192.168.5.0/24, 172.18.0.1/32").unwrap();
            assert!(scope.allows(dst, client));
            assert!(scope.allows(dst, "172.18.0.1".parse().unwrap()));
            assert!(!scope.allows("172.19.0.2".parse().unwrap(), client));
            for peer in ["172.18.0.3", "192.168.6.1", "8.8.8.8", "::1", "127.0.0.1"] {
                assert!(!scope.allows(dst, peer.parse().unwrap()));
            }
        }
    }

    #[test]
    fn malformed_or_nonprivate_sources_fail_closed() {
        for value in [
            "",
            "0.0.0.0/0",
            "172.16.0.0/11",
            "10.0.0.0/7",
            "192.168.1.1/24",
            "127.0.0.1/32",
            "1.2.3.4/32",
            "10.0.0.1/33",
            "192.168.1.0/24,",
            "10.0.0.0/8,8.8.8.8/32",
            "::/0",
        ] {
            assert!(
                Scope::new(Binding::All(vec![]))
                    .with_sources(value)
                    .is_err(),
                "{value}"
            );
        }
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
        let mut forwarder =
            Forwarder::start(port, target.local_addr().unwrap().port(), "TCP").unwrap();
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
        let all = Scope::new(Binding::All(vec![]));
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
        assert!(Forwarder::start(port, 1, "TCP").is_err());
        drop(busy);
        let listener = Forwarder::start(port, 1, "TCP").unwrap();
        assert!(listener.running());
        assert!(TcpListener::bind((n.ip, port)).is_err());
        drop(listener);
        assert!(TcpListener::bind((n.ip, port)).is_ok());
    }
}
