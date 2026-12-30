//! Statistics that can be added up in parts. Weights are counts in a
//! simulation and chances in an exact report.

use std::collections::BTreeMap;

/// The normal quantile for a 95% interval.
pub(super) const Z: f64 = 1.959963984540054;

/// Above this many different values, a [`Dist`] groups them.
const EXACT: usize = 1024;

/// The bits that a group drops from the key of a value: all but the sign, the exponent and 7 bits
/// of the mantissa.
const DROPPED: u32 = 45;

/// The weight, mean, spread and range of weighted values (Welford), which can
/// be merged (Chan).
#[derive(Debug, Clone, Copy)]
pub(super) struct Moments {
    pub weight: f64,
    pub mean: f64,
    /// The weighted sum of squared differences from the mean.
    pub m2: f64,
    pub min: f64,
    pub max: f64,
}

impl Default for Moments {
    fn default() -> Self {
        Self {
            weight: 0.0,
            mean: 0.0,
            m2: 0.0,
            min: f64::INFINITY,
            max: f64::NEG_INFINITY,
        }
    }
}

impl Moments {
    pub fn push(&mut self, value: f64, weight: f64) {
        self.weight += weight;
        let delta = value - self.mean;
        self.mean += delta * (weight / self.weight);
        self.m2 += weight * delta * (value - self.mean);
        self.min = self.min.min(value);
        self.max = self.max.max(value);
    }

    pub fn merge(&mut self, other: &Self) {
        if other.weight == 0.0 {
            return;
        }
        if self.weight == 0.0 {
            *self = *other;
            return;
        }
        let weight = self.weight + other.weight;
        let share = other.weight / weight;
        let delta = other.mean - self.mean;
        self.mean += delta * share;
        self.m2 += other.m2 + delta * delta * self.weight * share;
        self.weight = weight;
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }
}

/// What each player recorded, as a sum `y` and a count `n`, for a ratio
/// estimate with the player as the cluster. Only players who recorded anything
/// are added. The sums are kept about their means, which loses less to
/// rounding than sums of squares.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Clusters {
    players: f64,
    y: f64,
    n: f64,
    yy: f64,
    yn: f64,
    nn: f64,
}

impl Clusters {
    pub fn push(&mut self, y: f64, n: f64) {
        self.merge(&Self {
            players: 1.0,
            y,
            n,
            ..Self::default()
        });
    }

    pub fn merge(&mut self, other: &Self) {
        if other.players == 0.0 {
            return;
        }
        if self.players == 0.0 {
            *self = *other;
            return;
        }
        let players = self.players + other.players;
        let share = other.players / players;
        let (dy, dn) = (other.y - self.y, other.n - self.n);
        let cross = self.players * share;
        self.yy += other.yy + dy * dy * cross;
        self.yn += other.yn + dy * dn * cross;
        self.nn += other.nn + dn * dn * cross;
        self.y += dy * share;
        self.n += dn * share;
        self.players = players;
    }

    /// How many players were added.
    pub fn count(&self) -> u64 {
        self.players as u64
    }

    /// The variance of the ratio `sum y / sum n` over `players` players. Players who were not added
    /// have 0 for both. The records of one player say nothing about how players differ, for any
    /// number of players without records.
    pub fn variance(&self, players: f64) -> Option<f64> {
        let total = self.n * self.players;
        if self.players < 2.0 || total == 0.0 {
            return None;
        }
        Some(players / (players - 1.0) * self.residual() / total / total)
    }

    /// The sum over those added of (y - ratio n) squared, whose mean over them
    /// is 0.
    pub fn residual(&self) -> f64 {
        if self.n == 0.0 {
            return 0.0;
        }
        let ratio = self.y / self.n;
        let residual = self.yy - 2.0 * ratio * self.yn + ratio * ratio * self.nn;
        // Not `max`, which would hide a NaN.
        if residual < 0.0 { 0.0 } else { residual }
    }

    /// The size of what the residual is what is left of.
    pub fn squares(&self) -> f64 {
        let ratio = if self.n == 0.0 { 0.0 } else { self.y / self.n };
        self.yy + ratio * ratio * self.nn
    }
}

/// The interval of a mean from the variance of its estimate.
pub(super) fn normal(mean: f64, variance: f64) -> (f64, f64) {
    let half = Z * variance.sqrt();
    (mean - half, mean + half)
}

