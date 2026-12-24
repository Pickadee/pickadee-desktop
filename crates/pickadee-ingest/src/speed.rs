//! The import's transfer speed (plan import-speed): how fast the card copies, and when it
//! is slow, which side holds it back. The copier times its card reads and its library work (writes,
//! the fsync and the read-back) separately; `SpeedMeter` keeps the last few seconds of those
//! timings, and `speed_tag` and `slow_side` qualify the result. MB is 1,000,000 bytes, as the UI
//! shows GB.
//!
//! The card's own speed comes from each file's first read only. While the copier writes a
//! chunk to the library, Windows goes on reading the card ahead in the background, so the next read
//! is often served from RAM: a stopwatch around every read saw a camera on USB at 40 to 107 MB/s
//! when it read at 38 MB/s, and blamed the library for an import the card held back. A file's first
//! read can't have been read ahead.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use crate::volumes::UsbLink;

pub const MB: f64 = 1_000_000.0;
/// The meter's memory: the speed is over the last five seconds.
pub const WINDOW: Duration = Duration::from_secs(5);
/// No speed until this much of the copy has run, so the first file doesn't flash a wild number.
pub const WARMUP: Duration = Duration::from_secs(2);
/// Slow under 50 MB/s, Medium 50 to under 150, Fast 150 and over.
pub const SLOW_BELOW: f64 = 50.0;
pub const FAST_FROM: f64 = 150.0;
/// A side is the slow one when its MB/s is below this share of the other side's.
pub const CLEARLY: f64 = 0.75;
/// The card's speed is over its last few first reads (a long video has only one).
pub const COLD_KEEP: usize = 8;

/// Time spent on each side for `bytes` copied: reading the card, and the library's writes, fsync
/// and read-back. The fsync and the read-back come with 0 bytes: they are more library time for
/// bytes already counted.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timing {
    pub bytes: u64,
    pub card: Duration,
    pub library: Duration,
    /// `card` is a file's first read (with its open): nothing was read ahead, it is the card's real
    /// speed. Later reads may come from what the OS read ahead while the library was busy.
    pub cold: bool,
}

/// The speed over the meter's window: overall (bytes over wall time) and per side: the library's
/// bytes over the time spent on it, the card's from its last first reads (`COLD_KEEP`). None when
/// nothing was copied in the window or that side took no measurable time.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub mbs: f64,
    pub card_mbs: Option<f64>,
    pub library_mbs: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct SpeedMeter {
    window: Duration,
    warmup: Duration,
    since: Option<Instant>,
    samples: VecDeque<(Instant, Timing)>,
    /// The last first reads of a file: bytes and card time.
    cold: VecDeque<(u64, Duration)>,
}

impl Default for SpeedMeter {
    fn default() -> Self {
        SpeedMeter::new(WINDOW, WARMUP)
    }
}

impl SpeedMeter {
    pub fn new(window: Duration, warmup: Duration) -> SpeedMeter {
        SpeedMeter { window, warmup, since: None, samples: VecDeque::new(), cold: VecDeque::new() }
    }

    /// The copy starts (or goes on) at `now`: the first call starts the wall clock.
    pub fn begin(&mut self, now: Instant) {
        self.since.get_or_insert(now);
    }

    /// `t` was measured, ending at `now`.
    pub fn add(&mut self, now: Instant, t: Timing) {
        self.begin(now.checked_sub(t.card + t.library).unwrap_or(now));
        if t.cold && t.bytes > 0 {
            self.cold.push_back((t.bytes, t.card));
            if self.cold.len() > COLD_KEEP {
                self.cold.pop_front();
            }
        }
        self.samples.push_back((now, t));
        self.forget(now);
    }

    /// Drops the samples older than the window.
    fn forget(&mut self, now: Instant) {
        while self.samples.front().is_some_and(|(at, _)| now.saturating_duration_since(*at) >= self.window) {
            self.samples.pop_front();
        }
    }

