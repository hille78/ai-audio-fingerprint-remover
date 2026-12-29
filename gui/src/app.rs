//! App state and everything that is not drawing.

mod view;
mod viewer;

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use eframe::egui;
use serde::{Deserialize, Serialize};

use crate::{
    analysis::Track,
    engine::{self, Engine, Event, Job, Located, Outcome, Process, Request, SetupEvent, Tags},
    player::Player,
    theme,
};

const EXTENSIONS: [&str; 5] = ["wav", "mp3", "flac", "aiff", "aif"];

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Level {
    Gentle,
    Moderate,
    Aggressive,
    Extreme,
}

impl Level {
    const ALL: [Self; 4] = [
        Self::Gentle,
        Self::Moderate,
        Self::Aggressive,
        Self::Extreme,
    ];

    fn name(self) -> &'static str {
        match self {
            Self::Gentle => "Gentle",
            Self::Moderate => "Moderate",
            Self::Aggressive => "Aggressive",
            Self::Extreme => "Extreme",
        }
    }

    fn about(self) -> &'static str {
        match self {
            Self::Gentle => "Removes only the most obvious tones. Closest to the original.",
            Self::Moderate => "A balance of removal and sound quality.",
            Self::Aggressive => "Removes fainter tones, with more variation in timing.",
            Self::Extreme => "Removes the faintest tones. You may hear the pitch drift.",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    level: Level,
    /// Where to save. `None` saves next to each original.
    folder: Option<PathBuf>,
    /// `None` follows the system.
    dark: Option<bool>,
    show_bands: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            level: Level::Moderate,
            folder: None,
            dark: None,
            show_bands: false,
        }
    }
}

enum Status {
    Ready,
    Queued,
    Running(u8),
    Done(Outcome),
    Failed(String),
}

struct Item {
    id: u64,
    path: PathBuf,
    /// Path below the folder it was added from, or just the file name.
    relative: PathBuf,
    bytes: u64,
    status: Status,
    /// Warnings from the engine, with how often each came up.
    notes: Vec<(String, usize)>,
    tags: Option<Tags>,
}

impl Item {
    fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn busy(&self) -> bool {
        matches!(self.status, Status::Queued | Status::Running(_))
    }
}

enum Load<T> {
    None,
    Pending,
    Ready(T),
    Failed(String),
}

impl<T> Load<T> {
    fn ready(&self) -> Option<&T> {
        match self {
            Self::Ready(t) => Some(t),
            _ => None,
        }
    }
}

struct Loaded {
    track: Arc<Track>,
    texture: egui::TextureHandle,
}

#[derive(Clone, Copy, PartialEq)]
enum View {
    Compare,
    Difference,
}

/// The decoded audio of the selected file.
struct Preview {
    item: u64,
    original: Load<Loaded>,
    cleaned: Load<Loaded>,
    difference: Option<egui::TextureHandle>,
    view: View,
    /// Where the original ends and the cleaned file begins, 0 to 1.
    split: f32,
}

enum Message {
    Located(Located),
    Found(Vec<(PathBuf, PathBuf, u64)>),
    Decoded {
        item: u64,
        path: PathBuf,
        cleaned: bool,
        /// `None` if another file was selected in the meantime.
        result: Option<Result<Track, String>>,
    },
}

enum EngineState {
    Locating,
    Located(Located),
    Installing {
        process: Process<SetupEvent>,
        log: Vec<String>,
    },
    InstallFailed {
        dir: PathBuf,
        error: String,
    },
}

