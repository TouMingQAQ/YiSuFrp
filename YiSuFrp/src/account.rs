use crate::{
    lan::{Forwarder, Scope},
    subscription::Subscription,
    tunnel::{Profile, Tunnel},
};
use base64::{
    Engine,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use ring::digest::{SHA256, digest};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned, pki_types::ServerName};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream, ToSocketAddrs},
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

type Channel = StreamOwned<ClientConnection, TcpStream>;
type Result<T> = std::result::Result<T, &'static str>;
const NETWORK: &str = "无法连接服务器，请检查地址和端口";
const NO_RESPONSE: &str = "服务端未响应，请检查地址和版本";
const NO_HELLO: &str = "请检查服务端版本和入口端口";
const INVALID: &str = "账号令牌格式不正确";
const TIMEOUT: Duration = Duration::from_secs(5);

const RETRY_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Reconnect {
    pub due: Option<Instant>,
    pub attempt: u32,
    pub account: String,
}

impl Reconnect {
    pub fn schedule(&mut self) {
        self.attempt = self.attempt.saturating_add(1);
        self.due = Some(Instant::now() + RETRY_INTERVAL);
    }

    pub fn active(&self) -> bool {
        self.attempt > 0
    }

    pub fn status(&self) -> String {
        match self.due {
            Some(at) => {
                let seconds = at
                    .saturating_duration_since(Instant::now())
                    .as_secs_f32()
                    .ceil();
                format!("{seconds} 秒后进行第 {} 次重连", self.attempt)
            }
            None => format!("正在进行第 {} 次重连…", self.attempt),
        }
    }

    pub fn ready(&self) -> bool {
        self.due.is_some_and(|at| Instant::now() >= at)
    }
}

#[derive(Deserialize)]
struct Hello {
    name: String,
    ca: String,
}

pub fn valid_token(token: &str) -> bool {
    decode(token).is_ok()
}
fn decode(token: &str) -> Result<Vec<u8>> {
    URL_SAFE_NO_PAD
        .decode(token.trim().strip_prefix("ys2_").ok_or(INVALID)?)
        .ok()
        .filter(|v| v.len() == 64)
        .ok_or(INVALID)
}
fn read_line(r: impl Read) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    BufReader::new(r.take(512 * 1024))
        .read_until(b'\n', &mut out)
        .map_err(|_| NETWORK)?;
    if out.last() != Some(&b'\n') {
        return Err(NO_RESPONSE);
    }
    Ok(out)
}
fn login(address: &str, token: &str) -> Result<(Directory, Channel)> {
    let key = decode(token)?;
    let address = address.trim();
    let address = if address.contains(':') {
        address.to_owned()
    } else {
        format!("{address}:7000")
    };
    let addr = address
        .to_socket_addrs()
        .map_err(|_| NETWORK)?
        .find(|v| v.is_ipv4())
        .ok_or(NETWORK)?;
    let mut socket = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|_| NETWORK)?;
    socket.set_nodelay(true).map_err(|_| NETWORK)?;
    socket
        .set_read_timeout(Some(TIMEOUT))
        .map_err(|_| NETWORK)?;
    socket
        .set_write_timeout(Some(TIMEOUT))
        .map_err(|_| NETWORK)?;
    socket.write_all(b"YISU3\n").map_err(|_| NETWORK)?;
    let h: Hello = serde_json::from_slice(&read_line(&mut socket).map_err(|_| NO_HELLO)?)
        .map_err(|_| NETWORK)?;
    let ca = STANDARD.decode(h.ca).map_err(|_| NETWORK)?;
    // The first half is a public CA fingerprint. Never send the secret until
    // both the pin and rustls's normal certificate validation have succeeded.
    if digest(&SHA256, &ca).as_ref() != &key[..32] {
        return Err("服务器与令牌不匹配，未发送凭据");
    }
    let mut roots = RootCertStore::empty();
    roots.add(ca.into()).map_err(|_| "证书无效")?;
    let mut config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| NETWORK)?
            .with_root_certificates(roots)
            .with_no_client_auth();
    // Older servers ignore ALPN and keep sending the original HTTP/TCP directory.
    config.alpn_protocols = vec![b"yisu-mappings/2".to_vec()];
    let conn = ClientConnection::new(
        Arc::new(config),
        ServerName::try_from(h.name).map_err(|_| "证书名称无效")?,
    )
    .map_err(|_| NETWORK)?;
    let mut channel = StreamOwned::new(conn, socket);
    channel.write_all(&key[32..]).map_err(|e| match e.kind() {
        std::io::ErrorKind::InvalidData => "服务器证书验证或 TLS 连接失败",
        _ => NETWORK,
    })?;
    channel.flush().map_err(|_| NETWORK)?;
    let data = read_line(&mut channel)?;
    if data == b"null\n" {
        return Err("令牌无效、已过期或服务已暂停");
    }
    Ok((Directory::parse(&data, addr)?, channel))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Directory {
    account: String,
    device: String,
    mappings: Vec<Mapping>,
}
#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Mapping {
    #[serde(rename = "ID")]
    pub id: String,
    pub name: String,
    pub kind: String,
    pub status: String,
    pub target_port: u16,
    pub local_port: u16,
    profile: Profile,
}