    /// The speed at `now`, or None until the warm-up has passed.
    pub fn reading(&mut self, now: Instant) -> Option<Reading> {
        let elapsed = now.saturating_duration_since(self.since?);
        if elapsed < self.warmup {
            return None;
        }
        self.forget(now);
        let span = elapsed.min(self.window).as_secs_f64();
        let (mut bytes, mut library) = (0u64, Duration::ZERO);
        for (_, t) in &self.samples {
            bytes += t.bytes;
            library += t.library;
        }
        let rate = |b: u64, d: Duration| (bytes > 0 && b > 0 && !d.is_zero()).then(|| b as f64 / MB / d.as_secs_f64());
        let (cold_bytes, cold_card) = self.cold.iter().fold((0u64, Duration::ZERO), |(b, d), (cb, cd)| (b + cb, d + *cd));
        Some(Reading {
            mbs: bytes as f64 / MB / span,
            card_mbs: rate(cold_bytes, cold_card),
            library_mbs: rate(bytes, library),
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpeedTag {
    Fast,
    Medium,
    Slow,
}

impl SpeedTag {
    pub fn as_str(self) -> &'static str {
        match self {
            SpeedTag::Fast => "fast",
            SpeedTag::Medium => "medium",
            SpeedTag::Slow => "slow",
        }
    }
}

/// What holds a slow import back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlowSide {
    /// The card reader is linked at USB 2 speed.
    Usb2,
    Card,
    Library,
}

impl SlowSide {
    pub fn as_str(self) -> &'static str {
        match self {
            SlowSide::Usb2 => "usb2",
            SlowSide::Card => "card",
            SlowSide::Library => "library",
        }
    }
}

pub fn speed_tag(mbs: f64) -> SpeedTag {
    if mbs < SLOW_BELOW {
        SpeedTag::Slow
    } else if mbs < FAST_FROM {
        SpeedTag::Medium
    } else {
        SpeedTag::Fast
    }
}

/// Under this the copy is stalled rather than slow: no side is named.
pub const STALLED_BELOW: f64 = 1.0;

/// Only for a Slow speed (and not a stall): the library when its MB/s is clearly below the card's
/// (a USB 2 reader isn't the limit then), else the reader on a USB 2 port, else the card when its
/// MB/s is clearly below the library's, else None (it can't be told).
pub fn slow_side(mbs: f64, card_mbs: Option<f64>, library_mbs: Option<f64>, usb: UsbLink) -> Option<SlowSide> {
    if speed_tag(mbs) != SpeedTag::Slow || mbs < STALLED_BELOW {
        return None;
    }
    let clearly_below = |a: Option<f64>, b: Option<f64>| matches!((a, b), (Some(a), Some(b)) if a < CLEARLY * b);
    if clearly_below(library_mbs, card_mbs) {
        Some(SlowSide::Library)
    } else if usb == UsbLink::Usb2 {
        Some(SlowSide::Usb2)
    } else if clearly_below(card_mbs, library_mbs) {
        Some(SlowSide::Card)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Duration = Duration::from_secs(1);
    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn tags_at_the_thresholds() {
        assert_eq!(speed_tag(0.0), SpeedTag::Slow);
        assert_eq!(speed_tag(49.9), SpeedTag::Slow);
        assert_eq!(speed_tag(50.0), SpeedTag::Medium);
        assert_eq!(speed_tag(149.9), SpeedTag::Medium);
        assert_eq!(speed_tag(150.0), SpeedTag::Fast);
        assert_eq!(speed_tag(900.0), SpeedTag::Fast);
    }

    #[test]
    fn a_side_is_named_only_when_slow() {
        // Medium and Fast name nothing, even on USB 2 or with one side far behind.
        for mbs in [50.0, 149.9, 150.0] {
            assert_eq!(slow_side(mbs, Some(10.0), Some(400.0), UsbLink::Usb2), None, "{mbs}");
            assert_eq!(slow_side(mbs, Some(10.0), Some(400.0), UsbLink::Usb3OrFaster), None, "{mbs}");
        }
        assert_eq!(slow_side(49.9, Some(30.0), Some(400.0), UsbLink::Usb3OrFaster), Some(SlowSide::Card));
    }

    #[test]
    fn usb2_wins_over_the_card_and_an_unclear_split() {
        assert_eq!(slow_side(32.0, Some(35.0), Some(200.0), UsbLink::Usb2), Some(SlowSide::Usb2));
        assert_eq!(slow_side(32.0, Some(60.0), Some(60.0), UsbLink::Usb2), Some(SlowSide::Usb2));
        assert_eq!(slow_side(32.0, None, None, UsbLink::Usb2), Some(SlowSide::Usb2));
        assert_eq!(slow_side(32.0, Some(200.0), None, UsbLink::Usb2), Some(SlowSide::Usb2));
    }

    #[test]
    fn a_clearly_slower_library_wins_over_usb2() {
        // The reader is on USB 2, but the library is what holds the copy back.
        assert_eq!(slow_side(32.0, Some(200.0), Some(35.0), UsbLink::Usb2), Some(SlowSide::Library));
        assert_eq!(slow_side(30.0, Some(100.0), Some(74.9), UsbLink::Usb2), Some(SlowSide::Library));
        assert_eq!(slow_side(30.0, Some(100.0), Some(75.0), UsbLink::Usb2), Some(SlowSide::Usb2));
    }

    #[test]
    fn a_stall_names_no_side() {
        // Under 1 MB/s the copy is stalled, not slow: neither USB 2 nor a side is to blame.
        for usb in [UsbLink::Usb2, UsbLink::Usb3OrFaster, UsbLink::Unknown] {
            assert_eq!(slow_side(0.0, None, None, usb), None);
            assert_eq!(slow_side(0.99, Some(1.0), Some(400.0), usb), None);
            assert_eq!(slow_side(0.99, Some(400.0), Some(1.0), usb), None);
        }
        assert_eq!(slow_side(1.0, Some(1.0), Some(400.0), UsbLink::Unknown), Some(SlowSide::Card));
    }

    #[test]
    fn a_stall_inside_the_window_brings_the_speed_down() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        // 100 MB/s for two seconds, then nothing: the reading falls while those samples are still in
        // the 5 s window, and the sides keep their rates (the time they spent is still measured).
        m.add(t0 + S, Timing { bytes: 100_000_000, card: 500 * MS, library: 400 * MS, cold: true });
        m.add(t0 + 2 * S, Timing { bytes: 100_000_000, card: 500 * MS, library: 400 * MS, cold: true });
        let r = m.reading(t0 + 2 * S).unwrap();
        assert!((r.mbs - 100.0).abs() < 1e-9, "{r:?}");
        let r = m.reading(t0 + 4 * S).unwrap();
        assert!((r.mbs - 50.0).abs() < 1e-9, "{r:?}");
        assert!((r.card_mbs.unwrap() - 200.0).abs() < 1e-9, "{r:?}");
        let r = m.reading(t0 + 6 * S + 500 * MS).unwrap();
        assert!((r.mbs - 20.0).abs() < 1e-9, "only the second sample is left: {r:?}");
        assert_eq!(slow_side(r.mbs, r.card_mbs, r.library_mbs, UsbLink::Usb2), Some(SlowSide::Usb2));
    }

    #[test]
    fn the_clearly_slower_side_is_named() {
        for usb in [UsbLink::Usb3OrFaster, UsbLink::NotUsb, UsbLink::Unknown] {
            assert_eq!(slow_side(24.0, Some(26.0), Some(180.0), usb), Some(SlowSide::Card));
            assert_eq!(slow_side(41.0, Some(90.0), Some(45.0), usb), Some(SlowSide::Library));
        }
        // Below 0.75× is clearly lower; at 0.75× or above it can't be told.
        assert_eq!(slow_side(30.0, Some(74.9), Some(100.0), UsbLink::Unknown), Some(SlowSide::Card));
        assert_eq!(slow_side(30.0, Some(75.0), Some(100.0), UsbLink::Unknown), None);
        assert_eq!(slow_side(30.0, Some(100.0), Some(75.0), UsbLink::Unknown), None);
        assert_eq!(slow_side(30.0, Some(60.0), Some(60.0), UsbLink::Unknown), None);
        // A side without a measure can't be compared.
        assert_eq!(slow_side(30.0, None, Some(100.0), UsbLink::Unknown), None);
        assert_eq!(slow_side(30.0, Some(10.0), None, UsbLink::Unknown), None);
    }

    #[test]
    fn nothing_until_the_warm_up() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        assert_eq!(m.reading(t0), None, "not begun");
        m.begin(t0);
        m.add(t0 + S, Timing { bytes: 100_000_000, card: 500 * MS, library: 500 * MS, cold: true });
        assert_eq!(m.reading(t0 + S), None);
        assert_eq!(m.reading(t0 + 1999 * MS), None);
        assert!(m.reading(t0 + 2 * S).is_some());
    }

