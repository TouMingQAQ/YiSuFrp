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
    time::{Duration, Instant},
};
use store::{Credentials, Store};
use yisufrp::account::{Authenticated, Session};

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
        ("tui", 0 | 1) | ("run" | "list" | "logout", 1) | ("login", 2)
    ) {
        return Err("参数错误，请使用 --help 查看用法。令牌只从标准输入读取。".into());
    }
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
            client.connect(true);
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
    login: Credentials,
    session: Option<Session>,
    pending: Option<Receiver<std::result::Result<Authenticated, &'static str>>>,
    retry: Option<Instant>,
    backoff: u64,
    retry_routes: Instant,
    reconnect: bool,
    save: bool,
    message: String,
}

impl Client {
    fn new(login: Credentials) -> Self {
        Self {
            login,
            session: None,
            pending: None,
            retry: None,
            backoff: 2,
            retry_routes: Instant::now(),
            reconnect: false,
            save: false,
            message: String::new(),
        }
    }

    fn connect(&mut self, reconnect: bool) {
        self.retry = None;
        self.reconnect = reconnect;
        self.message = "正在验证服务器和令牌…".into();
        let (tx, rx) = mpsc::channel();
        let server = self.login.server.clone();
        let token = self.login.token.clone();
        self.pending = Some(rx);
        thread::spawn(move || {
            let _ = tx.send(Authenticated::login(&server, &token));
        });
    }

    fn failed(&mut self, reason: &str) {
        self.session = None;
        self.message = reason.to_owned();
        if self.reconnect {
            self.retry = Some(Instant::now() + Duration::from_secs(self.backoff));
            self.message
                .push_str(&format!("，{} 秒后重连", self.backoff));
            self.backoff = (self.backoff * 2).min(30);
        }
    }

    fn tick(&mut self, store: &Store) {
        if self.retry.is_some_and(|at| Instant::now() >= at) {
            self.connect(true);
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
                    self.session = Some(auth.start());
                    self.backoff = 2;
                    self.retry_routes = Instant::now() + Duration::from_secs(15);
                    self.message.clear();
                    self.reconnect = true;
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
            } else if Instant::now() >= self.retry_routes {
                for route in &mut s.routes {
                    if route.enabled() && route.error.is_some() {
                        route.retry();
                    }
                }
                self.retry_routes = Instant::now() + Duration::from_secs(15);
            }
        }
    }

    fn summary(&self) -> String {
        let Some(s) = &self.session else {
            return self.message.clone();
        };
        let mut lines = vec![format!(
            "已连接 · {} · {} 条映射",
            clean(&s.name),
            s.routes.len()
        )];
        for r in &s.routes {
            lines.push(format!(
                "{} {} 127.0.0.1:{}  {}",
                r.mapping.kind,
                clean(&r.mapping.name),
                r.port(),
                r.status()
            ));
        }
        if s.save_error {
            lines.push("端口偏好保存失败".into());
        }
        lines.join("\n")
    }
}