/// The mean of what was summed over `n` runs, each compared with itself, and
/// its interval of `z` standard errors. `sum` and `squares` add up the values
/// and their squares.
///
/// Without an interval if one run says nothing of the spread. Where the values
/// compared are shares (`boolean`), the variance is widened as in a Wilson
/// interval, so that the interval is never empty.
pub(super) fn contrast(
    sum: f64,
    squares: f64,
    n: u64,
    z: f64,
    boolean: bool,
) -> (f64, Option<(f64, f64)>) {
    let mean = sum / n as f64;
    let variance = if boolean {
        Some(((squares + z * z) / n as f64 - mean * mean) / n as f64)
    } else {
        standard_error(sum, squares, n).map(|error| error * error)
    };
    let bounds = variance.map(|variance| {
        let half = z * variance.sqrt();
        (mean - half, mean + half)
    });
    (mean, bounds)
}

/// The standard error of the mean of `n` values, from their sum and the sum of
/// their squares.
pub(super) fn standard_error(sum: f64, squares: f64, n: u64) -> Option<f64> {
    let count = n as f64;
    let mean = sum / count;
    // Rounding can leave a little less than nothing.
    let spread = (squares / count - mean * mean).max(0.0);
    (n > 1).then(|| (spread / (count - 1.0)).sqrt())
}

/// The value below which a standard normal variable is with chance `p`, between 0 and 1. This is
/// the approximation by Acklam, which is within 2 parts in a billion.
pub(super) fn normal_quantile(p: f64) -> f64 {
    const A: [f64; 6] = [
        -3.969683028665376e+01,
        2.209460984245205e+02,
        -2.759285104469687e+02,
        1.383_577_518_672_69e2,
        -3.066479806614716e+01,
        2.506628277459239e+00,
    ];
    const B: [f64; 5] = [
        -5.447609879822406e+01,
        1.615858368580409e+02,
        -1.556989798598866e+02,
        6.680131188771972e+01,
        -1.328068155288572e+01,
    ];
    const C: [f64; 6] = [
        -7.784894002430293e-03,
        -3.223964580411365e-01,
        -2.400758277161838e+00,
        -2.549732539343734e+00,
        4.374664141464968e+00,
        2.938163982698783e+00,
    ];
    const D: [f64; 4] = [
        7.784695709041462e-03,
        3.224671290700398e-01,
        2.445134137142996e+00,
        3.754408661907416e+00,
    ];
    let horner = |x: f64, of: &[f64]| of.iter().fold(0.0, |sum, &term| sum * x + term);
    // The lower tail. The upper one mirrors it.
    let tail = |p: f64| {
        let q = (-2.0 * p.ln()).sqrt();
        horner(q, &C) / (horner(q, &D) * q + 1.0)
    };
    if p < 0.02425 {
        tail(p)
    } else if p > 1.0 - 0.02425 {
        -tail(1.0 - p)
    } else {
        let q = p - 0.5;
        let r = q * q;
        horner(r, &A) * q / (horner(r, &B) * r + 1.0)
    }
}

/// The Wilson interval of a share `p` of `n`.
pub(super) fn wilson(p: f64, n: f64) -> (f64, f64) {
    let z2 = Z * Z;
    let scale = 1.0 + z2 / n;
    let centre = (p + z2 / (2.0 * n)) / scale;
    let half = Z * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / scale;
    // At the ends the bound is exact, which rounding would blur.
    let low = if p == 0.0 { 0.0 } else { centre - half };
    let high = if p == 1.0 { 1.0 } else { centre + half };
    (low, high)
}

/// The number of independent runs that would tell as much about a share as `runs` runs by `players`
/// players. It depends on what each player saw. `seen` holds the number of runs with it for each
/// player who saw any.
pub(super) fn effective(p: f64, runs: f64, players: f64, seen: &Moments) -> f64 {
    if p == 0.0 || p == 1.0 || players < 2.0 {
        return players;
    }
    let mut all = *seen;
    all.merge(&Moments {
        weight: players - seen.weight,
        mean: 0.0,
        m2: 0.0,
        ..Moments::default()
    });
    let variance = players / (players - 1.0) * all.m2 / runs / runs;
    let design = variance / (p * (1.0 - p) / runs);
    (runs / design).clamp(players, runs)
}

/// A number whose order is that of [`f64::total_cmp`]. It undoes itself on the
/// bits.
pub(super) fn key(value: f64) -> i64 {
    flip(value.to_bits() as i64)
}

pub(super) fn value_of(key: i64) -> f64 {
    f64::from_bits(flip(key) as u64)
}

fn flip(bits: i64) -> i64 {
    bits ^ (((bits >> 63) as u64) >> 1) as i64
}

