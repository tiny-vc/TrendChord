use std::{
    sync::Arc,
    time::{Duration, Instant},
};

use price_action::{indicators::Candle, order_flow::Aggressor};

use super::{
    depth_feed::{self, Frame},
    market_data::{Bar, Interval},
    perpetual_feed::{self, Data, Liquidation},
    trade_feed::{Print, Tape},
};

const BREAKOUT_CLOSE: u64 = perpetual_feed::DEMO_START;
pub(super) const START: u64 = BREAKOUT_CLOSE - 1_000;
pub(super) const BOUNDARY: f64 = 67_142.;
const INTERVAL: Interval = Interval::M5;

pub(super) struct Replay {
    book_start: Instant,
    book: Vec<Arc<Frame>>,
    history: Vec<Print>,
    trades: Vec<Print>,
    liquidations: Vec<Liquidation>,
}

pub(super) struct Sample {
    pub book: Arc<Frame>,
    pub bars: Vec<Bar>,
    pub tape: Tape,
    pub perpetual: Data,
}

impl Replay {
    pub fn new(through: u8) -> Self {
        let book_start = Instant::now();
        let book = Frame::dense_heat_replay(book_start, START, through, 90);
        let history = trade_history();
        let mut trades = Vec::with_capacity(book.len());
        let mut liquidations = Vec::new();
        let mut previous_mid = midpoint(&book[0]);
        for frame in &book {
            let mid = midpoint(frame);
            let side = if mid >= previous_mid {
                Aggressor::Buy
            } else {
                Aggressor::Sell
            };
            previous_mid = mid;
            let level = match side {
                Aggressor::Buy => frame.asks[0],
                Aggressor::Sell => frame.bids[0],
            };
            let price = depth_feed::quote_price(level.price_ticks as f64);
            let forced_quantity = match frame.time - START {
                1_000 => 1.15,
                4_000 => 1.61,
                7_000 => 2.56,
                _ => 0.,
            };
            if forced_quantity > 0. {
                liquidations.push(Liquidation {
                    time: frame.time,
                    long: side == Aggressor::Sell,
                    average: price,
                    filled: forced_quantity,
                });
            }
            trades.push(Print::fixture(
                (history.len() + trades.len()) as u64,
                frame.time,
                price,
                0.13 + forced_quantity,
                side,
            ));
        }
        Self {
            book_start,
            book,
            history,
            trades,
            liquidations,
        }
    }

    pub fn book_clock(&self, elapsed: Duration) -> Instant {
        self.book_start + elapsed
    }

    pub fn sample(&self, tick: usize, started: Instant) -> Sample {
        let book = self.book[tick].clone();
        let trades = &self.trades[..=tick];
        let mut bars = Vec::new();
        for &trade in self.history.iter().chain(trades) {
            add_to_candles(&mut bars, trade);
        }
        if let Some(bar) = bars.last_mut() {
            bar.closed = false;
        }
        let tape = Tape::from_replay_trades(
            self.history
                .iter()
                .map(|&trade| (trade, started, false))
                .chain(trades.iter().map(|&trade| {
                    let received = started + Duration::from_millis(trade.time - START);
                    (trade, received, true)
                })),
        );
        let perpetual = Data::from_replay(
            START,
            started,
            book.time,
            midpoint(&book),
            self.liquidations
                .iter()
                .copied()
                .take_while(|order| order.time <= book.time),
        );
        Sample {
            book,
            bars,
            tape,
            perpetual,
        }
    }
}

impl Sample {
    pub fn breakout_bar(&self) -> Option<(usize, &Bar)> {
        let index = self.bars.len().checked_sub(2)?;
        let bar = &self.bars[index];
        (bar.time + INTERVAL.duration() == BREAKOUT_CLOSE
            && bar.closed
            && bar.candle.close > BOUNDARY)
            .then_some((index, bar))
    }
}

fn midpoint(book: &Frame) -> f64 {
    let ticks = book.bids[0].price_ticks + book.asks[0].price_ticks;
    depth_feed::quote_price(ticks as f64 / 2.)
}