pub struct App {
    settings: Settings,
    items: Vec<Item>,
    next_id: u64,
    selected: Option<u64>,
    /// The selected file, for decoding threads to check. `u64::MAX` is none.
    wanted: Arc<AtomicU64>,
    preview: Option<Preview>,
    player: Player,
    engine: EngineState,
    run: Option<Process<Event>>,
    /// Side files of the current run, removed when it is cancelled.
    partials: Vec<PathBuf>,
    tag_reader: Option<(u64, Process<Event>)>,
    /// Shown at the bottom of the window until dismissed.
    alert: Option<String>,
    tx: Sender<Message>,
    rx: Receiver<Message>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, paths: Vec<PathBuf>) -> Self {
        let settings: Settings = cc
            .storage
            .and_then(|s| eframe::get_value(s, eframe::APP_KEY))
            .unwrap_or_default();
        theme::install(&cc.egui_ctx);
        cc.egui_ctx.set_theme(match settings.dark {
            None => egui::ThemePreference::System,
            Some(true) => egui::ThemePreference::Dark,
            Some(false) => egui::ThemePreference::Light,
        });
        let (tx, rx) = channel();
        let mut app = Self {
            settings,
            items: vec![],
            next_id: 0,
            selected: None,
            wanted: Arc::new(AtomicU64::new(u64::MAX)),
            preview: None,
            player: Player::default(),
            engine: EngineState::Locating,
            run: None,
            partials: vec![],
            tag_reader: None,
            alert: None,
            tx,
            rx,
        };
        app.locate_engine(&cc.egui_ctx);
        app.add_paths(paths, &cc.egui_ctx);
        app
    }

    /// Runs `work` off the UI thread and delivers its result as a message.
    fn spawn(&self, ctx: &egui::Context, work: impl FnOnce() -> Message + Send + 'static) {
        let (tx, ctx) = (self.tx.clone(), ctx.clone());
        thread::spawn(move || {
            let _ = tx.send(work());
            ctx.request_repaint();
        });
    }

    fn locate_engine(&mut self, ctx: &egui::Context) {
        self.engine = EngineState::Locating;
        self.spawn(ctx, || Message::Located(engine::locate()));
    }

    fn ready_engine(&self) -> Option<&Engine> {
        match &self.engine {
            EngineState::Located(Located::Ready(engine)) => Some(engine),
            _ => None,
        }
    }

    fn install_engine(&mut self, dir: &Path, ctx: &egui::Context) {
        self.engine = EngineState::Installing {
            process: engine::set_up(dir, ctx),
            log: vec![],
        };
    }

    fn add_paths(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        if !paths.is_empty() {
            self.spawn(ctx, move || Message::Found(find_audio(paths)));
        }
    }

    fn pick_files(&mut self, ctx: &egui::Context) {
        let files = rfd::FileDialog::new()
            .add_filter("Audio", &EXTENSIONS)
            .pick_files();
        self.add_paths(files.unwrap_or_default(), ctx);
    }

    fn pick_folder(&mut self, ctx: &egui::Context) {
        self.add_paths(
            rfd::FileDialog::new().pick_folder().into_iter().collect(),
            ctx,
        );
    }

    fn item(&self, id: u64) -> Option<&Item> {
        self.items.iter().find(|i| i.id == id)
    }

    fn item_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    fn selected_item(&self) -> Option<&Item> {
        self.selected.and_then(|id| self.item(id))
    }

    fn select(&mut self, id: u64, ctx: &egui::Context) {
        if self.selected == Some(id) {
            return;
        }
        self.selected = Some(id);
        self.wanted.store(id, Relaxed);
        self.player.clear();
        let Some(item) = self.item(id) else { return };
        let (path, output) = (item.path.clone(), output_of(item));
        self.preview = Some(Preview {
            item: id,
            original: Load::Pending,
            cleaned: Load::None,
            difference: None,
            view: View::Compare,
            split: 0.5,
        });
        self.decode(id, path, false, ctx);
        if let Some(output) = output {
            self.decode(id, output, true, ctx);
        }
    }

    fn decode(&mut self, item: u64, path: PathBuf, cleaned: bool, ctx: &egui::Context) {
        if let (true, Some(preview)) = (cleaned, &mut self.preview) {
            preview.cleaned = Load::Pending;
            preview.difference = None;
        }
        let wanted = self.wanted.clone();
        self.spawn(ctx, move || Message::Decoded {
            item,
            cleaned,
            result: Track::load(&path, || wanted.load(Relaxed) == item),
            path,
        });
    }

    fn remove(&mut self, id: u64, ctx: &egui::Context) {
        let Some(at) = self.items.iter().position(|i| i.id == id && !i.busy()) else {
            return;
        };
        self.items.remove(at);
        if self.selected == Some(id) {
            self.selected = None;
            self.wanted.store(u64::MAX, Relaxed);
            self.preview = None;
            self.player.clear();
            let next = self.items.get(at).or(self.items.last()).map(|i| i.id);
            if let Some(next) = next {
                self.select(next, ctx);
            }
        }
    }

    /// Files the main button would clean: everything not cleaned yet.
    fn pending(&self) -> Vec<u64> {
        self.items
            .iter()
            .filter(|i| matches!(i.status, Status::Ready | Status::Failed(_)))
            .map(|i| i.id)
            .collect()
    }

    fn clean(&mut self, ids: &[u64], ctx: &egui::Context) {
        let Some(engine) = self.ready_engine().cloned() else {
            return;
        };
        if self.run.is_some() || ids.is_empty() {
            return;
        }
        let mut taken = HashSet::new();
        let mut jobs = vec![];
        for item in self.items.iter().filter(|i| ids.contains(&i.id)) {
            let output = plan_output(item, self.settings.folder.as_deref(), &mut taken);
            jobs.push(Job {
                id: item.id,
                input: item.path.clone(),
                partial: partial_path(&output, item.id),
                output,
            });
        }
        let partials = jobs.iter().map(|j| j.partial.clone()).collect();
        let level = self.settings.level.name().to_lowercase();
        match engine::run(&engine, &Request::Clean { level, jobs }, ctx) {
            Ok(process) => {
                self.run = Some(process);
                self.partials = partials;
                for item in self.items.iter_mut().filter(|i| ids.contains(&i.id)) {
                    item.status = Status::Queued;
                    item.notes.clear();
                }
                if let Some(preview) = &mut self.preview
                    && ids.contains(&preview.item)
                {
                    preview.cleaned = Load::None;
                    preview.difference = None;
                    if let Load::Ready(original) = &preview.original {
                        self.player.set_tracks(original.track.clone(), None);
                    }
                }
            }
            Err(error) => self.alert = Some(error),
        }
    }

    /// Ends the run. Files that did not finish get `status`.
    fn end_run(&mut self, status: impl Fn() -> Status) {
        self.run = None; // Kills the process, so nothing holds the side files.
        for partial in self.partials.drain(..) {
            let _ = std::fs::remove_file(partial);
        }
        for item in self.items.iter_mut().filter(|i| i.busy()) {
            item.status = status();
        }
    }

    fn cancel(&mut self) {
        self.end_run(|| Status::Ready);
    }

    fn read_tags(&mut self, id: u64, ctx: &egui::Context) {
        let (Some(engine), Some(item)) = (self.ready_engine(), self.item(id)) else {
            return;
        };
        let request = Request::Tags {
            path: item.path.clone(),
        };
        match engine::run(engine, &request, ctx) {
            Ok(process) => self.tag_reader = Some((id, process)),
            Err(error) => self.alert = Some(error),
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(message) = self.rx.try_recv() {
            self.on_message(message, ctx);
        }

        let events: Vec<Event> = self.run.iter().flat_map(|r| r.events.try_iter()).collect();
        for event in events {
            self.on_event(event, ctx);
        }

        let mut tags_done = false;
        if let Some((id, process)) = &self.tag_reader {
            let id = *id;
            let events: Vec<Event> = process.events.try_iter().collect();
            for event in events {
                match event {
                    Event::Tags { tags } => {
                        if let Some(item) = self.item_mut(id) {
                            item.tags = Some(tags);
                        }
                        tags_done = true;
                    }
                    Event::Exited(error) if !tags_done => {
                        self.alert = Some(format!("The tags could not be read.\n{error}"));
                        tags_done = true;
                    }
                    _ => {}
                }
            }
        }
        if tags_done {
            self.tag_reader = None;
        }

        let mut installed = None;
        if let EngineState::Installing { process, log } = &mut self.engine {
            for event in process.events.try_iter() {
                match event {
                    SetupEvent::Line(line) => log.push(line),
                    SetupEvent::Finished(result) => installed = Some(result),
                }
            }
        }
        match installed {
            Some(Ok(())) => self.locate_engine(ctx),
            Some(Err(error)) => {
                self.engine = match engine::locate_dir() {
                    Some(dir) => EngineState::InstallFailed { dir, error },
                    None => EngineState::Located(Located::Missing),
                };
            }
            None => {}
        }
    }

    fn on_message(&mut self, message: Message, ctx: &egui::Context) {
        match message {
            Message::Located(located) => self.engine = EngineState::Located(located),
            Message::Found(files) => {
                if files.is_empty() {
                    self.alert =
                        Some("No WAV, MP3, FLAC or AIFF files were found there.".to_owned());
                }
                let mut first = None;
                for (path, relative, bytes) in files {
                    if self.items.iter().any(|i| i.path == path) {
                        continue;
                    }
                    let id = self.next_id;
                    self.next_id += 1;
                    first.get_or_insert(id);
                    self.items.push(Item {
                        id,
                        path,
                        relative,
                        bytes,
                        status: Status::Ready,
                        notes: vec![],
                        tags: None,
                    });
                }
                if let (None, Some(id)) = (self.selected, first) {
                    self.select(id, ctx);
                }
            }
            Message::Decoded {
                item,
                path,
                cleaned,
                result,
            } => {
                let Some(result) = result else { return };
                // A cleaned file can be superseded while it is being decoded.
                let current = !cleaned
                    || self
                        .item(item)
                        .and_then(output_of)
                        .is_some_and(|output| output == path);
                let Some(preview) = self.preview.as_mut().filter(|p| p.item == item && current)
                else {
                    return;
                };
                let load = match result {
                    Ok(track) => Load::Ready(Loaded {
                        texture: viewer::spectrum_texture(ctx, &track, cleaned),
                        track: Arc::new(track),
                    }),
                    Err(error) => Load::Failed(error),
                };
                if cleaned {
                    preview.cleaned = load;
                } else {
                    preview.original = load;
                }
                if let Load::Ready(a) = &preview.original {
                    let b = preview.cleaned.ready();
                    preview.difference =
                        b.map(|b| viewer::difference_texture(ctx, &a.track, &b.track));
                    self.player
                        .set_tracks(a.track.clone(), b.map(|b| b.track.clone()));
                }
            }
        }
    }

    fn on_event(&mut self, event: Event, ctx: &egui::Context) {
        match event {
            Event::Ready | Event::Tags { .. } => {}
            Event::Start { id } => {
                if let Some(item) = self.item_mut(id) {
                    item.status = Status::Running(0);
                }
            }
            Event::Stage { id, stage } => {
                if let Some(item) = self.item_mut(id) {
                    item.status = Status::Running(stage);
                }
            }
            Event::Note { id, text } => {
                if let Some(item) = self.item_mut(id) {
                    match item.notes.iter_mut().find(|(t, _)| *t == text) {
                        Some((_, count)) => *count += 1,
                        None => item.notes.push((text, 1)),
                    }
                }
            }
            Event::Done { id, outcome } => {
                let output = outcome.output.clone();
                if let Some(item) = self.item_mut(id) {
                    item.status = Status::Done(outcome);
                }
                if self.preview.as_ref().is_some_and(|p| p.item == id) {
                    self.decode(id, output, true, ctx);
                }
            }
            Event::Failed { id, error } => {
                if let Some(item) = self.item_mut(id) {
                    item.status = Status::Failed(error);
                }
            }
            Event::Finished => self.end_run(|| Status::Ready),
            Event::Exited(error) => {
                self.end_run(|| Status::Failed("The engine stopped before this file.".into()));
                self.alert = Some(format!("The engine stopped unexpectedly.\n{error}"));
            }
        }
    }

    fn toggle_play(&mut self) {
        if self.player.playing() {
            self.player.pause();
        } else if let Err(error) = self.player.play() {
            self.alert = Some(error);
        }
    }

    fn shortcuts(&mut self, ctx: &egui::Context) {
        use egui::Key;
        // Leave the keys to whichever control has keyboard focus.
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pressed = |key| ctx.input(|i| i.key_pressed(key) && i.modifiers.is_none());
        let has_cleaned = self
            .preview
            .as_ref()
            .is_some_and(|p| p.cleaned.ready().is_some());
        if pressed(Key::Space) {
            self.toggle_play();
        }
        if pressed(Key::ArrowLeft) {
            self.player.seek(self.player.seconds() - 5.0);
        }
        if pressed(Key::ArrowRight) {
            self.player.seek(self.player.seconds() + 5.0);
        }
        if has_cleaned && pressed(Key::X) {
            self.player.set_cleaned(!self.player.cleaned());
        }
        if let (true, Some(id)) = (pressed(Key::Delete), self.selected) {
            self.remove(id, ctx);
        }
        let step = isize::from(pressed(Key::ArrowDown)) - isize::from(pressed(Key::ArrowUp));
        if let (true, Some(at)) = (
            step != 0,
            self.items.iter().position(|i| Some(i.id) == self.selected),
        ) && let Some(item) = at.checked_add_signed(step).and_then(|i| self.items.get(i))
        {
            self.select(item.id, ctx);
        }
    }
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_owned())
                .collect()
        });
        self.add_paths(dropped, ctx);
        self.shortcuts(ctx);
        if self.player.playing() {
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(storage, eframe::APP_KEY, &self.settings);
    }

    fn on_exit(&mut self) {
        self.cancel();
    }
}

