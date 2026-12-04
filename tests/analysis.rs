use std::num::NonZeroU64;

use price_action::indicators::{Candle, atr, ema, rsi};
use price_action::order_flow::{
    Aggressor, ExecutedVolume, Footprint, Level, Trade, cumulative_delta, depth_metrics,
};
use price_action::structure::{Side, swings};

#[test]
fn indicator_warmup_aligns_with_input() {
    assert_eq!(ema(&[1.0, 2.0, 3.0], 2), [None, Some(1.5), Some(2.5)]);
    assert_eq!(rsi(&[1.0, 2.0, 3.0], 2), [None, None, Some(100.0)]);
    assert_eq!(rsi(&[1.0, 1.0], 1), [None, Some(50.0)]);
    assert!(rsi(&[], 0).is_empty());
}

#[test]
fn pivot_needs_a_closed_bar_on_its_right() {
    let candles = [2.0, 5.0, 3.0].map(|high| Candle {
        open: 1.0,
        high,
        low: 1.0,
        close: 1.0,
        volume: 1.0,
    });
    assert!(swings(&candles[..2], 1, 1).is_empty());
    let confirmed = swings(&candles, 1, 1);
    assert_eq!(confirmed.len(), 1);
    assert_eq!(confirmed[0].side, Side::High);
    assert_eq!((confirmed[0].bar, confirmed[0].confirmed_at), (1, 2));
    assert_eq!(atr(&candles, 2), [None, Some(2.5), Some(2.25)]);
}

#[test]
fn footprint_keeps_aggressor_side_and_price_buckets() {
    let mut footprint = Footprint::new(NonZeroU64::new(10).unwrap());
    for (price_ticks, quantity, aggressor) in [
        (101, 3.0, Aggressor::Buy),
        (109, 1.0, Aggressor::Sell),
        (111, 4.0, Aggressor::Sell),
    ] {
        assert!(footprint.apply(Trade {
            price_ticks,
            quantity,
            aggressor
        }));
    }
    assert_eq!(
        footprint.levels()[&100],
        ExecutedVolume {
            buy: 3.0,
            sell: 1.0
        }
    );
    assert_eq!(footprint.point_of_control(), Some(100));
    assert_eq!(footprint.vwap_ticks(), Some(107.0));
    assert_eq!(
        cumulative_delta(&[footprint.levels()[&100], footprint.levels()[&110]]),
        [2.0, -2.0]
    );
}

#[test]
fn order_book_uses_opposite_price_weight_for_microprice() {
    let bids = [Level {
        price_ticks: 100,
        quantity: 3.0,
    }];
    let asks = [Level {
        price_ticks: 104,
        quantity: 1.0,
    }];
    let levels = NonZeroU64::new(1).unwrap();
    let metrics = depth_metrics(&bids, &asks, levels).unwrap();
    assert_eq!(metrics.microprice_ticks, 103.0);
    assert_eq!(metrics.depth_imbalance, 0.5);
    assert!(depth_metrics(&asks, &bids, levels).is_none());
}

#[test]
fn volume_profile_value_area_expands_from_poc_and_retains_empty_prices() {
    let mut profile = Footprint::new(NonZeroU64::new(10).unwrap());
    for (price_ticks, quantity) in [(80, 2.), (100, 7.), (130, 5.), (160, 2.)] {
        assert!(profile.apply(Trade {
            price_ticks,
            quantity,
            aggressor: Aggressor::Buy
        }));
    }
    let area = profile.value_area(0.7).unwrap();
    assert_eq!(profile.point_of_control(), Some(100));
    assert_eq!((area.low_bucket, area.high_bucket), (100, 130));
    assert_eq!(area.share, 0.75);
    assert!(profile.value_area(f64::NAN).is_none());
    assert!(
        Footprint::new(NonZeroU64::new(10).unwrap())
            .value_area(0.7)
            .is_none()
    );
}

#[test]
fn footprint_marks_stacks_without_crossing_missing_or_zero_opposing_buckets() {
    let mut book = Footprint::new(NonZeroU64::new(10).unwrap());
    for (price_ticks, buy, sell) in [
        (100, 0., 1.),
        (110, 3., 1.),
        (120, 4., 1.),
        (130, 5., 0.),
        (140, 9., 0.),
        (160, 9., 0.),
        (210, 0., 7.),
        (220, 2., 0.),
    ] {
        for (aggressor, quantity) in [(Aggressor::Buy, buy), (Aggressor::Sell, sell)] {
            book.apply(Trade {
                price_ticks,
                quantity,
                aggressor,
            });
        }
    }
    let buying = book.diagonal_imbalances(Aggressor::Buy, 3., 300.);
    assert_eq!(buying.keys().copied().collect::<Vec<_>>(), [110, 120, 130]);
    assert!(buying.values().all(|mark| mark.stacked));
    assert_eq!(buying[&110].ratio, 3.);
    let buying_with_floor = book.diagonal_imbalances(Aggressor::Buy, 3., 400.);
    assert!(buying_with_floor.values().all(|mark| !mark.stacked));
    let selling = book.diagonal_imbalances(Aggressor::Sell, 3., 300.);
    assert_eq!(selling.keys().copied().collect::<Vec<_>>(), [210]);
    assert_eq!(selling[&210].ratio, 3.5);
}
