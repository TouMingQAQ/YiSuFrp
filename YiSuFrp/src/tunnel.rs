use serde::Deserialize;
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::Duration,
};

#[derive(Deserialize, Clone)]
#[serde(rename_all = "PascalCase", deny_unknown_fields)]
pub struct Profile {
    #[serde(skip)]
    pub proxy: String,
    version: u8,
    pub host: String,
    #[serde(skip)]
    pub endpoint: Option<SocketAddr>,
    pub port: u16,
    pub device: String,
    token: String,
    secret: String,
    #[serde(rename = "ServerCA")]
    server_ca: String,
    cert: String,
    key: String,
}

impl Profile {
    pub fn cert_changed(&self, other: &Self) -> bool {
        self.cert != other.cert
    }
    pub fn read(path: &Path) -> Result<Self, &'static str> {
        let mut data = Vec::new();
        fs::File::open(path)
            .map_err(|_| "无法打开配置文件")?
            .take(65537)
            .read_to_end(&mut data)
            .map_err(|_| "读取配置失败")?;
        if data.len() > 65536 {
            return Err("文件过大，请选择后台下载的设备配置");
        }
        Self::parse(&data)
    }
    pub fn parse(data: &[u8]) -> Result<Self, &'static str> {
        let p: Self =
            serde_json::from_slice(data).map_err(|_| "请选择 YiSuFrp 后台签发的 JSON 文件")?;
        p.validate()?;
        Ok(p)
    }
    pub fn validate(&self) -> Result<(), &'static str> {
        let p = self;
        let valid_hex = |v: &str| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit());
        if p.version != 1
            || p.host.is_empty()
            || p.host.len() > 253
            || !p
                .host
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b".-:".contains(&c))
            || p.port < 1024
            || p.device.is_empty()
            || p.device.chars().count() > 32
            || !valid_hex(&p.token)
            || !valid_hex(&p.secret)
            || !p.server_ca.starts_with("-----BEGIN CERTIFICATE-----")
            || !p.cert.starts_with("-----BEGIN CERTIFICATE-----")
            || !p.key.starts_with("-----BEGIN PRIVATE KEY-----")
        {
            return Err("配置字段无效，请重新签发设备配置");
        }
        Ok(())
    }

    fn config(&self, port: u16) -> String {
        // Only validated host / port / hex fields can enter the frp template.
        format!(
            r#"serverAddr = "{}"
serverPort = {}
auth.token = "{}"
transport.tls.enable = true
transport.tls.serverName = "{}"
transport.tls.trustedCaFile = "server-ca.crt"
transport.tls.certFile = "device.crt"
transport.tls.keyFile = "device.key"
[[visitors]]
name = "visit-home-web"
type = "stcp"
serverName = "{}"
secretKey = "{}"
bindAddr = "127.0.0.1"
bindPort = {}
"#,
            self.endpoint
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|| self.host.clone()),
            self.endpoint.map(|a| a.port()).unwrap_or(self.port),
            self.token,
            self.host,
            if self.proxy.is_empty() {
                "home-web"
            } else {
                &self.proxy
            },
            self.secret,
            port
        )
    }
}

pub struct Tunnel {
    pub(crate) listener: Option<crate::lan::Forwarder>,
    visitor_port: u16,
    kind: String,
    child: Child,
    _dir: tempfile::TempDir,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
    events: Receiver<&'static str>,
    pub login: bool,
    pub listening: bool,
    pub note: &'static str,
    pub port: u16,
}