fn output_of(item: &Item) -> Option<PathBuf> {
    match &item.status {
        Status::Done(outcome) => Some(outcome.output.clone()),
        _ => None,
    }
}

fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.contains(&e.to_lowercase().as_str()))
}

/// Expands folders. Returns each file's path, its path below the folder it
/// was found in, and its size.
fn find_audio(paths: Vec<PathBuf>) -> Vec<(PathBuf, PathBuf, u64)> {
    let mut found = vec![];
    for root in paths {
        // The engine runs in another folder, so relative paths will not do.
        let root = std::path::absolute(&root).unwrap_or(root);
        if root.is_file() {
            if is_audio(&root) {
                let name = root.file_name().unwrap_or_default().into();
                let bytes = root.metadata().map_or(0, |m| m.len());
                found.push((root, name, bytes));
            }
            continue;
        }
        let mut stack = vec![root.clone()];
        let mut files = vec![];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                // Does not follow links, so loops are not possible.
                let Ok(meta) = entry.metadata() else { continue };
                let path = entry.path();
                if meta.is_dir() {
                    stack.push(path);
                } else if meta.is_file() && is_audio(&path) {
                    let relative = path.strip_prefix(&root).unwrap_or(&path).to_owned();
                    files.push((path, relative, meta.len()));
                }
            }
        }
        files.sort();
        found.append(&mut files);
    }
    found
}

