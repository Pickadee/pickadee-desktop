//! Median and 95th percentile of benchmark timings.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Summary {
    pub median: f64,
    /// Nearest-rank 95th percentile.
    pub p95: f64,
}

pub fn summary(values: &[f64]) -> Option<Summary> {
    if values.is_empty() {
        return None;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let median = if n % 2 == 1 { v[n / 2] } else { (v[n / 2 - 1] + v[n / 2]) / 2.0 };
    let rank = ((0.95 * n as f64).ceil() as usize).clamp(1, n);
    Some(Summary { median, p95: v[rank - 1] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summarises_timings() {
        assert_eq!(summary(&[]), None);
        assert_eq!(summary(&[5.0]), Some(Summary { median: 5.0, p95: 5.0 }));
        assert_eq!(summary(&[4.0, 1.0, 3.0, 2.0]), Some(Summary { median: 2.5, p95: 4.0 }));
        let twenty: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(summary(&twenty), Some(Summary { median: 10.5, p95: 19.0 }));
    }
}