    #[test]
    fn overall_and_per_side_rates() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        // Four seconds: 86 MB each second, the card 0.4 s of it and the library 0.6 s.
        for i in 1..=4 {
            m.add(t0 + i * S, Timing { bytes: 86_000_000, card: 400 * MS, library: 600 * MS, cold: true });
        }
        let r = m.reading(t0 + 4 * S).unwrap();
        assert!((r.mbs - 86.0).abs() < 1e-9, "{r:?}");
        assert!((r.card_mbs.unwrap() - 215.0).abs() < 1e-9, "{r:?}");
        assert!((r.library_mbs.unwrap() - 86.0 / 0.6).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn the_fsync_and_read_back_count_as_library_time() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        m.add(t0 + S, Timing { bytes: 40_000_000, card: 200 * MS, library: 200 * MS, cold: true });
        m.add(t0 + 2 * S, Timing { bytes: 0, card: Duration::ZERO, library: 200 * MS, cold: false });
        let r = m.reading(t0 + 2 * S).unwrap();
        assert!((r.mbs - 20.0).abs() < 1e-9);
        assert!((r.card_mbs.unwrap() - 200.0).abs() < 1e-9);
        assert!((r.library_mbs.unwrap() - 100.0).abs() < 1e-9);
    }

    #[test]
    fn only_the_last_five_seconds_count() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        // Fast for 10 s, then slow for 5 s: the reading is the slow one. The card's rate is over its
        // last eight first reads: three fast, five slow.
        for i in 1..=10 {
            m.add(t0 + i * S, Timing { bytes: 200_000_000, card: 500 * MS, library: 400 * MS, cold: true });
        }
        for i in 11..=15 {
            m.add(t0 + i * S, Timing { bytes: 30_000_000, card: 900 * MS, library: 100 * MS, cold: true });
        }
        let r = m.reading(t0 + 15 * S).unwrap();
        assert!((r.mbs - 30.0).abs() < 1e-9, "{r:?}");
        let card = (3.0 * 200.0 + 5.0 * 30.0) / (3.0 * 0.5 + 5.0 * 0.9);
        assert!((r.card_mbs.unwrap() - card).abs() < 1e-9, "{r:?}");
        assert!((r.library_mbs.unwrap() - 300.0).abs() < 1e-9, "{r:?}");
    }

    /// One 45 MB raw as the copier times it with Windows reading the card ahead: the first 8 MB read
    /// at the card's real speed, the other 37 MB mostly from RAM, filled while the library wrote.
    fn raw_read_ahead(card_mbs: f64, library: Duration) -> [Timing; 2] {
        let first = 8_000_000u64;
        [
            Timing { bytes: first, card: Duration::from_secs_f64(first as f64 / MB / card_mbs), library: library / 5, cold: true },
            Timing { bytes: 37_000_000, card: 120 * MS, library: library * 4 / 5, cold: false },
        ]
    }

    /// The import of 2026-12-05, as measured: a camera on USB reading at 38.5 MB/s, the
    /// library on a NAS.
    fn import_of_2026_12_05(library: Duration) -> Reading {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        let per_file = Duration::from_secs_f64(45.0 / 38.5) + library / 2;
        for i in 1..=6 {
            for t in raw_read_ahead(38.5, library) {
                m.add(t0 + per_file * i, t);
            }
        }
        m.reading(t0 + per_file * 6).unwrap()
    }

    #[test]
    fn card_time_hidden_by_read_ahead_doesnt_blame_the_library() {
        // On the wired link (about 107 MB/s each way) a 45 MB raw's write and read-back take 0.84 s:
        // the library copies at 53 MB/s and the card, at 38.5, holds the import back.
        let r = import_of_2026_12_05(840 * MS);
        assert_eq!(speed_tag(r.mbs), SpeedTag::Slow, "{r:?}");
        assert!((r.card_mbs.unwrap() - 38.5).abs() < 1e-6, "the card's real speed: {r:?}");
        assert_eq!(slow_side(r.mbs, r.card_mbs, r.library_mbs, UsbLink::Usb3OrFaster), Some(SlowSide::Card));
        // Timed over every read, the card looked 137 MB/s and the library was named instead.
        let all_reads = 45.0 / (8.0 / 38.5 + 0.12);
        assert!(all_reads > 130.0);
        assert_eq!(slow_side(r.mbs, Some(all_reads), r.library_mbs, UsbLink::Usb3OrFaster), Some(SlowSide::Library));

        // Over the Wi-Fi it was on that day (writes about 47 MB/s, read-back shared with the other
        // reads of the library), the library takes 1.5 s a raw, 30 MB/s: the two sides are alike and
        // neither is named.
        let r = import_of_2026_12_05(1500 * MS);
        assert!((r.library_mbs.unwrap() - 30.0).abs() < 1e-6, "{r:?}");
        assert_eq!(slow_side(r.mbs, r.card_mbs, r.library_mbs, UsbLink::Usb3OrFaster), None);
    }

    #[test]
    fn a_long_file_keeps_the_card_speed_of_its_first_read() {
        // A 4 GB clip has one first read, then minutes of reads helped by read-ahead.
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        m.add(t0 + 200 * MS, Timing { bytes: 8_000_000, card: 200 * MS, library: 80 * MS, cold: true });
        for i in 1..=100 {
            m.add(t0 + i * S, Timing { bytes: 40_000_000, card: 100 * MS, library: 900 * MS, cold: false });
        }
        let r = m.reading(t0 + 100 * S).unwrap();
        assert!((r.card_mbs.unwrap() - 40.0).abs() < 1e-9, "{r:?}");
        assert!((r.library_mbs.unwrap() - 40.0 / 0.9).abs() < 1e-9, "{r:?}");
    }

    #[test]
    fn a_stalled_copy_reads_zero() {
        let t0 = Instant::now();
        let mut m = SpeedMeter::default();
        m.begin(t0);
        m.add(t0 + S, Timing { bytes: 50_000_000, card: 500 * MS, library: 500 * MS, cold: true });
        let r = m.reading(t0 + 10 * S).unwrap();
        assert_eq!(r, Reading { mbs: 0.0, card_mbs: None, library_mbs: None });
    }
}
