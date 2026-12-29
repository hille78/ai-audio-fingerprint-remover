//! Desktop app for AI Audio Fingerprint Remover.
//!
//! The Python engine does the processing; this crate runs it, and decodes,
//! draws and plays the audio before and after.

mod analysis;
mod app;
mod engine;
mod player;
mod theme;

pub use app::App;
pub use theme::icon;
