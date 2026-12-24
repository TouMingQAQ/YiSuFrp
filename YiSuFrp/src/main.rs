#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]
mod account;
mod theme;
mod tunnel;
use theme::*;
#[cfg(windows)]
mod windows;
use account::Session;
use eframe::egui::{self, Button, Color32 as C, Frame, RichText as Text, Stroke};
use std::{
    path::Path,
    sync::mpsc::{self, Receiver},
    time::Duration,
};
use tunnel::Profile;

fn main() -> eframe::Result {
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(concat!("YiSuFrp ", env!("CARGO_PKG_VERSION")))
            .with_icon(eframe::icon_data::from_png_bytes(ICON).expect("YiSu icon"))
            .with_inner_size([780., 484.])
            .with_min_inner_size([670., 460.])
            .with_drag_and_drop(true),
        ..Default::default()
    };
    eframe::run_native(
        "YiSuFrp",
        opts,
        Box::new(|cc| {
            let ctx = &cc.egui_ctx;
            let mut fonts = egui::FontDefinitions::default();
            #[cfg(windows)]
            let font_paths = {
                let fonts =
                    std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default())
                        .join("Fonts");
                [fonts.join("msyh.ttc"), fonts.join("simhei.ttf")]
            };
            #[cfg(not(windows))]
            let font_paths = [
                "/System/Library/Fonts/PingFang.ttc",
                "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            ];
            for file in font_paths {
                if let Ok(bytes) = std::fs::read(file) {
                    fonts
                        .font_data
                        .insert("cjk".into(), egui::FontData::from_owned(bytes).into());
                    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                        fonts.families.get_mut(&family).unwrap().push("cjk".into());
                    }
                    break;
                }
            }
            ctx.set_fonts(fonts);
            ctx.set_theme(egui::Theme::Light);
            let mut style = (*ctx.style()).clone();
            style.visuals = egui::Visuals::light();
            style.visuals.override_text_color = Some(INK);
            style.visuals.hyperlink_color = VIOLET;
            style.visuals.selection.bg_fill = C::from_rgb(207, 198, 255);
            style.visuals.selection.stroke = Stroke::new(1_f32, VIOLET);
            style.visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, BORDER);
            style.visuals.widgets.hovered.bg_stroke = Stroke::new(1_f32, VIOLET);
            style.visuals.widgets.hovered.weak_bg_fill = PALE;
            for w in [
                &mut style.visuals.widgets.inactive,
                &mut style.visuals.widgets.hovered,
                &mut style.visuals.widgets.active,
            ] {
                w.corner_radius = 9.into();
            }
            style.spacing.item_spacing = egui::vec2(10., 8.);
            style.spacing.button_padding = egui::vec2(14., 8.);
            style
                .text_styles
                .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
            style
                .text_styles
                .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
            ctx.set_style_of(egui::Theme::Light, style);
            let mut app = App {
                server: "127.0.0.1:7000".into(),
                #[cfg(windows)]
                tray: windows::Tray::create(cc),
                icon: theme::texture(ctx, "icon", ICON),
                portrait: theme::texture(ctx, "client", include_bytes!("../assets/client.png")),
                profile: None,
                session: None,
                pending: None,
                checking: None,
                token: String::new(),
                message: String::new(),
                quitting: false,
                error: false,
            };
            if let Some(path) = std::env::args_os().nth(1) {
                app.import(Path::new(&path))
            }
            Ok(Box::new(app))
        }),
    )
}

struct App {
    icon: egui::TextureHandle,
    portrait: egui::TextureHandle,
    profile: Option<Profile>,
    session: Option<Session>,
    pending: Option<Receiver<Result<Session, &'static str>>>,
    server: String,
    token: String,
    #[cfg(windows)]
    tray: Option<windows::Tray>,
    quitting: bool,

