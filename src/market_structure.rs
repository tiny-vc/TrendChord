//! Incremental price-action analysis. Feed closed candles in chronological order.

use std::collections::VecDeque;

use crate::indicators::Candle;
use crate::structure::{Comparison, Side, Swing, swings};

#[derive(Clone, Copy, Debug)]
pub struct Config {
    pub swing_left: usize,
    pub swing_right: usize,
    pub lookback: usize,
    /// Relative price distance. 0.0025 means 0.25%.
    pub zone_tolerance: f64,
    pub breakout_buffer: f64,
    pub breakout_lifetime: usize,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            swing_left: 2,
            swing_right: 2,
            lookback: 100,
            zone_tolerance: 0.0025,
            breakout_buffer: 0.0005,
            breakout_lifetime: 20,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Regime {
    Undetermined,
    Uptrend,
    Downtrend,
    Range,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    pub side: Side,
    pub low: f64,
    pub high: f64,
    /// Confirmed pivots that contributed to the zone.
    pub pivots: Vec<Swing>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventKind {
    IntrabarCandidate,
    Breakout,
    Retest,
    Failed,
    TrendSetup(SetupKind, SetupStage),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupKind {
    Continuation,
    Reversal,
}

impl SetupKind {
    const ALL: [Self; 2] = [Self::Continuation, Self::Reversal];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupStage {
    Candidate,
    Confirmed,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupFailure {
    Rejected,
    PullbackBroken,
    TriggerReclaimed,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetupEvidence {
    pub trigger: Swing,
    pub pullback: Option<Swing>,
    pub failure: Option<SetupFailure>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Event {
    pub kind: EventKind,
    pub bar: usize,
    /// High denotes an upward break, Low denotes a downward break.
    pub side: Side,
    pub boundary: f64,
    pub breakout_bar: Option<usize>,
    pub zone: Zone,
    pub setup: Option<SetupEvidence>,
}

#[derive(Clone, Debug)]
pub struct Update {
    pub bar: usize,
    pub swings: Vec<Swing>,
    pub regime: Regime,
    pub events: Vec<Event>,
}

#[derive(Debug)]
struct ActiveBreakout {
    zone: Zone,
    boundary: f64,
    bar: usize,
    retested: bool,
}

#[derive(Clone, Copy, Debug)]
struct TrendSetup {
    kind: SetupKind,
    trigger: Swing,
    pullback: Option<Swing>,
    armed_at: usize,
    confirmed_at: Option<usize>,
}

impl TrendSetup {
    fn direction(self) -> f64 {
        if self.trigger.side == Side::High {
            1.
        } else {
            -1.
        }
    }

    fn crossed(self, price: f64) -> bool {
        self.direction() * (price - self.trigger.price) > 0.
    }

    fn touched(self, candle: Candle) -> bool {
        self.crossed(if self.trigger.side == Side::High {
            candle.high
        } else {
            candle.low
        })
    }

    fn event(self, bar: usize, stage: SetupStage, failure: Option<SetupFailure>) -> Event {
        let trigger = self.trigger;
        Event {
            kind: EventKind::TrendSetup(self.kind, stage),
            bar,
            side: trigger.side,
            boundary: trigger.price,
            breakout_bar: self.confirmed_at,
            zone: Zone {
                side: trigger.side,
                low: trigger.price,
                high: trigger.price,
                pivots: vec![trigger],
            },
            setup: Some(SetupEvidence {
                trigger,
                pullback: self.pullback,
                failure,
            }),
        }
    }

    fn active_at(self, bar: usize, lifetime: usize) -> bool {
        bar - self.confirmed_at.unwrap_or(self.armed_at) <= lifetime
    }
}

#[derive(Debug)]
pub struct MarketStructure {
    config: Config,
    width: usize,
    window: VecDeque<Candle>,
    bar_count: usize,
    recent: VecDeque<Swing>,
    previous_swings: [Option<f64>; 2],
    zones: Vec<Zone>,
    active: Vec<ActiveBreakout>,
    setups: [Option<TrendSetup>; 2],
    last_armed: [Option<(usize, Option<usize>)>; 2],
}

impl MarketStructure {
    pub fn new(config: Config) -> Option<Self> {
        let width = config
            .swing_left
            .checked_add(config.swing_right)?
            .checked_add(1)?;
        if config.swing_left == 0
            || config.swing_right == 0
            || config.lookback < width
            || config.breakout_lifetime == 0
            || !(0.0..1.0).contains(&config.zone_tolerance)
            || !(0.0..1.0).contains(&config.breakout_buffer)
        {
            return None;
        }
        Some(Self {
            config,
            width,
            window: VecDeque::new(),
            bar_count: 0,
            recent: VecDeque::new(),
            previous_swings: [None, None],
            zones: Vec::new(),
            active: Vec::new(),
            setups: [None; 2],
            last_armed: [None; 2],
        })
    }

    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Repeated previews do not mutate state or confirm a pivot or breakout.
    pub fn preview(&self, candle: Candle) -> Vec<Event> {
        self.crossed_zones(candle, false)
            .map(|(zone, boundary)| {
                event(
                    EventKind::IntrabarCandidate,
                    self.bar_count,
                    zone,
                    boundary,
                    None,
                )
            })
            .chain(self.setups.iter().flatten().filter_map(|setup| {
                (setup.confirmed_at.is_none()
                    && setup.active_at(self.bar_count, self.config.breakout_lifetime)
                    && setup.touched(candle))
                .then(|| setup.event(self.bar_count, SetupStage::Candidate, None))
            }))
            .collect()
    }

    pub fn push_closed(&mut self, candle: Candle) -> Update {
        let bar = self.bar_count;
        let mut events = Vec::new();
        self.active.retain_mut(|active| {
            if bar - active.bar > self.config.breakout_lifetime {
                return false;
            }
            let boundary = active.boundary;
            let (failed, touched) = match active.zone.side {
                Side::High => (candle.close < boundary, candle.low <= active.zone.high),
                Side::Low => (candle.close > boundary, candle.high >= active.zone.low),
            };
            if failed || (touched && !active.retested) {
                let kind = if failed {
                    EventKind::Failed
                } else {
                    EventKind::Retest
                };
                events.push(event(kind, bar, &active.zone, boundary, Some(active.bar)));
                active.retested = true;
            }
            !failed
        });

        // Evaluate the candle against zones that existed before its close.
        let confirmed: Vec<_> = self
            .crossed_zones(candle, true)
            .map(|(zone, boundary)| ActiveBreakout {
                zone: zone.clone(),
                boundary,
                bar,
                retested: false,
            })
            .collect();
        for active in confirmed {
            events.push(event(
                EventKind::Breakout,
                bar,
                &active.zone,
                active.boundary,
                Some(bar),
            ));
            self.active.push(active);
        }
        self.advance_setups(candle, &mut events);

        self.bar_count += 1;
        self.window.push_back(candle);
        if self.window.len() > self.width {
            self.window.pop_front();
        }
        let mut newly_confirmed = Vec::new();
        if self.window.len() == self.width {
            newly_confirmed = swings(
                self.window.make_contiguous(),
                self.config.swing_left,
                self.config.swing_right,
            );
            for pivot in &mut newly_confirmed {
                let index = usize::from(pivot.side == Side::Low);
                pivot.bar += self.bar_count - self.width;
                pivot.confirmed_at = bar;
                pivot.comparison = match self.previous_swings[index] {
                    None => Comparison::First,
                    Some(price) if pivot.price > price => Comparison::Higher,
                    Some(price) if pivot.price < price => Comparison::Lower,
                    Some(_) => Comparison::Equal,
                };
                self.previous_swings[index] = Some(pivot.price);
                self.recent.push_back(*pivot);
            }
        }

        let old_len = self.recent.len();
        while self
            .recent
            .front()
            .is_some_and(|p| bar - p.bar >= self.config.lookback)
        {
            self.recent.pop_front();
        }
        if !newly_confirmed.is_empty() || self.recent.len() != old_len {
            self.rebuild_zones();
        }
        let regime = self.regime(candle.close);
        self.arm_setups(regime, candle.close);
        Update {
            bar,
            swings: newly_confirmed,
            regime,
            events,
        }
    }

    fn advance_setups(&mut self, candle: Candle, events: &mut Vec<Event>) {
        let bar = self.bar_count;
        for active in &mut self.setups {
            let Some(mut setup) = *active else { continue };
            if !setup.active_at(bar, self.config.breakout_lifetime) {
                *active = None;
                continue;
            }
            let distance = setup.direction() * (candle.close - setup.trigger.price);
            let failure = if setup.confirmed_at.is_some() {
                (distance < 0.).then_some(SetupFailure::TriggerReclaimed)
            } else if distance > setup.trigger.price.abs() * self.config.breakout_buffer {
                setup.confirmed_at = Some(bar);
                events.push(setup.event(bar, SetupStage::Confirmed, None));
                *active = Some(setup);
                None
            } else if setup
                .pullback
                .is_some_and(|pivot| setup.direction() * (candle.close - pivot.price) < 0.)
            {
                Some(SetupFailure::PullbackBroken)
            } else {
                setup.touched(candle).then_some(SetupFailure::Rejected)
            };
            if let Some(reason) = failure {
                events.push(setup.event(bar, SetupStage::Failed, Some(reason)));
                *active = None;
            }
        }
    }

    fn arm_setups(&mut self, regime: Regime, close: f64) {
        let (trend, counter) = match regime {
            Regime::Uptrend => (Side::High, Side::Low),
            Regime::Downtrend => (Side::Low, Side::High),
            _ => return,
        };
        let latest = |side| self.recent.iter().rev().find(|p| p.side == side).copied();
        let (Some(extreme), Some(protected)) = (latest(trend), latest(counter)) else {
            return;
        };
        for (i, kind) in SetupKind::ALL.into_iter().enumerate() {
            if self.setups[i].is_some_and(|setup| setup.confirmed_at.is_some()) {
                continue;
            }
            let (trigger, pullback) = match kind {
                SetupKind::Continuation if extreme.bar < protected.bar => {
                    (extreme, Some(protected))
                }
                SetupKind::Continuation => continue,
                SetupKind::Reversal => (protected, None),
            };
            let key = (trigger.bar, pullback.map(|pivot| pivot.bar));
            let setup = TrendSetup {
                kind,
                trigger,
                pullback,
                armed_at: self.bar_count - 1,
                confirmed_at: None,
            };
            if !setup.crossed(close) && self.last_armed[i] != Some(key) {
                self.setups[i] = Some(setup);
                self.last_armed[i] = Some(key);
            }
        }
    }

    fn crossed_zones(&self, candle: Candle, closed: bool) -> impl Iterator<Item = (&Zone, f64)> {
        let previous = self.window.back().map(|c| c.close);
        self.zones.iter().filter_map(move |zone| {
            let (boundary, direction, price) = match zone.side {
                Side::High => (
                    zone.high,
                    1.0,
                    if closed { candle.close } else { candle.high },
                ),
                Side::Low => (
                    zone.low,
                    -1.0,
                    if closed { candle.close } else { candle.low },
                ),
            };
            let threshold = if closed {
                boundary + direction * boundary.abs() * self.config.breakout_buffer
            } else {
                boundary
            };
            let already_active = self.active.iter().any(|active| {
                active.zone.side == zone.side
                    && active.zone.low <= zone.high
                    && zone.low <= active.zone.high
            });
            (!already_active
                && previous.is_some_and(|p| direction * (p - threshold) <= 0.0)
                && direction * (price - threshold) > 0.0)
                .then_some((zone, boundary))
        })
    }

    fn rebuild_zones(&mut self) {
        self.zones.clear();
        for side in [Side::High, Side::Low] {
            let mut pivots: Vec<_> = self
                .recent
                .iter()
                .copied()
                .filter(|p| p.side == side)
                .collect();
            pivots.sort_by(|a, b| a.price.total_cmp(&b.price));
            for pivot in pivots {
                if let Some(zone) = self.zones.last_mut().filter(|zone| {
                    zone.side == side
                        && pivot.price - zone.low <= zone.low.abs() * self.config.zone_tolerance
                }) {
                    zone.high = pivot.price;
                    zone.pivots.push(pivot);
                } else {
                    self.zones.push(Zone {
                        side,
                        low: pivot.price,
                        high: pivot.price,
                        pivots: vec![pivot],
                    });
                }
            }
        }
    }

    fn regime(&self, close: f64) -> Regime {
        let comparison = |side| {
            let mut matching = self.recent.iter().rev().filter(|p| p.side == side);
            matching
                .next()
                .zip(matching.next())
                .map(|(latest, _)| latest.comparison)
        };
        match (comparison(Side::High), comparison(Side::Low)) {
            (Some(Comparison::Higher), Some(Comparison::Higher)) => Regime::Uptrend,
            (Some(Comparison::Lower), Some(Comparison::Lower)) => Regime::Downtrend,
            _ if self.zones.iter().any(|zone| {
                zone.side == Side::High && zone.pivots.len() >= 2 && zone.low >= close
            }) && self.zones.iter().any(|zone| {
                zone.side == Side::Low && zone.pivots.len() >= 2 && zone.high <= close
            }) =>
            {
                Regime::Range
            }
            _ => Regime::Undetermined,
        }
    }
}

fn event(
    kind: EventKind,
    bar: usize,
    zone: &Zone,
    boundary: f64,
    breakout_bar: Option<usize>,
) -> Event {
    Event {
        kind,
        bar,
        side: zone.side,
        boundary,
        breakout_bar,
        zone: zone.clone(),
        setup: None,
    }
}
