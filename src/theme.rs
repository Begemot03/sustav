//! Палитра и общие элементы интерфейса редактора.

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Painter, Pos2, Rect,
    Response, RichText, Sense, Shadow, Stroke, TextStyle, Ui, Vec2, style::HandleShape, vec2,
};
use std::sync::Arc;

pub mod pal {
    use eframe::egui::Color32;

    const fn rgb(r: u8, g: u8, b: u8) -> Color32 {
        Color32::from_rgb(r, g, b)
    }

    /// Самый глубокий фон (вьюпорт, поля ввода).
    pub const BG: Color32 = rgb(0x10, 0x11, 0x14);
    /// Панели.
    pub const PANEL: Color32 = rgb(0x17, 0x18, 0x1c);
    /// Кнопки и поверхности.
    pub const SURFACE: Color32 = rgb(0x22, 0x24, 0x29);
    pub const SURFACE_HI: Color32 = rgb(0x2d, 0x30, 0x37);
    pub const BORDER: Color32 = rgb(0x26, 0x28, 0x2e);
    pub const TEXT: Color32 = rgb(0xe8, 0xea, 0xee);
    pub const TEXT_DIM: Color32 = rgb(0x9c, 0xa2, 0xad);
    pub const TEXT_FAINT: Color32 = rgb(0x92, 0x99, 0xa4);
    /// Тёмный текст на ярких заливках.
    pub const INK: Color32 = rgb(0x12, 0x12, 0x14);

    pub const ACCENT: Color32 = rgb(0xf2, 0xaa, 0x70);
    pub const ANIM: Color32 = rgb(0xe5, 0x91, 0xa3);
    pub const IK: Color32 = rgb(0xb0, 0x7c, 0xff);
    pub const PHYS: Color32 = rgb(0xa3, 0xe6, 0x35);

    pub const CH_BONE: Color32 = rgb(0xff, 0xc2, 0x4b);
    pub const CH_ROTATE: Color32 = rgb(0x5b, 0xe4, 0x9b);
    pub const CH_TRANSLATE: Color32 = rgb(0x4d, 0xa3, 0xff);
    pub const CH_SCALE: Color32 = rgb(0xff, 0x8a, 0x5b);
    pub const CH_IMAGE: Color32 = rgb(0xf4, 0x72, 0xd0);
    pub const CH_DEFORM: Color32 = rgb(0x2d, 0xd4, 0xbf);
}

