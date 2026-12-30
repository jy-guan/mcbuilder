//! The histogram bins of a part of a metric, the same for every policy.

use serde::Serialize;

use super::stats::{Dist, Moments};

/// The most bins that hold the middle 99% of the recordings.
const MIDDLE: i128 = 40;

/// The maximum number of bins, when they then hold every record.
const ALL: i128 = 50;

/// The shares of the records in bins of equal width. A bin holds the values from its lower edge to,
/// but not at, its upper edge.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Bins {
    /// One more than there are bins.
    pub edges: Vec<f64>,
    pub shares: Vec<f64>,
    /// The share below the first edge.
    pub below: f64,
    /// The share at or above the last edge.
    pub above: f64,
}

/// A width of 1, 2 or 5 times a power of ten.
#[derive(Debug, Clone, Copy)]
struct Width {
    factor: i128,
    exponent: i32,
}

impl Width {
    /// The edge `k` widths from 0, correctly rounded.
    fn edge(self, k: i128) -> f64 {
        let decimal = format!("{}e{}", k * self.factor, self.exponent);
        decimal.parse().expect("a number")
    }

    fn size(self) -> f64 {
        self.edge(1)
    }

    fn wider(self) -> Self {
        let Self { factor, exponent } = self;
        match factor {
            1 => Self {
                factor: 2,
                exponent,
            },
            2 => Self {
                factor: 5,
                exponent,
            },
            _ => Self {
                factor: 1,
                exponent: exponent + 1,
            },
        }
    }

    /// The number of the bin that holds `value`, if it is small enough for the
    /// edges about it to differ.
    fn index(self, value: f64) -> Option<i128> {
        let estimate = (value / self.size()).floor();
        if estimate.is_nan() || estimate.abs() >= 1e16 {
            return None;
        }
        // Division rounds, so the estimate can be one out.
        let mut k = estimate as i128;
        for _ in 0..4 {
            if self.edge(k) > value {
                k -= 1;
            } else if self.edge(k + 1) <= value {
                k += 1;
            } else {
                return Some(k);
            }
        }
        None
    }

    /// The first and last bin from `low` to `high`, if at most `most`.
    fn cover(self, low: f64, high: f64, most: i128) -> Option<(i128, i128)> {
        let first = self.index(low)?;
        let last = self.index(high)?;
        (last - first < most).then_some((first, last))
    }
}

/// The narrowest width with which [`MIDDLE`] bins hold `low` to `high`, and
/// those bins.
fn narrowest(low: f64, high: f64, whole: bool) -> Option<(Width, i128, i128)> {
    let apart = high / MIDDLE as f64 - low / MIDDLE as f64;
    if !(apart > 0.0 && apart.is_finite()) {
        return None;
    }
    // Narrower than will do, so that none is passed over.
    let mut exponent = apart.log10().floor() as i32 - 1;
    if whole {
        exponent = exponent.max(0);
    }
    let mut width = Width {
        factor: 1,
        exponent,
    };
    while width.exponent <= 308 {
        if width.size() > 0.0
            && let Some((first, last)) = width.cover(low, high, MIDDLE)
        {
            return Some((width, first, last));
        }
        width = width.wider();
    }
    None
}

/// The edges to use for the policies that recorded anything, if any of them has
/// more than `values` different values.
fn edges(parts: &[(&Dist, &Moments)], values: usize) -> Option<Vec<f64>> {
    let recorded = || parts.iter().filter(|(_, moments)| moments.weight > 0.0);
    if recorded().all(|(dist, _)| dist.values(values).is_some()) {
        return None;
    }
    let mut middle = (f64::INFINITY, f64::NEG_INFINITY);
    let mut range = middle;
    let mut whole = true;
    for (dist, moments) in recorded() {
        let ends = (moments.min, moments.max);
        let at = |percent| dist.quantile(percent, moments.weight, 0.0, ends);
        middle = (middle.0.min(at(0.5)?), middle.1.max(at(99.5)?));
        range = (range.0.min(moments.min), range.1.max(moments.max));
        whole &= dist.whole();
    }
    let (low, high) = if middle.0 < middle.1 { middle } else { range };
    let (width, mut first, mut last) = narrowest(low, high, whole)?;
    if let Some(all) = width.cover(range.0, range.1, ALL) {
        (first, last) = all;
    }
    let edges: Vec<f64> = (first..=last + 1).map(|k| width.edge(k)).collect();
    let usable = edges.iter().all(|edge| edge.is_finite());
    let rising = edges.windows(2).all(|pair| pair[0] < pair[1]);
    (usable && rising).then_some(edges)
}

