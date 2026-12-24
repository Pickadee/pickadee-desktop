//! Shoot days (spec §3): 04:00 to 03:59 the next morning, in the camera's local time, as in Bursty.

use chrono::{Duration, NaiveDate, NaiveDateTime};

pub const DAY_START_HOURS: i64 = 4;

pub fn shoot_day(local: NaiveDateTime) -> NaiveDate {
    (local - Duration::hours(DAY_START_HOURS)).date()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").unwrap()
    }

    #[test]
    fn night_frames_belong_to_the_previous_day() {
        assert_eq!(shoot_day(t("2026-05-23 09:43:05")).to_string(), "2026-05-23");
        assert_eq!(shoot_day(t("2026-05-24 02:10:00")).to_string(), "2026-05-23");
        assert_eq!(shoot_day(t("2026-05-24 03:59:59")).to_string(), "2026-05-23");
        assert_eq!(shoot_day(t("2026-05-24 04:00:00")).to_string(), "2026-05-24");
    }
}