    message: String,
    error: bool,
    checking: Option<Receiver<Result<String, &'static str>>>,
}
fn button(s: &str) -> Button<'static> {
    Button::new(Text::new(s.to_owned()).color(VIOLET))
        .corner_radius(8)
        .fill(C::WHITE)
        .stroke(Stroke::new(1_f32, BORDER))
}
fn primary(s: &str) -> Button<'static> {
    Button::new(Text::new(s.to_owned()).strong().color(C::WHITE))
        .corner_radius(8)
        .fill(VIOLET)
        .stroke(Stroke::NONE)
}
impl App {
    fn busy(&self) -> bool {
        self.pending.is_some() || self.session.is_some()
    }
    fn say(&mut self, msg: &str, error: bool) {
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
    fn disconnect(&mut self) {
        self.pending = None;
        self.session = None;
        self.checking = None;
        self.say("已断开连接", false)
    }
    fn connect(&mut self) {
        if let Some(p) = self.profile.clone() {
            self.session = Some(Session::legacy(p));
            self.say("", false);
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.pending = Some(rx);
        let addr = self.server.trim().to_string();
        let token = self.token.trim().to_string();
        self.say("", false);
        std::thread::spawn(move || {
            let _ = tx.send(Session::connect(&addr, &token));
        });
    }
    fn poll(&mut self, ctx: &egui::Context) {
        if self.busy() {
            ctx.request_repaint_after(Duration::from_millis(200))
        }
        if let Some(rx) = &self.pending
            && let Ok(r) = rx.try_recv()
        {
            self.pending = None;
            match r {
                Ok(s) => {
                    self.session = Some(s);
                    if ctx.content_rect().width() < 920. {
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                            960., 650.,
                        )));
                    }
                }
                Err(e) => self.say(e, true),
            }
        }
        if let Some(s) = &mut self.session
            && let Err(e) = s.poll()
        {
            self.disconnect();
            self.say(e, true)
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
        let mut outcome = None;
        ui.horizontal(|ui| {
            ui.label(Text::new("端口映射").size(17.).color(INK));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (on, title) in [(false, "全部停用"), (true, "全部启用")] {
                    if ui.add(button(title)).clicked() {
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
        let list_height = (ui.available_height() - 96.).max(86.);
        egui::ScrollArea::vertical()
            .id_salt("mappings")
            .max_height(list_height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if s.routes.is_empty() {
                    ui.add_space(25.);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            Text::new("暂无可用映射，请联系管理员授权或启用服务").color(MUTED),
                        );
                    });
                }
                for i in 0..s.routes.len() {
                    let mut toggle = None;
                    let mut choose = false;
                    let mut probe = false;
                    let r = &mut s.routes[i];
                    ui.push_id(r.mapping.id.clone(), |ui| {
                        let color = if r.error.is_some() || r.mapping.status == "error" {
                            RED
                        } else if r.ready() {
                            C::from_rgb(19, 122, 108)
                        } else {
                            MUTED
                        };
                        let status = if r.ready() && r.dirty() {
                            format!("已监听 {}，点击应用切换端口", r.port())
                        } else {
                            r.status().to_owned()
                        };

                        Frame::new()
                            .fill(C::WHITE)
                            .stroke(Stroke::new(1_f32, BORDER))
                            .corner_radius(12)
                            .inner_margin(10)
                            .show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.horizontal(|ui| {
                                    let caption = if r.mapping.target_port == 0 {
                                        "旧版配置".to_string()
                                    } else {
                                        format!(
                                            "{}  ·  目标 {}",
                                            r.mapping.kind, r.mapping.target_port
                                        )
                                    };
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(ui.available_width() - 212., 20.),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.add(
                                                egui::Label::new(
                                                    Text::new(&r.mapping.name).size(16.).color(INK),
                                                )
                                                .truncate(),
                                            )
                                            .on_hover_text(&r.mapping.name);
                                        },
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let short = if r.error.is_some() {
                                                "异常"
                                            } else if r.ready() {
                                                "已监听"
                                            } else if !r.enabled() {
                                                "已停用"
                                            } else if r.mapping.status == "error" {
                                                "服务异常"
                                            } else {
                                                "连接中"
                                            };
                                            ui.label(Text::new(short).size(13.).color(color))
                                                .on_hover_text(&status);
                                            ui.label(Text::new(caption).size(13.).color(MUTED));
                                        },
                                    );
                                });
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x =
                                        if ui.available_width() > 470. { 14. } else { 6. };
                                    ui.label(Text::new("127.0.0.1 :").monospace().color(MUTED));
                                    ui.add(
                                        egui::TextEdit::singleline(&mut r.draft)
                                            .char_limit(5)
                                            .desired_width(52.)
                                            .margin(egui::Margin::symmetric(6, 5)),
                                    );
                                    if r.dirty() && ui.add(primary("应用")).clicked() {
                                        toggle = Some(true)
                                    }
                                    if ui
                                        .add(button(if r.enabled() { "停用" } else { "启用" }))
                                        .clicked()
                                    {
                                        toggle = Some(!r.enabled())
                                    }
                                    if r.error.is_some() {
                                        if ui.add(button("重试")).clicked() {
                                            toggle = Some(true)
                                        }
                                        if ui.add(button("换端口")).clicked() {
                                            choose = true
                                        }
                                    }
                                    if r.ready() {
                                        let address = format!("127.0.0.1:{}", r.port());
                                        let http = r.mapping.kind == "HTTP";
                                        let url = if http {
                                            format!("http://{address}/")
                                        } else {
                                            address
                                        };
                                        if ui.link("复制").clicked() {
                                            ui.ctx().copy_text(url.clone());
                                            outcome = Some(("已复制本地地址", false))
                                        }
                                        if !http
                                            && ui
                                                .link("检测")
                                                .on_hover_text("从服务端检测 TCP 目标端口")
                                                .clicked()
                                            && self.checking.is_none()
                                        {
                                            probe = true
                                        }
                                        if http {
                                            if ui.link("打开").clicked()
                                                && webbrowser::open(&url).is_err()
                                            {
                                                outcome = Some(("打开失败，请复制地址", true))
                                            }
                                            if ui.link("检测").clicked() && self.checking.is_none()
                                            {
                                                let port = r.port();
                                                let (tx, rx) = mpsc::channel();
                                                self.checking = Some(rx);
                                                outcome = Some(("正在检测…", false));
                                                std::thread::spawn(move || {
                                                    let _ = tx.send(
                                                        tunnel::check(port)
                                                            .map(|v| format!("{port} · {v}")),
                                                    );
                                                });
                                            }
                                        }
                                    }
                                });
                                if r.error.is_some() || r.dirty() && r.ready() {
                                    ui.label(Text::new(status).size(13.).color(color));
                                }
                            });
                    });
                    if probe {
                        self.checking = Some(s.check_tcp(i));
                        outcome = Some(("正在检测…", false))
                    }
                    if let Some(on) = toggle {
                        outcome = Some(match s.set(i, on) {
                            Ok(()) => ("", false),
                            Err(e) => (e, true),
                        })
                    } else if choose {
                        outcome = Some(match s.choose_port(i) {
                            Ok(()) => ("", false),
                            Err(e) => (e, true),
                        })
                    }
                }
            });
        if let Some((msg, error)) = outcome {
            self.say(msg, error)
        }
    }
    fn show(&mut self, ui: &mut egui::Ui) {
        let busy = self.busy();
        let ready = self.session.is_some();
        let latency = self
            .session
            .as_ref()
            .and_then(|s| s.latency)
            .map(|d| format!("{:.1} ms", d.as_secs_f64() * 1000.));
        ui.horizontal(|ui| {
            ui.image((self.icon.id(), egui::vec2(38., 38.)));
            ui.label(Text::new("YiSuFrp").strong().color(INK).size(25.));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                #[cfg(windows)]
                if let Some(tray) = &self.tray
                    && ui.add(button("收起到托盘")).clicked()
                {
                    tray.hide()
                }
            });
        });
        ui.add_space(12.);
        Frame::new()
            .fill(PALE)
            .corner_radius(13)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (status, color) = if ready {
                        ("已连接", C::from_rgb(19, 149, 139))
                    } else if busy {
                        ("连接中", C::from_rgb(208, 140, 45))
                    } else {
                        ("未连接", C::from_rgb(141, 135, 177))
                    };
                    let (dot, _) =
                        ui.allocate_exact_size(egui::vec2(12., 12.), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), 7., color.gamma_multiply(0.16));
                    ui.painter().circle_filled(dot.center(), 4., color);
                    ui.label(Text::new(status).size(18.).strong().color(INK));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            Text::new(format!(
                                "延迟   {}",
                                latency.unwrap_or_else(|| "— ms".into())
                            ))
                            .color(MUTED),
                        )
                        .on_hover_text("每 3 秒测量一次到服务器的往返时间");
                    });
                });
                if let Some(s) = &self.session {
                    let n = s.routes.iter().filter(|r| r.ready()).count();
                    ui.add(
                        egui::Label::new(
                            Text::new(format!(
                                "已监听 {n} / {}   ·   {}   ·   {}",
                                s.routes.len(),
                                s.name,
                                self.server
                            ))
                            .color(MUTED),
                        )
                        .truncate(),
                    );
                } else {
                    ui.label(
                        Text::new(if busy {
                            "正在验证服务器和账号…"
                        } else {
                            "STCP   /   双向 TLS"
                        })
                        .size(13.)
                        .color(MUTED),
                    );
                }
            });
        ui.add_space(12.);
        if !ready {
            ui.add_enabled_ui(!busy, |ui| {
                ui.label("服务器地址");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.server)
                            .desired_width(f32::INFINITY)
                            .hint_text("IP 或域名:端口")
                            .margin(egui::Margin::symmetric(11, 12)),
                    )
                    .changed()
                {
                    self.profile = None
                }
                ui.add_space(7.);
                ui.horizontal(|ui| {
                    ui.label("账号令牌");
                    #[cfg(windows)]
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.link("导入旧配置").clicked()
                            && let Some(path) = windows::pick()
                        {
                            self.import(&path)
                        }
                    });
                });
                let hint = if self.profile.is_some() {
                    "已载入旧版设备配置"
                } else {
                    "粘贴管理后台生成的令牌"
                };
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.token)
                            .desired_width(f32::INFINITY)
                            .password(true)
                            .hint_text(Text::new(hint).color(MUTED))
                            .margin(egui::Margin::symmetric(11, 12)),
                    )
                    .changed()
                {
                    self.profile = None
                }
            });
        } else {
            self.mapping_list(ui);
        }
        ui.add_space(13.);
        let action = if ready {
            button("断开连接")
        } else if busy {
            button("取消连接")
        } else {
            primary("登录并获取映射")
        };
        if ui.add_sized([ui.available_width(), 44.], action).clicked() {
            if busy {
                self.disconnect()
            } else {
                self.connect();
                ui.ctx().request_repaint()
            }
        }
        ui.vertical_centered(|ui| {
            ui.label(Text::new(&self.message).size(13.).color(if self.error {
                RED
            } else {
                MUTED
            }));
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
            .frame(Frame::NONE)
            .show(ctx, |ui| {
                let screen = ui.max_rect();
                let connected = self.session.is_some();
                let width = if connected {
                    (screen.width() * 0.64).clamp(456., 720.)
                } else {
                    (screen.width() * 0.54).clamp(390., 480.)
                };
                let span = (screen.height() * 0.7 + width).max(940.);
                let left = ((screen.width() - span) * 0.5).max(22.);
                let height = screen.height().min(if connected { 790. } else { 484. }) - 44.;
                let card = egui::Rect::from_center_size(
                    egui::pos2(screen.left() + left + width / 2., screen.center().y),
                    egui::vec2(width, height),
                );
                let art = egui::Rect::from_min_max(
                    egui::pos2(card.right(), screen.top()),
                    egui::pos2(screen.right() - left + 22., screen.bottom()),
                );
                theme::backdrop(ui, &self.portrait, art);
                ui.painter().rect_filled(
                    card.translate(egui::vec2(0., 5.)),
                    22,
                    C::from_black_alpha(9),
                );
                ui.painter().rect_filled(card, 22, C::from_white_alpha(248));
                let content = card.shrink2(egui::vec2(26., 20.));
                ui.scope_builder(egui::UiBuilder::new().max_rect(content), |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt(connected)
                        .auto_shrink([false, false])
                        .show(ui, |ui| self.show(ui));
                });
            });
    }
}
