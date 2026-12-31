use super::{Client, Credentials, Result, STOP, Store, TICK, clean};
use crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode as Key, KeyEventKind,
        KeyModifiers,
    },
    execute,
};
use ratatui::{
    Frame,
    layout::{Constraint, Rect},
    style::{Color, Style, Stylize},
    text::{Line, Span},
    widgets::{Block, BorderType, Cell, Clear, Paragraph, Row, Table, TableState, Wrap},
};
use std::{
    io::{self, IsTerminal},
    sync::atomic::Ordering,
};
use yisufrp::lan;

const ICE: Color = Color::Rgb(129, 207, 255);
const LILAC: Color = Color::Rgb(195, 179, 255);
const GOLD: Color = Color::Rgb(246, 202, 121);
const MUTED: Color = Color::Rgb(158, 171, 201);
const INK: Color = Color::Rgb(232, 236, 250);
const PANEL: Color = Color::Rgb(26, 29, 48);
const SELECTED: Color = Color::Rgb(58, 53, 96);

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn disconnection_replaces_login_until_explicit_logout() {
        let mut client = Client::new(Credentials {
            server: "localhost:7000".into(),
            token: "secret".into(),
        });
        let mut view = View::default();
        let mut t = Terminal::new(TestBackend::new(80, 24)).unwrap();
        client.failed("服务已暂停");
        for attempt in 1..=2 {
            assert_eq!(client.retry.attempt, attempt);
            t.draw(|f| view.draw(f, &client)).unwrap();
            let text: String = t
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            // Ratatui pads the second cell of each wide CJK glyph.
            let text = text.replace(' ', "");
            assert!(text.contains("已断链") && text.contains("退出登录"));
            assert!(!text.contains("账号令牌") && !text.contains("secret"));
            client.retry.due = None;
            assert!(client.summary().contains("已断链"));
            client.failed("连接超时");
        }
        client.logout();
        assert!(!client.retry.active() && client.pending.is_none());
    }

    #[test]
    fn login_masks_token_and_handles_small_terminals() {
        let mut view = View::default();
        let mut c = Client::new(Credentials::default());
        let token = format!("ys2_{}", "A".repeat(86));
        view.insert(&mut c, &token);
        assert!(c.login.server.is_empty());
        view.insert(&mut c, "localhost:7000");
        view.token_field = true;
        view.insert(&mut c, &token);
        assert!(c.login.valid_input());
        for (w, h) in [(10, 4), (54, 16), (90, 24)] {
            let mut t = Terminal::new(TestBackend::new(w, h)).unwrap();
            t.draw(|f| view.draw(f, &c)).unwrap();
            let text: String = t
                .backend()
                .buffer()
                .content
                .iter()
                .map(|c| c.symbol())
                .collect();
            assert!(!text.contains("ys2_"));
            if w >= 54 {
                assert!(text.contains("localhost:7000"));
                assert!(text.contains("••••"));
            }
        }
    }
}
#[cfg(windows)]
pub const STORAGE_NOTE: &str = "使用当前 Windows 用户的 DPAPI 加密保存。";
#[cfg(not(windows))]
pub const STORAGE_NOTE: &str = "令牌以明文保存到当前用户的 tui.json，权限为 600。";

#[derive(Default)]
struct View {
    token_field: bool,
    remember: bool,
    table: TableState,
    edit: Option<(String, String)>,
    lan_index: usize,
    lan_dialog: Option<(Vec<lan::Scope>, usize)>,
}

pub fn run(store: &Store) -> Result<()> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err("需要交互终端。后台运行请使用 yisufrp-tui run".into());
    }
    let mut view = View::default();
    let mut client = Client::new(Credentials::default());
    match store.load() {
        Ok(Some(login)) => {
            client.login = login;
            view.remember = true;
            client.connect();
        }
        Ok(None) => {}
        Err(e) => client.message = e.to_string(),
    }
    let mut terminal = ratatui::try_init()?;
    struct Restore;
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = execute!(io::stdout(), DisableBracketedPaste);
            ratatui::restore();
        }
    }
    let _restore = Restore;
    execute!(io::stdout(), EnableBracketedPaste)?;
    while !STOP.load(Ordering::Relaxed) {
        client.tick(store);
        view.sync(&client);
        terminal.draw(|frame| view.draw(frame, &client))?;
        if !event::poll(TICK)? {
            continue;
        }
        match event::read()? {
            Event::Key(k) if k.kind != KeyEventKind::Release => {
                let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                if ctrl && k.code == Key::Char('c') || view.input(&mut client, store, k.code, ctrl)
                {
                    break;
                }
            }
            Event::Paste(s) => view.insert(&mut client, s.trim()),
            _ => {}
        }
    }
    Ok(())
}

