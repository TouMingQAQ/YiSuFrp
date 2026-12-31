#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod activity;
#[cfg(windows)]
mod instance;
#[cfg(windows)]
mod login;
#[cfg(any(windows, target_os = "linux"))]
mod startup;
mod theme;
use theme::*;
use yisufrp::{account, lan, tunnel};
#[cfg(windows)]
mod windows;
use account::{Authenticated, Reconnect, Session};
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Stroke};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use tunnel::Profile;

const DEFAULT_SERVER: &str = "127.0.0.1:7000";

fn main() -> eframe::Result {
    // Keep the guard on the UI thread until the event loop and tunnels exit.
    #[cfg(windows)]
    let Some(_instance) =
        instance::acquire().map_err(|e| eframe::Error::AppCreation(Box::new(e)))?
    else {
        return Ok(());
    };
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("YiSuFrp ", env!("CARGO_PKG_VERSION")))
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("YiSu icon"))
            .with_inner_size([544., 572.])
            .with_min_inner_size([500., 500.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "YiSuFrp",
        opts,
        Box::new(|cc| {
            #[cfg(windows)]
            instance::register(cc)?;
            let ctx = &cc.egui_ctx;
            theme::configure(ctx);
            let mut app = App::new(ctx);
            let dir = account::config_dir();
            app.activity = activity::Activity::new(dir.as_deref());
            #[cfg(windows)]
            {
                app.tray = windows::Tray::create(cc);
            }
            if let Some(path) = std::env::args_os().nth(1) {
                app.import(Path::new(&path));
            } else {
                #[cfg(windows)]
                app.restore_login();
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(windows)]
struct LoginOptions {
    store: login::Store,
    remember: bool,
    auto_login: bool,
    has_record: bool,
}

#[cfg(windows)]
impl Default for LoginOptions {
    fn default() -> Self {
        Self {
            store: login::Store::current_user(),
            remember: true,
            auto_login: true,
            has_record: false,
        }
    }
}

struct App {
    icon: egui::TextureHandle,
    profile: Option<Profile>,
    session: Option<Session>,
    lan_dialog: Option<(Vec<lan::Scope>, usize)>,
    pending: Option<Receiver<Result<Authenticated, &'static str>>>,
    server: String,
    token: String,
    automatic: bool,
    retry: Reconnect,
    activity: activity::Activity,
    #[cfg(windows)]
    saved: LoginOptions,
    #[cfg(windows)]
    tray: Option<windows::Tray>,
    #[cfg(windows)]
    quitting: bool,
    #[cfg(any(windows, target_os = "linux"))]
    startup: bool,

    message: String,
    error: bool,
    checking: Option<Receiver<Result<String, &'static str>>>,
}
fn button(s: &str) -> Button<'static> {
    Button::new(Text::new(s.to_owned()).color(VIOLET)).corner_radius(8)
}
fn primary(s: &str) -> Button<'static> {
    Button::new(emphasis(s, 14.).color(C::WHITE))
        .corner_radius(8)
        .fill(VIOLET)
        .stroke(Stroke::NONE)
}
enum MappingAction {
    Set(bool),
    ChoosePort,
    Copy,
    CopyLan(std::net::Ipv4Addr),
    Open,
    Check,
}

fn mapping_title(ui: &mut egui::Ui, r: &account::Route, width: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, 44.),
        egui::Layout::top_down(egui::Align::Min),
        |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 4.;
            ui.add(egui::Label::new(emphasis(&r.mapping.name, 15.)).truncate())
                .on_hover_text(&r.mapping.name);
            let caption = if r.mapping.target_port == 0 {
                "旧版配置".to_owned()
            } else {
                format!(
                    "{}   ·   目标端口 {}",
                    r.mapping.kind, r.mapping.target_port
                )
            };
            ui.label(Text::new(caption).size(13.).color(MUTED));
        },
    );
}

