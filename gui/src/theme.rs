//! Colours, type and shared widgets.
//!
//! One idea runs through the app: the original is warm, the cleaned file is
//! cool. The same two hues colour the spectrograms, the playback switch and
//! the difference view.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Galley, Margin,
    Painter, Response, RichText, Role, Stroke, StrokeKind, TextStyle, Ui, Vec2, WidgetInfo,
    text::LayoutJob, vec2,
};

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    /// The original.
    pub warm: Color32,
    /// The cleaned file, and the main action.
    pub cool: Color32,
    pub on_cool: Color32,
    pub error: Color32,
}

const DARK: Palette = Palette {
    bg: Color32::from_rgb(14, 16, 20),
    panel: Color32::from_rgb(20, 23, 29),
    raised: Color32::from_rgb(29, 33, 41),
    hover: Color32::from_rgb(38, 43, 53),
    line: Color32::from_rgb(38, 43, 52),
    text: Color32::from_rgb(233, 236, 241),
    dim: Color32::from_rgb(150, 158, 172),
    warm: Color32::from_rgb(255, 143, 97),
    cool: Color32::from_rgb(98, 214, 194),
    on_cool: Color32::from_rgb(8, 32, 28),
    error: Color32::from_rgb(255, 122, 122),
};

const LIGHT: Palette = Palette {
    bg: Color32::from_rgb(240, 242, 245),
    panel: Color32::from_rgb(252, 253, 254),
    raised: Color32::from_rgb(235, 238, 242),
    hover: Color32::from_rgb(224, 228, 234),
    line: Color32::from_rgb(218, 222, 229),
    text: Color32::from_rgb(24, 28, 35),
    dim: Color32::from_rgb(91, 99, 113),
    warm: Color32::from_rgb(188, 76, 30),
    cool: Color32::from_rgb(8, 117, 103),
    on_cool: Color32::WHITE,
    error: Color32::from_rgb(186, 38, 38),
};

pub fn palette(ui: &Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

pub fn regular(size: f32) -> FontId {
    FontId::proportional(size)
}
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}
pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}
pub fn mono(size: f32) -> FontId {
    FontId::monospace(size)
}
pub fn icon_fill(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("phosphor-fill".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let mut add = |name: &str, bytes: &'static [u8], family: FontFamily| {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let fallback = fonts.families[&FontFamily::Proportional].clone();
        let list = fonts.families.entry(family).or_insert(fallback);
        list.insert(0, name.into());
    };
    add(
        "geist-medium",
        include_bytes!("../assets/Geist-Medium.ttf"),
        FontFamily::Name("medium".into()),
    );
    add(
        "geist-semibold",
        include_bytes!("../assets/Geist-SemiBold.ttf"),
        FontFamily::Name("semibold".into()),
    );
    add(
        "geist",
        include_bytes!("../assets/Geist-Regular.ttf"),
        FontFamily::Proportional,
    );
    add(
        "geist-mono",
        include_bytes!("../assets/GeistMono-Regular.ttf"),
        FontFamily::Monospace,
    );
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    for name in ["medium", "semibold"] {
        if let Some(list) = fonts.families.get_mut(&FontFamily::Name(name.into())) {
            list.insert(1, "phosphor".into());
        }
    }
    egui_phosphor::add_font_bytes_as_family(
        &mut fonts,
        "phosphor-fill",
        egui_phosphor::Variant::Fill.font_bytes(),
    );
    ctx.set_fonts(fonts);

    for (theme, p) in [(egui::Theme::Dark, DARK), (egui::Theme::Light, LIGHT)] {
        let mut style = (*ctx.style_of(theme)).clone();
        style.text_styles = [
            (TextStyle::Small, regular(12.0)),
            (TextStyle::Body, regular(13.5)),
            (TextStyle::Button, medium(13.5)),
            (TextStyle::Heading, semibold(20.0)),
            (TextStyle::Monospace, mono(12.0)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 7.0);
        style.spacing.scroll = egui::style::ScrollStyle::thin();
        style.interaction.selectable_labels = false;

        let v = &mut style.visuals;
        v.panel_fill = p.bg;
        v.window_fill = p.panel;
        v.window_stroke = Stroke::new(1.0, p.line);
        v.extreme_bg_color = p.bg;
        v.faint_bg_color = p.raised;
        v.weak_text_color = Some(p.dim);
        v.error_fg_color = p.error;
        v.warn_fg_color = p.warm;
        v.hyperlink_color = p.cool;
        v.selection.bg_fill = p.cool.gamma_multiply(0.3);
        v.selection.stroke = Stroke::new(1.5, p.cool);
        let states = [
            (&mut v.widgets.noninteractive, p.panel, p.text),
            (&mut v.widgets.inactive, p.raised, p.text),
            (&mut v.widgets.hovered, p.hover, p.text),
            (&mut v.widgets.active, p.line, p.text),
            (&mut v.widgets.open, p.hover, p.text),
        ];
        for (w, fill, text) in states {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.bg_stroke = Stroke::NONE;
            w.fg_stroke = Stroke::new(1.0, text);
            w.corner_radius = CornerRadius::same(8);
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
        ctx.set_style_of(theme, style);
    }
}

pub fn panel_frame(ui: &Ui, margin: impl Into<Margin>) -> egui::Frame {
    egui::Frame::new()
        .fill(palette(ui).panel)
        .inner_margin(margin)
}

/// A one-line galley that ends in an ellipsis when it does not fit.
pub fn elided(
    painter: &Painter,
    text: &str,
    font: FontId,
    color: Color32,
    width: f32,
) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap.max_width = width;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    painter.layout_job(job)
}

pub fn dim(ui: &mut Ui, text: impl Into<String>) -> Response {
    let color = palette(ui).dim;
    ui.label(RichText::new(text).size(12.5).color(color))
}

pub fn section(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(semibold(13.5)));
}

