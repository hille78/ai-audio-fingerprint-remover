//! Playback of the original and the cleaned track at one shared position.

use std::{
    num::NonZero,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed},
    },
    time::Duration,
};

use rodio::{DeviceSinkBuilder, MixerDeviceSink, Source};

use crate::analysis::Track;

#[derive(Default)]
struct Shared {
    /// Position in frames of the original.
    frame: AtomicUsize,
    playing: AtomicBool,
    cleaned: AtomicBool,
    /// Tells the audio thread to drop its source.
    stopped: AtomicBool,
}

#[derive(Default)]
pub struct Player {
    shared: Arc<Shared>,
    tracks: Option<(Arc<Track>, Option<Arc<Track>>)>,
    sink: Option<MixerDeviceSink>,
    /// Whether the current tracks were handed to the audio thread.
    started: bool,
}

impl Player {
    pub fn set_tracks(&mut self, original: Arc<Track>, cleaned: Option<Arc<Track>>) {
        let playing = self.playing();
        let same = matches!(&self.tracks, Some((a, _)) if Arc::ptr_eq(a, &original));
        let frame = if same {
            self.shared.frame.load(Relaxed)
        } else {
            0
        };
        self.clear();
        self.shared.frame.store(frame, Relaxed);
        self.shared.cleaned.store(cleaned.is_some(), Relaxed);
        self.tracks = Some((original, cleaned));
        if same && playing {
            let _ = self.play();
        }
    }

    pub fn clear(&mut self) {
        self.shared.stopped.store(true, Relaxed);
        self.shared = Arc::default();
        self.tracks = None;
        self.started = false;
    }

    pub fn play(&mut self) -> Result<(), String> {
        let Some((a, b)) = &self.tracks else {
            return Ok(());
        };
        if self.shared.frame.load(Relaxed) >= a.frames() {
            self.shared.frame.store(0, Relaxed);
        }
        if self.sink.is_none() {
            let mut sink = DeviceSinkBuilder::open_default_sink()
                .map_err(|e| format!("No audio output is available: {e}"))?;
            sink.log_on_drop(false);
            self.sink = Some(sink);
        }
        if let (false, Some(sink)) = (self.started, &self.sink) {
            sink.mixer().add(AbSource {
                shared: self.shared.clone(),
                mix: if self.cleaned() { 1.0 } else { 0.0 },
                a: a.clone(),
                b: b.clone(),
                channel: 0,
                frame: 0,
                audible: false,
            });
            self.started = true;
        }
        self.shared.playing.store(true, Relaxed);
        Ok(())
    }

    pub fn pause(&self) {
        self.shared.playing.store(false, Relaxed);
    }

    pub fn playing(&self) -> bool {
        self.shared.playing.load(Relaxed)
    }

    pub fn cleaned(&self) -> bool {
        self.shared.cleaned.load(Relaxed)
    }

    pub fn set_cleaned(&self, cleaned: bool) {
        self.shared.cleaned.store(cleaned, Relaxed);
    }

    pub fn seconds(&self) -> f64 {
        self.tracks.as_ref().map_or(0.0, |(a, _)| {
            self.shared.frame.load(Relaxed).min(a.frames()) as f64 / f64::from(a.rate)
        })
    }

    pub fn seek(&self, seconds: f64) {
        if let Some((a, _)) = &self.tracks {
            let frame = (seconds.max(0.0) * f64::from(a.rate)) as usize;
            self.shared.frame.store(frame.min(a.frames()), Relaxed);
        }
    }
}

struct AbSource {
    shared: Arc<Shared>,
    a: Arc<Track>,
    b: Option<Arc<Track>>,
    /// 0 is the original, 1 is the cleaned track. Ramped to avoid clicks.
    mix: f32,
    channel: usize,
    frame: usize,
    audible: bool,
}

impl AbSource {
    /// The sample of `track` that plays at the current frame of the original.
    fn sample(&self, track: &Track) -> f32 {
        let frame = if track.rate == self.a.rate {
            self.frame
        } else {
            (self.frame as u64 * u64::from(track.rate) / u64::from(self.a.rate)) as usize
        };
        let at = frame * track.channels + self.channel.min(track.channels - 1);
        track
            .samples
            .get(at)
            .map_or(0.0, |&s| f32::from(s) / f32::from(i16::MAX))
    }
}

impl Iterator for AbSource {
    type Item = f32;

    fn next(&mut self) -> Option<f32> {
        if self.channel == 0 {
            if self.shared.stopped.load(Relaxed) {
                return None;
            }
            self.audible = self.shared.playing.load(Relaxed);
            if self.audible {
                // fetch_add keeps a seek from the UI thread from being lost.
                self.frame = self.shared.frame.fetch_add(1, Relaxed);
                if self.frame >= self.a.frames() {
                    self.shared.playing.store(false, Relaxed);
                    self.audible = false;
                }
                let target = f32::from(u8::from(self.shared.cleaned.load(Relaxed)));
                let step = 100.0 / self.a.rate as f32;
                self.mix += (target - self.mix).clamp(-step, step);
            }
        }
        let out = if self.audible {
            match &self.b {
                Some(b) => self.sample(&self.a) * (1.0 - self.mix) + self.sample(b) * self.mix,
                None => self.sample(&self.a),
            }
        } else {
            0.0
        };
        self.channel = (self.channel + 1) % self.a.channels;
        Some(out)
    }
}

impl Source for AbSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> NonZero<u16> {
        NonZero::new(self.a.channels as u16).expect("a track has channels")
    }
    fn sample_rate(&self) -> NonZero<u32> {
        NonZero::new(self.a.rate).expect("a track has a sample rate")
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(value: i16) -> Arc<Track> {
        Arc::new(Track {
            samples: Arc::new(vec![value; 2000]),
            channels: 2,
            rate: 1000,
            rms_db: 0.0,
            peaks: vec![],
            spec: vec![],
        })
    }

    #[test]
    fn switches_tracks_in_place_and_stops_at_the_end() {
        let shared = Arc::new(Shared::default());
        shared.playing.store(true, Relaxed);
        let mut source = AbSource {
            shared: shared.clone(),
            a: track(i16::MAX),
            b: Some(track(-i16::MAX)),
            mix: 0.0,
            channel: 0,
            frame: 0,
            audible: false,
        };
        assert!(source.by_ref().take(200).all(|s| s == 1.0));
        shared.cleaned.store(true, Relaxed);
        assert_eq!(source.by_ref().take(200).last(), Some(-1.0));
        assert_eq!(shared.frame.load(Relaxed), 200);
        source.by_ref().take(4000).for_each(drop);
        assert!(!shared.playing.load(Relaxed));
        assert_eq!(source.next(), Some(0.0));
        source.next();
        shared.stopped.store(true, Relaxed);
        assert_eq!(source.next(), None);
    }

    #[test]
    #[ignore = "needs an audio device; plays silence"]
    fn plays_on_the_default_device() {
        let mut player = Player::default();
        player.set_tracks(track(0), Some(track(0)));
        player.play().unwrap();
        std::thread::sleep(Duration::from_millis(400));
        player.pause();
        assert!(player.seconds() > 0.1, "at {}", player.seconds());
    }
}