/// The shares of one policy's recordings in the bins between `edges`.
fn fill(edges: &[f64], dist: &Dist, moments: &Moments) -> Bins {
    // Below the first edge, then each bin, then above the last.
    let mut held = vec![0.0; edges.len() + 1];
    let place = |value: f64| edges.partition_point(|&edge| edge <= value);
    for (low, high, weight) in dist.spans((moments.min, moments.max)) {
        let (first, last) = (place(low), place(high));
        if first == last {
            held[first] += weight;
            continue;
        }
        // Halves, since the difference of two large numbers can overflow.
        let length = high / 2.0 - low / 2.0;
        for (bin, held) in held.iter_mut().enumerate().take(last + 1).skip(first) {
            let from = if bin == first { low } else { edges[bin - 1] };
            let to = if bin == last { high } else { edges[bin] };
            *held += weight * ((to / 2.0 - from / 2.0) / length);
        }
    }
    held.iter_mut().for_each(|held| *held /= moments.weight);
    let above = held.pop().expect("above");
    let below = held.remove(0);
    Bins {
        edges: edges.to_vec(),
        shares: held,
        below,
        above,
    }
}

/// The bins of each policy, given the records of each. There are none for any policy if all of them
/// have at most `values` different values. There are also none for a policy without records.
pub(super) fn choose(parts: &[(&Dist, &Moments)], values: usize) -> Vec<Option<Bins>> {
    let edges = edges(parts, values);
    let filled = parts.iter().map(|&(dist, moments)| {
        let edges = edges.as_ref().filter(|_| moments.weight > 0.0);
        edges.map(|edges| fill(edges, dist, moments))
    });
    filled.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The recordings of one policy.
    #[derive(Default)]
    struct Held(Dist, Moments);

    impl Held {
        fn add(&mut self, value: f64, weight: f64) {
            self.0.add(value, weight);
            self.1.push(value, weight);
        }
    }

    fn held(values: impl IntoIterator<Item = f64>) -> Held {
        let mut held = Held::default();
        values.into_iter().for_each(|value| held.add(value, 1.0));
        held
    }

    fn bins(parts: &[&Held]) -> Vec<Option<Bins>> {
        let parts: Vec<_> = parts.iter().map(|held| (&held.0, &held.1)).collect();
        choose(&parts, 50)
    }

    fn one(held: &Held) -> Bins {
        let bins = bins(&[held]).remove(0).expect("bins");
        sums_to_1(&bins);
        bins
    }

    #[track_caller]
    fn sums_to_1(bins: &Bins) {
        assert_eq!(bins.edges.len(), bins.shares.len() + 1);
        let sum: f64 = bins.shares.iter().sum::<f64>() + bins.below + bins.above;
        assert!((sum - 1.0).abs() < 1e-9, "{sum}");
    }

    #[track_caller]
    fn shares(found: &[f64], expected: &[f64]) {
        assert_eq!(found.len(), expected.len(), "{found:?}");
        for (found, expected) in found.iter().zip(expected) {
            assert!((found - expected).abs() < 1e-12, "{found} {expected}");
        }
    }

    fn whole(from: i32, to: i32) -> impl Iterator<Item = f64> {
        (from..to).map(f64::from)
    }

    fn steps(from: i32, to: i32, by: i32) -> Vec<f64> {
        (from..=to).step_by(by as usize).map(f64::from).collect()
    }

    #[test]
    fn whole_numbers() {
        // 0 to 99: 40 bins of 2 would not do, so 20 of 5.
        let found = one(&held(whole(0, 100)));
        assert_eq!(found.edges, steps(0, 100, 5));
        shares(&found.shares, &[0.05; 20]);
        assert_eq!((found.below, found.above), (0.0, 0.0));
        // Never narrower than 1, however close together.
        let many = held(whole(0, 1000).map(|v| v % 60.0));
        assert_eq!(one(&many).edges, steps(0, 60, 2));
    }

    #[test]
    fn negative_numbers() {
        let found = one(&held(whole(-100, 0)));
        assert_eq!(found.edges, steps(-100, 0, 5));
        shares(&found.shares, &[0.05; 20]);
    }

    #[test]
    fn decimals_have_round_edges() {
        let found = one(&held(whole(0, 100).map(|v| v / 100.0)));
        let expected: Vec<f64> = (0..=20).map(|k| f64::from(k * 5) / 100.0).collect();
        assert_eq!(found.edges, expected);
        assert_eq!(found.edges[6], 0.3);
        // A value on an edge is in the bin above it.
        shares(&found.shares, &[0.05; 20]);
    }

    #[test]
    fn a_long_tail_is_above_the_last_edge() {
        let values = || whole(0, 1000).map(|v| v % 100.0);
        let found = one(&held(values().chain([10_000.0, -10_000.0])));
        assert_eq!(found.edges, steps(0, 100, 5));
        let each = 50.0 / 1002.0;
        shares(&found.shares, &[each; 20]);
        shares(&[found.below, found.above], &[1.0 / 1002.0; 2]);
        // Within 50 bins, everything is held.
        let found = one(&held(values().chain([230.0])));
        assert_eq!(found.edges, steps(0, 235, 5));
        assert_eq!(found.above, 0.0);
    }

    #[test]
    fn a_middle_of_one_value_takes_its_width_from_the_range() {
        let mut most_alike = held(whole(1, 61));
        most_alike.add(0.0, 100_000.0);
        let found = one(&most_alike);
        assert_eq!(found.edges, steps(0, 62, 2));
    }

    #[test]
    fn policies_share_bins() {
        let few = held([0.0, 1.0, 1.0, 199.0]);
        let many = held(whole(0, 100));
        let none = Held::default();
        let found = bins(&[&few, &many, &none]);
        let [Some(few), Some(many), None] = &found[..] else {
            panic!("{found:?}");
        };
        assert_eq!(few.edges, many.edges);
        assert_eq!(few.edges, steps(0, 200, 5));
        sums_to_1(few);
        sums_to_1(many);
        assert_eq!((few.shares[0], few.shares[39]), (0.75, 0.25));
        // Neither has more than 50 values.
        let small = held(whole(0, 50));
        assert_eq!(bins(&[&small, &small]), [None, None]);
        assert!(bins(&[&held(whole(0, 51))])[0].is_some());
    }

    #[test]
    fn extreme_numbers_give_no_edges() {
        let wide = whole(-30, 31).map(|v| v / 30.0 * f64::MAX);
        assert_eq!(bins(&[&held(wide)]), [None]);
        let top = whole(0, 60).map(|v| f64::MAX - v * 1e292);
        assert_eq!(bins(&[&held(top)]), [None]);
        // Far out, but not too far.
        one(&held(whole(1, 61).map(|v| v * 1e300)));
        one(&held(whole(1, 61).map(|v| v * 1e-300)));
        // One value far from the rest is only above them.
        let found = one(&held(whole(0, 1000).chain([f64::MAX])));
        assert!(found.above > 0.0);
    }

    /// The bins of grouped values, against a count of the values.
    fn against_count(values: Vec<f64>, within: f64) {
        let found = one(&held(values.iter().copied()));
        assert!(held(values.iter().copied()).0.values(usize::MAX).is_none());
        let total = values.len() as f64;
        let count = |from: f64, to: f64| {
            let held = values.iter().filter(|&&v| v >= from && v < to);
            held.count() as f64 / total
        };
        for (pair, share) in found.edges.windows(2).zip(&found.shares) {
            let direct = count(pair[0], pair[1]);
            assert!(
                (share - direct).abs() <= within,
                "{pair:?} {share} {direct}"
            );
        }
        let last = found.edges[found.edges.len() - 1];
        assert!((found.below - count(f64::NEG_INFINITY, found.edges[0])).abs() <= within);
        assert!((found.above - count(last, f64::INFINITY)).abs() <= within);
    }

    #[test]
    fn grouped_values_leave_no_comb() {
        // Each number once, so a share of a range in proportion is exact.
        against_count(whole(0, 100_000).collect(), 1e-12);
        against_count(whole(-5000, 3000).collect(), 1e-12);
        against_count(whole(0, 50_000).map(|v| v / 7.0).collect(), 1e-4);
        against_count(whole(1, 50_000).map(|v| v.sqrt() * 10.0).collect(), 4e-3);
    }

    #[test]
    fn whether_values_are_whole_is_known_after_grouping() {
        let many = || held(whole(0, 2000));
        assert!(many().0.whole());
        let mut added = many();
        added.add(0.5, 1.0);
        assert!(!added.0.whole());
        for (first, second) in [
            (many(), held([0.5])),
            (held([0.5]), many()),
            (held(whole(0, 2000).map(|v| v + 0.5)), many()),
            (held(whole(0, 600)), held(whole(600, 1200).chain([0.5]))),
        ] {
            let mut merged = first.0;
            merged.merge(second.0);
            assert!(!merged.whole());
        }
        let mut merged = held(whole(0, 600)).0;
        merged.merge(held(whole(600, 1200)).0);
        assert!(merged.whole());
    }
}
