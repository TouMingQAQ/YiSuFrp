use eframe::egui::{self, Color32 as C, Frame, RichText as Text, Stroke, TextureHandle, Ui};

pub const INK: C = C::from_rgb(41, 41, 66);
pub const VIOLET: C = C::from_rgb(102, 83, 194);
pub const MUTED: C = C::from_rgb(102, 107, 134);
pub const BORDER: C = C::from_rgb(224, 226, 240);
pub const EDGE: C = C::from_rgb(205, 209, 230);
pub const PALE: C = C::from_rgb(240, 237, 255);
pub const SILVER: C = C::from_rgb(245, 246, 251);
pub const RED: C = C::from_rgb(182, 57, 82);
pub const BLUE: C = C::from_rgb(35, 99, 145);
pub const GOLD: C = C::from_rgb(146, 96, 22);
pub const ICON: &[u8] = include_bytes!("../assets/icon.png");

pub fn configure(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    #[cfg(windows)]
    let font_paths = {
        let fonts =
            std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default()).join("Fonts");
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
    let mut bold = Vec::new();
    #[cfg(windows)]
    for file in ["segoeuib.ttf", "msyhbd.ttc"] {
        let path = std::path::PathBuf::from(std::env::var_os("WINDIR").unwrap_or_default())
            .join("Fonts")
            .join(file);
        if let Ok(data) = std::fs::read(path) {
            fonts
                .font_data
                .insert(file.into(), egui::FontData::from_owned(data).into());
            bold.push(file.to_string());
        }
    }
    bold.extend_from_slice(&fonts.families[&egui::FontFamily::Proportional]);
    fonts
        .families
        .insert(egui::FontFamily::Name("bold".into()), bold);
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Light);
    let mut style = (*ctx.style()).clone();
    style.visuals = egui::Visuals::light();
    style.visuals.override_text_color = Some(INK);
    style.visuals.hyperlink_color = VIOLET;
    style.visuals.selection.bg_fill = C::from_rgb(209, 229, 255);
    style.visuals.extreme_bg_color = C::WHITE;
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, BORDER);
    style.visuals.widgets.inactive.weak_bg_fill = C::WHITE;
    style.visuals.selection.stroke = Stroke::new(1_f32, VIOLET);
    style.visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, EDGE);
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
    style.spacing.button_padding = egui::vec2(12., 7.);
    style
        .text_styles
        .insert(egui::TextStyle::Body, egui::FontId::proportional(14.));
    style
        .text_styles
        .insert(egui::TextStyle::Button, egui::FontId::proportional(14.));
    ctx.set_style_of(egui::Theme::Light, style);
}

pub fn emphasis(label: &str, size: f32) -> Text {
    Text::new(label)
        .family(egui::FontFamily::Name("bold".into()))
        .size(size)
        .color(INK)
}

pub fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> TextureHandle {
    let img = eframe::icon_data::from_png_bytes(png).expect("embedded YiSu icon");
    let data = egui::ColorImage::from_rgba_unmultiplied(
        [img.width as usize, img.height as usize],
        &img.rgba,
    );
    ctx.load_texture(
        name,
        data,
        egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
    )
}

pub fn card() -> Frame {
    Frame::new()
        .fill(C::WHITE)
        .stroke(Stroke::new(1_f32, BORDER))
        .corner_radius(16)
}

#[cfg(any(windows, target_os = "linux"))]
pub fn startup_switch(ui: &mut Ui, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(114., 32.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, true, on, "开机自启动")
    });
    let track = egui::Rect::from_center_size(
        rect.right_center() - egui::vec2(18., 0.),
        egui::vec2(36., 20.),
    );
    let color = if on {
        VIOLET
    } else if response.hovered() {
        MUTED
    } else {
        C::from_rgb(172, 178, 202)
    };
    ui.painter().rect_filled(track, 10., color);
    let t = ui.ctx().animate_bool(response.id, on);
    ui.painter().circle_filled(
        track.left_center() + egui::vec2(10. + 16. * t, 0.),
        7.,
        C::WHITE,
    );
    ui.painter().text(
        track.left_center() - egui::vec2(9., 0.),
        egui::Align2::RIGHT_CENTER,
        "开机自启动",
        egui::FontId::proportional(13.),
        if on || response.hovered() { INK } else { MUTED },
    );
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect.expand(2.),
            6.,
            Stroke::new(1_f32, VIOLET),
            egui::StrokeKind::Outside,
        );
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("登录当前系统账户后自动启动 YiSuFrp")
}

pub fn badge(ui: &mut Ui, label: &str, color: C) -> egui::Response {
    let fill = match color {
        BLUE => C::from_rgb(230, 244, 255),
        GOLD => C::from_rgb(255, 244, 217),
        RED => C::from_rgb(255, 237, 241),
        VIOLET => PALE,
        _ => C::from_rgb(239, 240, 246),
    };
    let dot = color != VIOLET;
    Frame::new()
        .fill(fill)
        .corner_radius(if dot { 14 } else { 6 })
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                let rtl = ui.layout().prefer_right_to_left();
                if rtl {
                    ui.label(Text::new(label).size(13.).color(color));
                }
                if dot {
                    let (r, _) = ui.allocate_exact_size(egui::vec2(7., 7.), egui::Sense::hover());
                    ui.painter().circle_filled(
                        r.center(),
                        3.5,
                        if color == BLUE {
                            C::from_rgb(69, 153, 212)
                        } else {
                            color
                        },
                    );
                }
                if !rtl {
                    ui.label(Text::new(label).size(13.).color(color));
                }
            });
        })
        .response
}

pub fn security(ui: &mut Ui) {
    ui.spacing_mut().item_spacing.x = 6.;
    let (r, _) = ui.allocate_exact_size(egui::vec2(16., 16.), egui::Sense::hover());
    let p = |x, y| r.min + egui::vec2(x, y);
    let line = Stroke::new(1.4_f32, C::from_rgb(181, 133, 56));
    ui.painter().add(egui::Shape::closed_line(
        vec![
            p(8., 1.),
            p(14., 3.),
            p(13., 10.),
            p(11., 13.),
            p(8., 15.),
            p(5., 13.),
            p(3., 10.),
            p(2., 3.),
        ],
        line,
    ));
    ui.painter().add(egui::Shape::line(
        vec![p(5., 7.), p(7., 9.5), p(11., 5.5)],
        line,
    ));
    ui.label(Text::new("STCP · 双向 TLS").size(13.).color(MUTED));
}