/// Пытается подключить системный Segoe UI (Windows; из WSL — через /mnt/c).
fn load_fonts(ctx: &egui::Context) {
    let dirs: Vec<std::path::PathBuf> = [
        std::env::var_os("WINDIR").map(|w| std::path::PathBuf::from(w).join("Fonts")),
        Some("/mnt/c/Windows/Fonts".into()),
    ]
    .into_iter()
    .flatten()
    .collect();
    let read = |name: &str| dirs.iter().find_map(|d| std::fs::read(d.join(name)).ok());

    let mut fonts = FontDefinitions::default();
    let mut add = |key: &str, file: &str, family: FontFamily| -> bool {
        let Some(bytes) = read(file) else { return false };
        fonts.font_data.insert(key.into(), Arc::new(FontData::from_owned(bytes)));
        let list = fonts.families.entry(family).or_default();
        list.insert(0, key.into());
        true
    };
    let regular = add("segoe", "segoeui.ttf", FontFamily::Proportional);
    add("consolas", "consola.ttf", FontFamily::Monospace);
    // Полужирный — отдельное семейство; без Segoe падает на обычный шрифт.
    let semibold = FontFamily::Name("semibold".into());
    if !add("segoe-sb", "seguisb.ttf", semibold.clone()) || !regular {
        let base = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.insert(semibold.clone(), base);
    } else {
        // запасные шрифты (эмодзи-иконки) — после основного
        let rest = fonts.families[&FontFamily::Proportional].clone();
        fonts.families.get_mut(&semibold).unwrap().extend(rest.into_iter().filter(|f| f != "segoe-sb"));
    }
    ctx.set_fonts(fonts);
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn apply(ctx: &egui::Context) {
    load_fonts(ctx);
    let mut style = (*ctx.style()).clone();

    let v = &mut style.visuals;
    *v = egui::Visuals::dark();
    v.window_corner_radius = CornerRadius::ZERO;
    v.menu_corner_radius = CornerRadius::same(4);
    v.window_shadow = Shadow::NONE;
    v.popup_shadow = Shadow::NONE;
    v.panel_fill = pal::PANEL;
    v.window_fill = pal::PANEL;
    v.window_stroke = Stroke::new(1.0_f32, pal::BORDER);
    v.extreme_bg_color = pal::BG;
    v.faint_bg_color = pal::SURFACE;
    v.code_bg_color = pal::SURFACE_HI;
    v.hyperlink_color = pal::ACCENT;
    v.selection.bg_fill = pal::ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, pal::INK);
    v.text_cursor.stroke = Stroke::new(2.0_f32, pal::ACCENT);
    v.slider_trailing_fill = true;
    v.handle_shape = HandleShape::Rect { aspect_ratio: 0.6 };
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;

    let w = &mut v.widgets;
    for wv in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        wv.corner_radius = CornerRadius::same(4);
        wv.expansion = 0.0;
    }
    w.noninteractive.bg_fill = pal::PANEL;
    w.noninteractive.weak_bg_fill = pal::PANEL;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, pal::BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, pal::TEXT_DIM);

    w.inactive.bg_fill = pal::SURFACE;
    w.inactive.weak_bg_fill = pal::SURFACE;
    w.inactive.bg_stroke = Stroke::NONE;
    w.inactive.fg_stroke = Stroke::new(1.0_f32, pal::TEXT);

    w.hovered.bg_fill = pal::SURFACE_HI;
    w.hovered.weak_bg_fill = pal::SURFACE_HI;
    w.hovered.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0x44, 0x48, 0x51));
    w.hovered.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);

    w.active.bg_fill = pal::ACCENT;
    w.active.weak_bg_fill = Color32::from_rgb(0x3a, 0x3e, 0x47);
    w.active.bg_stroke = Stroke::new(1.0_f32, pal::ACCENT);
    w.active.fg_stroke = Stroke::new(1.5_f32, Color32::WHITE);

    w.open = w.hovered;

    let s = &mut style.spacing;
    s.item_spacing = vec2(8.0, 6.0);
    s.button_padding = vec2(10.0, 4.0);
    s.interact_size = vec2(40.0, 26.0);
    s.indent = 14.0;
    s.combo_width = 150.0;
    s.slider_width = 130.0;
    s.window_margin = Margin::same(10);
    s.menu_margin = Margin::same(6);
    s.icon_width = 14.0;
    s.icon_spacing = 6.0;
    s.scroll = egui::style::ScrollStyle::thin();

    style.text_styles = [
        (TextStyle::Heading, semibold(17.0)),
        (TextStyle::Body, FontId::proportional(14.0)),
        (TextStyle::Button, FontId::proportional(14.0)),
        (TextStyle::Small, FontId::proportional(11.5)),
        (TextStyle::Monospace, FontId::monospace(13.0)),
    ]
    .into();

    ctx.set_style(style);
}

// ---------------------------------------------------------------------------
// Маленькие виджеты
// ---------------------------------------------------------------------------

pub fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(semibold(14.0)).color(pal::TEXT));
}

pub fn seg(ui: &mut Ui, label: &str, active: bool) -> Response {
    let text = RichText::new(label).color(if active { pal::ACCENT } else { pal::TEXT_DIM });
    let mut button = egui::Button::new(text).selected(active);
    if active {
        button = button.fill(pal::SURFACE_HI).stroke(Stroke::NONE);
    }
    ui.add(button)
}

