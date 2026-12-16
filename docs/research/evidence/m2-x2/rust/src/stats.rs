//! Latency summaries.

/// Nearest-rank summary of a set of samples (any unit).
#[derive(Debug, PartialEq)]
pub struct Summary {
    pub n: usize,
    pub min: u64,
    pub p50: u64,
    pub p90: u64,
    pub p99: u64,
    pub p999: u64,
    pub max: u64,
    pub mean: f64,
}

/// Summarizes `samples` (sorted in place). Panics on an empty slice.
pub fn summarize(samples: &mut [u64]) -> Summary {
    assert!(!samples.is_empty(), "no samples");
    samples.sort_unstable();
    let n = samples.len();
    let rank = |permille: usize| samples[(permille * n).div_ceil(1000).clamp(1, n) - 1];
    Summary {
        n: samples.len(),
        min: samples[0],
        p50: rank(500),
        p90: rank(900),
        p99: rank(990),
        p999: rank(999),
        max: samples[samples.len() - 1],
        mean: samples.iter().map(|&s| s as f64).sum::<f64>() / samples.len() as f64,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearest_rank_percentiles() {
        let mut s: Vec<u64> = (1..=1000).rev().collect();
        let sum = summarize(&mut s);
        assert_eq!(
            (sum.n, sum.min, sum.p50, sum.p90, sum.p99, sum.p999, sum.max),
            (1000, 1, 500, 900, 990, 999, 1000)
        );
        assert_eq!(sum.mean, 500.5);
    }

    #[test]
    fn one_sample_is_every_percentile() {
        let sum = summarize(&mut [42]);
        assert_eq!((sum.p50, sum.p99, sum.p999, sum.max), (42, 42, 42, 42));
    }
}
