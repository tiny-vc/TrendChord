use std::{cell::Cell, rc::Rc};

use super::instruments::Instrument;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Span {
    pub start: u64,
    pub end: u64,
}

impl Span {
    pub fn bucket(start: u64, duration: u64) -> Self {
        Self {
            start,
            end: start.saturating_add(duration),
        }
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let start = self.start.max(other.start);
        let end = self.end.min(other.end);
        (start < end).then_some(Self { start, end })
    }
}

pub(super) struct Links {
    instruments: [Option<Instrument>; 3],
    // Each canvas publishes its local hit during prepaint. Paint can read all
    // sources regardless of the panes' order and never retransmits a peer hit.
    hovered: [Cell<Option<Span>>; 3],
}

#[derive(Clone)]
pub(super) struct Link {
    links: Rc<Links>,
    slot: usize,
}

impl Links {
    pub fn new(instruments: [Option<Instrument>; 3]) -> Rc<Self> {
        Rc::new(Self {
            instruments,
            hovered: Default::default(),
        })
    }

    pub fn handle(self: &Rc<Self>, slot: usize) -> Option<Link> {
        let instrument = self.instruments[slot]?;
        self.instruments
            .iter()
            .enumerate()
            .any(|(i, &peer)| i != slot && peer == Some(instrument))
            .then(|| Link {
                links: Rc::clone(self),
                slot,
            })
    }
}

impl Link {
    pub fn publish(&self, span: Option<Span>) {
        self.links.hovered[self.slot].set(span);
    }

    pub fn peer(&self) -> Option<Span> {
        let instrument = self.links.instruments[self.slot];
        self.links
            .instruments
            .iter()
            .enumerate()
            .find_map(|(slot, &peer)| {
                (slot != self.slot && peer == instrument)
                    .then(|| self.links.hovered[slot].get())
                    .flatten()
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instruments::{MarketKind, Pair};

    #[test]
    fn interval_boundaries_and_partial_coverage_are_distinct() {
        let five_minutes = Span::bucket(300_000, 300_000);
        let coverage = Span {
            start: 389_000,
            end: 505_001,
        };
        let observed = five_minutes.intersect(coverage).unwrap();
        let columns: Vec<_> = (4..=10)
            .filter(|&minute| {
                Span::bucket(minute * 60_000, 60_000)
                    .intersect(observed)
                    .is_some()
            })
            .collect();
        assert_eq!(columns, [6, 7, 8]);
        assert!(five_minutes.intersect(Span::bucket(600_000, 1)).is_none());
        assert!(five_minutes.intersect(Span::bucket(599_999, 1)).is_some());
    }

    #[test]
    fn links_stay_local_to_the_same_market_and_pair_and_clear_on_leave() {
        let btc = Instrument {
            kind: MarketKind::Spot,
            pair: Pair::BTC,
        };
        let other = [
            Instrument {
                pair: Pair::ETH,
                ..btc
            },
            Instrument {
                kind: MarketKind::Perpetual,
                ..btc
            },
        ];
        for other in other {
            let links = Links::new([Some(btc), Some(other), Some(btc)]);
            let main = links.handle(0).unwrap();
            let flow = links.handle(2).unwrap();
            assert!(links.handle(1).is_none());
            let time = Span::bucket(900_000, 60_000);
            flow.publish(Some(time));
            assert_eq!(main.peer(), Some(time));
            assert_eq!(flow.peer(), None);
            flow.publish(None);
            assert_eq!(main.peer(), None);
        }
    }
}