impl Directory {
    fn parse(data: &[u8], addr: SocketAddr) -> Result<Self> {
        let mut dir: Self = serde_json::from_slice(data).map_err(|_| "映射列表格式无效")?;
        let hex = |id: &str| id.len() == 20 && id.bytes().all(|b| b.is_ascii_hexdigit());
        if !hex(&dir.account) || dir.mappings.len() > 32 {
            return Err("账号或映射数量无效");
        }
        let mut seen = std::collections::HashSet::new();
        for m in &mut dir.mappings {
            if !(m.id == "home-web" || m.id.strip_prefix("map-").is_some_and(hex))
                || !seen.insert(m.id.clone())
                || m.local_port < 1024
                || m.target_port == 0
                || !matches!(m.kind.as_str(), "HTTP" | "TCP" | "UDP" | "V2RAY")
            {
                return Err("映射参数无效");
            }
            m.profile.validate()?;
            m.profile.endpoint = Some(addr);
            m.profile.proxy = m.id.clone();
        }
        Ok(dir)
    }
}

#[derive(Serialize, Deserialize, Clone, Copy)]
struct Preference {
    port: u16,
    enabled: bool,
}
type Preferences = BTreeMap<String, Preference>;

pub struct Route {
    pub mapping: Mapping,
    pub draft: String,
    pub tunnel: Option<Tunnel>,
    pub error: Option<&'static str>,
    pref: Preference,
}
impl Route {
    pub fn ready(&self) -> bool {
        self.tunnel.as_ref().is_some_and(|t| t.login && t.listening)
    }
    pub fn shared(&self) -> bool {
        self.tunnel
            .as_ref()
            .and_then(|t| t.listener.as_ref())
            .is_some_and(Forwarder::shared)
    }
    pub fn port(&self) -> u16 {
        self.tunnel.as_ref().map_or(self.pref.port, |t| t.port)
    }
    pub fn enabled(&self) -> bool {
        self.pref.enabled
    }
    pub fn dirty(&self) -> bool {
        self.draft != self.pref.port.to_string()
    }
    pub fn retry(&mut self) {
        self.start()
    }
    fn start(&mut self) {
        self.error = None;
        if self.mapping.status != "ready" || !self.pref.enabled || self.tunnel.is_some() {
            return;
        }
        match Tunnel::start(&self.mapping.profile, self.pref.port, &self.mapping.kind) {
            Ok(t) => self.tunnel = Some(t),
            Err(e) => self.error = Some(e),
        }
    }
    pub fn status(&self) -> &'static str {
        if let Some(e) = self.error {
            return e;
        }
        if !self.enabled() {
            return "已停用";
        }
        if self.mapping.status == "error" {
            return "服务端异常";
        }
        if self.mapping.status != "ready" {
            return "服务端启动中";
        }
        if self.ready() {
            return "已监听";
        }
        self.tunnel.as_ref().map_or("未启动", |t| t.note)
    }
}

struct Sample(Duration, Option<Directory>);
struct Probe(String, bool, Sender<Result<String>>);
fn probe(c: &mut Channel, id: &str, socks: bool) -> Result<String> {
    let mut request = vec![3, id.len() as u8];
    request.extend_from_slice(id.as_bytes());
    let mut ok = [0];
    c.write_all(&request)
        .and_then(|_| c.flush())
        .and_then(|_| c.read_exact(&mut ok))
        .map_err(|_| NETWORK)?;
    if socks {
        return if ok == [1] {
            Ok("SOCKS5 握手成功".into())
        } else {
            Err("请检查免密 SOCKS5 目标和映射授权")
        };
    }
    if ok == [1] {
        Ok("TCP 目标可达".into())
    } else {
        Err("TCP 目标不可达或已撤销授权")
    }
}
pub struct Session {
    account: String,
    subscription: Option<Subscription>,
    lan_subscriptions: BTreeMap<Ipv4Addr, std::result::Result<Subscription, Instant>>,
    pub subscription_error: bool,
    lan: Option<Scope>,
    check_network: Instant,
    retry_routes: Instant,
    pub lan_error: Option<String>,
    pub routes: Vec<Route>,
    pub name: String,
    pub latency: Option<Duration>,
    samples: Receiver<Sample>,
    probes: Sender<Probe>,
    path: Option<PathBuf>,
    prefs: Preferences,
    pub save_error: bool,
}