fn trade_history() -> Vec<Print> {
    let closes = [
        67_006., 66_983., 67_022., 67_010., 67_054., 67_031., 67_063., 67_091., 67_062., 67_027.,
        67_008., 67_070., 67_111., 67_064., 67_096., 67_127., 67_101., 67_126., 67_081., 67_115.,
        67_129., 67_117., 67_132., 67_136.,
    ];
    let period = INTERVAL.duration();
    let first = BREAKOUT_CLOSE - closes.len() as u64 * period;
    let mut history = Vec::new();
    let mut open = 67_018.;
    for (index, close) in closes.into_iter().enumerate() {
        let time = first + index as u64 * period;
        let start_price = open;
        for trade in 0..12 {
            let progress = f64::from(trade) / 11.;
            let offset = if trade == 0 || trade == 11 {
                0.
            } else {
                f64::from((trade * 17 + index as i32 * 19) % 25 - 12)
            };
            let price = (start_price + (close - start_price) * progress + offset)
                .min(BOUNDARY)
                .round();
            history.push(Print::fixture(
                history.len() as u64,
                time + trade as u64 * period / 12,
                price,
                f64::from(6 + (trade * 13 + index as i32 * 3) % 30) / 100.,
                if price >= open {
                    Aggressor::Buy
                } else {
                    Aggressor::Sell
                },
            ));
            open = price;
        }
    }
    history
}

fn add_to_candles(bars: &mut Vec<Bar>, trade: Print) {
    let time = trade.bar_time(INTERVAL);
    if let Some(last) = bars.last_mut().filter(|bar| bar.time == time) {
        last.candle.high = last.candle.high.max(trade.price);
        last.candle.low = last.candle.low.min(trade.price);
        last.candle.close = trade.price;
        last.candle.volume += trade.quantity;
    } else {
        bars.push(Bar {
            time,
            closed: true,
            candle: Candle {
                open: trade.price,
                high: trade.price,
                low: trade.price,
                close: trade.price,
                volume: trade.quantity,
            },
        });
    }
}

#[test]
fn four_panels_share_trade_prices_and_the_five_minute_close() {
    use super::preview::FRAME_MS;

    let started = Instant::now();
    let replay = Replay::new((perpetual_feed::DEMO_WINDOW_MS / FRAME_MS) as u8);
    let trigger = (1_000 / FRAME_MS) as usize;
    let before = replay.sample(trigger - 1, started);
    let frame = replay.sample(trigger, started);
    assert!(before.breakout_bar().is_none());
    assert!(before.perpetual.liquidations.is_empty());
    let (_, closed) = frame
        .breakout_bar()
        .expect("a candle closes above the boundary");
    assert_eq!(closed.candle.close, before.tape.last_price.unwrap());
    assert_eq!(closed.time + INTERVAL.duration(), BREAKOUT_CLOSE);
    let open = frame.bars.last().unwrap();
    let liquidation = frame.perpetual.liquidations.back().unwrap().order;
    assert!(!open.closed);
    assert!(!liquidation.long);
    assert_eq!(open.time, frame.book.time);
    assert_eq!(frame.book.time, frame.tape.newest);
    assert_eq!(frame.tape.newest, liquidation.time);
    assert_eq!(frame.tape.last_price, Some(liquidation.average));
    assert_eq!(open.candle.close, liquidation.average);
    let footprint = frame
        .tape
        .footprints(10 * super::instruments::PRICE_SCALE, INTERVAL);
    assert_eq!(footprint.times.last(), Some(&open.time));
    assert_eq!(
        footprint.bars.last().unwrap().totals().total(),
        open.candle.volume
    );
    assert_eq!(frame.perpetual.mark.unwrap().price, midpoint(&frame.book));
    let received = started + Duration::from_secs(1);
    assert_eq!(frame.tape.impacts(1., received).count(), 1);
    assert_eq!(frame.perpetual.impacts(received).count(), 1);
    assert_eq!(frame.book.last_change.unwrap().time, frame.book.time);
    let final_frame = replay.sample(
        (perpetual_feed::DEMO_WINDOW_MS / FRAME_MS) as usize,
        started,
    );
    assert_eq!(
        final_frame.tape.newest,
        START + perpetual_feed::DEMO_WINDOW_MS
    );
    assert_eq!(final_frame.perpetual.liquidations.len(), 3);
}
