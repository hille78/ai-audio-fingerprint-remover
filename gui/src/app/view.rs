//! The window: file list, viewer and settings.

use std::path::Path;

use eframe::egui::{
    self, Align, Align2, Color32, Layout, Margin, Panel, Rect, RichText, Role, ScrollArea, Sense,
    Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use egui_phosphor::regular as icon;

use super::{App, EngineState, Item, Level, Load, Located, Status, viewer};
use crate::{
    engine::Tags,
    theme::{self, medium, palette, regular, semibold},
};

const STAGES: [&str; 5] = [
    "Opening",
    "Removing tags",
    "Filtering watermarks",
    "Evening out patterns",
    "Varying timing",
];

fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1e6;
    if mb < 0.1 {
        format!("{} KB", bytes.div_ceil(1000))
    } else {
        format!("{mb:.1} MB")
    }
}

fn plural(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn show_in_folder(path: &Path) {
    use std::process::Command;
    #[cfg(windows)]
    let result = {
        use std::os::windows::process::CommandExt as _;
        // Explorer has its own quoting rules. A path cannot contain quotes.
        Command::new("explorer")
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()
    };
    #[cfg(target_os = "macos")]
    let result = Command::new("open").arg("-R").arg(path).spawn();
    #[cfg(not(any(windows, target_os = "macos")))]
    let result = Command::new("xdg-open")
        .arg(path.parent().unwrap_or(path))
        .spawn();
    drop(result);
}

impl App {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let frame = theme::panel_frame(ui, Margin::same(12));
        Panel::left("files")
            .exact_size(284.0)
            .resizable(false)
            .frame(frame)
            .show(ui, |ui| self.file_list(ui));
        Panel::right("settings")
            .exact_size(316.0)
            .resizable(false)
            .frame(theme::panel_frame(ui, Margin::same(16)))
            .show(ui, |ui| self.side(ui));
        if let Some(alert) = self.alert.clone() {
            let frame = theme::panel_frame(ui, Margin::symmetric(16, 10));
            Panel::bottom("alert").frame(frame).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.colored_label(palette(ui).error, icon::WARNING);
                    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                        if theme::icon_button(ui, icon::X, "Dismiss").clicked() {
                            self.alert = None;
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            ScrollArea::vertical().max_height(120.0).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                ui.add(egui::Label::new(alert).selectable(true).wrap());
                            });
                        });
                    });
                });
            });
        }
        let frame = egui::Frame::new()
            .fill(palette(ui).bg)
            .inner_margin(Margin::same(20));
        egui::CentralPanel::default().frame(frame).show(ui, |ui| {
            if self.selected.is_some() {
                self.file(ui);
            } else {
                self.empty(ui);
            }
        });
        self.drop_overlay(ui);
    }

    fn file_list(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        ui.horizontal(|ui| {
            ui.set_height(32.0);
            ui.add_space(4.0);
            ui.label(RichText::new("Files").font(semibold(15.0)));
            if !self.items.is_empty() {
                theme::dim(ui, self.items.len().to_string());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                if theme::icon_button(ui, icon::FOLDER_PLUS, "Add folder").clicked() {
                    self.pick_folder(&ctx);
                }
                if theme::icon_button(ui, icon::PLUS, "Add files").clicked() {
                    self.pick_files(&ctx);
                }
            });
        });
        ui.add_space(4.0);

        let mut select = None;
        let mut remove = None;
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            self.footer(ui);
            ui.add_space(4.0);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                if self.items.is_empty() {
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.add_space(4.0);
                        theme::dim(ui, "Files you add show up here.");
                    });
                }
                ui.spacing_mut().item_spacing.y = 2.0;
                ScrollArea::vertical().auto_shrink(false).show_rows(
                    ui,
                    54.0,
                    self.items.len(),
                    |ui, rows| {
                        for item in &self.items[rows] {
                            match row(ui, item, self.selected == Some(item.id)) {
                                Some(RowAction::Select) => select = Some(item.id),
                                Some(RowAction::Remove) => remove = Some(item.id),
                                None => {}
                            }
                        }
                    },
                );
            });
        });
        if let Some(id) = remove {
            self.remove(id, &ctx);
        } else if let Some(id) = select {
            self.select(id, &ctx);
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        ui.allocate_ui_with_layout(
            vec2(ui.available_width(), 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.add_space(4.0);
                let (color, text) = match &self.engine {
                    EngineState::Locating => (p.dim, "Looking for the engine"),
                    EngineState::Located(Located::Ready(_)) => (p.cool, "Engine ready"),
                    EngineState::Installing { .. } => (p.warm, "Setting up the engine"),
                    _ => (p.error, "Engine not set up"),
                };
                let (dot, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
                ui.painter().circle_filled(dot.center(), 3.5, color);
                let label = theme::dim(ui, text);
                if let Some(engine) = self.ready_engine() {
                    label.on_hover_text(engine.python.display().to_string());
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let dark = ui.visuals().dark_mode;
                    let (glyph, name) = if dark {
                        (icon::SUN, "Use light theme")
                    } else {
                        (icon::MOON, "Use dark theme")
                    };
                    if theme::icon_button(ui, glyph, name).clicked() {
                        self.settings.dark = Some(!dark);
                        ui.ctx().set_theme(if dark {
                            egui::Theme::Light
                        } else {
                            egui::Theme::Dark
                        });
                    }
                });
            },
        );
    }

    fn empty(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let ctx = ui.ctx().clone();
        let rect = ui.available_rect_before_wrap();
        // A quiet spectrum in the two brand hues.
        let bars = (rect.width() / 14.0) as usize;
        let time = ui.input(|i| i.time) as f32;
        for i in 0..bars {
            let f = i as f32 / bars as f32;
            let wave = (f * 9.0 + time * 0.5).sin() * 0.5 + (f * 23.0 - time * 0.8).sin() * 0.3;
            let envelope = (f * std::f32::consts::PI).sin();
            let height = (0.25 + 0.2 * wave).max(0.03) * envelope * rect.height() * 0.6;
            let x = rect.left() + (i as f32 + 0.5) * 14.0;
            let y = rect.bottom() - 24.0;
            let bar = Rect::from_min_max(pos2(x - 3.0, y - height), pos2(x + 3.0, y));
            let color = p
                .warm
                .lerp_to_gamma(p.cool, ((f - 0.4) / 0.2).clamp(0.0, 1.0));
            ui.painter().rect_filled(bar, 3, color.gamma_multiply(0.28));
        }
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));

        ui.add_space(rect.height() * 0.2);
        ui.vertical_centered(|ui| {
            ui.label(RichText::new("Drop audio here").font(semibold(30.0)));
            ui.label(
                RichText::new("WAV, MP3, FLAC or AIFF. Everything stays on this computer.")
                    .size(14.0)
                    .color(p.dim),
            );
            ui.add_space(16.0);
            if theme::primary_button(ui, "Choose files", 168.0).clicked() {
                self.pick_files(&ctx);
            }
            ui.add_space(2.0);
            if ui
                .add(egui::Button::new("Choose a folder").frame(false))
                .clicked()
            {
                self.pick_folder(&ctx);
            }
        });
    }

    fn file(&mut self, ui: &mut Ui) {
        let Some(item) = self.selected_item() else {
            return;
        };
        let mut chips = vec![];
        if let Some(extension) = item.path.extension() {
            chips.push(extension.to_string_lossy().to_uppercase());
        }
        chips.push(size_text(item.bytes));
        if let Some(Load::Ready(a)) = self.preview.as_ref().map(|p| &p.original) {
            chips.push(format!("{:.1} kHz", a.track.rate as f32 / 1000.0));
            chips.push(match a.track.channels {
                1 => "Mono".into(),
                2 => "Stereo".into(),
                n => format!("{n} channels"),
            });
        }
        let name = item.name();
        viewer::title(ui, &name, ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            for chip in &chips {
                viewer::chip(ui, chip);
            }
        });
        ui.add_space(6.0);
        self.viewer(ui);
    }

    fn side(&mut self, ui: &mut Ui) {
        // The panel scrolls as a whole when the window is short.
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            match &self.engine {
                EngineState::Located(Located::Ready(_)) | EngineState::Locating => {}
                _ => {
                    self.setup_card(ui);
                    ui.add_space(12.0);
                }
            }
            ui.add_enabled_ui(self.run.is_none(), |ui| self.options(ui));
            ui.add_space(12.0);
            self.action(ui);
            ui.add_space(16.0);
            self.result(ui);
        });
    }

    fn setup_card(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let ctx = ui.ctx().clone();
        let mut install = None;
        let mut retry = false;
        egui::Frame::new()
            .fill(p.raised)
            .corner_radius(12)
            .inner_margin(14)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                match &self.engine {
                    EngineState::Located(Located::NeedsSetup(dir)) => {
                        theme::section(ui, "Set up the engine");
                        theme::dim(
                            ui,
                            "Cleaning runs on Python. This downloads the packages it needs into \
                         the app's own folder and leaves your other Python setups alone.",
                        );
                        ui.add_space(4.0);
                        if theme::primary_button(ui, "Set up", ui.available_width()).clicked() {
                            install = Some(dir.clone());
                        }
                    }
                    EngineState::Installing { log, .. } => {
                        ui.horizontal(|ui| {
                            ui.add(egui::Spinner::new().size(14.0).color(p.cool));
                            theme::section(ui, "Setting up the engine");
                        });
                        let line = log.last().map_or("Starting", String::as_str);
                        let font = theme::mono(11.0);
                        let galley =
                            theme::elided(ui.painter(), line, font, p.dim, ui.available_width());
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), 16.0), Sense::hover());
                        ui.painter().galley(rect.min, galley, p.dim);
                        theme::dim(ui, "You can add files while this runs.");
                    }
                    EngineState::InstallFailed { dir, error } => {
                        theme::section(ui, "Setup did not finish");
                        let text = RichText::new(error).size(12.0).color(p.dim);
                        ScrollArea::vertical()
                            .id_salt("setup error")
                            .max_height(140.0)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(text).selectable(true).wrap())
                            });
                        ui.add_space(4.0);
                        if theme::primary_button(ui, "Try again", ui.available_width()).clicked() {
                            install = Some(dir.clone());
                        }
                    }
                    _ => {
                        theme::section(ui, "Engine files not found");
                        theme::dim(
                            ui,
                            "Run this app from inside the ai-audio-fingerprint-remover folder, or \
                         set FINGERPRINT_ENGINE_DIR to that folder.",
                        );
                        ui.add_space(4.0);
                        retry = ui.button("Look again").clicked();
                    }
                }
            });
        if let Some(dir) = install {
            self.install_engine(&dir, &ctx);
        }
        if retry {
            self.locate_engine(&ctx);
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        theme::section(ui, "Strength");
        level_picker(ui, &mut self.settings.level);
        // Two lines tall for every level, so the button below never moves.
        ui.allocate_ui(vec2(ui.available_width(), 34.0), |ui| {
            ui.set_min_height(34.0);
            theme::dim(ui, self.settings.level.about());
        });
        ui.add_space(8.0);

        theme::section(ui, "Save to");
        let text = match &self.settings.folder {
            None => "Next to each original".to_owned(),
            Some(folder) => folder.display().to_string(),
        };
        let size = vec2(ui.available_width(), 40.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            WidgetInfo::labeled(Role::Button, ui.is_enabled(), format!("Save to: {text}"))
        });
        let t = ui.ctx().animate_bool(response.id, response.hovered());
        ui.painter()
            .rect_filled(rect, 10, p.raised.lerp_to_gamma(p.hover, t));
        let left = pos2(rect.left() + 12.0, rect.center().y);
        ui.painter().text(
            left,
            Align2::LEFT_CENTER,
            icon::FOLDER_SIMPLE,
            regular(17.0),
            p.dim,
        );
        let width = rect.width() - 76.0;
        let galley = theme::elided(ui.painter(), &text, regular(13.5), p.text, width);
        let at = pos2(rect.left() + 38.0, rect.center().y - galley.size().y / 2.0);
        ui.painter().galley(at, galley, p.text);
        let right = pos2(rect.right() - 12.0, rect.center().y);
        ui.painter().text(
            right,
            Align2::RIGHT_CENTER,
            icon::CARET_DOWN,
            regular(13.0),
            p.dim,
        );
        theme::focus_ring(ui, &response, 10);
        egui::Popup::menu(&response).width(rect.width()).show(|ui| {
            if ui.button("Next to each original").clicked() {
                self.settings.folder = None;
            }
            if ui.button("Choose a folder…").clicked()
                && let Some(folder) = rfd::FileDialog::new().pick_folder()
            {
                self.settings.folder = Some(folder);
            }
        });
        theme::dim(ui, "Originals are never changed.");
    }

    fn action(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let ctx = ui.ctx().clone();
        let width = ui.available_width();
        if self.run.is_some() {
            let running = self.items.iter().find_map(|i| match i.status {
                Status::Running(stage) => Some(stage),
                _ => None,
            });
            let left = self.items.iter().filter(|i| i.busy()).count();
            egui::Frame::new()
                .fill(p.raised)
                .corner_radius(10)
                .inner_margin(12)
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(p.cool));
                        let text = running.map_or("Starting the engine", |s| {
                            STAGES[usize::from(s).min(STAGES.len() - 1)]
                        });
                        ui.label(RichText::new(text).font(medium(13.5)));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            theme::dim(ui, format!("{} left", plural(left, "file")));
                        });
                    });
                    stage_bar(ui, running.unwrap_or(0), 4.0);
                });
            if ui
                .add_sized([width, 34.0], egui::Button::new("Cancel"))
                .clicked()
            {
                self.cancel();
            }
            return;
        }

        let pending = self.pending();
        let ready = self.ready_engine().is_some();
        let again = pending.is_empty() && !self.items.is_empty();
        let ids: Vec<u64> = if again {
            self.selected.into_iter().collect()
        } else {
            pending
        };
        let text = match ids.len() {
            _ if again => "Clean this file again".to_owned(),
            0 => "Clean".to_owned(),
            n => format!("Clean {}", plural(n, "file")),
        };
        let button = ui
            .add_enabled_ui(ready && !ids.is_empty(), |ui| {
                theme::primary_button(ui, &text, width)
            })
            .inner;
        if button.clicked() {
            self.clean(&ids, &ctx);
        }
    }

    fn result(&mut self, ui: &mut Ui) {
        let p = palette(ui);
        let Some(item) = self.selected_item() else {
            return;
        };
        let id = item.id;
        let level_change = self.preview.as_ref().and_then(|preview| {
            let (a, b) = (preview.original.ready()?, preview.cleaned.ready()?);
            Some(b.track.rms_db - a.track.rms_db)
        });
        let can_read = self.ready_engine().is_some() && self.tag_reader.is_none();
        let mut read_tags = false;

        match &item.status {
            Status::Ready | Status::Queued | Status::Running(_) => {
                theme::section(ui, "Tags");
                match &item.tags {
                    Some(tags) if tags.is_empty() => {
                        theme::dim(ui, "This file has no tags the engine can read.");
                    }
                    Some(tags) => tag_list(ui, tags),
                    None => {
                        theme::dim(ui, "See what is stored in this file before you clean it.");
                        let reading = self.tag_reader.is_some();
                        let text = if reading { "Reading…" } else { "Read tags" };
                        read_tags = ui.add_enabled(can_read, egui::Button::new(text)).clicked();
                    }
                }
            }
            Status::Failed(error) => {
                theme::section(ui, "This file was not cleaned");
                ui.add(egui::Label::new(RichText::new(error).color(p.error)).selectable(true));
            }
            Status::Done(outcome) => {
                theme::section(ui, "Result");
                stat(
                    ui,
                    "Suspected watermarks",
                    &outcome.watermarks.to_string(),
                    "What the engine's detectors flagged and filtered. They look for patterns \
                     that ordinary music can also contain.",
                );
                stat(
                    ui,
                    "Patterns evened out",
                    &outcome.patterns.to_string(),
                    "Statistical patterns the engine flagged and adjusted",
                );
                if let Some(change) = level_change {
                    stat(
                        ui,
                        "Loudness change",
                        &format!("{change:+.1} dB"),
                        "Average level of the cleaned file compared with the original",
                    );
                }
                stat(ui, "Time taken", &format!("{:.0} s", outcome.seconds), "");
                ui.add_space(4.0);
                let button = egui::Button::new(format!("{}  Show in folder", icon::FOLDER_OPEN));
                if ui.add_sized([ui.available_width(), 34.0], button).clicked() {
                    show_in_folder(&outcome.output);
                }
                // Rewriting a WAV is not a tag, and the raw byte matches are
                // mostly chance hits in the audio data.
                let tags: Tags = outcome
                    .tags
                    .iter()
                    .filter(|(k, _)| *k != "wav_rewrite" && *k != "binary_metadata")
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if !tags.is_empty() {
                    ui.add_space(12.0);
                    theme::section(ui, "Tags removed");
                    tag_list(ui, &tags);
                }
            }
        }
        if !item.notes.is_empty() {
            ui.add_space(12.0);
            let count: usize = item.notes.iter().map(|n| n.1).sum();
            let title = RichText::new(plural(count, "engine warning"))
                .size(12.5)
                .color(p.dim);
            egui::CollapsingHeader::new(title)
                .id_salt("notes")
                .show(ui, |ui| {
                    for (text, count) in &item.notes {
                        let times = if *count > 1 {
                            format!(" (×{count})")
                        } else {
                            String::new()
                        };
                        theme::dim(ui, format!("{text}{times}"));
                    }
                });
        }
        if read_tags {
            self.read_tags(id, &ui.ctx().clone());
        }
    }

    fn drop_overlay(&self, ui: &Ui) {
        let hovering = ui.input(|i| !i.raw.hovered_files.is_empty());
        let t = ui
            .ctx()
            .animate_bool(egui::Id::unique("drop overlay"), hovering);
        if t == 0.0 {
            return;
        }
        let p = palette(ui);
        let rect = ui.ctx().content_rect();
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop overlay"));
        let painter = ui.ctx().layer_painter(layer);
        painter.rect_filled(rect, 0, p.bg.gamma_multiply(t * 0.88));
        let inner = rect.shrink(20.0);
        let line = Stroke::new(2.0, p.cool.gamma_multiply(t));
        painter.rect_stroke(inner, 16, line, StrokeKind::Inside);
        let color = p.text.gamma_multiply(t);
        let font = semibold(28.0);
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Drop to add",
            font,
            color,
        );
    }
}

