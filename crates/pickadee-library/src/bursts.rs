//! Bursts (spec §3): frames with consecutive camera frame numbers, at most 2 s apart, at the
//! same focal length (within 1 mm). A frame that fits no burst is a one-frame burst.

pub const MAX_GAP_MS: i64 = 2_000;
pub const MAX_FOCAL_DIFF_MM: f64 = 1.0;

/// What the burst rule needs to know about a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub number: Option<u32>,
    pub captured_ms: Option<i64>,
    pub focal_mm: Option<f64>,
}

/// The camera's frame number: the digits at the end of the original name's stem.
pub fn frame_number(original_name: &str) -> Option<u32> {
    let stem = original_name.rsplit_once('.').map_or(original_name, |(stem, _)| stem);
    let digits = stem.len() - stem.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    stem[stem.len() - digits..].parse().ok()
}

/// Groups frames, given in capture order, into bursts of indices. Each frame joins the previous
/// frame's burst when it has the next number (9999 wraps to 1), was taken at most 2 s later, and
/// its focal length is within 1 mm (an unknown focal length doesn't split).
pub fn group(frames: &[Frame]) -> Vec<Vec<usize>> {
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (i, frame) in frames.iter().enumerate() {
        if i > 0 && follows(&frames[i - 1], frame) {
            groups.last_mut().expect("the previous frame has a group").push(i);
        } else {
            groups.push(vec![i]);
        }
    }
    groups
}

/// Whether `next` continues `prev`'s burst.
pub fn follows(prev: &Frame, next: &Frame) -> bool {
    let consecutive = match (prev.number, next.number) {
        (Some(a), Some(b)) => b == a + 1 || (a == 9999 && b == 1),
        _ => false,
    };
    let close = match (prev.captured_ms, next.captured_ms) {
        (Some(a), Some(b)) => (0..=MAX_GAP_MS).contains(&(b - a)),
        _ => false,
    };
    let same_focal = match (prev.focal_mm, next.focal_mm) {
        (Some(a), Some(b)) => (a - b).abs() <= MAX_FOCAL_DIFF_MM,
        _ => true,
    };
    consecutive && close && same_focal
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(number: u32, ms: i64, focal: f64) -> Frame {
        Frame { number: Some(number), captured_ms: Some(ms), focal_mm: Some(focal) }
    }

    #[test]
    fn reads_frame_numbers_from_original_names() {
        assert_eq!(frame_number("DSC03743.ARW"), Some(3743));
        assert_eq!(frame_number("DSC_4761.NEF"), Some(4761));
        assert_eq!(frame_number("_DSC0001.ARW"), Some(1));
        assert_eq!(frame_number("IMG.JPG"), None);
    }

    #[test]
    fn groups_consecutive_close_frames_at_one_focal_length() {
        let frames = [
            f(3933, 0, 600.0),
            f(3934, 120, 600.0),
            f(3935, 240, 600.5),   // within 1 mm
            f(3936, 2_800, 600.0), // 2.56 s later: new burst
            f(3937, 2_900, 600.0),
            f(3938, 3_000, 400.0), // zoomed: new burst
            f(3940, 3_100, 400.0), // number gap: new burst
        ];
        assert_eq!(group(&frames), vec![vec![0, 1, 2], vec![3, 4], vec![5], vec![6]]);
    }

    #[test]
    fn frame_numbers_wrap_after_9999_and_missing_data_splits() {
        let frames = [
            f(9998, 0, 200.0),
            f(9999, 100, 200.0),
            f(1, 200, 200.0),
            Frame { number: Some(2), captured_ms: None, focal_mm: Some(200.0) },
        ];
        assert_eq!(group(&frames), vec![vec![0, 1, 2], vec![3]]);
        let unknown_focal = [Frame { focal_mm: None, ..f(5, 0, 0.0) }, f(6, 50, 300.0)];
        assert_eq!(group(&unknown_focal), vec![vec![0, 1]]);
        assert!(group(&[]).is_empty());
    }
}