pub fn config_dir() -> Option<PathBuf> {
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")))?;
    Some(root.join("YiSuFrp"))
}
fn preference_path(account: &str) -> Option<PathBuf> {
    if account.is_empty() {
        return None;
    }
    Some(config_dir()?.join(format!("ports-{account}.json")))
}
fn sample(c: &mut Channel) -> Result<Sample> {
    let start = Instant::now();
    c.write_all(&[1])
        .and_then(|_| c.flush())
        .map_err(|_| NETWORK)?;
    let mut b = [0];
    c.read_exact(&mut b).map_err(|_| NETWORK)?;
    if b != [1] {
        return Err(NETWORK);
    }
    let latency = start.elapsed();
    c.write_all(&[2])
        .and_then(|_| c.flush())
        .map_err(|_| NETWORK)?;
    let data = read_line(&mut *c)?;
    let dir = if data == b"null\n" {
        None
    } else {
        Some(Directory::parse(
            &data,
            c.sock.peer_addr().map_err(|_| NETWORK)?,
        )?)
    };
    Ok(Sample(latency, dir))
}

/// An authenticated control channel. Listing mappings or checking credentials
/// must never start a visitor or change the user's port preferences.
pub struct Authenticated(Directory, Channel);

impl Authenticated {
    pub fn login(server: &str, token: &str) -> Result<Self> {
        login(server, token).map(|(dir, channel)| Self(dir, channel))
    }
    pub fn mappings(&self) -> &[Mapping] {
        &self.0.mappings
    }
    pub fn start(self) -> Session {
        Session::start(self.0, Some(self.1))
    }
}

