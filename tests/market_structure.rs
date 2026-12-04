use price_action::indicators::Candle;
use price_action::market_structure::{
    Config, EventKind, MarketStructure, Regime, SetupFailure, SetupKind, SetupStage,
};
use price_action::structure::Side;

fn candle(high: f64, low: f64, close: f64) -> Candle {
    Candle {
        open: close,
        high,
        low,
        close,
        volume: 1.0,
    }
}

fn engine() -> MarketStructure {
    MarketStructure::new(Config {
        swing_left: 1,
        swing_right: 1,
        zone_tolerance: 0.02,
        ..Config::default()
    })
    .unwrap()
}

#[test]
fn breakout_retest_and_failure_share_prior_zone() {
    let mut engine = engine();
    engine.push_closed(candle(101.0, 98.0, 100.0));
    engine.push_closed(candle(105.0, 99.0, 103.0));
    assert!(engine.zones().is_empty());
    assert!(engine.preview(candle(106.0, 101.0, 104.0)).is_empty());

    let update = engine.push_closed(candle(104.0, 100.0, 102.0));
    assert_eq!(update.swings[0].bar, 1);
    assert_eq!(update.swings[0].confirmed_at, 2);
    assert!(update.events.is_empty());

    let preview = engine.preview(candle(106.0, 101.0, 104.0));
    assert_eq!(preview[0].kind, EventKind::IntrabarCandidate);
    assert_eq!(preview[0].boundary, 105.0);
    assert_eq!(preview, engine.preview(candle(106.0, 101.0, 104.0)));
    assert!(
        engine
            .push_closed(candle(106.0, 101.0, 104.0))
            .events
            .is_empty()
    );

    let confirmed = engine.push_closed(candle(108.0, 104.0, 107.0));
    assert_eq!(confirmed.events[0].kind, EventKind::Breakout);
    let retest = engine.push_closed(candle(107.0, 105.0, 106.0));
    assert_eq!(retest.events[0].kind, EventKind::Retest);
    assert_eq!(retest.events[0].breakout_bar, Some(confirmed.bar));
    assert!(
        engine
            .push_closed(candle(107.0, 105.0, 106.0))
            .events
            .is_empty()
    );

    let failed = engine.push_closed(candle(106.0, 103.0, 104.0));
    assert_eq!(failed.events[0].kind, EventKind::Failed);
    assert_eq!(failed.events[0].zone, confirmed.events[0].zone);
}

#[test]
fn repeated_pivots_can_establish_a_range() {
    let mut engine = engine();
    let mut regime = Regime::Undetermined;
    for (high, low) in [
        (105., 96.),
        (110., 97.),
        (104., 90.),
        (109., 97.),
        (104., 91.),
        (105., 96.),
    ] {
        regime = engine.push_closed(candle(high, low, 100.0)).regime;
    }
    assert_eq!(regime, Regime::Range);
    assert_eq!(engine.zones().len(), 2);
    assert!(engine.zones().iter().all(|zone| zone.pivots.len() == 2));
}

#[test]
fn higher_confirmed_highs_and_lows_establish_an_uptrend() {
    let mut engine = engine();
    let mut regime = Regime::Undetermined;
    for (high, low) in [
        (105., 96.),
        (110., 97.),
        (104., 90.),
        (113., 98.),
        (108., 94.),
        (111., 97.),
    ] {
        regime = engine.push_closed(candle(high, low, 100.0)).regime;
    }
    assert_eq!(regime, Regime::Uptrend);
}

fn trend_sample() -> [Candle; 6] {
    [
        candle(105., 96., 102.),
        candle(110., 97., 108.),
        candle(104., 90., 98.),
        candle(113., 98., 111.),
        candle(108., 94., 100.),
        candle(111., 97., 107.),
    ]
}

#[test]
fn a_pullback_continuation_uses_only_confirmed_swings_and_tracks_invalidation() {
    let mut engine = engine();
    let bars = trend_sample();
    for bar in &bars[..5] {
        engine.push_closed(*bar);
    }
    let forming = candle(114., 102., 112.);
    let kind = |stage| EventKind::TrendSetup(SetupKind::Continuation, stage);
    assert!(
        !engine
            .preview(forming)
            .iter()
            .any(|event| event.kind == kind(SetupStage::Candidate))
    );
    assert_eq!(engine.push_closed(bars[5]).regime, Regime::Uptrend);
    let preview = engine.preview(forming);
    let candidate = preview
        .iter()
        .find(|event| event.kind == kind(SetupStage::Candidate))
        .unwrap();
    assert_eq!(candidate.boundary, 113.);
    assert_eq!(candidate.setup.unwrap().pullback.unwrap().price, 94.);
    assert_eq!(candidate.setup.unwrap().pullback.unwrap().confirmed_at, 5);
    assert_eq!(engine.preview(forming), preview);

    let confirmed = engine.push_closed(candle(115., 102., 114.));
    assert!(
        confirmed
            .events
            .iter()
            .any(|event| event.kind == kind(SetupStage::Confirmed))
    );
    let invalidated = engine.push_closed(candle(114., 105., 111.));
    let failed = invalidated
        .events
        .iter()
        .find(|event| event.kind == kind(SetupStage::Failed))
        .unwrap();
    assert_eq!(failed.breakout_bar, Some(confirmed.bar));
    assert_eq!(
        failed.setup.unwrap().failure,
        Some(SetupFailure::TriggerReclaimed)
    );
}

#[test]
fn a_reversal_requires_a_close_beyond_the_protected_swing_in_both_directions() {
    for (side, transform) in [
        (Side::Low, (|bar| bar) as fn(Candle) -> Candle),
        (
            Side::High,
            (|bar: Candle| candle(220. - bar.low, 220. - bar.high, 220. - bar.close))
                as fn(Candle) -> Candle,
        ),
    ] {
        let mut engine = engine();
        for bar in trend_sample() {
            engine.push_closed(transform(bar));
        }
        let kind = |stage| EventKind::TrendSetup(SetupKind::Reversal, stage);
        let preview = engine.preview(transform(candle(100., 92., 95.)));
        let candidate = preview
            .iter()
            .find(|event| event.kind == kind(SetupStage::Candidate))
            .unwrap();
        assert_eq!(candidate.side, side);
        assert_eq!(
            candidate.boundary,
            if side == Side::Low { 94. } else { 126. }
        );
        let rejected = engine.push_closed(transform(candle(100., 92., 95.)));
        assert!(
            !rejected
                .events
                .iter()
                .any(|event| event.kind == kind(SetupStage::Confirmed))
        );
        assert!(
            rejected
                .events
                .iter()
                .any(|event| event.kind == kind(SetupStage::Failed)
                    && event.setup.unwrap().failure == Some(SetupFailure::Rejected))
        );
    }
    let mut engine = engine();
    for bar in trend_sample() {
        engine.push_closed(bar);
    }
    let closed = engine.push_closed(candle(100., 91., 92.));
    assert!(closed.events.iter().any(|event| {
        event.kind == EventKind::TrendSetup(SetupKind::Reversal, SetupStage::Confirmed)
            && event.boundary == 94.
    }));
}