/// Плоская кнопка с цветной заливкой (главное действие).
pub fn primary(ui: &mut Ui, label: &str, color: Color32) -> Response {
    ui.add(egui::Button::new(RichText::new(label).color(pal::INK).font(semibold(14.0))).fill(color).stroke(Stroke::NONE))
}

/// Тонкая вертикальная черта-разделитель в горизонтальной раскладке.
pub fn vsep(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().line_segment([rect.center_top(), rect.center_bottom()], Stroke::new(1.0_f32, pal::BORDER));
}

/// Глубокая ветка может занять до половины места, отведённого под имя.
pub fn hierarchy_indent(depth: usize, step: f32, width: f32) -> f32 {
    (depth as f32 * step).min(width.max(0.0) * 0.5)
}

/// Рисует подпись в одну строку и сообщает, понадобилось ли многоточие.
pub fn row_label(p: &Painter, rect: Rect, text: &str, font: FontId, color: Color32) -> bool {
    if rect.width() <= 0.0 {
        return true;
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = p.layout_job(job);
    let elided = galley.elided;
    let pos = Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5);
    p.with_clip_rect(rect).galley(pos, galley, color);
    elided
}

/// Строка списка (кости): во всю ширину, отступ по глубине, полоса выделения слева, цветные метки справа.
pub fn list_row(ui: &mut Ui, depth: usize, text: &str, selected: bool, tags: &[(&str, Color32)]) -> Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::ZERO, pal::ACCENT.gamma_multiply(0.18));
        p.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), CornerRadius::ZERO, pal::ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::ZERO, pal::SURFACE);
    }
    let mut tx = rect.right() - 6.0;
    for (t, c) in tags.iter().rev() {
        let g = p.layout_no_wrap(t.to_string(), semibold(10.5), *c);
        let w = g.size().x + 8.0;
        let r = Rect::from_min_size(Pos2::new(tx - w, rect.center().y - 8.0), vec2(w, 16.0));
        p.rect_filled(r, CornerRadius::ZERO, c.gamma_multiply(0.16));
        p.galley(Pos2::new(r.left() + 4.0, r.center().y - g.size().y / 2.0), g, *c);
        tx -= w + 4.0;
    }
    let left = rect.left() + 10.0;
    let x = left + hierarchy_indent(depth, 14.0, tx - left);
    if depth > 0 {
        // короткая «ветка» иерархии
        let y = rect.center().y;
        p.line_segment([Pos2::new(x - 9.0, y), Pos2::new(x - 4.0, y)], Stroke::new(1.0_f32, pal::TEXT_FAINT));
    }
    let color = if selected { Color32::WHITE } else { pal::TEXT };
    let label_rect = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(tx, rect.bottom()));
    if row_label(p, label_rect, text, FontId::proportional(13.5), color) {
        return resp.on_hover_text(text);
    }
    resp
}

/// Плашка с текстом на холсте (индикаторы во вьюпорте).
pub fn chip(p: &Painter, anchor: Pos2, align: Align2, text: &str, fill: Color32, color: Color32) -> Rect {
    let g = p.layout_no_wrap(text.to_string(), semibold(12.0), color);
    let size = g.size() + vec2(16.0, 8.0);
    let rect = align.anchor_size(anchor, size);
    p.rect_filled(rect, CornerRadius::ZERO, fill);
    p.galley(rect.min + vec2(8.0, 4.0), g, color);
    rect
}

/// Клавиша в справке.
pub fn key(ui: &mut Ui, k: &str) {
    ui.label(RichText::new(format!(" {k} ")).font(FontId::monospace(12.0)).color(pal::TEXT).background_color(pal::SURFACE_HI));
}

pub fn hint(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(pal::TEXT_FAINT));
}

/// Квадратик-индикатор цвета (легенда каналов и т. п.).
pub fn swatch(ui: &mut Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::ZERO, color);
}