enum RowAction {
    Select,
    Remove,
}

fn row(ui: &mut Ui, item: &Item, selected: bool) -> Option<RowAction> {
    let p = palette(ui);
    let name = item.name();
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &name));
    let hovered = ui.rect_contains_pointer(rect);
    if selected {
        ui.painter().rect_filled(rect, 10, p.raised);
    } else if hovered {
        ui.painter()
            .rect_filled(rect, 10, p.raised.gamma_multiply(0.5));
    }

    let removable = hovered && !item.busy();
    let width = rect.width() - if removable { 60.0 } else { 24.0 };
    let title = theme::elided(ui.painter(), &name, medium(13.5), p.text, width);
    ui.painter()
        .galley(rect.min + vec2(12.0, 9.0), title, p.text);

    let line = pos2(rect.left() + 12.0, rect.bottom() - 16.0);
    let status = |color: Color32, text: &str| {
        let galley = theme::elided(ui.painter(), text, regular(12.0), color, width);
        ui.painter()
            .galley(line - vec2(0.0, galley.size().y / 2.0), galley, color);
    };
    match &item.status {
        Status::Ready => status(p.dim, &size_text(item.bytes)),
        Status::Queued => status(p.dim, "Waiting"),
        Status::Running(stage) => {
            let bar = Rect::from_min_size(line - vec2(0.0, 2.0), vec2(rect.width() - 24.0, 4.0));
            paint_stage_bar(ui, bar, *stage);
        }
        Status::Done(_) => status(p.cool, "Cleaned"),
        Status::Failed(error) => status(p.error, &format!("Failed: {error}")),
    }

    let mut action = response.clicked().then_some(RowAction::Select);
    if removable {
        let at = Rect::from_center_size(rect.right_center() - vec2(24.0, 0.0), vec2(32.0, 32.0));
        let button = ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
            theme::icon_button(ui, icon::X, "Remove from list")
        });
        if button.inner.clicked() {
            action = Some(RowAction::Remove);
        }
    }
    theme::focus_ring(ui, &response, 10);
    action
}