impl Tunnel {
    pub fn available(port: u16, kind: &str) -> bool {
        if kind == "UDP" {
            std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        } else {
            TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok()
        }
    }
    pub fn start(p: &Profile, port: u16, kind: &str) -> Result<Self, &'static str> {
        if port < 1024 {
            return Err("请选择 1024 至 65535 之间的本地端口");
        }
        let busy = "本地端口已占用或不可用，请更换端口";
        let reservation = if kind == "UDP" {
            std::net::UdpSocket::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| busy)?;
            None
        } else {
            Some(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).map_err(|_| busy)?)
        };
        let dir = tempfile::Builder::new()
            .prefix("yisufrp-")
            .tempdir()
            .map_err(|_| "无法创建临时目录")?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700))
                .map_err(|_| "无法设置目录权限")?;
        }
        // Keep frpc on an internal loopback port. The client owns the user's
        // port so it can switch to a wildcard socket without restarting STCP.
        let visitor =
            TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(|_| "无法分配内部转发端口")?;
        let visitor_port = visitor.local_addr().map_err(|_| "无法读取内部端口")?.port();
        let cfg = p.config(visitor_port);
        for (name, content) in [
            ("visitor.toml", &cfg),
            ("device.key", &p.key),
            ("device.crt", &p.cert),
            ("server-ca.crt", &p.server_ca),
        ] {
            fs::write(dir.path().join(name), content).map_err(|_| "无法写入临时配置")?;
        }
        let exe = std::env::current_exe().map_err(|_| "无法定位程序目录")?;
        let bin = exe.with_file_name(format!("frpc{}", std::env::consts::EXE_SUFFIX));
        let mut cmd = Command::new(bin);
        cmd.current_dir(dir.path())
            .args(["-c", "visitor.toml"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        drop(visitor);
        drop(reservation);
        let mut child = cmd
            .spawn()
            .map_err(|_| "无法启动 frpc，请检查程序同目录的 frpc 文件")?;
        #[cfg(windows)]
        let job = match crate::job::attach(&child) {
            Ok(job) => job,
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("无法托管 frpc 进程");
            }
        };
        let stdout = child.stdout.take().unwrap();
        let (tx, events) = mpsc::channel();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let kind = if line.contains("login to server success") {
                    "login"
                } else if line.contains("start visitor success")
                    || line.contains("start visitor for name")
                {
                    "listen"
                } else if line.contains("address already in use") || line.contains("bind:") {
                    "port"
                } else if line.contains("certificate")
                    || line.contains("tls:")
                    || line.contains("token in login")
                {
                    "auth"
                } else if line.contains("try to connect to server") {
                    "dial"
                } else if line.contains("login to server failed")
                    || line.contains("login to the server failed")
                {
                    "failed"
                } else {
                    continue;
                };
                if tx.send(kind).is_err() {
                    break;
                }
            }
        });
        Ok(Self {
            listener: None,
            kind: kind.into(),
            visitor_port,
            child,
            _dir: dir,
            #[cfg(windows)]
            _job: job,
            events,
            port,
            login: false,
            listening: false,
            note: "正在建立安全连接…",
        })
    }
    pub fn poll(&mut self) -> Result<(), &'static str> {
        for event in self.events.try_iter() {
            match event {
                "login" => {
                    self.login = true;
                    self.note = "已通过身份校验"
                }
                "listen" => {
                    self.listening = true;
                    self.note = "本地转发已启动"
                }
                "port" => return Err("端口冲突，请更换本地端口"),
                "auth" => return Err("认证失败，请核对入口证书和设备授权"),
                "dial" => {
                    self.login = false;
                    self.listening = false;
                    self.note = "正在连接服务器…"
                }
                "failed" => {
                    self.login = false;
                    self.listening = false;
                    self.note = "无法连接，请检查网络或授权"
                }
                _ => {}
            }
        }
        if self.child.try_wait().ok().flatten().is_some() {
            return Err("连接已结束，请检查服务地址、网络和设备授权");
        }
        if !self.login || !self.listening {
            self.listener = None;
        } else if let Some(listener) = &self.listener {
            if !listener.running() {
                return Err("监听已停止，请检查本地端口后重试");
            }
        } else {
            self.listener = Some(
                crate::lan::Forwarder::start(self.port, self.visitor_port, &self.kind)
                    .map_err(|_| "本地端口无法监听，请更换端口")?,
            );
        }
        Ok(())
    }
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        self.listener = None;
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn check(port: u16) -> Result<String, &'static str> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let timeout = Duration::from_secs(4);
    let mut stream = TcpStream::connect_timeout(&addr, timeout).map_err(|_| "本地端口尚未监听")?;
    let _ = stream.set_read_timeout(Some(timeout));
    let _ = stream.set_write_timeout(Some(timeout));
    write!(
        stream,
        "HEAD / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|_| "请求发送失败")?;
    let mut line = String::new();
    BufReader::new(stream.take(1024))
        .read_line(&mut line)
        .map_err(|_| "网站未响应，请检查转发目标")?;
    let mut fields = line.split_whitespace();
    if fields.next().is_some_and(|s| s.starts_with("HTTP/"))
        && let Some(code) = fields
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .filter(|s| (100..600).contains(s))
    {
        return Ok(format!("HTTP {code}"));
    }
    Err("未收到 HTTP 响应，请检查服务端目标或设备授权")
}