fn mapping_row(
    ui: &mut egui::Ui,
    r: &mut account::Route,
    checking: bool,
    lan_nets: &[lan::Network],
) -> Option<MappingAction> {
    let mut action = None;
    let (short, color) = if r.error.is_some() {
        ("异常", RED)
    } else if !r.enabled() {
        ("已停用", MUTED)
    } else if r.mapping.status == "error" {
        ("服务异常", RED)
    } else if r.ready() {
        ("已监听", BLUE)
    } else {
        ("连接中", GOLD)
    };
    card()
        .inner_margin(egui::Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let wide = ui.available_width() >= 700.;
            if !wide {
                ui.horizontal(|ui| {
                    mapping_title(ui, r, ui.available_width() - 108.);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        badge(ui, short, color).on_hover_text(r.status());
                    });
                });
            }
            ui.horizontal(|ui| {
                if wide {
                    // Reserve space for the status, address and the longest set of actions.
                    mapping_title(ui, r, ui.available_width() - 526.);
                    ui.allocate_ui(egui::vec2(94., 28.), |ui| {
                        ui.set_width(94.);
                        badge(ui, short, color).on_hover_text(r.status());
                    });
                }
                ui.spacing_mut().item_spacing.x = 4.;
                ui.label(Text::new("127.0.0.1:").monospace().size(14.).color(MUTED));
                ui.add(
                    egui::TextEdit::singleline(&mut r.draft)
                        .font(egui::FontId::monospace(14.))
                        .char_limit(5)
                        .desired_width(51.)
                        .margin(egui::Margin::symmetric(8, 7)),
                )
                .on_hover_text("本地端口范围为 1024 至 65535");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x =
                        if ui.available_width() < 230. { 7. } else { 14. };
                    if ui
                        .add(button(if r.enabled() { "停用" } else { "启用" }))
                        .clicked()
                    {
                        action = Some(MappingAction::Set(!r.enabled()));
                    }
                    if r.dirty() && ui.add(primary("应用")).clicked() {
                        action = Some(MappingAction::Set(true));
                    }
                    if r.error.is_some() {
                        if ui.link("重试").clicked() {
                            action = Some(MappingAction::Set(true));
                        }
                        if ui.link("换端口").clicked() {
                            action = Some(MappingAction::ChoosePort);
                        }
                    } else if r.ready() {
                        if ui.link("复制").on_hover_text("复制本地访问地址").clicked() {
                            action = Some(MappingAction::Copy);
                        }
                        if r.mapping.kind == "HTTP" && ui.link("打开").clicked() {
                            action = Some(MappingAction::Open);
                        }
                        let hint = if r.mapping.kind == "HTTP" {
                            "通过本地端口检测 HTTP 服务"
                        } else if r.mapping.kind == "V2RAY" {
                            "从服务端检测 SOCKS5 免密握手"
                        } else {
                            "从服务端检测 TCP 目标端口"
                        };
                        if r.mapping.kind != "UDP"
                            && ui
                                .add_enabled(!checking, egui::Link::new("检测"))
                                .on_hover_text(hint)
                                .clicked()
                        {
                            action = Some(MappingAction::Check);
                        }
                    }
                });
            });
            if r.shared() {
                for net in lan_nets {
                    ui.horizontal(|ui| {
                        ui.label(Text::new("局域网").size(13.).color(BLUE));
                        let addr = format!("{}:{}", net.ip, r.port());
                        ui.label(Text::new(addr).monospace().size(14.).color(INK))
                            .on_hover_text(net.label());
                        if ui.link("复制共享地址").clicked() {
                            action = Some(MappingAction::CopyLan(net.ip));
                        }
                    });
                }
            }
            if let Some(error) = r.error {
                ui.colored_label(RED, error);
            } else if r.dirty() && r.ready() {
                ui.colored_label(
                    GOLD,
                    format!("当前监听 127.0.0.1:{}，点击「应用」切换端口", r.port()),
                );
            }
        });
    action
}

impl App {
    fn new(ctx: &egui::Context) -> Self {
        Self {
            server: DEFAULT_SERVER.into(),
            #[cfg(windows)]
            saved: LoginOptions::default(),
            automatic: false,
            retry: Reconnect::default(),
            activity: activity::Activity::default(),
            #[cfg(windows)]
            tray: None,
            icon: theme::texture(ctx, "icon", ICON),
            profile: None,
            session: None,
            lan_dialog: None,
            pending: None,
            checking: None,
            token: String::new(),
            message: String::new(),
            #[cfg(windows)]
            quitting: false,
            #[cfg(any(windows, target_os = "linux"))]
            startup: startup::enabled().unwrap_or(false),
            error: false,
        }
    }

    #[cfg(windows)]
    fn restore_login(&mut self) {
        match self.saved.store.load() {
            Ok(Some(login)) => {
                self.server = login.server;
                self.token = login.token;
                self.saved.has_record = true;
                self.saved.auto_login = login.auto_login;
                if login.auto_login {
                    self.automatic = true;
                    self.connect();
                }
            }
            Ok(None) => {}
            Err(_) => {
                self.saved.has_record = true;
                self.saved.auto_login = false;
                self.say("无法读取已保存的登录信息，请重新登录或清除记录。", true);
            }
        }
    }