impl View {
    fn sync(&mut self, client: &Client) {
        let Some(s) = &client.session else {
            self.lan_dialog = None;
            self.edit = None;
            self.table = TableState::default();
            return;
        };
        if let Some((id, _)) = &self.edit {
            let index = s.routes.iter().position(|r| &r.mapping.id == id);
            self.table.select(index);
            if index.is_none() {
                self.edit = None;
            }
        }
        self.table.select(if s.routes.is_empty() {
            None
        } else {
            Some(self.table.selected().unwrap_or(0).min(s.routes.len() - 1))
        });
    }

    fn insert(&mut self, client: &mut Client, text: &str) {
        if let Some((_, draft)) = &mut self.edit {
            if text.bytes().all(|b| b.is_ascii_digit()) && draft.len() + text.len() <= 5 {
                draft.push_str(text);
            }
        } else if client.session.is_none() && client.pending.is_none() && client.retry.due.is_none()
        {
            let field = if self.token_field {
                &mut client.login.token
            } else {
                &mut client.login.server
            };
            if text.bytes().all(|b| {
                b.is_ascii_alphanumeric()
                    || if self.token_field {
                        b"_-".contains(&b)
                    } else {
                        b".-:".contains(&b)
                    }
            }) && field.len() + text.len() <= 260
            {
                field.push_str(text);
            }
        }
    }