/// The weight of each value, or of each narrow range of values when there are too many. Its
/// contents do not depend on the order of the additions.
#[derive(Debug, Clone, Default)]
pub(super) struct Dist {
    weights: BTreeMap<i64, f64>,
    grouped: bool,
    /// Whether a value that is not whole is in a group. Before that, the keys tell.
    fraction: bool,
}

impl Dist {
    pub fn add(&mut self, value: f64, weight: f64) {
        let shift = if self.grouped { DROPPED } else { 0 };
        *self.weights.entry(key(value) >> shift).or_insert(0.0) += weight;
        if self.grouped {
            self.fraction |= value.fract() != 0.0;
        }
        if !self.grouped && self.weights.len() > EXACT {
            self.group();
        }
    }

    fn group(&mut self) {
        self.fraction = !self.whole();
        self.grouped = true;
        for (key, weight) in std::mem::take(&mut self.weights) {
            *self.weights.entry(key >> DROPPED).or_insert(0.0) += weight;
        }
    }

    pub fn merge(&mut self, mut other: Self) {
        if other.grouped && !self.grouped {
            self.group();
        }
        if self.grouped && !other.grouped {
            other.group();
        }
        self.fraction |= other.fraction;
        if self.weights.is_empty() {
            self.weights = other.weights;
        } else {
            for (key, weight) in other.weights {
                *self.weights.entry(key).or_insert(0.0) += weight;
            }
        }
        if !self.grouped && self.weights.len() > EXACT {
            self.group();
        }
    }

    /// Whether every value is whole.
    pub fn whole(&self) -> bool {
        if self.grouped {
            !self.fraction
        } else {
            self.weights.keys().all(|&key| value_of(key).fract() == 0.0)
        }
    }

    /// The range over which the values of each key spread, and their weight. An exact value is a
    /// range of no length. `ends` is the smallest and largest value. Each whole number covers the 1
    /// that begins at it. So bins of whole width get a share for each number that they can hold.
    pub fn spans(&self, (min, max): (f64, f64)) -> impl Iterator<Item = (f64, f64, f64)> {
        let whole = self.grouped && self.whole();
        self.weights.iter().map(move |(&key, &weight)| {
            let value = self.value(key).clamp(min, max);
            if !self.grouped || key == 0 || key == -1 {
                return (value, value, weight);
            }
            let first = key << DROPPED;
            let last = first | ((1 << DROPPED) - 1);
            let mut low = value_of(first).max(min);
            let mut high = value_of(last).min(max);
            if whole {
                (low, high) = (low.ceil(), high.floor());
                // Only one number can be in a range narrower than 2.
                if high <= low {
                    return (low, low, weight);
                }
                high += 1.0;
            }
            (low, high.max(low), weight)
        })
    }

    /// The value that stands for a key: itself, or the middle of its range.
    fn value(&self, key: i64) -> f64 {
        if !self.grouped {
            value_of(key)
        } else if key == 0 || key == -1 {
            0.0
        } else {
            let low = key << DROPPED;
            let high = low | ((1 << DROPPED) - 1);
            value_of(low) / 2.0 + value_of(high) / 2.0
        }
    }

    /// The smallest value that at least `percent` of `total` does not exceed,
    /// short by no more than `slack` of it. `range` is that of the values.
    pub fn quantile(
        &self,
        percent: f64,
        total: f64,
        slack: f64,
        (min, max): (f64, f64),
    ) -> Option<f64> {
        // In hundredths, so that whole counts are compared without rounding.
        let needed = percent * total * (1.0 - slack);
        let mut below = 0.0;
        let mut last = None;
        for (&key, &weight) in &self.weights {
            below += weight;
            last = Some(key);
            if below * 100.0 >= needed {
                break;
            }
        }
        last.map(|key| self.value(key).clamp(min, max))
    }

