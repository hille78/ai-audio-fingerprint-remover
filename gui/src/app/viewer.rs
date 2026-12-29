//! The spectrogram, waveform and playback controls.

use eframe::egui::{
    self, Align2, Color32, ColorImage, CursorIcon, Mesh, Pos2, Rect, Role, Sense, Shape, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::fill as icon;

use super::{App, Load, Preview, View};
use crate::{
    analysis::{SPEC_H, SPEC_W, Track, level_to_db},
    theme::{self, Palette, medium, mono, palette, regular},
};

/// The bands the engine watches (`POTENTIAL_WATERMARK_FREQS` above
/// `MIN_TONE_FREQ`), in Hz.
const BANDS: [(f32, f32); 4] = [
    (8000.0, 8500.0),
    (12000.0, 12500.0),
    (15000.0, 17000.0),
    (19500.0, 20000.0),
];

/// Ink for text over a spectrogram, which is dark in both themes.
const ON_PLOT: Color32 = Color32::from_rgb(226, 230, 237);

fn texture(ctx: &egui::Context, name: &str, pixels: Vec<Color32>) -> TextureHandle {
    ctx.load_texture(
        name,
        ColorImage::new([SPEC_W, SPEC_H], pixels),
        TextureOptions::LINEAR,
    )
}

pub fn spectrum_texture(ctx: &egui::Context, track: &Track, cleaned: bool) -> TextureHandle {
    let colors = theme::spectrum_colors(cleaned);
    let pixels = track.spec.iter().map(|&v| colors[usize::from(v)]).collect();
    texture(ctx, "spectrum", pixels)
}

pub fn difference_texture(ctx: &egui::Context, before: &Track, after: &Track) -> TextureHandle {
    let pixels = before.spec.iter().zip(&after.spec);
    let pixels = pixels
        .map(|(&a, &b)| theme::difference_color(a, b))
        .collect();
    texture(ctx, "difference", pixels)
}

pub fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn khz(hz: f32) -> String {
    if hz < 1000.0 {
        format!("{hz:.0} Hz")
    } else {
        format!("{:.1} kHz", hz / 1000.0)
    }
}

/// A distance between axis labels that keeps them readable.
fn tick_step(range: f64, max_ticks: f64, steps: &[f64]) -> f64 {
    let fits = steps.iter().copied().find(|s| range / s <= max_ticks);
    fits.unwrap_or_else(|| (range / max_ticks).ceil())
}

impl App {
    pub(super) fn viewer(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let Some(preview) = &mut self.preview else {
            return;
        };
        let original = match &preview.original {
            Load::Ready(loaded) => loaded.track.clone(),
            Load::Failed(error) => {
                let text = format!("This file could not be previewed.\n{error}");
                ui.centered_and_justified(|ui| {
                    ui.label(egui::RichText::new(text).color(p.dim));
                });
                return;
            }
            Load::None | Load::Pending => {
                ui.centered_and_justified(|ui| ui.spinner());
                return;
            }
        };

        ui.horizontal(|ui| {
            ui.set_height(32.0);
            if preview.cleaned.ready().is_some() {
                let options = [
                    (View::Compare, "Compare", p.text),
                    (View::Difference, "Difference", p.text),
                ];
                theme::segmented(ui, &mut preview.view, &options);
                ui.add_space(8.0);
            }
            // The controls on this row need the space in a narrow window.
            if ui.available_width() < 300.0 {
            } else if preview.view == View::Difference {
                key(ui, p.warm, "Quieter");
                key(ui, p.cool, "Louder");
            } else {
                key(ui, p.warm, "Original");
                match &preview.cleaned {
                    Load::Ready(_) => key(ui, p.cool, "Cleaned"),
                    Load::Pending => drop(ui.spinner()),
                    Load::Failed(e) => {
                        ui.colored_label(p.error, "Cleaned file could not be previewed")
                            .on_hover_text(e);
                    }
                    Load::None => {}
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let line = Stroke::new(1.0, p.dim);
                ui.visuals_mut().widgets.inactive.bg_stroke = line;
                ui.visuals_mut().widgets.hovered.bg_stroke = line;
                ui.checkbox(&mut self.settings.show_bands, "Watched bands")
                    .on_hover_text(
                        "Outline the ranges the engine watches for raised levels. It looks for \
                     steady tones everywhere above 4 kHz.",
                    );
            });
        });

        const BELOW: f32 = 18.0 + 64.0 + 56.0;
        let size = vec2(
            ui.available_width(),
            (ui.available_height() - BELOW - 24.0).max(120.0),
        );
        let bands = self.settings.show_bands;
        let mut seek = spectrogram(ui, preview, &original, size, self.player.seconds(), bands);
        time_axis(ui, original.seconds());
        seek = waveform(ui, preview, &original, self.player.seconds(), &p).or(seek);
        if let Some(fraction) = seek {
            self.player.seek(f64::from(fraction) * original.seconds());
        }
        let has_cleaned = preview.cleaned.ready().is_some();
        self.transport(ui, original.seconds(), has_cleaned, &p);
    }

    fn transport(&mut self, ui: &mut Ui, total: f64, has_cleaned: bool, p: &Palette) {
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            let playing = self.player.playing();
            let (rect, response) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::click());
            let name = if playing { "Pause" } else { "Play" };
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            let t = ui.ctx().animate_bool(response.id, response.hovered());
            ui.painter()
                .circle_filled(rect.center(), 21.0, p.text.lerp_to_gamma(p.dim, t * 0.35));
            let glyph = if playing { icon::PAUSE } else { icon::PLAY };
            let center = Align2::CENTER_CENTER;
            ui.painter()
                .text(rect.center(), center, glyph, theme::icon_fill(18.0), p.bg);
            theme::focus_ring(ui, &response, 22);
            if response.on_hover_text(format!("{name} (Space)")).clicked() {
                self.toggle_play();
            }

            ui.add_space(4.0);
            let time = format!("{} / {}", clock(self.player.seconds()), clock(total));
            ui.label(egui::RichText::new(time).font(mono(13.0)).color(p.dim));

            let roomy = ui.available_width() > 320.0;
            if has_cleaned {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut cleaned = self.player.cleaned();
                    let options = [(false, "Original", p.warm), (true, "Cleaned", p.cool)];
                    theme::segmented(ui, &mut cleaned, &options);
                    self.player.set_cleaned(cleaned);
                    if roomy {
                        theme::dim(ui, "Listen to").on_hover_text("Press X to switch");
                    }
                });
            }
        });
    }
}

