//! Finding, installing and running the Python engine.

use std::{
    collections::BTreeMap,
    ffi::OsStr,
    io::{BufRead as _, BufReader, Read, Write as _},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    thread,
};

use eframe::egui;
use serde::{Deserialize, Serialize};

const ENGINE_FILE: &str = "ai_audio_fingerprint_remover.py";
const BRIDGE_FILE: &str = "gui_bridge.py";

pub type Tags = BTreeMap<String, Vec<String>>;

#[derive(Clone)]
pub struct Engine {
    pub dir: PathBuf,
    pub python: PathBuf,
}

pub enum Located {
    Ready(Engine),
    /// The engine is here, but no Python has the packages it needs.
    NeedsSetup(PathBuf),
    /// The engine's files are not on this computer.
    Missing,
}

#[derive(Serialize)]
pub struct Job {
    pub id: u64,
    pub input: PathBuf,
    pub partial: PathBuf,
    pub output: PathBuf,
}

#[derive(Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Clean { level: String, jobs: Vec<Job> },
    Tags { path: PathBuf },
}

#[derive(Clone, Deserialize)]
pub struct Outcome {
    pub output: PathBuf,
    pub watermarks: usize,
    pub patterns: usize,
    pub seconds: f64,
    pub tags: Tags,
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    Ready,
    Start {
        id: u64,
    },
    Stage {
        id: u64,
        stage: u8,
    },
    Note {
        id: u64,
        text: String,
    },
    Done {
        id: u64,
        #[serde(flatten)]
        outcome: Outcome,
    },
    Failed {
        id: u64,
        error: String,
    },
    Tags {
        tags: Tags,
    },
    Finished,
    /// The process is gone. Carries the end of its error output.
    #[serde(skip)]
    Exited(String),
}

fn command(program: impl AsRef<OsStr>) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("PYTHONUTF8", "1").env("PYTHONUNBUFFERED", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn data_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FINGERPRINT_DATA_DIR") {
        return Some(PathBuf::from(dir));
    }
    directories::ProjectDirs::from("", "", "fingerprint-remover")
        .map(|d| d.data_local_dir().to_owned())
}

fn venv_python(venv: &Path) -> PathBuf {
    if cfg!(windows) {
        venv.join("Scripts").join("python.exe")
    } else {
        venv.join("bin").join("python")
    }
}

pub fn locate_dir() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("FINGERPRINT_ENGINE_DIR") {
        return Some(PathBuf::from(dir));
    }
    let exe = std::env::current_exe().ok();
    let cwd = std::env::current_dir().ok();
    [exe, cwd]
        .iter()
        .flatten()
        .flat_map(|p| p.ancestors())
        .find(|p| p.join(ENGINE_FILE).is_file() && p.join(BRIDGE_FILE).is_file())
        .map(Path::to_owned)
}

fn has_packages(python: &Path) -> bool {
    // MP3 quality settings came with soundfile 0.13.
    let check = "import importlib.util as u, importlib.metadata as m, sys; \
                 names = ('numpy', 'scipy', 'librosa', 'soundfile', 'mutagen'); \
                 missing = any(u.find_spec(n) is None for n in names); \
                 sys.exit(missing or \
                 tuple(map(int, m.version('soundfile').split('.')[:2])) < (0, 13))";
    command(python)
        .args(["-c", check])
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success())
}

/// Slow: starts Python to look for packages.
pub fn locate() -> Located {
    let Some(dir) = locate_dir() else {
        return Located::Missing;
    };
    let candidates = [
        std::env::var_os("FINGERPRINT_PYTHON").map(PathBuf::from),
        data_dir().map(|d| venv_python(&d.join("venv"))),
        Some(venv_python(&dir.join("venv"))),
        Some(venv_python(&dir.join(".venv"))),
        Some("python3".into()),
        Some("python".into()),
    ];
    match candidates.into_iter().flatten().find(|p| has_packages(p)) {
        Some(python) => Located::Ready(Engine { dir, python }),
        None => Located::NeedsSetup(dir),
    }
}

/// A child process that is killed when this is dropped.
pub struct Process<T> {
    child: Arc<Mutex<Option<Child>>>,
    pub events: Receiver<T>,
    scratch: Option<PathBuf>,
}

