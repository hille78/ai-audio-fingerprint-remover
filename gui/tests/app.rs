//! Drives the real app without a window.
//!
//! Set `FINGERPRINT_SHOTS` to a folder to save screenshots along the way.

use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use eframe::egui::{Theme, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT as _, Queryable as _},
};
use fingerprint_remover_gui::App;

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fpr-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Writes a two-second 16-bit stereo WAV with a few harmonics.
fn write_wav(path: &Path) {
    let rate = 44_100u32;
    let data: Vec<u8> = (0..rate * 2)
        .flat_map(|i| {
            let t = i as f32 / rate as f32;
            let beat = (-(t % 0.5) * 6.0).exp();
            let v: f32 = (1..20)
                .map(|h| (std::f32::consts::TAU * 330.0 * h as f32 * t).sin() / h as f32)
                .sum();
            let s = ((v * beat * 0.3).clamp(-1.0, 1.0) * 32_767.0) as i16;
            [s.to_le_bytes(), s.to_le_bytes()].concat()
        })
        .collect();
    let mut wav = Vec::new();
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(2u16.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 4).to_le_bytes());
    wav.extend(4u16.to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    std::fs::write(path, wav).unwrap();
}

fn launch(paths: Vec<PathBuf>, theme: Theme, size: [f32; 2]) -> Harness<'static, App> {
    Harness::builder()
        .with_size(vec2(size[0], size[1]))
        .with_theme(theme)
        .wgpu()
        .build_eframe(move |cc| App::new(cc, paths))
}

fn wait(
    harness: &mut Harness<'_, App>,
    seconds: u64,
    what: &str,
    done: impl Fn(&Harness<'_, App>) -> bool,
) {
    let end = Instant::now() + Duration::from_secs(seconds);
    while !done(harness) {
        assert!(Instant::now() < end, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(30));
        harness.step();
    }
    // Let animations finish.
    harness.run_steps(60);
}

fn shot(harness: &mut Harness<'_, App>, name: &str) {
    if let Some(dir) = std::env::var_os("FINGERPRINT_SHOTS") {
        let path = PathBuf::from(dir).join(format!("{name}.png"));
        harness.render().unwrap().save(path).unwrap();
    }
}

fn enabled(harness: &Harness<'_, App>, label: &str) -> bool {
    harness
        .query_by_label(label)
        .is_some_and(|n| !n.accesskit_node().is_disabled())
}

#[test]
fn adds_previews_and_removes_files() {
    let dir = scratch("list");
    write_wav(&dir.join("one.wav"));
    write_wav(&dir.join("two.wav"));
    std::fs::write(dir.join("notes.txt"), "not audio").unwrap();
    std::fs::write(dir.join("zz broken.wav"), "not audio either").unwrap();

    let mut app = launch(vec![dir.clone()], Theme::Dark, [1280.0, 800.0]);
    wait(&mut app, 20, "the preview", |h| {
        h.query_by_label("Spectrogram").is_some()
    });
    assert!(app.query_by_label("notes.txt").is_none());

    app.get_by_role_and_label(eframe::egui::Role::Button, "zz broken.wav")
        .click();
    wait(&mut app, 20, "the decode error", |h| {
        h.query_by_label_contains("could not be previewed")
            .is_some()
    });
    app.key_press(eframe::egui::Key::Delete);
    app.run_steps(5);
    assert!(app.query_by_label("zz broken.wav").is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

#[derive(Debug)]
struct Dropped(PathBuf);

impl eframe::egui::DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

#[test]
fn takes_dropped_files_and_quick_selection() {
    let dir = scratch("drop");
    let mut app = launch(vec![], Theme::Dark, [1280.0, 800.0]);
    for i in 0..6 {
        let path = dir.join(format!("song {i}.wav"));
        write_wav(&path);
        app.input_mut()
            .dropped_files
            .push(std::sync::Arc::new(Dropped(path)));
    }
    wait(&mut app, 20, "the files", |h| {
        h.query_by_label("song 5.wav").is_some()
    });
    for _ in 0..5 {
        app.key_press(eframe::egui::Key::ArrowDown);
        app.step();
    }
    wait(&mut app, 20, "the last preview", |h| {
        h.query_by_label("Spectrogram").is_some()
    });
    // Once in the list and once as the title.
    assert_eq!(app.query_all_by_label("song 5.wav").count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn shows_the_empty_state() {
    for (theme, name) in [(Theme::Dark, "empty-dark"), (Theme::Light, "empty-light")] {
        let mut app = launch(vec![], theme, [1280.0, 800.0]);
        wait(&mut app, 60, "the engine check", |h| {
            h.query_by_label("Looking for the engine").is_none()
        });
        assert!(!enabled(&app, "Clean"));
        shot(&mut app, name);
    }
}

/// Needs a Python with the engine's packages; name one in `FINGERPRINT_PYTHON`.
/// `FINGERPRINT_AUDIO` names a WAV to use instead of a test tone.
#[test]
#[ignore = "runs the Python engine"]
fn cleans_with_the_real_engine() {
    let dir = scratch("clean");
    let song = dir.join("short.wav");
    if let Some(source) = std::env::var_os("FINGERPRINT_AUDIO") {
        std::fs::copy(source, &song).unwrap();
    } else {
        write_wav(&song);
    }

    let mut app = launch(vec![song.clone()], Theme::Dark, [1280.0, 800.0]);
    wait(&mut app, 60, "the engine", |h| enabled(h, "Clean 1 file"));
    wait(&mut app, 20, "the preview", |h| {
        h.query_by_label("Spectrogram").is_some()
    });
    shot(&mut app, "ready");

    // Cancelling leaves nothing behind.
    app.get_by_label("Clean 1 file").click();
    wait(&mut app, 60, "stage 2", |h| {
        h.query_by_label("Filtering watermarks").is_some()
    });
    shot(&mut app, "running");
    app.get_by_label("Cancel").click();
    wait(&mut app, 10, "the cancel", |h| enabled(h, "Clean 1 file"));
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);

    let before = std::fs::read(&song).unwrap();
    app.get_by_label("Clean 1 file").click();
    wait(&mut app, 120, "the result", |h| {
        h.query_by_label("Loudness change").is_some()
    });
    assert_eq!(std::fs::read(&song).unwrap(), before);
    assert!(dir.join("short_clean.wav").is_file());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    shot(&mut app, "result");

    app.get_by_label("Difference").click();
    app.run_steps(30);
    shot(&mut app, "difference");

    app.get_by_label("Compare").click();
    app.run_steps(5);
    app.get_by_label("Watched bands").click();
    app.run_steps(5);
    app.get_by_label("Use light theme").click();
    app.run_steps(5);
    app.set_size(vec2(1040.0, 620.0));
    app.run_steps(30);
    shot(&mut app, "small-light");
    std::fs::remove_dir_all(dir).unwrap();
}

/// Set `FINGERPRINT_DATA_DIR` to an empty folder so that this has work to do.
#[test]
#[ignore = "downloads the engine's packages"]
fn sets_up_the_engine() {
    let mut app = launch(vec![], Theme::Dark, [1280.0, 800.0]);
    wait(&mut app, 60, "the setup card", |h| enabled(h, "Set up"));
    app.get_by_label("Set up").click();
    wait(&mut app, 20, "the start", |h| {
        h.query_by_label("You can add files while this runs.")
            .is_some()
    });
    shot(&mut app, "installing");
    wait(&mut app, 500, "the engine", |h| {
        h.query_by_label("Engine ready").is_some()
    });
}