    fn input(&mut self, c: &mut Client, store: &Store, key: Key, ctrl: bool) -> bool {
        if c.retry.active() {
            match key {
                Key::Char('d' | 'D') => {
                    c.logout();
                    if !self.remember {
                        c.login.token.clear();
                    }
                }
                Key::Char('q' | 'Q') => return true,
                _ => {}
            }
            return false;
        }
        if c.pending.is_some() {
            if key == Key::Esc {
                c.pending = None;
                c.retry = Default::default();
                c.message = "已取消连接".into();
            }
            return false;
        }
        if c.session.is_none() {
            match key {
                Key::Esc => return true,
                Key::Tab | Key::BackTab | Key::Up | Key::Down => {
                    self.token_field = !self.token_field
                }
                Key::Char('s') if ctrl => {
                    if self.remember
                        && let Err(e) = store.forget()
                    {
                        c.message = e.to_string();
                    } else {
                        self.remember = !self.remember;
                    }
                }
                Key::Char('f') if ctrl => match store.forget() {
                    Ok(()) => {
                        *self = Self::default();
                        *c = Client::new(Credentials::default());
                        c.message = "已清除终端登录记录".into();
                    }
                    Err(e) => c.message = e.to_string(),
                },
                Key::Backspace | Key::Char('u') if ctrl || key == Key::Backspace => {
                    let field = if self.token_field {
                        &mut c.login.token
                    } else {
                        &mut c.login.server
                    };
                    if ctrl {
                        field.clear();
                    } else {
                        field.pop();
                    }
                }
                Key::Enter if !self.token_field && c.login.token.is_empty() => {
                    self.token_field = true
                }
                Key::Enter => {
                    if c.login.valid_input() {
                        c.save = self.remember;
                        c.connect();
                    } else {
                        c.message = "请检查服务器地址和令牌格式".into();
                    }
                }
                Key::Char(ch) if !ctrl => self.insert(c, &ch.to_string()),
                _ => {}
            }
            return false;
        }
        let s = c.session.as_mut().unwrap();
        if let Some((all, selected)) = &mut self.lan_dialog {
            match key {
                Key::Esc => self.lan_dialog = None,
                Key::Char('0') => *selected = all.len() - 1,
                Key::Up | Key::Left => *selected = (*selected + all.len() - 1) % all.len(),
                Key::Down | Key::Right | Key::Tab => *selected = (*selected + 1) % all.len(),
                Key::Enter => {
                    self.lan_index = 0;
                    s.set_lan(Some(all[*selected].clone()));
                    self.lan_dialog = None;
                    c.message.clear();
                }
                _ => {}
            }
            return false;
        }
        let selected = self.table.selected();
        if let Some((_, draft)) = &mut self.edit {
            match key {
                Key::Esc => self.edit = None,
                Key::Backspace => {
                    draft.pop();
                }
                Key::Char('u') if ctrl => draft.clear(),
                Key::Char(ch) if !ctrl => self.insert(c, &ch.to_string()),
                Key::Enter => {
                    if let Some(i) = selected {
                        s.routes[i].draft = draft.clone();
                        match s.set(i, true) {
                            Ok(()) => {
                                self.edit = None;
                                c.message.clear();
                            }
                            Err(e) => {
                                s.routes[i].draft = s.routes[i].port().to_string();
                                c.message = e.into();
                            }
                        }
                    }
                }
                _ => {}
            }
            return false;
        }
        match key {
            Key::Char('q' | 'Q') | Key::Esc => return true,
            Key::Char('l' | 'L') => {
                c.message.clear();
                if s.lan().is_some() {
                    s.set_lan(None);
                } else {
                    match lan::choices() {
                        Ok(all) => self.lan_dialog = Some((all, 0)),
                        Err(e) => s.lan_error = Some(e.into()),
                    }
                }
            }
            Key::Char('d' | 'D') => {
                c.logout();
                if !self.remember {
                    c.login.token.clear();
                }
            }
            Key::Left | Key::Right if s.lan().is_some() => {
                let count = if selected
                    .and_then(|i| s.routes.get(i))
                    .is_some_and(|r| r.mapping.kind == "V2RAY" && r.ready())
                {
                    1 + s.lan_subscriptions().len()
                } else {
                    s.lan().unwrap().networks().len()
                };
                self.lan_index =
                    (self.lan_index + if key == Key::Left { count - 1 } else { 1 }) % count;
                c.message.clear();
            }
            Key::Up => self.table.select_previous(),
            Key::Down => self.table.select_next(),
            Key::Home => self.table.select_first(),
            Key::End => self.table.select_last(),
            _ => {
                if let Some(i) = selected {
                    let r = &s.routes[i];
                    let result = match key {
                        Key::Char(' ') => s.set(i, !r.enabled()),
                        Key::Char('r' | 'R') => s.set(i, true),
                        Key::Char('a' | 'A') => s.choose_port(i),
                        Key::Enter => {
                            self.edit = Some((r.mapping.id.clone(), String::new()));
                            Ok(())
                        }
                        _ => return false,
                    };
                    c.message = result.err().unwrap_or_default().into();
                }
            }
        }
        false
    }