fn stage_bar(ui: &mut Ui, stage: u8, height: f32) {
    let size = vec2(ui.available_width(), height);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    paint_stage_bar(ui, rect, stage);
}

/// Four segments, one per engine stage. The current one pulses.
fn paint_stage_bar(ui: &Ui, rect: Rect, stage: u8) {
    let p = palette(ui);
    let gap = 4.0;
    let width = (rect.width() - 3.0 * gap) / 4.0;
    for i in 0..4u8 {
        let left = rect.left() + f32::from(i) * (width + gap);
        let segment = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
        ui.painter().rect_filled(segment, 2, p.line);
        let strength = match (i + 1).cmp(&stage) {
            std::cmp::Ordering::Less => 1.0,
            std::cmp::Ordering::Equal => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(33));
                0.55 + 0.35 * (ui.input(|i| i.time) as f32 * 4.0).sin()
            }
            std::cmp::Ordering::Greater => 0.0,
        };
        ui.painter()
            .rect_filled(segment, 2, p.cool.gamma_multiply(strength));
    }
}

/// Four steps that grow with strength.
fn level_picker(ui: &mut Ui, level: &mut Level) {
    let p = palette(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let width = (ui.available_width() - 18.0) / 4.0;
        let chosen = Level::ALL.iter().position(|l| l == level).unwrap_or(0);
        for (i, option) in Level::ALL.into_iter().enumerate() {
            let on = i == chosen;
            let (rect, response) = ui.allocate_exact_size(vec2(width, 72.0), Sense::click());
            response.widget_info(|| {
                WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, option.name())
            });
            if response.clicked() {
                *level = option;
            }
            let t = ui.ctx().animate_bool(response.id, on);
            let fill = if response.hovered() {
                p.hover
            } else {
                p.raised
            };
            ui.painter()
                .rect_filled(rect, 10, fill.lerp_to_gamma(p.cool, t * 0.16));
            if on {
                let line = Stroke::new(1.5, p.cool);
                ui.painter().rect_stroke(rect, 10, line, StrokeKind::Inside);
            }
            let base = rect.center_bottom() - vec2(0.0, 30.0);
            for bar in 0..4usize {
                let x = base.x + (bar as f32 - 1.5) * 7.0;
                let height = 7.0 + bar as f32 * 6.0;
                let shape =
                    Rect::from_min_max(pos2(x - 2.0, base.y - height), pos2(x + 2.0, base.y));
                let lit = if on { p.cool } else { p.dim };
                let color = if bar <= i {
                    lit
                } else {
                    p.dim.gamma_multiply(0.25)
                };
                ui.painter().rect_filled(shape, 2, color);
            }
            let ink = if on { p.text } else { p.dim };
            let at = rect.center_bottom() - vec2(0.0, 15.0);
            ui.painter()
                .text(at, Align2::CENTER_CENTER, option.name(), medium(11.5), ink);
            theme::focus_ring(ui, &response, 10);
        }
    });
}

fn stat(ui: &mut Ui, label: &str, value: &str, about: &str) {
    let row = ui.horizontal(|ui| {
        theme::dim(ui, label);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(value).font(medium(13.5)));
        });
    });
    if !about.is_empty() {
        row.response.on_hover_text(about);
    }
}

fn tag_list(ui: &mut Ui, tags: &Tags) {
    let p = palette(ui);
    // The engine lists MP3 tags twice, by frame and by name.
    let shown = tags
        .iter()
        .flat_map(|(kind, values)| values.iter().map(move |v| (kind.ends_with("easyid3"), v)));
    for (_, tag) in shown {
        let tag: String = tag.chars().filter(|c| !c.is_control()).take(300).collect();
        let (name, value) = tag.split_once(": ").unwrap_or(("", &tag));
        let value = value.trim_start_matches("['").trim_end_matches("']");
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if !name.is_empty() {
                ui.label(RichText::new(name).font(theme::mono(11.5)).color(p.dim));
            }
            ui.add(egui::Label::new(RichText::new(value).size(13.0)).selectable(true));
        });
    }
}
