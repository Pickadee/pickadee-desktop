//! Statistics for the eval tool.

/// The probability that a random positive scores above a random negative, ties counting half
/// (the area under the ROC curve). None when either side is empty.
pub fn auc(positives: &[f64], negatives: &[f64]) -> Option<f64> {
    if positives.is_empty() || negatives.is_empty() {
        return None;
    }
    let mut won = 0.0;
    for p in positives {
        for n in negatives {
            won += if p > n {
                1.0
            } else if p == n {
                0.5
            } else {
                0.0
            };
        }
    }
    Some(won / (positives.len() * negatives.len()) as f64)
}

/// For "reject when value < threshold": the highest threshold that leaves at most `allowed`
/// keepers below it, which is the (allowed+1)-th lowest keeper value.
pub fn safe_threshold(keepers: &[f64], allowed: usize) -> Option<f64> {
    let mut v = keepers.to_vec();
    v.sort_by(f64::total_cmp);
    v.get(allowed).copied()
}

/// How many values fall below the threshold.
pub fn caught(values: &[f64], threshold: f64) -> usize {
    values.iter().filter(|v| **v < threshold).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auc_counts_pairs_won() {
        assert_eq!(auc(&[3.0, 4.0], &[1.0, 2.0]), Some(1.0));
        assert_eq!(auc(&[1.0, 2.0], &[3.0, 4.0]), Some(0.0));
        assert_eq!(auc(&[2.0], &[2.0]), Some(0.5));
        assert_eq!(auc(&[3.0, 1.0], &[2.0]), Some(0.5));
        assert_eq!(auc(&[], &[1.0]), None);
    }

    #[test]
    fn the_safe_threshold_rejects_no_keeper() {
        // Reject when value < threshold: with 0 keepers allowed below, the threshold is the lowest keeper.
        assert_eq!(safe_threshold(&[0.6, 0.3, 0.9], 0), Some(0.3));
        assert_eq!(safe_threshold(&[0.6, 0.3, 0.9], 1), Some(0.6));
        assert_eq!(safe_threshold(&[], 0), None);
        assert_eq!(caught(&[0.1, 0.2, 0.35, 0.5], 0.3), 2);
    }
}
