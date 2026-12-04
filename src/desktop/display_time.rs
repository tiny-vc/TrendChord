use std::cell::Cell;

use serde::{Deserialize, Serialize};
use time::{OffsetDateTime, UtcOffset};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DisplayZone(i16);

thread_local! {
    static DISPLAY_ZONE: Cell<DisplayZone> = const { Cell::new(DisplayZone(0)) };
}

impl DisplayZone {
    pub const MINUTES: std::ops::RangeInclusive<i16> = -720..=840;

    pub fn from_minutes(minutes: i16) -> Self {
        Self((minutes.clamp(*Self::MINUTES.start(), *Self::MINUTES.end()) / 15) * 15)
    }

    pub fn adjusted(self, delta: i16) -> Self {
        Self::from_minutes(self.0.saturating_add(delta))
    }

    pub fn install(self) {
        DISPLAY_ZONE.set(self);
    }

    pub fn label(self) -> String {
        if self.0 == 0 {
            return "UTC".into();
        }
        let sign = if self.0 < 0 { '-' } else { '+' };
        let minutes = self.0.abs();
        format!("UTC{sign}{:02}:{:02}", minutes / 60, minutes % 60)
    }

    fn datetime(self, unix_ms: u64) -> Option<OffsetDateTime> {
        let offset = UtcOffset::from_whole_seconds(i32::from(self.0) * 60).ok()?;
        OffsetDateTime::from_unix_timestamp((unix_ms / 1000) as i64)
            .ok()
            .and_then(|time| time.checked_to_offset(offset))
    }

    fn clock(self, unix_ms: u64, seconds: bool) -> String {
        let Some(time) = self.datetime(unix_ms) else {
            return "—".into();
        };
        let (h, m, s) = time.to_hms();
        if seconds {
            format!("{h:02}:{m:02}:{s:02}")
        } else {
            format!("{h:02}:{m:02}")
        }
    }
}

pub fn zone_label() -> String {
    DISPLAY_ZONE.with(|zone| zone.get().label())
}

pub fn display_clock(time: u64, seconds: bool) -> String {
    DISPLAY_ZONE.with(|zone| zone.get().clock(time, seconds))
}

pub fn display_date(time: u64) -> Option<time::Date> {
    DISPLAY_ZONE.with(|zone| zone.get().datetime(time).map(OffsetDateTime::date))
}

pub fn date_label(time: u64) -> String {
    display_date(time).map_or_else(
        || "—".into(),
        |date| format!("{:02}/{:02}", u8::from(date.month()), date.day()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offsets_move_clock_and_date_together() {
        let east = DisplayZone::from_minutes(345);
        let west = DisplayZone::from_minutes(-210);
        assert_eq!(east.label(), "UTC+05:45");
        assert_eq!(west.label(), "UTC-03:30");
        assert_eq!(east.clock(80_999_000, true), "04:14:59");
        assert_eq!(east.datetime(80_999_000).unwrap().day(), 2);
        assert_eq!(west.clock(60_000, false), "20:31");
        assert_eq!(west.datetime(60_000).unwrap().day(), 31);
        assert_eq!(east.adjusted(1000).label(), "UTC+14:00");
    }
}
