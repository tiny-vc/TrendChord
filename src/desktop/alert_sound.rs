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