    fn draw(&mut self, f: &mut Frame, c: &Client) {
        let area = f.area();
        f.render_widget(Block::new().bg(PANEL).fg(INK), area);
        if area.width < 54 || area.height < 16 {
            f.render_widget(
                Paragraph::new("请放大终端至 54 × 16 以上 · Ctrl+C 退出").wrap(Wrap { trim: true }),
                area,
            );
            return;
        }
        if c.retry.active() {
            let frame = Block::bordered()
                .border_type(BorderType::Rounded)
                .border_style(MUTED)
                .title(" YiSuFrp · 已断链 ".fg(GOLD));
            let mut lines = vec![Line::from(clean(&c.login.server)).fg(INK)];
            if !c.retry.account.is_empty() {
                lines.push(Line::from(format!("账号  {}", clean(&c.retry.account))).fg(MUTED));
            }
            lines.extend([
                Line::default(),
                Line::from(c.retry.status()).fg(ICE),
                Line::from(clean(&c.message)).fg(GOLD),
                Line::default(),
                Line::from("每 5 秒自动重连，恢复后自动启动已启用的映射。"),
                Line::from("D 退出登录   Q 退出程序").fg(LILAC),
            ]);
            f.render_widget(
                Paragraph::new(lines).block(frame).wrap(Wrap { trim: true }),
                area.inner(ratatui::layout::Margin {
                    horizontal: 2,
                    vertical: 1,
                }),
            );
            return;
        }
        let Some(s) = &c.session else {
            self.login(f, area, c);
            return;
        };
        let w = area.width.min(106);
        let body = Rect::new((area.width - w) / 2 + 2, 1, w - 4, area.height - 2);
        let [title, account, list, note, keys] = body.layout(&ratatui::layout::Layout::vertical([
            Constraint::Length(2),
            Constraint::Length(2),
            Constraint::Fill(1),
            Constraint::Length(if w < 60 { 3 } else { 2 }),
            Constraint::Length(2),
        ]));
        let ready = s.routes.iter().filter(|r| r.ready()).count();
        f.render_widget(
            Paragraph::new(Line::from(vec![
                "YiSuFrp  ".bold().fg(LILAC),
                "● 已连接   ".fg(ICE),
                c.login.server.as_str().fg(INK),
            ])),
            title,
        );
        let latency = s
            .latency
            .map(|d| format!("{:.1} ms", d.as_secs_f64() * 1000.))
            .unwrap_or_else(|| "—".into());
        let scope = match s.lan() {
            Some(net) => format!(
                "局域网共享  {}  ·  已共享 {} 项",
                net.title(),
                s.routes.iter().filter(|r| r.shared()).count()
            ),
            None => "仅本机访问".to_string(),
        };
        f.render_widget(
            Paragraph::new(vec![
                Line::from(format!(
                    "已监听 {ready}/{}    延迟 {latency}    {}",
                    s.routes.len(),
                    clean(&s.name)
                )),
                Line::from(scope).fg(if s.lan().is_some() { ICE } else { MUTED }),
            ])
            .fg(MUTED),
            account,
        );
        let block = Block::bordered()
            .border_type(BorderType::Rounded)
            .border_style(MUTED)
            .title(" 端口映射 ".fg(LILAC));
        if s.routes.is_empty() {
            f.render_widget(
                Paragraph::new(" 暂无授权映射，等待服务端同步。").block(block),
                list,
            );
        } else {
            let rows = s.routes.iter().map(|r| {
                let color = if r.ready() {
                    ICE
                } else if r.enabled() {
                    GOLD
                } else {
                    MUTED
                };
                Row::new(vec![
                    Cell::from(clean(&r.mapping.name)),
                    Cell::from(r.mapping.kind.as_str()),
                    Cell::from(format!("127.0.0.1:{}", r.port())),
                    Cell::from(r.status()).fg(color),
                ])
            });
            let table = Table::new(
                rows,
                [
                    Constraint::Fill(1),
                    Constraint::Length(5),
                    Constraint::Length(16),
                    Constraint::Length(if w >= 80 { 18 } else { 9 }),
                ],
            )
            .block(block)
            .header(Row::new(["映射名称", "类型", "本地地址", "状态"]).fg(MUTED))
            .row_highlight_style(Style::new().fg(INK).bg(SELECTED).bold())
            .highlight_symbol("› ");
            f.render_stateful_widget(table, list, &mut self.table);
        }
        let status = if let Some((_, draft)) = &self.edit {
            format!(
                "新端口  {draft}_   Enter 应用并启用   Esc 取消   {}",
                c.message
            )
        } else if let Some(error) = &s.lan_error {
            error.clone()
        } else if s.save_error {
            "无法保存端口偏好，请检查目录权限。".into()
        } else if !c.message.is_empty() {
            c.message.clone()
        } else {
            self.table
                .selected()
                .map(|i| {
                    let r = &s.routes[i];
                    if r.mapping.kind == "V2RAY" && r.ready() {
                        let count = 1 + s.lan_subscriptions().len();
                        let i = self.lan_index % count;
                        let more = if count > 1 {
                            format!("  ←→ 切换 {}/{}", i + 1, count)
                        } else {
                            String::new()
                        };
                        if i == 0 {
                            let url = s.subscription_url().unwrap_or("无法启动本机订阅服务");
                            return format!("本机订阅{more}\n{url}");
                        }
                        if let Some((ip, url)) = s.lan_subscriptions().nth(i - 1) {
                            let url = url.unwrap_or("局域网订阅启动失败，5 秒后重试");
                            return format!("局域网订阅  {ip}:{}{more}\n{url}", r.port());
                        }
                    }
                    if let Some(net) = s.lan()
                        && r.shared()
                    {
                        let nets = net.networks();
                        let i = self.lan_index % nets.len();
                        let more = if nets.len() > 1 {
                            format!("  ←→ 切换 {}/{}", i + 1, nets.len())
                        } else {
                            String::new()
                        };
                        return format!("共享地址  {}:{}{more}", nets[i].ip, r.port());
                    }
                    format!(
                        "{} · 目标端口 {} · {}",
                        clean(&r.mapping.name),
                        r.mapping.target_port,
                        r.status()
                    )
                })
                .unwrap_or_default()
        };
        f.render_widget(
            Paragraph::new(status).fg(GOLD).wrap(Wrap { trim: true }),
            note,
        );
        f.render_widget(
            Paragraph::new(
                "↑↓ 选择   空格 启停   Enter 改端口   A 自动选端口\nL 局域网共享   R 重试   D 退出登录   Q 退出",
            )
            .fg(MUTED),
            keys,
        );
        if let Some((all, selected)) = &self.lan_dialog {
            let width = area.width.min(64);
            let popup = Rect::new((area.width - width) / 2, (area.height - 12) / 2, width, 12);
            f.render_widget(Clear, popup);
            let info = vec![
                Line::from(""),
                Line::from(format!(
                    "  共享范围   {}/{}    0 所有网卡",
                    *selected + 1,
                    all.len()
                ))
                .fg(MUTED),
                Line::from(format!("  {}", all[*selected].label())).fg(ICE),
                Line::from(""),
                Line::from("  同网段设备可免令牌访问启用的映射和 V2RAY 订阅，").fg(GOLD),
                Line::from("  包括之后启用的映射。请仅在可信网络中开启。").fg(GOLD),
                Line::from("  保留 127.0.0.1，断开后自动关闭共享。").fg(MUTED),
                Line::from(""),
                Line::from("  ↑↓ 切换地址   Enter 开启共享   Esc 取消").fg(LILAC),
            ];
            f.render_widget(
                Paragraph::new(info).bg(PANEL).block(
                    Block::bordered()
                        .title(" 开启局域网共享 ")
                        .border_type(BorderType::Rounded)
                        .border_style(LILAC),
                ),
                popup,
            );
        }
    }

