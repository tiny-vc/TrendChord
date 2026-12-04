use std::time::{Duration, Instant};

use super::market_data::{Bar, Interval};

pub const FLASH: Duration = Duration::from_millis(360);

#[derive(Clone, Copy)]
pub struct Price {
    pub value: f64,
    pub from_trade: bool,
    pub flash: Option<(u64, Instant)>,
}

pub fn confirmed_close(previous: Option<&Bar>, incoming: &[Bar]) -> Option<u64> {
    let previous = previous.filter(|bar| !bar.closed)?;
    let index = incoming
        .binary_search_by_key(&previous.time, |bar| bar.time)
        .ok()?;
    incoming[index].closed.then_some(previous.time)
}

pub fn countdown(open: u64, interval: Interval, observed: (u64, Instant)) -> String {
    let elapsed = observed.1.elapsed().as_millis() as u64;
    format_remaining(open, interval, observed.0.saturating_add(elapsed))
}

fn format_remaining(open: u64, interval: Interval, now: u64) -> String {
    let seconds = open
        .saturating_add(interval.duration())
        .saturating_sub(now)
        .div_ceil(1000);
    if seconds == 0 {
        tr!("待确认", "Pending").into()
    } else if seconds < 3600 {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    } else {
        format!(
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use price_action::indicators::Candle;

    fn bar(time: u64, closed: bool) -> Bar {
        Bar {
            time,
            closed,
            candle: Candle {
                open: 1.,
                high: 1.,
                low: 1.,
                close: 1.,
                volume: 0.,
            },
        }
    }

    #[test]
    fn flashes_only_when_a_known_open_candle_closes() {
        assert_eq!(
            confirmed_close(Some(&bar(0, false)), &[bar(0, true), bar(60_000, false)]),
            Some(0)
        );
        assert_eq!(confirmed_close(Some(&bar(0, true)), &[bar(0, true)]), None);
        assert_eq!(
            confirmed_close(Some(&bar(0, false)), &[bar(60_000, false)]),
            None
        );
        assert_eq!(confirmed_close(None, &[bar(0, true)]), None);
    }

    #[test]
    fn countdown_waits_for_exchange_close_at_the_boundary() {
        assert_eq!(format_remaining(0, Interval::M1, 58_900), "00:02");
        assert_eq!(format_remaining(0, Interval::M1, 60_000), "待确认");
        assert_eq!(format_remaining(0, Interval::H4, 0), "04:00:00");
    }
}