pub fn focus_ring(ui: &Ui, response: &Response, radius: u8) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect.expand(2.0),
            CornerRadius::same(radius + 2),
            Stroke::new(1.5, palette(ui).cool),
            StrokeKind::Outside,
        );
    }
}

/// A square button that shows only an icon. `label` is its tooltip and name.
pub fn icon_button(ui: &mut Ui, icon: &str, label: &str) -> Response {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(32.0), egui::Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), label));
    let t = ui.ctx().animate_bool(response.id, response.hovered());
    ui.painter().rect_filled(rect, 8, p.hover.gamma_multiply(t));
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        regular(17.0),
        p.dim.lerp_to_gamma(p.text, t),
    );
    focus_ring(ui, &response, 8);
    response.on_hover_text(label)
}

pub fn primary_button(ui: &mut Ui, text: &str, width: f32) -> Response {
    let p = palette(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 42.0), egui::Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, ui.is_enabled(), text));
    let (fill, color) = if ui.is_enabled() {
        let t = ui.ctx().animate_bool(response.id, response.hovered());
        (p.cool.lerp_to_gamma(p.text, t * 0.18), p.on_cool)
    } else {
        (p.raised, p.dim)
    };
    ui.painter().rect_filled(rect, 10, fill);
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        text,
        semibold(14.0),
        color,
    );
    focus_ring(ui, &response, 10);
    response
}

/// A row of mutually exclusive choices.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str, Color32)]) {
    let p = palette(ui);
    let font = medium(13.0);
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, text, _)| {
            let galley = ui
                .painter()
                .layout_no_wrap((*text).to_owned(), font.clone(), p.text);
            galley.size().x + 24.0
        })
        .collect();
    let gaps = 2.0 * (options.len() - 1) as f32;
    let size = vec2(widths.iter().sum::<f32>() + gaps + 6.0, 32.0);
    let (rect, whole) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 9, p.raised);
    let mut left = rect.left() + 3.0;
    for (&(option, text, color), width) in options.iter().zip(widths) {
        let on = *value == option;
        let rect = egui::Rect::from_min_size(egui::pos2(left, rect.top() + 3.0), vec2(width, 26.0));
        left += width + 2.0;
        let response = ui.interact(rect, whole.id.with(text), egui::Sense::click());
        response.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, text));
        if response.clicked() {
            *value = option;
        }
        let t = ui.ctx().animate_bool(response.id, on);
        ui.painter()
            .rect_filled(rect, 7, color.gamma_multiply(t * 0.2));
        let ink = if on || response.hovered() {
            p.text
        } else {
            p.dim
        };
        let ink = ink.lerp_to_gamma(color, t);
        let center = egui::Align2::CENTER_CENTER;
        ui.painter()
            .text(rect.center(), center, text, font.clone(), ink);
        focus_ring(ui, &response, 7);
    }
}

type Ramp = [(f32, [f32; 3]); 5];

const EMBER: Ramp = [
    (0.0, [12.0, 13.0, 18.0]),
    (0.3, [58.0, 26.0, 48.0]),
    (0.55, [163.0, 55.0, 56.0]),
    (0.78, [255.0, 143.0, 97.0]),
    (1.0, [255.0, 238.0, 214.0]),
];
const TIDE: Ramp = [
    (0.0, [12.0, 13.0, 18.0]),
    (0.3, [17.0, 43.0, 68.0]),
    (0.55, [20.0, 108.0, 122.0]),
    (0.78, [98.0, 214.0, 194.0]),
    (1.0, [232.0, 255.0, 244.0]),
];

fn ramp(stops: &Ramp, t: f32) -> Color32 {
    let i = (1..stops.len() - 1)
        .find(|&i| t <= stops[i].0)
        .unwrap_or(stops.len() - 1);
    let ((t0, a), (t1, b)) = (stops[i - 1], stops[i]);
    let k = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    let c = |j: usize| (a[j] + (b[j] - a[j]) * k) as u8;
    Color32::from_rgb(c(0), c(1), c(2))
}

pub fn spectrum_colors(cleaned: bool) -> [Color32; 256] {
    let stops = if cleaned { &TIDE } else { &EMBER };
    // Music mostly sits between -90 and -20 dB, so stretch that range.
    std::array::from_fn(|i| ramp(stops, ((i as f32 / 255.0 - 0.1) / 0.72).clamp(0.0, 1.0)))
}

/// Colour for a change in level: warm is what was taken away, cool is what
/// was added. Saturates at 24 dB.
pub fn difference_color(before: u8, after: u8) -> Color32 {
    let db = (f32::from(after) - f32::from(before)) / 255.0 * 100.0;
    let stops = if db < 0.0 { &EMBER } else { &TIDE };
    ramp(stops, (db.abs() / 24.0).min(1.0) * 0.85)
}

/// Window icon: a bar spectrum that turns from warm to cool.
pub fn icon() -> egui::IconData {
    const N: usize = 64;
    const BARS: [usize; 5] = [20, 38, 48, 30, 16];
    let mut rgba = vec![0; N * N * 4];
    for (i, height) in BARS.into_iter().enumerate() {
        let color = if i < 2 { DARK.warm } else { DARK.cool };
        for y in (N - height) / 2..(N + height) / 2 {
            for x in 5 + i * 11..5 + i * 11 + 8 {
                rgba[(y * N + x) * 4..][..4].copy_from_slice(&color.to_array());
            }
        }
    }
    egui::IconData {
        rgba,
        width: N as u32,
        height: N as u32,
    }
}
