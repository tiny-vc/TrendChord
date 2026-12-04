use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use super::instruments::Instrument;

const WINDOW: Duration = Duration::from_millis(75);
const MIN_GAP: Duration = Duration::from_millis(330);
const MAX_AGE: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Class {
    Structure(usize),
    Trade,
    Liquidation,
    Flow,
}

impl Class {
    fn priority(self) -> u8 {
        match self {
            Self::Liquidation => 5,
            Self::Structure(1 | 3 | 5) => 4,
            Self::Flow => 3,
            Self::Structure(2 | 4) => 2,
            Self::Trade => 1,
            Self::Structure(_) => 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct Cue {
    pub class: Class,
    pub sample: usize,
    pub observed: Instant,
    pub event_id: Option<u64>,
}

#[derive(Default)]
pub struct Queue {
    seen: HashMap<(Instrument, Class), Cue>,
    pending: Option<Cue>,
    last_play: Option<Instant>,
}

impl Queue {
    pub fn push(&mut self, instrument: Instrument, cue: Cue, now: Instant) -> Option<Duration> {
        self.seen.retain(|_, previous| {
            now.saturating_duration_since(previous.observed) < Duration::from_secs(5)
        });
        if now.saturating_duration_since(cue.observed) >= MAX_AGE
            || self
                .seen
                .get(&(instrument, cue.class))
                .is_some_and(|previous| {
                    previous.observed >= cue.observed
                        || cue.event_id.is_some_and(|id| previous.event_id == Some(id))
                })
        {
            return None;
        }
        self.seen.insert((instrument, cue.class), cue);
        let idle = self.pending.is_none();
        if self.pending.is_none_or(|pending| {
            (cue.class.priority(), cue.observed) > (pending.class.priority(), pending.observed)
        }) {
            self.pending = Some(cue);
        }
        idle.then(|| {
            self.last_play.map_or(WINDOW, |at| {
                MIN_GAP
                    .saturating_sub(now.saturating_duration_since(at))
                    .max(WINDOW)
            })
        })
    }

    pub fn take(&mut self, now: Instant) -> Option<Cue> {
        let cue = self.pending.take()?;
        (now.saturating_duration_since(cue.observed) < MAX_AGE).then_some(cue)
    }

    pub fn played(&mut self, now: Instant) {
        self.last_play = Some(now);
    }
}

#[cfg(target_os = "macos")]
mod native {
    use objc2::{AnyThread, rc::Retained};
    use objc2_app_kit::NSSound;
    use objc2_foundation::NSString;
    use std::{cell::RefCell, collections::HashMap, time::Duration};

    #[derive(Default)]
    struct Player {
        clips: HashMap<&'static str, Option<Retained<NSSound>>>,
        active: Option<&'static str>,
    }

    thread_local! { static PLAYER: RefCell<Player> = RefCell::default(); }

    impl Player {
        fn load(&mut self, name: &'static str) -> Option<&NSSound> {
            self.clips
                .entry(name)
                .or_insert_with(|| {
                    let path = NSString::from_str(&format!("/System/Library/Sounds/{name}.aiff"));
                    NSSound::initWithContentsOfFile_byReference(NSSound::alloc(), &path, false)
                })
                .as_deref()
        }
    }

    pub fn preload() {
        PLAYER.with_borrow_mut(|player| {
            for name in ["Tink", "Glass", "Pop", "Funk", "Morse", "Ping", "Submarine"] {
                player.load(name);
            }
        });
    }

    pub fn play(name: &'static str, volume: u8) -> Option<Duration> {
        PLAYER.with_borrow_mut(|player| {
            if let Some(previous) = player.active.take()
                && let Some(sound) = player.load(previous)
                && sound.isPlaying()
            {
                sound.stop();
            }
            let sound = player.load(name)?;
            sound.setVolume(f32::from(volume.min(100)) / 100.);
            if !sound.play() {
                return None;
            }
            let duration = Duration::try_from_secs_f64(sound.duration().clamp(0.01, 10.)).ok()?;
            player.active = Some(name);
            Some(duration)
        })
    }
}

#[cfg(target_os = "macos")]
pub use native::{play, preload};

#[cfg(target_os = "windows")]
mod native_windows {
    use std::{f32::consts::TAU, ptr, sync::Mutex, time::Duration};
    use windows_sys::Win32::Media::Audio::{PlaySoundA, SND_ASYNC, SND_MEMORY, SND_NODEFAULT};

    const SAMPLE_RATE: u32 = 24_000;
    static ACTIVE: Mutex<Option<Vec<u8>>> = Mutex::new(None);

    pub fn play(name: &'static str, volume: u8) -> Option<Duration> {
        let (frequency, harmonic, milliseconds) = match name {
            "Tink" => (1_120., 2., 115),
            "Glass" => (880., 2.5, 220),
            "Pop" => (440., 1.5, 100),
            "Funk" => (390., 2.1, 185),
            "Morse" => (680., 1.5, 150),
            "Ping" => (1_320., 2., 190),
            "Submarine" => (310., 1.7, 245),
            _ => return None,
        };
        let wav = wave(frequency, harmonic, milliseconds, volume);
        let mut active = ACTIVE.lock().ok()?;
        // PlaySound replaces the previous waveform when a new one starts.
        // Keep both buffers live during the call and retain the active one.
        unsafe {
            if PlaySoundA(
                wav.as_ptr(),
                ptr::null_mut(),
                SND_ASYNC | SND_MEMORY | SND_NODEFAULT,
            ) == 0
            {
                return None;
            }
        }
        *active = Some(wav);
        Some(Duration::from_millis(u64::from(milliseconds)))
    }

    fn wave(frequency: f32, harmonic: f32, milliseconds: u32, volume: u8) -> Vec<u8> {
        let samples = SAMPLE_RATE * milliseconds / 1_000;
        let data_bytes = samples * 2;
        let mut wav = Vec::with_capacity((44 + data_bytes) as usize);
        wav.extend(b"RIFF");
        wav.extend((data_bytes + 36).to_le_bytes());
        wav.extend(b"WAVEfmt ");
        wav.extend(16_u32.to_le_bytes());
        wav.extend(1_u16.to_le_bytes()); // PCM
        wav.extend(1_u16.to_le_bytes()); // Mono
        wav.extend(SAMPLE_RATE.to_le_bytes());
        wav.extend((SAMPLE_RATE * 2).to_le_bytes());
        wav.extend(2_u16.to_le_bytes());
        wav.extend(16_u16.to_le_bytes());
        wav.extend(b"data");
        wav.extend(data_bytes.to_le_bytes());
        let gain = 0.55 * f32::from(volume.min(100)) / 100.;
        for sample in 0..samples {
            let t = sample as f32 / SAMPLE_RATE as f32;
            let progress = sample as f32 / samples as f32;
            let envelope = (t / 0.005).min(1.) * (1. - progress).powi(3);
            let phase = TAU * frequency * t;
            let tone = 0.8 * phase.sin() + 0.2 * (harmonic * phase).sin();
            let amplitude = (tone * envelope * gain * f32::from(i16::MAX)) as i16;
            wav.extend(amplitude.to_le_bytes());
        }
        wav
    }
}

#[cfg(target_os = "windows")]
pub use native_windows::play;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{MarketKind, Pair};

    #[test]
    fn simultaneous_sounds_merge_by_priority_and_repeated_windows_do_not_replay() {
        let instrument = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let now = Instant::now();
        let mut queue = Queue::default();
        let trade = Cue {
            class: Class::Trade,
            sample: 1,
            observed: now,
            event_id: None,
        };
        let flow = Cue {
            class: Class::Flow,
            event_id: Some(42),
            ..trade
        };
        let liquidation = Cue {
            class: Class::Liquidation,
            ..trade
        };
        assert_eq!(queue.push(instrument, trade, now), Some(WINDOW));
        assert_eq!(queue.push(instrument, flow, now), None);
        assert_eq!(queue.push(instrument, liquidation, now), None);
        let played = now + WINDOW;
        assert_eq!(queue.take(played).unwrap().class, Class::Liquidation);
        queue.played(played);
        let later = played + Duration::from_millis(10);
        assert_eq!(
            queue.push(
                instrument,
                Cue {
                    observed: later,
                    ..flow
                },
                later
            ),
            None
        );
        let next = Cue {
            observed: later,
            ..liquidation
        };
        assert_eq!(
            queue.push(instrument, next, later),
            Some(MIN_GAP - Duration::from_millis(10))
        );
    }
}
