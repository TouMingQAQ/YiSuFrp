//! Desktop event history. Only log client-generated descriptions and port numbers.
use crate::theme::{MUTED, RED};
use eframe::egui;
use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use time::OffsetDateTime;
use yisufrp::account::Session;

const MAX_LINES: usize = 300;
const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Default)]
pub struct Activity {
    pub open: bool,
    file: Option<PathBuf>,
    write_failed: bool,
    lines: VecDeque<String>,
    routes: BTreeMap<String, (u16, &'static str)>,
    lan: Option<String>,
    save_error: bool,
}

impl Activity {
    pub fn new(dir: Option<&Path>) -> Self {
        let mut log = Self {
            file: dir.map(|p| p.join("client.log")),
            ..Self::default()
        };
        log.record(&format!("客户端启动 · v{}", env!("CARGO_PKG_VERSION")));
        log
    }

    pub fn record(&mut self, message: &str) {
        let now = OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc());
        let line = format!(
            "{} {:02}:{:02}:{:02} {:+03}:{:02}  {message}",
            now.date(),
            now.hour(),
            now.minute(),
            now.second(),
            now.offset().whole_hours(),
            now.offset().minutes_past_hour().unsigned_abs()
        );
        if let Some(path) = &self.file {
            self.write_failed = append(path, &line).is_err();
        }
        if self.lines.len() == MAX_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }

    pub fn observe(&mut self, s: &Session) {
        let mut removed = Vec::new();
        self.routes.retain(|id, (port, _)| {
            let keep = s.routes.iter().any(|r| &r.mapping.id == id);
            if !keep {
                removed.push(*port);
            }
            keep
        });
        for port in removed {
            self.record(&format!("本地端口 {port} · 映射已移除"));
        }
        for route in &s.routes {
            let state = (route.port(), route.status());
            if self.routes.get(&route.mapping.id) != Some(&state) {
                self.routes.insert(route.mapping.id.clone(), state);
                self.record(&format!("本地端口 {} · {}", state.0, state.1));
            }
        }
        let lan = s
            .lan_error
            .as_deref()
            .or_else(|| s.lan().map(|_| "局域网共享已开启"));
        if self.lan.as_deref() != lan {
            self.record(lan.unwrap_or("局域网共享已关闭"));
            self.lan = lan.map(str::to_owned);
        }
        if s.save_error != self.save_error {
            self.save_error = s.save_error;
            self.record(if s.save_error {
                "端口偏好保存失败"
            } else {
                "端口偏好已保存"
            });
        }
    }

    pub fn end_session(&mut self) {
        self.routes.clear();
        self.lan = None;
        self.save_error = false;
    }

    pub fn window(&mut self, ctx: &egui::Context) {
        egui::Window::new("运行日志")
            .open(&mut self.open)
            .default_size([620., 340.])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("复制日志").clicked() {
                        ui.ctx()
                            .copy_text(self.lines.iter().cloned().collect::<Vec<_>>().join("\n"));
                    }
                    ui.colored_label(MUTED, format!("本次运行最近 {} 条", self.lines.len()));
                });
                if let Some(file) = &self.file
                    && !self.write_failed
                {
                    ui.add(egui::Label::new(file.display().to_string()).truncate())
                        .on_hover_text(file.display().to_string());
                } else {
                    ui.colored_label(RED, "无法写入日志文件，仅在本次运行中显示。");
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &self.lines {
                            ui.label(line);
                        }
                    });
            });
    }
}

fn append(path: &Path, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::metadata(path).is_ok_and(|m| m.len() + line.len() as u64 + 1 > MAX_BYTES) {
        fs::rename(path, path.with_extension("log.1"))?;
    }
    let mut options = fs::OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    writeln!(options.open(path)?, "{line}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_and_keeps_history_when_disk_is_unavailable() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("client.log");
        fs::File::create(&file).unwrap().set_len(MAX_BYTES).unwrap();
        fs::write(dir.path().join("client.log.1"), "old").unwrap();
        let log = Activity::new(Some(dir.path()));
        assert!(!log.write_failed);
        assert_eq!(
            fs::metadata(dir.path().join("client.log.1")).unwrap().len(),
            MAX_BYTES
        );
        assert!(fs::read_to_string(&file).unwrap().contains("客户端启动"));
        let mut log = Activity::new(Some(&file));
        assert!(log.write_failed);
        log.file = None;
        for i in 0..=MAX_LINES {
            log.record(&format!("event {i}"));
        }
        assert_eq!(log.lines.len(), MAX_LINES);
        assert!(log.lines[0].ends_with("event 1"));
    }
}