    /// Each value and its weight, if there are at most `most`.
    pub fn values(&self, most: usize) -> Option<impl Iterator<Item = (f64, f64)>> {
        let few = !self.grouped && self.weights.len() <= most;
        few.then(|| {
            let weights = self.weights.iter();
            weights.map(|(&key, &weight)| (value_of(key), weight))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moments(values: &[f64]) -> Moments {
        let mut moments = Moments::default();
        values.iter().for_each(|&value| moments.push(value, 1.0));
        moments
    }

    fn dist(values: impl IntoIterator<Item = f64>) -> Dist {
        let mut dist = Dist::default();
        values.into_iter().for_each(|value| dist.add(value, 1.0));
        dist
    }

    #[track_caller]
    fn near(found: f64, expected: f64, within: f64) {
        assert!(
            (found - expected).abs() <= within,
            "{found} is not within {within} of {expected}"
        );
    }

    #[test]
    fn moments_of_a_few_values() {
        // Mean 5, squared differences 9+1+1+1+0+0+4+16 = 32.
        let values = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
        let whole = moments(&values);
        assert_eq!((whole.weight, whole.mean, whole.min), (8.0, 5.0, 2.0));
        near(whole.m2, 32.0, 1e-12);
        for split in 0..=values.len() {
            let mut merged = moments(&values[..split]);
            merged.merge(&moments(&values[split..]));
            assert_eq!((merged.weight, merged.min, merged.max), (8.0, 2.0, 9.0));
            near(merged.mean, 5.0, 1e-12);
            near(merged.m2, 32.0, 1e-12);
        }
    }

    #[test]
    fn moments_match_direct_sums() {
        // Large values close together, where sums of squares would fail.
        let values: Vec<f64> = (0..1000).map(|i| 1e9 + f64::from(i % 7)).collect();
        let mean = values.iter().sum::<f64>() / 1000.0;
        let direct: f64 = values.iter().map(|v| (v - mean) * (v - mean)).sum();
        let mut merged = Moments::default();
        values.chunks(33).for_each(|c| merged.merge(&moments(c)));
        near(merged.mean, mean, 1e-6);
        near(merged.m2, direct, direct * 1e-8);
    }

    #[test]
    fn ratio_estimate_of_a_small_example() {
        // Three of four players have records: sums 3, 6, 6 of 1, 2, 3 values. The ratio is 15/6 =
        // 2.5 and the residuals are 0.5, 1, -1.5, 0. Their squares add to 3.5, so the variance is
        // 4/3 * 3.5 / 36.
        let players = [(3.0, 1.0), (6.0, 2.0), (6.0, 3.0)];
        let mut whole = Clusters::default();
        players.iter().for_each(|&(y, n)| whole.push(y, n));
        near(whole.variance(4.0).unwrap(), 4.0 / 3.0 * 3.5 / 36.0, 1e-12);
        let mut left = Clusters::default();
        left.push(3.0, 1.0);
        let mut right = Clusters::default();
        right.push(6.0, 2.0);
        right.push(6.0, 3.0);
        left.merge(&right);
        near(left.variance(4.0).unwrap(), 4.0 / 3.0 * 3.5 / 36.0, 1e-12);
        let mut one = Clusters::default();
        one.push(6.0, 2.0);
        assert_eq!(one.variance(1.0), None);
        assert_eq!(one.variance(4.0), None);
    }

    #[test]
    fn wilson_matches_published_values() {
        // Newcombe (1998), table I, method 3.
        for (seen, of, low, high) in [
            (81.0, 263.0, 0.2553, 0.3662),
            (15.0, 148.0, 0.0624, 0.1605),
            (0.0, 20.0, 0.0000, 0.1611),
            (1.0, 29.0, 0.0061, 0.1718),
        ] {
            let found = wilson(seen / of, of);
            near(found.0, low, 5e-5);
            near(found.1, high, 5e-5);
        }
        assert_eq!(wilson(1.0, 7.0).1, 1.0);
    }

    #[test]
    fn normal_quantiles_of_published_tables() {
        for (p, z) in [
            (0.5, 0.0),
            (0.9, 1.2815515655),
            (0.975, 1.9599639845),
            (0.995, 2.5758293035),
            (0.9975, 2.8070337683),
            (0.999, 3.0902323062),
            (0.9995, 3.2905267315),
            (0.999999, 4.7534243088),
        ] {
            near(normal_quantile(p), z, 1e-8);
            near(normal_quantile(1.0 - p), -z, 1e-8);
        }
    }

    #[test]
    fn contrasts_by_hand() {
        // 1, 1, 0, -1 has mean 1/4 and squared differences 11/4.
        let (mean, bounds) = contrast(1.0, 3.0, 4, 2.0, false);
        let half = 2.0 * (11.0 / 4.0 / 3.0 / 4.0_f64).sqrt();
        assert_eq!(mean, 0.25);
        let (low, high) = bounds.unwrap();
        near(low, 0.25 - half, 1e-12);
        near(high, 0.25 + half, 1e-12);
        assert_eq!(contrast(1.0, 1.0, 1, 2.0, false), (1.0, None));
        // A share widened: (0 + 4) / 10 / 10 where nothing differed.
        let (mean, bounds) = contrast(0.0, 0.0, 10, 2.0, true);
        assert_eq!(mean, 0.0);
        near(bounds.unwrap().1, 2.0 * 0.04_f64.sqrt(), 1e-12);
    }

    #[test]
    fn effective_runs() {
        // 10 players of 4 runs, 5 of whom see it every time. All runs of a player agree, so there
        // is about as much evidence as there are players.
        let mut seen = Moments::default();
        (0..5).for_each(|_| seen.push(4.0, 1.0));
        // Variance 10/9 * (10 * 4) / 40^2 = 1/36, against 0.25/40 = 1/160 for independent runs. So
        // the runs are worth 9, but never fewer than the players.
        assert_eq!(effective(0.5, 40.0, 10.0, &seen), 10.0);
        // Half of them see it in 3 runs, half in 1. The variance is 10/9 * 10 / 40^2 = 1/144, so
        // the 40 runs are worth 40 * 144/160 = 36.
        let mut mixed = Moments::default();
        (0..10).for_each(|i| mixed.push(f64::from(1 + 2 * (i % 2)), 1.0));
        near(effective(0.5, 40.0, 10.0, &mixed), 36.0, 1e-12);
        assert_eq!(effective(0.0, 40.0, 10.0, &Moments::default()), 10.0);
        // Every player sees it equally often: no more than the runs there are.
        let mut even = Moments::default();
        (0..10).for_each(|_| even.push(2.0, 1.0));
        assert_eq!(effective(0.5, 40.0, 10.0, &even), 40.0);
    }

    #[test]
    fn keys_keep_the_order() {
        let values = [-f64::MAX, -2.0, -1.0, -0.0, 0.0, 1e-300, 1.0, f64::MAX];
        for pair in values.windows(2) {
            assert!(key(pair[0]) < key(pair[1]), "{pair:?}");
        }
        assert!(values.iter().all(|&v| value_of(key(v)) == v));
    }

    fn at(dist: &Dist, percent: f64, total: f64, range: (f64, f64)) -> f64 {
        dist.quantile(percent, total, 0.0, range).unwrap()
    }

    #[test]
    fn quantiles_of_a_few_values() {
        let range = (1.0, 20.0);
        let twenty = dist((1..=20).map(f64::from));
        // 5% of 20 is exactly one value, but 0.05 * 20 rounds above 1.
        assert_eq!(at(&twenty, 5.0, 20.0, range), 1.0);
        assert_eq!(at(&twenty, 25.0, 20.0, range), 5.0);
        assert_eq!(at(&twenty, 50.0, 20.0, range), 10.0);
        assert_eq!(at(&twenty, 95.0, 20.0, range), 19.0);
        let five = dist([-3.0, 0.0, 0.0, 0.0, 1e300]);
        let range = (-3.0, 1e300);
        assert_eq!(at(&five, 5.0, 5.0, range), -3.0);
        assert_eq!(at(&five, 50.0, 5.0, range), 0.0);
        assert_eq!(at(&five, 95.0, 5.0, range), 1e300);
        assert_eq!(Dist::default().quantile(50.0, 0.0, 0.0, range), None);
    }

    #[test]
    fn groups_beyond_1024_values_in_any_order() {
        let exact = dist((0..1024).map(f64::from));
        assert!(exact.values(2000).is_some());
        assert_eq!(at(&exact, 50.0, 1024.0, (0.0, 1023.0)), 511.0);

        let values: Vec<f64> = (-3000..3000).map(|i| f64::from(i) * 1.37).collect();
        let forwards = dist(values.iter().copied());
        assert!(forwards.values(usize::MAX).is_none());
        let backwards = dist(values.iter().rev().copied());
        // In parts, the small ones not grouped themselves.
        let mut parts = Dist::default();
        values
            .chunks(700)
            .for_each(|c| parts.merge(dist(c.iter().copied())));
        assert_eq!(forwards.weights, backwards.weights);
        assert_eq!(forwards.weights, parts.weights);
        let range = (values[0], values[5999]);
        for percent in [5.0, 25.0, 50.0, 75.0, 95.0] {
            // The value at that place in order.
            let exact = values[(60.0 * percent) as usize - 1];
            let found = at(&forwards, percent, 6000.0, range);
            near(found, exact, exact.abs() * 0.004 + 1e-12);
        }
    }

    #[test]
    fn the_group_of_zero_is_zero_and_ranges_are_clamped() {
        // From 1024 to 2048, ranges are 8 wide, so the last is 1992 to 2000.
        let many = dist((0..1994).map(f64::from).chain([0.0; 2000]));
        assert_eq!(at(&many, 25.0, 3994.0, (0.0, 1993.0)), 0.0);
        // The middle of that range is above the largest value.
        assert_eq!(at(&many, 100.0, 3994.0, (0.0, 1993.0)), 1993.0);
    }
}
