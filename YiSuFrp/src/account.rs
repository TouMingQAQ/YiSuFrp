use crate::{
    lan::{self, Forwarder, Network},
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
const INVALID: &str = "账号令牌格式不正确";
const TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Deserialize)]
struct Hello {
    name: String,
    ca: String,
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
        return Err("服务端未响应，请检查地址和版本");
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
    let h: Hello =
        serde_json::from_slice(&read_line(&mut socket).map_err(|_| "请检查服务端版本和入口端口")?)
            .map_err(|_| NETWORK)?;
    let ca = STANDARD.decode(h.ca).map_err(|_| NETWORK)?;
    // The first half is a public CA fingerprint. Never send the secret until
    // both the pin and rustls's normal certificate validation have succeeded.
    if digest(&SHA256, &ca).as_ref() != &key[..32] {
        return Err("服务器与令牌不匹配，未发送凭据");
    }
    let mut roots = RootCertStore::empty();
    roots.add(ca.into()).map_err(|_| "证书无效")?;
    let config =
        ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(|_| NETWORK)?
            .with_root_certificates(roots)
            .with_no_client_auth();
    let conn = ClientConnection::new(
        Arc::new(config),
        ServerName::try_from(h.name).map_err(|_| "证书名称无效")?,
    )
    .map_err(|_| NETWORK)?;
    let mut channel = StreamOwned::new(conn, socket);
    channel
        .write_all(&key[32..])
        .map_err(|_| "服务器证书验证或 TLS 连接失败")?;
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
                || !matches!(m.kind.as_str(), "HTTP" | "TCP")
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
            .and_then(|t| t.share.as_ref())
            .is_some_and(Forwarder::running)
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
        match Tunnel::start(&self.mapping.profile, self.pref.port) {
            Ok(t) => self.tunnel = Some(t),
            Err(e) => self.error = Some(e),
        }
    }
    pub fn status(&self) -> &str {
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
struct Probe(String, Sender<Result<String>>);
fn probe(c: &mut Channel, id: &str) -> Result<String> {
    let mut request = vec![3, id.len() as u8];
    request.extend_from_slice(id.as_bytes());
    let mut ok = [0];
    c.write_all(&request)
        .and_then(|_| c.flush())
        .and_then(|_| c.read_exact(&mut ok))
        .map_err(|_| NETWORK)?;
    if ok == [1] {
        Ok("TCP 目标可达".into())
    } else {
        Err("TCP 目标不可达或已撤销授权")
    }
}
pub struct Session {
    lan: Option<Network>,
    check_network: Instant,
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

fn preference_path(account: &str) -> Option<PathBuf> {
    if account.is_empty() {
        return None;
    }
    let root = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("XDG_CONFIG_HOME"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|v| PathBuf::from(v).join(".config")))?;
    Some(root.join("YiSuFrp").join(format!("ports-{account}.json")))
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
                    Ok(Probe(id, reply)) => {
                        if let Some(c) = channel.as_mut() {
                            let _ = reply.send(probe(c, &id));
                        }
                    }
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                }
            }
        });
        let mut s = Self {
            lan: None,
            check_network: Instant::now(),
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
                let restart =
                    r.mapping.profile.cert_changed(&m.profile) || r.mapping.status != m.status;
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
    pub fn lan(&self) -> Option<&Network> {
        self.lan.as_ref()
    }

    pub fn set_lan(&mut self, network: Option<Network>) {
        self.lan_error = None;
        self.stop_lan();
        self.lan = network;
        self.check_network = Instant::now();
        self.update_lan();
    }

    fn stop_lan(&mut self) {
        self.lan = None;
        for route in &mut self.routes {
            if let Some(t) = &mut route.tunnel {
                t.share = None;
            }
        }
    }

    fn update_lan(&mut self) {
        let Some(net) = &self.lan else { return };
        if Instant::now() >= self.check_network {
            self.check_network = Instant::now() + Duration::from_secs(3);
            if !lan::networks().is_ok_and(|all| all.contains(net)) {
                self.lan_error = Some("所选网络已不可用，局域网共享已关闭".into());
                self.stop_lan();
                return;
            }
        }
        for route in &mut self.routes {
            let Some(t) = &mut route.tunnel else { continue };
            if !t.login || !t.listening {
                t.share = None;
                continue;
            }
            if t.share.is_none() {
                t.share = Forwarder::start(net, t.port).ok();
            }
            if !t.share.as_ref().is_some_and(Forwarder::running) {
                self.lan_error = Some(format!(
                    "无法监听 {}:{}，已关闭全部共享，本机访问不受影响",
                    net.ip, t.port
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
                if let Some(net) = &self.lan {
                    TcpListener::bind((net.ip, port))
                        .map_err(|_| "局域网端口被占用，已保留原映射")?;
                }
                TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                    .map_err(|_| "端口被占用，已保留原映射")?;
                r.tunnel = None
            }
            r.pref = Preference {
                port,
                enabled: true,
            };
            r.draft = port.to_string();
            r.start()
        }
        self.save();
        Ok(())
    }
    pub fn check_tcp(&self, i: usize) -> Receiver<Result<String>> {
        let (tx, rx) = mpsc::channel();
        let _ = self
            .probes
            .send(Probe(self.routes[i].mapping.id.clone(), tx));
        rx
    }
    pub fn choose_port(&mut self, i: usize) -> Result<()> {
        for _ in 0..16 {
            let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
                .and_then(|l| l.local_addr())
                .map_err(|_| "没有可用端口")?
                .port();
            if self.routes.iter().all(|r| r.port() != port)
                && self
                    .lan
                    .as_ref()
                    .is_none_or(|net| TcpListener::bind((net.ip, port)).is_ok())
            {
                self.routes[i].draft = port.to_string();
                return self.set(i, true);
            }
        }
        Err("没有可用端口")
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
                    return Ok(());
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("连接已断开，请检查网络或账号授权");
                }
            }
        }
    }
}