impl<T> Drop for Process<T> {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.lock().ok().and_then(|mut c| c.take()) {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(dir) = &self.scratch {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Starts the bridge and forwards its events.
pub fn run(
    engine: &Engine,
    request: &Request,
    ctx: &egui::Context,
) -> Result<Process<Event>, String> {
    // The engine unpacks audio into the temp folder. Giving it a private one
    // lets a cancelled run be cleaned up.
    static RUN: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let run = RUN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let scratch =
        std::env::temp_dir().join(format!("fingerprint-remover-{}-{run}", std::process::id()));
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;

    let mut child = command(&engine.python)
        .arg(engine.dir.join(BRIDGE_FILE))
        .current_dir(&engine.dir)
        .env("TEMP", &scratch)
        .env("TMP", &scratch)
        .env("TMPDIR", &scratch)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Python did not start: {e}"))?;

    let mut stdin = child.stdin.take().expect("stdin is piped");
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    let request = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    let (tx, events) = channel();
    let ctx = ctx.clone();
    thread::spawn(move || {
        let _ = stdin.write_all(&request);
        drop(stdin);
        let tail = thread::spawn(move || tail(stderr));
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if let Ok(event) = serde_json::from_str(&line) {
                let _ = tx.send(event);
                ctx.request_repaint();
            }
        }
        let _ = tx.send(Event::Exited(tail.join().unwrap_or_default()));
        ctx.request_repaint();
    });
    Ok(Process {
        child: Arc::new(Mutex::new(Some(child))),
        events,
        scratch: Some(scratch),
    })
}

/// Drains `reader` and returns its last lines.
fn tail(reader: impl Read) -> String {
    let mut last = std::collections::VecDeque::new();
    for line in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        if last.len() == 12 {
            last.pop_front();
        }
        last.push_back(String::from_utf8_lossy(&line).trim_end().to_owned());
    }
    Vec::from(last).join("\n")
}

pub enum SetupEvent {
    Line(String),
    Finished(Result<(), String>),
}

/// Creates a private virtual environment and installs the packages into it.
pub fn set_up(engine_dir: &Path, ctx: &egui::Context) -> Process<SetupEvent> {
    let (tx, events) = channel();
    let slot = Arc::new(Mutex::new(None));
    let child = slot.clone();
    let requirements = engine_dir.join("requirements.txt");
    let ctx = ctx.clone();
    thread::spawn(move || {
        let say = |event| {
            let sent = tx.send(event).is_ok();
            ctx.request_repaint();
            sent
        };
        let result = (|| {
            let venv = data_dir()
                .ok_or("There is no folder for app data on this computer.")?
                .join("venv");
            let (python, version) = base_python().ok_or(
                "Python 3.10 or newer was not found. Install it from python.org, then try again.",
            )?;
            say(SetupEvent::Line(format!("Using {version}")));
            let mut create = command(&python[0]);
            create
                .args(&python[1..])
                .args(["-m", "venv", "--clear"])
                .arg(&venv);
            stream(create, &slot, &say)?;
            let mut install = command(venv_python(&venv));
            install
                .args(["-m", "pip", "install", "--disable-pip-version-check"])
                .args(["--progress-bar", "off", "-r"])
                .arg(&requirements);
            stream(install, &slot, &say)
        })();
        say(SetupEvent::Finished(result));
    });
    Process {
        child,
        events,
        scratch: None,
    }
}

fn base_python() -> Option<([String; 2], String)> {
    let py = |minor: u32| ["py".to_owned(), format!("-3.{minor}")];
    // `-u` only pads the command; output is unbuffered already.
    let plain = |name: &str| [name.to_owned(), "-u".to_owned()];
    [
        py(13),
        py(12),
        py(11),
        py(10),
        plain("python3"),
        plain("python"),
    ]
    .into_iter()
    .find_map(|cmd| {
        let out = command(&cmd[0])
            .args([&cmd[1], "--version"])
            .stdin(Stdio::null())
            .output()
            .ok()?;
        let version = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        let minor: u32 = version
            .strip_prefix("Python 3.")?
            .split('.')
            .next()?
            .parse()
            .ok()?;
        (out.status.success() && minor >= 10).then_some((cmd, version))
    })
}

fn stream(
    mut cmd: Command,
    slot: &Mutex<Option<Child>>,
    say: &impl Fn(SetupEvent) -> bool,
) -> Result<(), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stdout = child.stdout.take().expect("stdout is piped");
    let stderr = child.stderr.take().expect("stderr is piped");
    *slot.lock().map_err(|e| e.to_string())? = Some(child);
    let errors = thread::spawn(move || tail(stderr));
    for line in BufReader::new(stdout).lines().map_while(Result::ok) {
        if !say(SetupEvent::Line(line)) {
            // The window is gone, so nothing will reap the child later.
            if let Some(mut child) = slot.lock().ok().and_then(|mut c| c.take()) {
                let _ = child.kill();
            }
            return Err("Cancelled".into());
        }
    }
    let errors = errors.join().unwrap_or_default();
    let child = slot.lock().map_err(|e| e.to_string())?.take();
    let status = child
        .ok_or("Cancelled")?
        .wait()
        .map_err(|e| e.to_string())?;
    if status.success() {
        Ok(())
    } else {
        Err(errors)
    }
}
