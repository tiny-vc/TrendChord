use std::{collections::VecDeque, time::Instant};

use super::{
    instruments::Instrument,
    live_structure::{EventKey, LiveEvent},
    market_data::Interval,
};

const CAPACITY: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoticeKey {
    pub instrument: Instrument,
    pub interval: Interval,
    pub event: EventKey,
}

#[derive(Clone, Copy)]
pub struct Notice {
    pub instrument: Instrument,
    pub interval: Interval,
    pub event: LiveEvent,
    pub observed: Instant,
}

impl Notice {
    pub fn key(self) -> NoticeKey {
        NoticeKey {
            instrument: self.instrument,
            interval: self.interval,
            event: self.event.key,
        }
    }
}

pub struct Entry {
    pub id: usize,
    pub notice: Notice,
    pub unread: bool,
}

#[derive(Default)]
pub struct Inbox {
    entries: VecDeque<Entry>,
    next_id: usize,
}

impl Inbox {
    pub fn record(&mut self, notice: Notice) -> bool {
        if self
            .entries
            .iter()
            .any(|entry| entry.notice.key() == notice.key())
        {
            return false;
        }
        let index = self
            .entries
            .partition_point(|entry| entry.notice.observed >= notice.observed);
        if index >= CAPACITY {
            return false;
        }
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        self.entries.insert(
            index,
            Entry {
                id,
                notice,
                unread: true,
            },
        );
        if self.entries.len() > CAPACITY {
            self.entries.pop_back();
        }
        true
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter()
    }

    pub fn unread(&self) -> usize {
        self.entries.iter().filter(|entry| entry.unread).count()
    }

    pub fn read(&mut self, key: NoticeKey) {
        if let Some(entry) = self
            .entries
            .iter_mut()
            .find(|entry| entry.notice.key() == key)
        {
            entry.unread = false;
        }
    }

    pub fn read_all(&mut self) {
        for entry in &mut self.entries {
            entry.unread = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        instruments::{MarketKind, Pair},
        live_structure::{BREAKOUTS, Series},
        market_data::Bar,
    };
    use price_action::indicators::Candle;
    use std::time::Duration;

    fn notice(now: Instant) -> Notice {
        let interval = Interval::M5;
        let bars: Vec<_> = [
            (101., 98., 100.),
            (102., 99., 101.),
            (105., 100., 103.),
            (104., 100., 102.),
            (103., 100., 102.),
            (108., 101., 107.),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (high, low, close))| Bar {
            time: i as u64 * interval.duration(),
            closed: true,
            candle: Candle {
                open: close,
                high,
                low,
                close,
                volume: 1.,
            },
        })
        .collect();
        let mut source = Series::default();
        source.update(&bars[..5], None);
        source.update(&bars, Some(now));
        Notice {
            instrument: Instrument {
                kind: MarketKind::Spot,
                pair: Pair::BTC,
            },
            interval,
            event: source.latest(BREAKOUTS).unwrap().0,
            observed: now,
        }
    }

    #[test]
    fn shared_inbox_deduplicates_and_preserves_read_state_across_sources() {
        let now = Instant::now();
        let first = notice(now);
        let second = Notice {
            interval: Interval::M1,
            observed: now + Duration::from_millis(5),
            ..first
        };
        let mut inbox = Inbox::default();
        assert!(inbox.record(second));
        assert!(inbox.record(first));
        assert_eq!(inbox.entries().next().unwrap().notice.key(), second.key());
        inbox.read(first.key());
        assert!(!inbox.record(Notice {
            observed: now + Duration::from_millis(10),
            ..first
        }));
        assert_eq!(inbox.unread(), 1);
        inbox.read_all();
        assert_eq!(inbox.unread(), 0);
        assert_eq!(inbox.entries().count(), 2);
    }

    #[test]
    fn inbox_evicts_the_oldest_without_hiding_new_unread_events() {
        let now = Instant::now();
        let first = notice(now);
        let mut inbox = Inbox::default();
        for i in 0..=CAPACITY {
            let mut next = first;
            next.event.key.time += i as u64 * next.interval.duration();
            next.observed += Duration::from_secs(i as u64);
            assert!(inbox.record(next));
        }
        assert!(!inbox.record(first));
        assert_eq!(inbox.unread(), CAPACITY);
        assert_eq!(
            inbox.entries().last().unwrap().notice.event.key.time,
            first.event.key.time + first.interval.duration()
        );
    }
}