impl Session {
    pub fn connect(server: &str, token: &str) -> Result<Self> {
        Ok(Authenticated::login(server, token)?.start())
    }
    pub fn legacy(profile: Profile) -> Self {
        Self::start(
            Directory {
                account: String::new(),
                device: profile.device.clone(),
                mappings: vec![Mapping {
                    id: "home-web".into(),
                    name: "默认网站".into(),
                    kind: "HTTP".into(),
                    status: "ready".into(),
                    target_port: 0,
                    local_port: 18080,
                    profile,
                }],
            },
            None,
        )
    }
    fn start(dir: Directory, mut channel: Option<Channel>) -> Self {
        let path = preference_path(&dir.account);
        let prefs = path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let (tx, samples) = mpsc::sync_channel(4);
        let (probes, rx) = mpsc::channel::<Probe>();
        let legacy = dir
            .mappings
            .first()
            .map(|m| (m.profile.host.clone(), m.profile.port));
        thread::spawn(move || {
            loop {
                let result = if let Some(c) = channel.as_mut() {
                    sample(c)
                } else {
                    let Some((host, port)) = &legacy else { break };
                    let Ok(mut addrs) = (host.as_str(), *port).to_socket_addrs() else {
                        break;
                    };
                    let Some(addr) = addrs.find(SocketAddr::is_ipv4) else {
                        break;
                    };
                    let start = Instant::now();
                    if TcpStream::connect_timeout(&addr, TIMEOUT).is_err() {
                        break;
                    }
                    Ok(Sample(start.elapsed(), None))
                };
                let Ok(update) = result else { break };
                match tx.try_send(update) {
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                    Err(mpsc::TrySendError::Full(update)) if update.1.is_some() => {
                        if tx.send(update).is_err() {
                            break;
                        }
                    }
                    _ => {}
                }
                match rx.recv_timeout(Duration::from_secs(3)) {
                    Ok(Probe(id, socks, reply)) => {
                        if let Some(c) = channel.as_mut() {
                            let _ = reply.send(probe(c, &id, socks));
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        let mut s = Self {
            account: dir.account.clone(),
            subscription: None,
            lan_subscriptions: BTreeMap::new(),
            subscription_error: false,
            lan: None,
            check_network: Instant::now(),
            retry_routes: Instant::now() + RETRY_INTERVAL,
            lan_error: None,
            path,
            prefs,
            routes: vec![],
            name: String::new(),
            latency: None,
            samples,
            probes,
            save_error: false,
        };
        let first = s.path.as_ref().is_none_or(|p| !p.exists());
        s.sync(dir, first);
        s
    }
    fn sync(&mut self, dir: Directory, first: bool) {
        self.name = dir.device;
        self.routes
            .retain(|r| dir.mappings.iter().any(|m| m.id == r.mapping.id));
        for m in dir.mappings {
            if let Some(r) = self.routes.iter_mut().find(|r| r.mapping.id == m.id) {
                let restart = r.mapping.kind != m.kind
                    || r.mapping.profile.cert_changed(&m.profile)
                    || r.mapping.status != m.status;
                r.mapping = m;
                if restart {
                    r.tunnel = None;
                    r.start()
                }
            } else {
                let pref = *self.prefs.entry(m.id.clone()).or_insert(Preference {
                    port: m.local_port,
                    enabled: first,
                });
                let mut route = Route {
                    draft: pref.port.to_string(),
                    pref,
                    mapping: m,
                    tunnel: None,
                    error: None,
                };
                route.start();
                self.routes.push(route);
            }
        }
        self.save()
    }
    fn save(&mut self) {
        for r in &self.routes {
            self.prefs.insert(r.mapping.id.clone(), r.pref);
        }
        if let Some(path) = &self.path {
            self.save_error = (|| -> std::io::Result<()> {
                let parent = path.parent().unwrap();
                std::fs::create_dir_all(parent)?;
                let mut tmp = tempfile::NamedTempFile::new_in(parent)?;
                serde_json::to_writer(&mut tmp, &self.prefs)?;
                tmp.persist(path)?;
                Ok(())
            })()
            .is_err()
        }
    }
    pub fn subscription_url(&self) -> Option<&str> {
        self.subscription.as_ref().map(|s| s.url.as_str())
    }
    /// A missing URL means the listener for this particular NIC failed to bind.
    pub fn lan_subscriptions(&self) -> impl ExactSizeIterator<Item = (Ipv4Addr, Option<&str>)> {
        self.lan_subscriptions
            .iter()
            .map(|(&ip, sub)| (ip, sub.as_ref().ok().map(|s| s.url.as_str())))
    }

    fn refresh_subscription(&mut self) {
        let mut nodes = Vec::new();
        let mut shared = Vec::new();
        for route in &self.routes {
            if route.mapping.kind == "V2RAY" && route.ready() {
                let node = (route.mapping.name.clone(), route.port());
                if route.shared() {
                    shared.push(node.clone());
                }
                nodes.push(node);
            }
        }
        if shared.is_empty() {
            self.lan_subscriptions.clear();
        } else if let Some(scope) = &self.lan {
            for net in scope.networks() {
                let ip = net.ip;
                match self.lan_subscriptions.get_mut(&ip) {
                    Some(Ok(sub)) => {
                        if sub.update(&shared) {
                            continue;
                        }
                    }
                    Some(Err(retry)) if Instant::now() < *retry => continue,
                    _ => {}
                }
                let reserved: Vec<_> = self.routes.iter().map(Route::port).collect();
                let sub =
                    Subscription::start_lan(&self.account, shared.clone(), &reserved, ip, scope)
                        .map_err(|_| Instant::now() + RETRY_INTERVAL);
                self.lan_subscriptions.insert(ip, sub);
            }
        }
        self.subscription_error = false;
        if nodes.is_empty() {
            self.subscription = None;
        } else if let Some(sub) = &mut self.subscription {
            if !sub.update(&nodes) {
                self.subscription = None;
                self.subscription_error = true
            }
        } else {
            let reserved: Vec<_> = self.routes.iter().map(Route::port).collect();
            self.subscription = Subscription::start(&self.account, nodes, &reserved).ok();
            self.subscription_error = self.subscription.is_none();
        }
    }

    pub fn lan(&self) -> Option<&Scope> {
        self.lan.as_ref()
    }

    pub fn set_lan(&mut self, network: Option<Scope>) {
        self.lan_error = None;
        self.stop_lan();
        self.lan = network;
        self.check_network = Instant::now();
        self.update_lan();
        self.refresh_subscription();
    }

    fn stop_lan(&mut self) {
        self.lan_subscriptions.clear();
        self.lan = None;
        for route in &mut self.routes {
            if let Some(listener) = route.tunnel.as_mut().and_then(|t| t.listener.as_mut()) {
                listener.set(None);
            }
        }
    }

    fn update_lan(&mut self) {
        let Some(scope) = &mut self.lan else { return };
        if Instant::now() >= self.check_network {
            self.check_network = Instant::now() + Duration::from_secs(3);
            let previous = scope.clone();
            if let Err(error) = scope.refresh() {
                self.lan_error = Some(format!("{error}，局域网共享已关闭"));
                self.stop_lan();
                return;
            }
            // Listeners capture the destination and permitted sources at bind time.
            if *scope != previous {
                self.lan_subscriptions.clear();
            }
        }
        for route in &mut self.routes {
            let Some(t) = &mut route.tunnel else { continue };
            if let Some(listener) = &mut t.listener
                && !listener.set(Some(scope))
            {
                self.lan_error = Some(format!(
                    "无法监听 {}:{}，已关闭共享，请检查端口占用",
                    scope.bind_ip(),
                    t.port
                ));
                self.stop_lan();
                return;
            }
        }
    }

    pub fn set(&mut self, i: usize, on: bool) -> Result<()> {
        if !on {
            let r = &mut self.routes[i];
            r.tunnel = None;
            r.pref.enabled = false;
            r.error = None;
        } else {
            let port = self.routes[i]
                .draft
                .parse::<u16>()
                .ok()
                .filter(|p| *p >= 1024)
                .ok_or("本地端口范围为 1024 至 65535")?;
            if self
                .routes
                .iter()
                .enumerate()
                .any(|(j, r)| i != j && r.enabled() && r.port() == port)
            {
                return Err("本地端口与其他映射重复");
            }
            let r = &mut self.routes[i];
            if r.port() != port && r.tunnel.is_some() {
                if let Some(scope) = &self.lan
                    && !scope.port_available(port, &r.mapping.kind)
                {
                    return Err("局域网端口被占用，已保留原映射");
                }
                if !Tunnel::available(port, &r.mapping.kind) {
                    return Err("端口被占用，已保留原映射");
                }
                r.tunnel = None
            }
            r.pref = Preference {
                port,
                enabled: true,
            };
            r.draft = port.to_string();
            r.start()
        }
        self.refresh_subscription();
        self.save();
        Ok(())
    }
    pub fn check_tcp(&self, i: usize) -> Receiver<Result<String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self.probes.send(Probe(
            self.routes[i].mapping.id.clone(),
            self.routes[i].mapping.kind == "V2RAY",
            tx,
        ));
        rx
    }
    pub fn choose_port(&mut self, i: usize) -> Result<()> {
        for _ in 0..16 {
            let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .and_then(|l| l.local_addr())
                .map_err(|_| "没有可用端口")?
                .port();
            if self.routes.iter().all(|r| r.port() != port)
                && Tunnel::available(port, &self.routes[i].mapping.kind)
                && self
                    .lan
                    .as_ref()
                    .is_none_or(|net| net.port_available(port, &self.routes[i].mapping.kind))
            {
                self.routes[i].draft = port.to_string();
                return self.set(i, true);
            }
        }
        Err("没有可用端口")
    }
    pub fn retry_failed_routes(&mut self) -> usize {
        if Instant::now() < self.retry_routes {
            return 0;
        }
        self.retry_routes = Instant::now() + RETRY_INTERVAL;
        let mut count = 0;
        for route in &mut self.routes {
            if route.enabled() && route.error.is_some() {
                route.retry();
                count += 1;
            }
        }
        count
    }
    pub fn poll(&mut self) -> Result<()> {
        for r in &mut self.routes {
            if let Some(t) = &mut r.tunnel
                && let Err(e) = t.poll()
            {
                r.error = Some(e);
                r.tunnel = None;
            }
        }
        loop {
            match self.samples.try_recv() {
                Ok(Sample(d, dir)) => {
                    self.latency = Some(d);
                    if let Some(dir) = dir {
                        self.sync(dir, false)
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {
                    self.update_lan();
                    self.refresh_subscription();
                    return Ok(());
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.lan_subscriptions.clear();
                    self.subscription = None;
                    return Err("连接已断开，请检查网络或账号授权");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retry_interval_stays_at_five_seconds_until_logout() {
        let mut retry = Reconnect::default();
        for attempt in 1..=100 {
            let start = Instant::now();
            retry.schedule();
            let due = retry.due.unwrap();
            assert!(due >= start + Duration::from_secs(5));
            assert!(due <= Instant::now() + Duration::from_secs(5));
            assert_eq!(retry.attempt, attempt);
            assert!(retry.active());
            assert!(!retry.ready());
            retry.due = Some(Instant::now());
            assert!(retry.ready());
        }
        retry = Reconnect::default();
        assert!(!retry.ready());
        assert!(!retry.active());
    }
}
