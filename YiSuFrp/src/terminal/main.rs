//! Console subsystem on Windows. Also runs without a terminal under systemd.
mod store;
mod ui;

use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    terminal,
};
use std::{
    env,
    io::{self, BufRead, IsTerminal, Read, Write},
    process::ExitCode,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
    time::Duration,
};
use store::{Credentials, Store};
use yisufrp::account::{Authenticated, Reconnect, Session};
use yisufrp::lan;

static STOP: AtomicBool = AtomicBool::new(false);
const TICK: Duration = Duration::from_millis(200);
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("YiSuFrp: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    let cmd = args.first().map_or("tui", String::as_str);
    if matches!(cmd, "--help" | "-h" | "help") {
        println!(
            "YiSuFrp TUI {}\n\
            yisufrp-tui                 打开交互界面\n\
            yisufrp-tui login 地址[:端口]  从标准输入读取令牌，验证后保存\n\
            yisufrp-tui run             使用已保存的登录信息持续运行并自动重连\n\
            yisufrp-tui run --lan IPv4  指定本机网卡，0.0.0.0 表示所有网卡（同网段免令牌）\n\
            yisufrp-tui run --lan 0.0.0.0 --lan-from 192.168.1.0/24  仅允许指定私有来源网段（可用逗号分隔）\n\
            yisufrp-tui networks        列出可共享的本机局域网地址\n\
            yisufrp-tui list            查看授权映射和服务端建议端口，不启动转发\n\
            yisufrp-tui logout          清除终端版的登录信息\n\
            Ctrl+C 退出并停止转发。请勿将令牌放入命令行参数。",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    if matches!(cmd, "--version" | "-V") {
        println!("YiSuFrp TUI {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if !matches!(
        (cmd, args.len()),
        ("tui", 0 | 1) | ("list" | "logout" | "networks", 1) | ("login", 2)
    ) && cmd != "run"
    {
        return Err("参数错误，请使用 --help 查看用法。令牌只从标准输入读取。".into());
    }
    if cmd == "networks" {
        for net in lan::choices()? {
            println!("{}", net.label());
        }
        return Ok(());
    }
    let run_lan = if cmd == "run" {
        run_scope(&args[1..])?
    } else {
        None
    };
    let store = Store::current()?;
    if cmd == "list" {
        let login = saved(&store)?;
        let auth = Authenticated::login(&login.server, &login.token)?;
        println!("类型\t建议端口\t服务状态\t映射名称");
        for m in auth.mappings() {
            println!(
                "{}\t{}\t{}\t{}",
                m.kind,
                m.local_port,
                clean(&m.status),
                clean(&m.name)
            );
        }
        return Ok(());
    }
    let _lock = store.lock()?;
    ctrlc::set_handler(|| STOP.store(true, Ordering::Relaxed))?;
    match cmd {
        "logout" => {
            store.forget()?;
            println!("已清除终端版登录记录，端口偏好已保留。");
        }
        "login" => {
            let login = Credentials {
                server: args[1].trim().to_owned(),
                token: read_token()?,
            };
            if !login.valid_input() {
                return Err("地址或令牌格式不正确".into());
            }
            Authenticated::login(&login.server, &login.token)?;
            store.save(&login)?;
            println!("验证成功。{}", ui::STORAGE_NOTE);
        }
        "run" => {
            let mut client = Client::new(saved(&store)?);
            client.run_lan = run_lan;
            client.connect();
            let mut previous = String::new();
            while !STOP.load(Ordering::Relaxed) {
                client.tick(&store);
                let state = client.summary();
                if previous != state {
                    println!("{state}");
                    previous = state;
                }
                thread::sleep(TICK);
            }
        }
        _ => ui::run(&store)?,
    }
    Ok(())
}

fn run_scope(args: &[String]) -> Result<Option<lan::Scope>> {
    let (address, sources) = match args {
        [] => return Ok(None),
        [flag, address] if flag == "--lan" => (address, None),
        [flag, address, from, value] if flag == "--lan" && from == "--lan-from" => {
            (address, Some(value))
        }
        _ => return Err("用法：run [--lan IPv4 [--lan-from 私有网段/前缀]]".into()),
    };
    let ip = address
        .parse::<std::net::Ipv4Addr>()
        .map_err(|_| "--lan 需要本机局域网 IPv4 地址")?;
    let mut network = lan::choices()?
        .into_iter()
        .find(|net| net.bind_ip() == ip)
        .ok_or("未找到该局域网地址，请使用 networks 查看可用地址")?;
    if let Some(value) = sources {
        network = network.with_sources(value)?;
    }
    eprintln!(
        "局域网共享 · {} · 允许来源 {} · 这些设备无需令牌即可访问已启用的映射及 V2RAY 订阅",
        network.label(),
        sources.map_or("同网段", String::as_str)
    );
    Ok(Some(network))
}

fn saved(store: &Store) -> Result<Credentials> {
    store
        .load()?
        .ok_or_else(|| "请先运行 yisufrp-tui login 地址[:端口] 保存登录信息。".into())
}

fn read_token() -> Result<String> {
    let mut token = String::new();
    if !io::stdin().is_terminal() {
        io::stdin().lock().take(1024).read_line(&mut token)?;
        return Ok(token.trim().to_owned());
    }
    eprint!("账号令牌（输入隐藏）: ");
    io::stderr().flush()?;
    terminal::enable_raw_mode()?;
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = terminal::disable_raw_mode();
            eprintln!();
        }
    }
    let _restore = Restore;
    while !STOP.load(Ordering::Relaxed) {
        if !event::poll(TICK)? {
            continue;
        }
        if let Event::Key(k) = event::read()?
            && k.kind != KeyEventKind::Release
        {
            match k.code {
                KeyCode::Enter => return Ok(token.trim().to_owned()),
                KeyCode::Esc => break,
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break,
                KeyCode::Char(c) if !c.is_control() && token.len() < 1024 => token.push(c),
                KeyCode::Backspace => {
                    token.pop();
                }
                _ => {}
            }
        }
    }
    Err("已取消登录".into())
}

fn clean(s: &str) -> String {
    s.chars().filter(|c| !c.is_control()).collect()
}

struct Client {
    run_lan: Option<lan::Scope>,
    login: Credentials,
    session: Option<Session>,
    pending: Option<Receiver<std::result::Result<Authenticated, &'static str>>>,
    retry: Reconnect,
    save: bool,
    message: String,
}

impl Client {
    fn new(login: Credentials) -> Self {
        Self {
            run_lan: None,
            login,
            session: None,
            pending: None,
            retry: Reconnect::default(),
            save: false,
            message: String::new(),
        }
    }

    fn connect(&mut self) {
        self.retry.due = None;
        if !self.retry.active() {
            self.message = "正在验证服务器和令牌…".into();
        }
        let (tx, rx) = mpsc::channel();
        let server = self.login.server.clone();
        let token = self.login.token.clone();
        self.pending = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(Authenticated::login(&server, &token));
        });
    }

    fn failed(&mut self, reason: &str) {
        if let Some(session) = self.session.take() {
            self.retry.account = session.name;
        }
        self.message = reason.to_owned();
        self.retry.schedule();
    }

    fn logout(&mut self) {
        self.session = None;
        self.pending = None;
        self.retry = Reconnect::default();
        self.save = false;
        self.message = "已退出登录。Ctrl+F 可清除已保存的登录记录。".into();
    }

    fn tick(&mut self, store: &Store) {
        if self.retry.ready() {
            self.connect();
        }
        if let Some(rx) = &self.pending {
            let result = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => Err("登录任务已结束"),
                Err(mpsc::TryRecvError::Empty) => return,
            };
            self.pending = None;
            match result {
                Ok(auth) => {
                    let mut session = auth.start();
                    if let Some(net) = self.run_lan.clone() {
                        session.set_lan(Some(net));
                    }
                    self.session = Some(session);
                    self.retry = Reconnect::default();
                    self.message.clear();
                    if self.save && store.save(&self.login).is_err() {
                        self.message = "无法保存登录信息，请检查配置目录权限".into();
                    }
                    self.save = false;
                }
                Err(e) => self.failed(e),
            }
        }
        if let Some(s) = &mut self.session {
            if let Err(e) = s.poll() {
                self.failed(e);
            } else {
                s.retry_failed_routes();
            }
        }
    }

    fn summary(&self) -> String {
        if self.retry.active() {
            return if self.retry.due.is_some() {
                format!(
                    "已断链 · {}，5 秒后进行第 {} 次重连",
                    self.message, self.retry.attempt
                )
            } else {
                format!("已断链 · {}", self.retry.status())
            };
        }
        let Some(s) = &self.session else {
            return self.message.clone();
        };
        let mut lines = vec![format!(
            "已连接 · {} · {} 条映射",
            clean(&s.name),
            s.routes.len()
        )];
        for r in &s.routes {
            let share = match s.lan() {
                Some(scope) if r.shared() => scope
                    .networks()
                    .iter()
                    .map(|net| format!("  局域网 {}:{}", net.ip, r.port()))
                    .collect::<String>(),
                _ => String::new(),
            };
            lines.push(format!(
                "{} {} 127.0.0.1:{}  {}{share}",
                r.mapping.kind,
                clean(&r.mapping.name),
                r.port(),
                r.status()
            ));
        }
        if let Some(url) = s.subscription_url() {
            lines.push(format!("V2RAY 本机订阅 {url}"));
        } else if s.subscription_error {
            lines.push("无法启动本机订阅服务".into());
        }
        for (ip, url) in s.lan_subscriptions() {
            lines.push(match url {
                Some(url) => format!("V2RAY 局域网订阅 {url}"),
                None => format!("{ip} 的局域网订阅启动失败，5 秒后重试"),
            });
        }
        if let Some(error) = &s.lan_error {
            lines.push(error.clone());
        }
        if s.save_error {
            lines.push("端口偏好保存失败".into());
        }
        lines.join("\n")
    }
}