    fn login(&self, f: &mut Frame, area: Rect, c: &Client) {
        let width = area.width.min(68);
        let left = (area.width - width) / 2 + 2;
        let top = (area.height - 16) / 2;
        let line = |y, h| Rect::new(left, top + y, width - 4, h);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                "YiSuFrp  ".fg(LILAC).bold(),
                "终端客户端   ".fg(INK),
                concat!("v", env!("CARGO_PKG_VERSION")).fg(MUTED),
                "    STCP · TLS".fg(ICE),
            ])),
            line(0, 1),
        );
        let token = if c.login.token.is_empty() {
            "输入或粘贴账号令牌".to_owned()
        } else {
            "•".repeat(c.login.token.len().min(24))
        };
        let address = if c.login.server.is_empty() {
            "域名或 IPv4 地址，默认端口 7000"
        } else {
            &c.login.server
        };
        for (y, label, value, active, empty) in [
            (
                2,
                " 服务器地址 ",
                address,
                !self.token_field,
                c.login.server.is_empty(),
            ),
            (
                5,
                " 账号令牌 ",
                token.as_str(),
                self.token_field,
                c.login.token.is_empty(),
            ),
        ] {
            let field = Paragraph::new(format!(" {value}"))
                .fg(if empty { MUTED } else { INK })
                .block(
                    Block::bordered()
                        .title(label)
                        .border_type(BorderType::Rounded)
                        .border_style(if active { LILAC } else { MUTED }),
                );
            f.render_widget(field, line(y, 3));
        }
        let toggle = if self.remember {
            "[×] 保存并自动登录"
        } else {
            "[ ] 保存并自动登录"
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                toggle.fg(ICE),
                Span::styled("  Ctrl+S", MUTED),
            ])),
            line(9, 1),
        );
        f.render_widget(
            Paragraph::new(STORAGE_NOTE)
                .fg(MUTED)
                .wrap(Wrap { trim: true }),
            line(10, 2),
        );
        f.render_widget(
            Paragraph::new(clean(&c.message))
                .fg(GOLD)
                .wrap(Wrap { trim: true }),
            line(12, 2),
        );
        f.render_widget(
            Paragraph::new(
                "Tab 切换   Enter 登录   Ctrl+U 清空当前输入\nCtrl+F 清除记录   Esc 返回或退出",
            )
            .fg(LILAC),
            line(14, 2),
        );
    }
}