fn key(ui: &mut Ui, color: Color32, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 4.0, color);
    theme::dim(ui, text);
    ui.add_space(4.0);
}

/// Draws the plot and returns where the user clicked to seek, 0 to 1.
fn spectrogram(
    ui: &mut Ui,
    preview: &mut Preview,
    original: &Track,
    size: egui::Vec2,
    seconds: f64,
    bands: bool,
) -> Option<f32> {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Image, true, "Spectrogram"));
    let painter = ui.painter().with_clip_rect(rect);
    let total = original.seconds();
    let image = |texture: &TextureHandle, from: f32, to: f32| {
        let x = |f: f32| rect.left() + f * rect.width();
        let mut mesh = Mesh::with_texture(texture.id());
        mesh.add_rect_with_uv(
            Rect::from_x_y_ranges(x(from)..=x(to), rect.y_range()),
            Rect::from_min_max(pos2(from, 0.0), pos2(to, 1.0)),
            Color32::WHITE,
        );
        painter.add(Shape::mesh(mesh));
    };

    // Reveal the cleaned side with a sweep when it arrives.
    let ready = preview.cleaned.ready().is_some();
    let reveal = ui.ctx().animate_bool_with_time_and_easing(
        response.id.with(("reveal", preview.item)),
        ready,
        0.7,
        egui::emath::easing::cubic_out,
    );
    let split = 1.0 - (1.0 - preview.split) * if ready { reveal } else { 0.0 };
    let comparing = ready && preview.view == View::Compare;
    let divider = rect.left() + split * rect.width();

    let mut seek = None;
    let pointer = response.interact_pointer_pos();
    let near = |pos: Pos2| comparing && (pos.x - divider).abs() < 12.0;
    let dragging = response.id.with("divider");
    if ui.input(|i| i.pointer.primary_pressed()) {
        let grabbed = ui.input(|i| i.pointer.press_origin()).is_some_and(near);
        ui.data_mut(|d| d.insert_temp(dragging, grabbed));
    }
    let grabbed = ui.data(|d| d.get_temp(dragging).unwrap_or(false));
    if let Some(pos) = pointer {
        let fraction = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
        if grabbed && comparing {
            preview.split = fraction;
        } else if !grabbed {
            seek = Some(fraction);
        }
    }
    let hover = response.hover_pos();
    if hover.is_some_and(near) || (grabbed && pointer.is_some()) {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }

    match (&preview.original, &preview.cleaned, &preview.difference) {
        (_, _, Some(difference)) if preview.view == View::Difference => {
            image(difference, 0.0, 1.0);
        }
        (Load::Ready(a), Load::Ready(b), _) => {
            image(&a.texture, 0.0, split);
            image(&b.texture, split, 1.0);
        }
        (Load::Ready(a), ..) => image(&a.texture, 0.0, 1.0),
        _ => {}
    }

    // Frequency axis.
    let nyquist = original.nyquist();
    let y_of = |hz: f32| rect.bottom() - hz / nyquist * rect.height();
    let ticks = f64::from(rect.height() / 56.0);
    let step = tick_step(f64::from(nyquist), ticks, &[1000.0, 2000.0, 4000.0, 5000.0]) as f32;
    let mut hz = step;
    while y_of(hz) > rect.top() + 12.0 {
        let y = y_of(hz);
        painter.hline(
            rect.x_range(),
            y,
            Stroke::new(1.0, ON_PLOT.gamma_multiply(0.07)),
        );
        let text = format!("{:.0} kHz", hz / 1000.0);
        let at = pos2(rect.left() + 10.0, y);
        painter.text(
            at,
            Align2::LEFT_CENTER,
            text,
            mono(11.0),
            ON_PLOT.gamma_multiply(0.75),
        );
        hz += step;
    }

    if bands {
        for (low, high) in BANDS.into_iter().filter(|b| b.1 <= nyquist) {
            let band = Rect::from_x_y_ranges(rect.x_range(), y_of(high)..=y_of(low));
            let band = band.expand2(vec2(2.0, (3.0 - band.height() / 2.0).max(0.0)));
            painter.rect_filled(band, 0, ON_PLOT.gamma_multiply(0.08));
            let line = Stroke::new(1.0, ON_PLOT.gamma_multiply(0.55));
            painter.rect_stroke(band, 0, line, StrokeKind::Inside);
        }
    }

    // Playback position.
    let x = rect.left() + (seconds / total) as f32 * rect.width();
    painter.vline(x, rect.y_range(), Stroke::new(1.5, ON_PLOT));

    if comparing {
        painter.vline(divider, rect.y_range(), Stroke::new(2.0, Color32::WHITE));
        let handle = Rect::from_center_size(pos2(divider, rect.center().y), vec2(24.0, 40.0));
        painter.rect_filled(handle, 12, Color32::WHITE);
        let arrows = egui_phosphor::regular::ARROWS_HORIZONTAL;
        let ink = Color32::from_rgb(20, 23, 29);
        painter.text(
            handle.center(),
            Align2::CENTER_CENTER,
            arrows,
            regular(15.0),
            ink,
        );
    }

    if let Some(pos) = hover.filter(|&pos| !near(pos) && !response.dragged()) {
        let fx = ((pos.x - rect.left()) / rect.width()).clamp(0.0, 0.9999);
        let fy = ((pos.y - rect.top()) / rect.height()).clamp(0.0, 0.9999);
        let cell = (fy * SPEC_H as f32) as usize * SPEC_W + (fx * SPEC_W as f32) as usize;
        let mut text = format!(
            "{}  {}",
            clock(f64::from(fx) * total),
            khz((1.0 - fy) * nyquist)
        );
        let before = level_to_db(original.spec[cell]);
        let after = preview
            .cleaned
            .ready()
            .map(|b| level_to_db(b.track.spec[cell]));
        text += &match after {
            Some(after) if preview.view == View::Difference => {
                format!("  {:+.0} dB", after - before)
            }
            Some(after) if fx > split => format!("  {after:.0} dB"),
            _ => format!("  {before:.0} dB"),
        };
        let faint = Stroke::new(1.0, ON_PLOT.gamma_multiply(0.25));
        painter.vline(pos.x, rect.y_range(), faint);
        painter.hline(rect.x_range(), pos.y, faint);
        let galley = painter.layout_no_wrap(text, mono(12.0), ON_PLOT);
        let mut at = pos + vec2(14.0, -34.0);
        at.x = at.x.min(rect.right() - galley.size().x - 18.0);
        at.y = at.y.max(rect.top() + 10.0);
        let bubble = Rect::from_min_size(at, galley.size()).expand2(vec2(8.0, 5.0));
        painter.rect_filled(bubble, 6, Color32::from_black_alpha(200));
        painter.galley(at, galley, ON_PLOT);
    }

    // Round the corners by covering them with the background.
    let outline = Stroke::new(12.0, palette(ui).bg);
    painter
        .with_clip_rect(rect)
        .rect_stroke(rect, 12, outline, StrokeKind::Outside);
    seek
}