/// Picks a path that no file has, so nothing is ever overwritten.
fn plan_output(item: &Item, folder: Option<&Path>, taken: &mut HashSet<PathBuf>) -> PathBuf {
    let (base, suffix) = match folder {
        Some(folder) => (folder.join(&item.relative), ""),
        None => (item.path.clone(), "_clean"),
    };
    let stem = base
        .file_stem()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let extension = base
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    (1..)
        .map(|n| {
            let number = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            base.with_file_name(format!("{stem}{suffix}{number}.{extension}"))
        })
        .find(|path| !path.exists() && taken.insert(path.clone()))
        .expect("there is always another number")
}

/// Where the engine writes before the result is complete.
fn partial_path(output: &Path, id: u64) -> PathBuf {
    let extension = output.extension().unwrap_or_default().to_string_lossy();
    let process = std::process::id();
    output.with_file_name(format!(".fingerprint-{process}-{id}.partial.{extension}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(path: &Path, relative: &str) -> Item {
        Item {
            id: 0,
            path: path.to_owned(),
            relative: relative.into(),
            bytes: 0,
            status: Status::Ready,
            notes: vec![],
            tags: None,
        }
    }

    #[test]
    fn output_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("fpr-plan-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        let song = dir.join("song.wav");
        std::fs::write(&song, "x").unwrap();
        std::fs::write(dir.join("sub/song.wav"), "x").unwrap();

        let mut taken = HashSet::new();
        let one = item(&song, "song.wav");
        assert_eq!(
            plan_output(&one, None, &mut taken),
            dir.join("song_clean.wav")
        );
        assert_eq!(
            plan_output(&one, None, &mut taken),
            dir.join("song_clean (2).wav")
        );
        // Saving into the source folder must not land on the source.
        assert_eq!(
            plan_output(&one, Some(&dir), &mut taken),
            dir.join("song (2).wav")
        );

        let found = find_audio(vec![dir.clone()]);
        let relative: Vec<_> = found.iter().map(|f| f.1.clone()).collect();
        assert_eq!(
            relative,
            [PathBuf::from("song.wav"), Path::new("sub").join("song.wav")]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
