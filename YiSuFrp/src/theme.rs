use eframe::egui::{self, Color32 as C, Mesh, Rect, Shape, Stroke, TextureHandle, pos2, vec2};

pub const INK: C = C::from_rgb(44, 40, 79);
pub const VIOLET: C = C::from_rgb(105, 81, 206);
pub const MUTED: C = C::from_rgb(104, 101, 139);
pub const BORDER: C = C::from_rgb(219, 217, 240);
pub const PALE: C = C::from_rgb(245, 244, 255);
pub const RED: C = C::from_rgb(177, 49, 84);
pub const ICON: &[u8] = include_bytes!("../assets/icon.png");

pub fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> TextureHandle {
    let img = eframe::icon_data::from_png_bytes(png).expect("embedded YiSu artwork");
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

pub fn backdrop(ui: &egui::Ui, art: &TextureHandle, area: Rect) {
    let painter = ui.painter();
    let r = ui.max_rect();
    let mut mesh = Mesh::default();
    for (p, color) in [
        (r.left_top(), C::from_rgb(245, 241, 255)),
        (r.right_top(), C::from_rgb(189, 185, 252)),
        (r.right_bottom(), C::from_rgb(193, 224, 255)),
        (r.left_bottom(), C::from_rgb(224, 220, 253)),
    ] {
        mesh.colored_vertex(p, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(mesh);
    let width = (area.width() * 1.29).min(area.height() * 0.97);
    let size = vec2(width, width * art.aspect_ratio().recip());
    let top = area.bottom() - (area.height() * 0.94).min(size.y - 1.);
    let center = pos2(area.center().x - width * 0.01, top + width * 0.47);
    for (radius, alpha) in [(0.39, 170), (0.41, 110), (0.55, 85)] {
        painter.circle_stroke(
            center,
            width * radius,
            Stroke::new(1_f32, C::from_white_alpha(alpha)),
        );
    }
    painter.circle_filled(center, width * 0.39, C::from_white_alpha(48));
    for (x, y, s) in [
        (0.09, 0.14, 8.),
        (0.14, 0.20, 3.),
        (0.68, 0.12, 5.),
        (0.86, 0.29, 10.),
        (0.81, 0.33, 4.),
        (0.94, 0.56, 6.),
        (0.07, 0.63, 6.),
        (0.15, 0.85, 10.),
    ] {
        let p = area.min + area.size() * vec2(x, y);
        for (dx, dy) in [(s * 0.7, s * 0.2), (s * 0.16, s)] {
            painter.add(Shape::convex_polygon(
                vec![
                    p + vec2(-dx, 0.),
                    p + vec2(0., -dy),
                    p + vec2(dx, 0.),
                    p + vec2(0., dy),
                ],
                C::WHITE,
                Stroke::NONE,
            ));
        }
    }
    let dest = Rect::from_min_size(pos2(area.center().x - width * 0.392, top), size);
    painter.image(
        art.id(),
        dest,
        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
        C::WHITE,
    );
}