fn time_axis(ui: &mut Ui, total: f64) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), Sense::hover());
    let steps = [1.0, 2.0, 5.0, 10.0, 15.0, 30.0, 60.0, 120.0, 300.0];
    let step = tick_step(total, f64::from(rect.width() / 90.0), &steps);
    let mut t = 0.0;
    while t < total {
        let x = rect.left() + (t / total) as f32 * rect.width();
        let align = if t == 0.0 {
            Align2::LEFT_CENTER
        } else {
            Align2::CENTER_CENTER
        };
        if t == 0.0 || x < rect.right() - 16.0 {
            let at = pos2(x, rect.center().y);
            ui.painter()
                .text(at, align, clock(t), mono(11.0), palette(ui).dim);
        }
        t += step;
    }
}

fn waveform(
    ui: &mut Ui,
    preview: &Preview,
    original: &Track,
    seconds: f64,
    p: &Palette,
) -> Option<f32> {
    let size = vec2(ui.available_width(), 56.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    response.widget_info(|| WidgetInfo::labeled(Role::Slider, true, "Position"));
    let played = (seconds / original.seconds()) as f32;
    let cleaned = preview.cleaned.ready();
    let bars = (rect.width() / 4.0) as usize;
    let height = |track: &Track, bar: usize| {
        let columns = bar * SPEC_W / bars..((bar + 1) * SPEC_W / bars).max(bar * SPEC_W / bars + 1);
        let peak = track.peaks[columns]
            .iter()
            .fold(0.0f32, |m, p| m.max(p.1).max(-p.0));
        (peak * rect.height()).max(2.0)
    };
    for bar in 0..bars {
        let x = rect.left() + (bar as f32 + 0.5) * 4.0;
        let strength = if (bar as f32) < played * bars as f32 {
            1.0
        } else {
            0.42
        };
        let draw = |height: f32, color: Color32| {
            let bar = Rect::from_center_size(pos2(x, rect.center().y), vec2(2.5, height));
            ui.painter()
                .rect_filled(bar, 1, p.bg.lerp_to_gamma(color, strength));
        };
        draw(height(original, bar), p.warm);
        if let Some(b) = cleaned {
            draw(height(&b.track, bar), p.cool);
        }
    }
    let x = rect.left() + played * rect.width();
    ui.painter()
        .vline(x, rect.y_range(), Stroke::new(1.5, p.text));
    let pos = response
        .on_hover_cursor(CursorIcon::PointingHand)
        .interact_pointer_pos()?;
    Some(((pos.x - rect.left()) / rect.width()).clamp(0.0, 1.0))
}

pub fn title(ui: &mut Ui, text: &str, width: f32) {
    let p = palette(ui);
    let galley = theme::elided(ui.painter(), text, theme::semibold(20.0), p.text, width);
    let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(rect.min, galley, p.text);
}

pub fn chip(ui: &mut Ui, text: &str) {
    let p = palette(ui);
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), medium(12.0), p.dim);
    let (rect, _) = ui.allocate_exact_size(galley.size() + vec2(16.0, 8.0), Sense::hover());
    ui.painter().rect_filled(rect, 6, p.raised);
    ui.painter()
        .galley(rect.min + vec2(8.0, 4.0), galley, p.dim);
}