    #[cfg(windows)]
    fn save_login(&mut self) {
        if !self.saved.remember || self.automatic {
            return;
        }
        let login = login::Login {
            server: self.server.trim().to_owned(),
            token: self.token.trim().to_owned(),
            auto_login: self.saved.auto_login,
        };
        if self.saved.store.save(&login).is_ok() {
            self.saved.has_record = true;
        } else {
            self.say("已连接，但无法保存登录信息，请检查本机目录权限。", true);
        }
    }

    #[cfg(windows)]
    fn login_options(&mut self, ui: &mut egui::Ui) {
        if self.profile.is_some() {
            return;
        }
        ui.add_space(4.);
        Frame::new()
            .fill(SILVER)
            .corner_radius(9)
            .inner_margin(egui::Margin::symmetric(12, 9))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().icon_width = 17.;
                    ui.spacing_mut().icon_width_inner = 10.;
                    ui.spacing_mut().icon_spacing = 6.;
                    ui.spacing_mut().item_spacing.x = 22.;
                    let widgets = &mut ui.visuals_mut().widgets;
                    for style in [
                        &mut widgets.inactive,
                        &mut widgets.hovered,
                        &mut widgets.active,
                    ] {
                        style.corner_radius = 5.into();
                        style.bg_fill = C::WHITE;
                        style.fg_stroke = Stroke::new(2_f32, VIOLET);
                    }
                    let remember = ui
                        .checkbox(&mut self.saved.remember, "记住地址和令牌")
                        .on_hover_text("登录成功后加密保存，取消勾选会删除本机记录。");
                    let auto = ui
                        .add_enabled(
                            self.saved.remember,
                            egui::Checkbox::new(&mut self.saved.auto_login, "自动登录"),
                        )
                        .on_disabled_hover_text("请先勾选「记住地址和令牌」")
                        .on_hover_text("下次打开客户端时自动登录");
                    let clear = self.saved.has_record
                        && ui
                            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.link(Text::new("清除记录").size(13.))
                                    .on_hover_text("清除地址和令牌，保留端口偏好")
                                    .clicked()
                            })
                            .inner;
                    if clear || (remember.changed() && !self.saved.remember) {
                        if self.saved.has_record && self.saved.store.forget().is_err() {
                            self.saved.remember = true;
                            self.say("无法清除登录记录，请检查本机目录权限。", true);
                            return;
                        }
                        self.saved.has_record = false;
                        self.saved.remember = false;
                        self.saved.auto_login = false;
                        if clear {
                            self.server = DEFAULT_SERVER.into();
                            self.token.clear();
                            self.say("已清除登录记录。", false);
                        }
                    } else if auto.changed()
                        && self.saved.has_record
                        && self
                            .saved
                            .store
                            .set_auto_login(self.saved.auto_login)
                            .is_err()
                    {
                        self.saved.auto_login = !self.saved.auto_login;
                        self.say("无法更改自动登录设置，请重新登录或清除记录。", true);
                    }
                })
            });
    }

    fn busy(&self) -> bool {
        self.pending.is_some() || self.session.is_some() || self.retry.due.is_some()
    }
    fn say(&mut self, msg: &str, error: bool) {
        if !msg.is_empty() {
            self.activity.record(msg);
        }
        self.message = msg.to_owned();
        self.error = error
    }
    fn import(&mut self, path: &Path) {
        if self.busy() {
            return;
        }
        match Profile::read(path) {
            Ok(p) => {
                self.server = format!("{}:{}", p.host, p.port);
                self.token.clear();
                self.profile = Some(p);
                self.say("已载入旧版配置，点击连接即可使用。", false)
            }
            Err(e) => self.say(e, true),
        }
    }
    fn end_session(&mut self) {
        self.lan_dialog = None;
        self.pending = None;
        self.session = None;
        self.checking = None;
        self.activity.end_session();
    }
    fn stop(&mut self) {
        self.end_session();
        self.automatic = false;
        self.retry = Reconnect::default();
        #[cfg(windows)]
        if !self.saved.remember {
            self.token.clear();
        }
    }
    fn disconnect(&mut self) {
        let logged_in = self.session.is_some() || self.retry.active();
        self.stop();
        self.say(
            if logged_in {
                "已退出登录"
            } else {
                "已取消连接"
            },
            false,
        )
    }
    fn interrupted(&mut self, reason: &str) {
        if let Some(session) = &self.session {
            self.retry.account.clone_from(&session.name);
            if session.lan().is_some() {
                self.activity.record("连接中断，局域网共享已关闭");
            }
        }
        // Stop the listeners and subscription without forgetting the login.
        self.end_session();
        self.retry.schedule();
        self.say(reason, true);
        self.activity.record(&self.retry.status());
    }
    fn connect(&mut self) {
        self.retry.due = None;
        if let Some(p) = self.profile.clone() {
            self.session = Some(Session::legacy(p));
            self.activity.record("已启动旧版设备配置");
            self.say("", false);
            return;
        }
        if self.retry.active() {
            self.activity
                .record(&format!("正在第 {} 次重连", self.retry.attempt));
        } else {
            self.activity.record(if self.automatic {
                "正在自动登录"
            } else {
                "正在登录"
            });
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let addr = self.server.trim().to_string();
        let token = self.token.trim().to_string();
        if !self.retry.active() {
            self.say("", false);
        }
        std::thread::spawn(move || {
            let _ = tx.send(Authenticated::login(&addr, &token));
        });
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200))
        }
        if self.retry.ready() {
            self.connect();
        }
        if let Some(rx) = &self.pending {
            let r = match rx.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Disconnected) => Err("登录任务已结束"),
                Err(mpsc::TryRecvError::Empty) => return,
            };
            self.pending = None;
            let reconnecting = self.retry.active();
            match r {
                Ok(auth) => {
                    let s = auth.start();
                    let event = if reconnecting {
                        "重连成功"
                    } else {
                        "登录成功"
                    };
                    self.activity
                        .record(&format!("{event} · {} 条映射", s.routes.len()));
                    self.say("", false);
                    #[cfg(windows)]
                    if self.retry.account.is_empty() {
                        self.save_login();
                    }
                    self.retry = Reconnect::default();
                    self.session = Some(s);
                    self.automatic = false;
                    if ctx.content_rect().width() < 780. {
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            920., 630.,
                        )));
                    }
                }
                Err(e) => self.interrupted(e),
            }
        }
        if let Some(s) = &mut self.session {
            if let Err(e) = s.poll() {
                self.interrupted(e);
            } else {
                self.activity.observe(s);
                if self.profile.is_some() && s.latency.is_some() && self.retry.active() {
                    self.retry = Reconnect::default();
                    self.activity.record("旧版设备已恢复连接");
                }
                let count = s.retry_failed_routes();
                if count > 0 {
                    self.activity
                        .record(&format!("自动重试 {count} 条异常映射"));
                }
            }
        }
        if let Some(rx) = &self.checking
            && let Ok(r) = rx.try_recv()
        {
            self.checking = None;
            match r {
                Ok(v) => self.say(&v, false),
                Err(e) => self.say(e, true),
            }
        }
    }
    fn mapping_list(&mut self, ui: &mut egui::Ui) {
        let s = self.session.as_mut().unwrap();
        let lan = s.lan().cloned();
        let lan_nets = lan.as_ref().map_or(&[][..], lan::Scope::networks);
        let mut outcome = None;
        ui.horizontal(|ui| {
            ui.label(emphasis("端口映射", 18.));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (on, title) in [(false, "全部停用"), (true, "全部启用")] {
                    if ui
                        .add_enabled(!s.routes.is_empty(), button(title))
                        .clicked()
                    {
                        outcome = Some(("", false));
                        for i in 0..s.routes.len() {
                            if let Err(e) = s.set(i, on) {
                                outcome = Some((e, true))
                            }
                        }
                    }
                }
            });
        });
        if s.save_error {
            ui.colored_label(RED, "无法保存端口偏好，请检查本机目录权限");
        }
        if let Some(url) = s.subscription_url() {
            ui.horizontal_wrapped(|ui| {
                if ui
                    .add(button("复制本机订阅链接"))
                    .on_hover_text(url)
                    .clicked()
                {
                    ui.ctx().copy_text(url.to_owned());
                    outcome = Some(("已复制，请在 v2rayN 的订阅分组中粘贴并更新订阅", false));
                }
                ui.label(
                    Text::new(if lan.is_some() {
                        "V2RAY · 仅本机使用"
                    } else {
                        "V2RAY · 开启局域网共享后可供其他设备订阅"
                    })
                    .size(13.)
                    .color(MUTED),
                );
            });
        } else if s.subscription_error {
            ui.colored_label(RED, "本地订阅服务启动失败，请检查端口占用");
        } else if s.routes.iter().any(|r| r.mapping.kind == "V2RAY") {
            ui.colored_label(
                MUTED,
                "启用 V2RAY 映射并等待「已监听」后，即可复制本机订阅链接。",
            );
        }
        let list_height = (ui.available_height() - 46.).max(110.);
        egui::ScrollArea::vertical()
            .id_salt("mappings")
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (ip, url) in s.lan_subscriptions() {
                    ui.horizontal_wrapped(|ui| {
                        if let Some(url) = url {
                            if ui
                                .add(button("复制局域网订阅链接"))
                                .on_hover_text(url)
                                .clicked()
                            {
                                ui.ctx().copy_text(url.to_owned());
                                outcome =
                                    Some(("已复制局域网链接，请在同网段设备上直接更新订阅", false));
                            }
                            ui.label(Text::new(format!("V2RAY · {ip}")).color(BLUE));
                        } else {
                            ui.colored_label(RED, format!("{ip} 的局域网订阅启动失败，5 秒后重试"));
                        }
                    });
                }
                if s.routes.is_empty() {
                    card().inner_margin(28).show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            ui.label(Text::new("暂无可用映射").size(16.));
                            ui.colored_label(MUTED, "请联系管理员授权或启用服务");
                        });
                    });
                }
                for i in 0..s.routes.len() {
                    let r = &mut s.routes[i];
                    let action = ui
                        .push_id(r.mapping.id.clone(), |ui| {
                            mapping_row(ui, r, self.checking.is_some(), lan_nets)
                        })
                        .inner;
                    let Some(action) = action else { continue };
                    let port = r.port();
                    let http = r.mapping.kind == "HTTP";
                    let result = match action {
                        MappingAction::Set(on) => s.set(i, on).map(|_| ""),
                        MappingAction::ChoosePort => s.choose_port(i).map(|_| ""),
                        MappingAction::Copy | MappingAction::CopyLan(_) => {
                            let shared = matches!(action, MappingAction::CopyLan(_));
                            let address = if let MappingAction::CopyLan(ip) = action {
                                format!("{ip}:{port}")
                            } else {
                                format!("127.0.0.1:{port}")
                            };
                            ui.ctx().copy_text(if http {
                                format!("http://{address}/")
                            } else {
                                address
                            });
                            Ok(if shared {
                                "已复制共享地址"
                            } else {
                                "已复制本地地址"
                            })
                        }
                        MappingAction::Open => {
                            webbrowser::open(&format!("http://127.0.0.1:{port}/"))
                                .map(|_| "")
                                .map_err(|_| "打开失败，请复制地址")
                        }
                        MappingAction::Check => {
                            self.checking = Some(if http {
                                let (tx, rx) = mpsc::channel();
                                std::thread::spawn(move || {
                                    let _ = tx
                                        .send(tunnel::check(port).map(|v| format!("{port} · {v}")));
                                });
                                rx
                            } else {
                                s.check_tcp(i)
                            });
                            Ok("正在检测…")
                        }
                    };
                    outcome = Some(match result {
                        Ok(msg) => (msg, false),
                        Err(e) => (e, true),
                    });
                }
            });
        if let Some((msg, error)) = outcome {
            self.say(msg, error)
        }
    }
    fn brand(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let show_badge = self.session.is_none() || ui.available_width() >= 520.;
            ui.image((self.icon.id(), egui::vec2(40., 40.)));
            ui.label(emphasis("YiSuFrp", 23.));
            if show_badge {
                badge(ui, "客户端", VIOLET);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.link("日志").clicked() {
                    self.activity.open = true;
                }
                #[cfg(any(windows, target_os = "linux"))]
                if toggle(
                    ui,
                    self.startup,
                    "开机自启动",
                    "登录当前系统账户后自动启动 YiSuFrp",
                )
                .clicked()
                {
                    match startup::set(!self.startup) {
                        Ok(()) => self.startup = !self.startup,
                        Err(e) => self.say(&format!("无法更改自启动设置：{e}"), true),
                    }
                }
            });
        });
    }

    fn login(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        let compact = ui.available_width() < 460.;
        card()
            .inner_margin(if compact { 20 } else { 30 })
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                self.brand(ui);
                ui.add_space(18.);
                ui.horizontal(|ui| {
                    ui.label(emphasis("连接服务器", 22.));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if busy {
                            badge(ui, "连接中", GOLD);
                        } else {
                            badge(ui, "未连接", MUTED);
                        }
                    });
                });
                ui.add_space(12.);
                let enter = ui
                    .add_enabled_ui(!busy, |ui| {
                        ui.label(emphasis("服务器地址", 14.));
                        let address = ui.add(
                            egui::TextEdit::singleline(&mut self.server)
                                .desired_width(f32::INFINITY)
                                .hint_text("IP 或域名:端口")
                                .margin(egui::Margin::symmetric(12, 12)),
                        );
                        if address.changed() {
                            self.profile = None;
                        }
                        ui.add_space(10.);
                        ui.horizontal(|ui| {
                            ui.label(emphasis("账号令牌", 14.));
                            #[cfg(windows)]
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.link("导入旧配置").clicked()
                                        && let Some(path) = windows::pick()
                                    {
                                        self.import(&path)
                                    }
                                },
                            );
                        });
                        let hint = if self.profile.is_some() {
                            "已载入旧版设备配置"
                        } else {
                            "粘贴管理控制台生成的令牌"
                        };
                        let token = ui.add(
                            egui::TextEdit::singleline(&mut self.token)
                                .desired_width(f32::INFINITY)
                                .password(true)
                                .hint_text(Text::new(hint).color(MUTED))
                                .margin(egui::Margin::symmetric(12, 12)),
                        );
                        if token.changed() {
                            self.profile = None;
                        }
                        #[cfg(windows)]
                        self.login_options(ui);
                        // A forgotten token must not be recoverable via Ctrl+Z.
                        if self.token.is_empty() && !token.has_focus() {
                            egui::text_edit::TextEditState::default().store(ui.ctx(), token.id);
                        }
                        let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
                        if enter && address.lost_focus() {
                            token.request_focus();
                        }
                        enter && token.lost_focus()
                    })
                    .inner;
                ui.add_space(14.);
                let action = if busy {
                    button("取消连接")
                } else {
                    primary("登录并获取映射")
                };
                if ui.add_sized([ui.available_width(), 44.], action).clicked() || enter {
                    if busy {
                        self.disconnect()
                    } else if self.profile.is_none()
                        && (self.server.trim().is_empty() || !account::valid_token(&self.token))
                    {
                        self.say("请检查服务器地址和令牌格式", true);
                    } else {
                        self.connect();
                        ui.ctx().request_repaint()
                    }
                }
                if self.pending.is_some() {
                    ui.colored_label(
                        GOLD,
                        if self.automatic {
                            "正在使用已保存的账号自动登录…"
                        } else {
                            "正在验证服务器和账号…"
                        },
                    );
                } else if !self.message.is_empty() {
                    ui.colored_label(if self.error { RED } else { MUTED }, &self.message);
                }
            });
        ui.add_space(6.);
        ui.horizontal(|ui| {
            security(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    Text::new(concat!("YiSuFrp Client · v", env!("CARGO_PKG_VERSION")))
                        .color(MUTED)
                        .size(13.),
                );
            });
        });
    }

    fn lan_settings(&mut self, ui: &mut egui::Ui) {
        let session = self.session.as_mut().unwrap();
        ui.separator();
        ui.horizontal(|ui| {
            let on = session.lan().is_some();
            if toggle(
                ui,
                on,
                "局域网共享",
                "仅本次连接有效。关闭共享不会中断本机访问。",
            )
            .clicked()
            {
                self.message.clear();
                if on {
                    session.set_lan(None);
                } else {
                    match lan::choices() {
                        Ok(all) => self.lan_dialog = Some((all, 0)),
                        Err(e) => session.lan_error = Some(e.into()),
                    }
                }
            }
            ui.add_space(4.);
            if let Some(net) = session.lan() {
                let count = session.routes.iter().filter(|r| r.shared()).count();
                ui.label(Text::new(format!("{}   ·   已共享 {count} 项", net.title())).color(BLUE))
                    .on_hover_text(net.label());
            } else {
                ui.label(Text::new("仅本机访问").color(MUTED));
            }
        });
        if let Some(error) = &session.lan_error {
            ui.colored_label(RED, error);
        }

        let Some((networks, selected)) = &mut self.lan_dialog else {
            return;
        };
        let mut confirm = false;
        let modal = egui::Modal::new(egui::Id::new("share-lan"))
            .frame(card().inner_margin(24))
            .backdrop_color(C::from_black_alpha(72))
            .show(ui.ctx(), |ui| {
                ui.set_width(378.);
                ui.label(emphasis("开启局域网共享", 20.));
                ui.add_space(6.);
                ui.label("本机始终可通过 127.0.0.1 访问，仅本次连接有效。");
                ui.add_space(6.);
                let all = networks.len() - 1;
                ui.horizontal(|ui| {
                    for (is_all, label) in [(false, "指定网卡"), (true, "所有网卡")] {
                        let active = (*selected == all) == is_all;
                        let mode = Button::new(emphasis(label, 14.).color(if active { VIOLET } else { MUTED }))
                            .fill(if active { PALE } else { C::WHITE })
                            .stroke(Stroke::new(1_f32, if active { VIOLET } else { BORDER }))
                            .corner_radius(9);
                        if ui.add_sized([182., 36.], mode).clicked() && !active {
                            *selected = if is_all { all } else { 0 };
                        }
                    }
                });
                if *selected == all {
                    ui.label(Text::new("监听 0.0.0.0，自动跟随网卡变化").color(BLUE));
                    let addresses = networks[all].networks().iter().map(|n| n.ip.to_string()).collect::<Vec<_>>().join("  ·  ");
                    ui.add(egui::Label::new(Text::new(&addresses).monospace().size(13.)).truncate()).on_hover_text(addresses);
                } else {
                  egui::ComboBox::from_id_salt("lan-network").width(ui.available_width())
                    .selected_text(networks[*selected].label())
                    .truncate()
                    .show_ui(ui, |ui| {
                        for (i, net) in networks[..all].iter().enumerate() {
                            ui.selectable_value(selected, i, net.label());
                        }
                    });
                }
                ui.add_space(8.);
                Frame::new().fill(C::from_rgb(255, 247, 228)).corner_radius(10).inner_margin(12)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.colored_label(GOLD, "同网段设备无需令牌即可访问已启用和之后启用的映射，包括 V2RAY 代理和订阅。请仅在可信网络中开启。");
                    });
                ui.add_space(12.);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    confirm = ui.add_sized([114., 36.], primary("开启共享")).clicked();
                    if ui.add_sized([82., 36.], button("取消")).clicked() {
                        ui.close();
                    }
                });
            });
        if confirm {
            session.set_lan(Some(networks[*selected].clone()));
        }
        if confirm || modal.should_close() {
            self.lan_dialog = None;
        }
    }

    fn offline(&mut self, ui: &mut egui::Ui) {
        self.brand(ui);
        ui.add_space(10.);
        card().inner_margin(18).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                badge(ui, "已断链", RED);
                ui.allocate_ui(egui::vec2(ui.available_width() - 112., 28.), |ui| {
                    ui.add(egui::Label::new(emphasis(self.server.trim(), 19.)).truncate());
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(button("退出登录")).clicked() {
                        self.disconnect();
                    }
                });
            });
            if !self.retry.active() {
                return;
            }
            if !self.retry.account.is_empty() {
                ui.label(Text::new(format!("账号   {}", self.retry.account)).color(MUTED));
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(emphasis(&self.retry.status(), 16.));
            });
            ui.colored_label(RED, &self.message);
            ui.add_space(6.);
            ui.colored_label(MUTED, "每 5 秒自动重连，连接恢复后将重新启动已启用的映射。");
        });
    }
    fn dashboard(&mut self, ui: &mut egui::Ui) {
        self.brand(ui);
        ui.add_space(10.);
        let disconnect = card()
            .inner_margin(18)
            .show(ui, |ui| {
                let s = self.session.as_ref().unwrap();
                let n = s.routes.iter().filter(|r| r.ready()).count();
                let latency = s.latency.map_or_else(
                    || "—".to_owned(),
                    |d| format!("{:.1} ms", d.as_secs_f64() * 1000.),
                );
                ui.set_width(ui.available_width());
                let disconnect = ui
                    .horizontal(|ui| {
                        badge(ui, "已连接", BLUE);
                        let reserved = 104.;
                        ui.allocate_ui(egui::vec2(ui.available_width() - reserved, 28.), |ui| {
                            ui.add(egui::Label::new(emphasis(self.server.trim(), 19.)).truncate())
                                .on_hover_text(&self.server);
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add(button("退出登录")).clicked()
                        })
                        .inner
                    })
                    .inner;
                ui.horizontal(|ui| {
                    ui.allocate_ui(
                        egui::vec2((ui.available_width() - 286.).max(50.), 20.),
                        |ui| {
                            ui.add(
                                egui::Label::new(
                                    Text::new(format!("账号   {}", s.name)).color(MUTED),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&s.name);
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            Text::new(format!("已监听   {n} / {}", s.routes.len())).color(BLUE),
                        );
                        ui.separator();
                        ui.label(Text::new(format!("延迟   {latency}")).color(MUTED))
                            .on_hover_text("每 3 秒测量一次到服务器的往返时间");
                    });
                });
                self.lan_settings(ui);
                disconnect
            })
            .inner;
        if disconnect {
            self.disconnect();
            return;
        }
        ui.add_space(12.);
        self.mapping_list(ui);
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            security(ui);
            ui.add_space(10.);
            let (text, color) = if self.message.is_empty() {
                ("通过 127.0.0.1 和本地端口访问服务", MUTED)
            } else {
                (self.message.as_str(), if self.error { RED } else { BLUE })
            };
            ui.label(Text::new(text).size(13.).color(color));
        });
    }
}
impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        #[cfg(windows)]
        if let Some(tray) = &self.tray {
            let command = tray.event();
            if ctx.input(|i| i.viewport().close_requested()) && !self.quitting {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                tray.hide();
            }
            match command.as_deref() {
                Some("disconnect") => self.disconnect(),
                Some("quit") => {
                    self.quitting = true;
                    self.disconnect();
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close)
                }
                _ => {}
            }
        }
        self.poll(ctx);
        if let Some(p) = ctx.input(|i| i.raw.dropped_files.first().and_then(|f| f.path.clone())) {
            self.import(&p)
        }
        egui::CentralPanel::default()
            .frame(Frame::NONE.fill(SILVER))
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let connected = self.session.is_some() || self.retry.active();
                let width = (screen.width() - 48.).min(if connected { 1060. } else { 464. });
                let top = if connected {
                    22.
                } else {
                    ((screen.height() - 464.) / 2.).max(14.)
                };
                let content = egui::Rect::from_min_size(
                    egui::pos2(screen.center().x - width / 2., screen.top() + top),
                    egui::vec2(width, screen.height() - top - 14.),
                );
                ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(connected)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if self.retry.active() {
                                self.offline(ui);
                            } else if connected {
                                self.dashboard(ui);
                            } else {
                                self.login(ui);
                            }
                        });
                });
            });
        self.activity.window(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fail_login(app: &mut App, ctx: &egui::Context, reason: &'static str) {
        let (tx, rx) = mpsc::channel();
        app.retry.due = None;
        app.pending = Some(rx);
        tx.send(Err(reason)).unwrap();
        app.poll(ctx);
    }

    #[test]
    fn failures_stay_offline_through_network_and_auth_errors() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        let dir = tempfile::tempdir().unwrap();
        app.activity = activity::Activity::new(Some(dir.path()));
        app.token = "private-test-credential".into();
        let network = "无法连接服务器，请检查地址和端口";
        fail_login(&mut app, &ctx, network);
        assert!(app.retry.active());
        app.automatic = true;
        fail_login(&mut app, &ctx, network);
        assert!(app.busy() && app.retry.due.is_some());
        fail_login(&mut app, &ctx, network);
        assert_eq!(app.retry.attempt, 3);
        fail_login(&mut app, &ctx, "令牌无效、已过期或服务已暂停");
        assert!(app.busy() && app.error && app.retry.attempt == 4);
        let logs = std::fs::read_to_string(dir.path().join("client.log")).unwrap();
        assert!(logs.contains("第 4 次重连"));
        assert!(!logs.contains("private-test-credential"));
    }

    #[test]
    fn disconnect_cancels_wait_and_in_flight_authentication() {
        let ctx = egui::Context::default();
        let mut app = App::new(&ctx);
        #[cfg(windows)]
        {
            app.saved.remember = false;
        }
        app.token = "session-only".into();
        app.interrupted("断线");
        assert!(app.busy() && app.token == "session-only");
        app.disconnect();
        app.poll(&ctx);
        assert!(!app.busy() && app.retry.attempt == 0);
        #[cfg(windows)]
        assert!(app.token.is_empty());
        app.interrupted("断线");
        app.retry.due = Some(std::time::Instant::now());
        app.poll(&ctx);
        app.disconnect();
        app.poll(&ctx);
        assert!(!app.busy() && app.retry.attempt == 0);
        assert!(!app.retry.active());
    }
}
