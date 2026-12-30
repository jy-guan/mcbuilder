//! The signals of a report: how close losses are, where runs end, how long the
//! wait between wins is and how much the policy matters. See
//! `docs/RESULTS.md`.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::stats::{Clusters, key, normal, value_of, wilson};
use super::{Cell, PolicyReport, Quantiles, Summary};
use crate::runtime::{Model, Run};

/// The most different values of `progress` a wall is made for.
const WALL: usize = 50;

/// The most groups of players whose results the gaps between policies are
/// worked out from.
const GROUPS: u64 = 65_536;

/// The `signals` of `project.yaml`, with `None` for what is left out.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Signals {
    pub win: Option<String>,
    pub progress: Option<String>,
    pub margin: Option<String>,
    pub near: Option<f64>,
    pub power: Option<String>,
}

/// The signals of one policy.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct PolicySignals {
    /// `None` without `win` and `margin`.
    pub losses: Option<Losses>,
    /// `None` without `win` and `progress`, or with more than 50 values of
    /// `progress` under all the policies together.
    pub wall: Option<Vec<WallRow>>,
    /// `None` without `win` or campaigns.
    pub waits: Option<Waits>,
}

/// The runs that did not end with `win`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Losses {
    /// Their values of `margin`.
    pub margin: Summary,
    /// `None` without `near` or a loss.
    pub near: Option<Near>,
}

/// The losses that were near misses.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Near {
    pub runs: u64,
    /// Of the losses.
    pub share: f64,
    pub low: f64,
    pub high: f64,
}

/// What happened to the runs that reached a value of `progress`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct WallRow {
    pub value: f64,
    /// Runs that ended with this value or a higher one.
    pub reached: u64,
    /// Of all runs.
    pub reached_share: f64,
    /// Runs that ended with this value and did not win.
    pub stopped: u64,
    /// `stopped` of `reached`. It is `None`, as are `low` and `high`, if no run reached it.
    pub share: Option<f64>,
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// The waits from one win to a player's next.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Waits {
    /// Wins with a run after them.
    pub count: u64,
    /// Those of them with no win after them.
    pub cut_off: u64,
    /// The longest of them, cut or not. 0 if there are none.
    pub longest: u64,
    /// `None` if not reached within `longest`.
    pub quantiles: Quantiles<Option<u64>>,
}

/// The differences between two policies: the first less the second.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Gap {
    pub policy: Option<String>,
    pub other: Option<String>,
    /// In the share of won runs. `None` without `win`.
    pub win: Option<Difference>,
    /// In the mean of `progress`. `None` without it.
    pub progress: Option<Difference>,
}

/// A difference with its 95% interval.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Difference {
    pub difference: f64,
    /// `None`, as is `high`, if there is only one player.
    pub low: Option<f64>,
    pub high: Option<f64>,
}

/// The signals the report names, if the project has any.
pub(super) fn names(model: &Model) -> Option<Signals> {
    let signals = model.signals.as_ref()?;
    let metric = |index: Option<usize>| index.map(|index| model.metrics[index].name.clone());
    Some(Signals {
        win: signals.win.as_ref().map(|(_, name)| name.clone()),
        progress: metric(signals.progress),
        margin: metric(signals.margin),
        near: signals.near,
        power: metric(signals.power),
    })
}

/// What is looked for in each run.
#[derive(Debug, Clone, Copy)]
struct Wanted {
    /// The position of `win` among the outcomes.
    win: Option<usize>,
    progress: Option<usize>,
    margin: Option<usize>,
    near: Option<f64>,
    campaign: u64,
}

/// The runs at one value of `progress`, in sums over players. Of a player, `n`
/// is the number of their runs that reached the value and `y` the number that
/// stopped there and lost.
#[derive(Debug, Clone, Copy, Default)]
struct Level {
    /// Runs that ended with the value. It is `n` after the addition of those of higher values.
    runs: u64,
    /// `n` squared, likewise.
    squares: u128,
    /// Players with any run that reached it, likewise.
    players: u64,
    /// The sums of `y`, `y` squared and `y n`, which need no later addition.
    stopped: u64,
    stopped_squares: u128,
    products: u128,
}

impl Level {
    fn merge(&mut self, other: &Level) {
        self.runs += other.runs;
        self.squares += other.squares;
        self.players += other.players;
        self.stopped += other.stopped;
        self.stopped_squares += other.stopped_squares;
        self.products += other.products;
    }
}

/// The levels of a policy, by the key of their value.
#[derive(Debug, Default)]
struct Wall {
    levels: BTreeMap<i64, Level>,
    /// Whether there were more values than the limit of a wall. In that case the report does not
    /// keep them.
    too_many: bool,
    /// The current player's runs: the key of `progress`, and whether lost.
    current: Vec<(i64, bool)>,
}

impl Wall {
    fn level(&mut self, at: i64) -> Option<&mut Level> {
        self.too_many |= self.levels.len() == WALL && !self.levels.contains_key(&at);
        if self.too_many {
            self.levels.clear();
            return None;
        }
        Some(self.levels.entry(at).or_default())
    }

    fn next_player(&mut self) {
        let mut runs = std::mem::take(&mut self.current);
        // Furthest first, so that a run's rank is the number that reached it.
        runs.sort_unstable_by(|a, b| b.cmp(a));
        let mut rank = 0u64;
        for equal in runs.chunk_by(|a, b| a.0 == b.0) {
            let Some(level) = self.level(equal[0].0) else {
                break;
            };
            for _ in equal {
                rank += 1;
                level.runs += 1;
                level.squares += u128::from(2 * rank - 1);
                level.players += u64::from(rank == 1);
            }
            let lost = equal.iter().filter(|run| run.1).count() as u64;
            level.stopped += lost;
            level.stopped_squares += u128::from(lost) * u128::from(lost);
            level.products += u128::from(lost) * u128::from(rank);
        }
        runs.clear();
        self.current = runs;
    }

    fn merge(&mut self, other: Wall) {
        self.too_many |= other.too_many;
        for (at, theirs) in other.levels {
            if let Some(level) = self.level(at) {
                level.merge(&theirs);
            }
        }
        if self.too_many {
            self.levels.clear();
        }
    }
}

/// What a group of adjacent players saw.
#[derive(Debug, Clone, Copy, Default)]
struct Group {
    number: u64,
    runs: u64,
    wins: u64,
    /// The sum of `progress`.
    progress: f64,
}

impl Group {
    fn merge(&mut self, other: &Group) {
        self.runs += other.runs;
        self.wins += other.wins;
        self.progress += other.progress;
    }
}

/// The groups of a policy, in order of their players.
#[derive(Debug)]
struct Groups {
    /// The players in each.
    size: u64,
    all: Vec<Group>,
    current: Group,
}

impl Groups {
    fn push(&mut self, group: Group) {
        match self.all.last_mut() {
            Some(last) if last.number == group.number => last.merge(&group),
            _ => self.all.push(group),
        }
    }
}

/// What a chunk of a simulation has seen of the signals.
pub(super) struct Tally {
    wanted: Wanted,
    /// The margins of lost runs.
    losses: Option<Cell>,
    /// Each player's near misses among their losses.
    near: Clusters,
    /// Those of the current player, and of all.
    missed: u64,
    near_misses: u64,
    wall: Option<Wall>,
    /// How many waits of each length ended in a win, and how many were cut
    /// off.
    waits: Option<BTreeMap<u64, (u64, u64)>>,
    /// The current player's run, from 0, that last won.
    won: Option<u64>,
    gaps: Option<Groups>,
}

impl Tally {
    /// For a model with signals. `compared` says whether there are several
    /// policies.
    pub fn new(model: &Model, players: u64, campaign: u64, compared: bool) -> Option<Self> {
        let signals = model.signals.as_ref()?;
        let win = signals.win.as_ref().map(|&(index, _)| index);
        let wanted = Wanted {
            win,
            progress: signals.progress,
            margin: signals.margin,
            near: signals.near,
            campaign,
        };
        let gaps = compared && (win.is_some() || signals.progress.is_some());
        Some(Self {
            wanted,
            losses: (win.is_some() && signals.margin.is_some()).then(Cell::default),
            near: Clusters::default(),
            missed: 0,
            near_misses: 0,
            wall: (win.is_some() && signals.progress.is_some()).then(Wall::default),
            waits: (win.is_some() && campaign > 1).then(BTreeMap::new),
            won: None,
            gaps: gaps.then(|| Groups {
                size: players.div_ceil(GROUPS).max(1),
                all: Vec::new(),
                current: Group::default(),
            }),
        })
    }

    /// Adds a finished run, with the position of its outcome.
    pub fn add(&mut self, run: &Run, outcome: usize) {
        let wanted = self.wanted;
        let index = run.snapshot().run() % wanted.campaign;
        let won = wanted.win == Some(outcome);
        // Those recorded at `run_end` come last.
        let value = |metric: usize| {
            let record = run.records().iter().rev().find(|r| r.metric == metric);
            record.expect("recorded in every finished run").value
        };
        if let (Some(losses), Some(margin), false) = (&mut self.losses, wanted.margin, won) {
            let margin = value(margin);
            losses.add(margin, 1.0);
            losses.sum += margin;
            losses.count += 1.0;
            self.missed += u64::from(wanted.near.is_some_and(|near| margin >= -near));
        }
        let progress = match wanted.progress {
            Some(metric) if self.wall.is_some() || self.gaps.is_some() => Some(value(metric)),
            _ => None,
        };
        if let (Some(wall), Some(progress)) = (&mut self.wall, progress)
            && !wall.too_many
        {
            wall.current.push((key(progress), !won));
        }
        if let (Some(waits), true) = (&mut self.waits, won)
            && let Some(last) = self.won.replace(index)
        {
            waits.entry(index - last).or_default().0 += 1;
        }
        if let Some(gaps) = &mut self.gaps {
            gaps.current.runs += 1;
            gaps.current.wins += u64::from(won);
            gaps.current.progress += progress.unwrap_or_default();
        }
    }

    pub fn next_player(&mut self, player: u64) {
        if let Some(losses) = &mut self.losses
            && losses.count > 0.0
        {
            losses.clusters.push(losses.sum, losses.count);
            self.near.push(self.missed as f64, losses.count);
            self.near_misses += self.missed;
            losses.sum = 0.0;
            losses.count = 0.0;
            self.missed = 0;
        }
        if let Some(wall) = &mut self.wall {
            wall.next_player();
        }
        if let (Some(waits), Some(last)) = (&mut self.waits, self.won.take()) {
            let after = self.wanted.campaign - 1 - last;
            if after > 0 {
                waits.entry(after).or_default().1 += 1;
            }
        }
        if let Some(gaps) = &mut self.gaps {
            let mut group = std::mem::take(&mut gaps.current);
            group.number = player / gaps.size;
            gaps.push(group);
        }
    }

    pub fn merge(&mut self, other: Tally) {
        if let (Some(mine), Some(theirs)) = (&mut self.losses, other.losses) {
            mine.merge(theirs);
        }
        self.near.merge(&other.near);
        self.near_misses += other.near_misses;
        if let (Some(mine), Some(theirs)) = (&mut self.wall, other.wall) {
            mine.merge(theirs);
        }
        if let (Some(mine), Some(theirs)) = (&mut self.waits, other.waits) {
            for (length, (ended, cut)) in theirs {
                let wait = mine.entry(length).or_default();
                wait.0 += ended;
                wait.1 += cut;
            }
        }
        if let (Some(mine), Some(theirs)) = (&mut self.gaps, other.gaps) {
            theirs.all.into_iter().for_each(|group| mine.push(group));
        }
    }

    /// The margins of lost runs, whose bins are chosen with those of the other
    /// policies.
    pub fn losses(&mut self) -> Option<&mut Cell> {
        self.losses.as_mut()
    }
}

/// The interval of a share that is a ratio over players: `y` of `n`. `with` players have some of
/// `n`, out of `players` in all. `variance` is that of the ratio.
pub(super) fn interval(
    (y, n): (u64, u64),
    with: u64,
    players: u64,
    campaign: u64,
    variance: Option<f64>,
) -> (f64, f64) {
    let p = y as f64 / n as f64;
    let (n_runs, with) = (n as f64, with as f64);
    let independent = if campaign == 1 {
        n_runs
    } else if y == 0 || y == n || players < 2 {
        with
    } else {
        // Without any spread the design says nothing against the runs.
        variance.map_or(with, |v| (p * (1.0 - p) / v).clamp(with, n_runs))
    };
    wilson(p, independent)
}

fn near(tally: &Tally, players: u64) -> Option<Near> {
    tally.wanted.near?;
    let margins = tally.losses.as_ref()?;
    let losses = margins.moments.weight as u64;
    if losses == 0 {
        return None;
    }
    let runs = tally.near_misses;
    let with = tally.near.count();
    let variance = tally.near.variance(players as f64);
    let campaign = tally.wanted.campaign;
    let (low, high) = interval((runs, losses), with, players, campaign, variance);
    Some(Near {
        runs,
        share: runs as f64 / losses as f64,
        low,
        high,
    })
}

/// The wall of one policy, over the values that any policy has, from the
/// furthest back.
fn wall(
    levels: &BTreeMap<i64, Level>,
    values: &BTreeSet<i64>,
    players: u64,
    campaign: u64,
    total: u64,
) -> Vec<WallRow> {
    let mut reached = Level::default();
    let mut rows: Vec<WallRow> = values
        .iter()
        .rev()
        .map(|at| {
            let level = levels.get(at).copied().unwrap_or_default();
            reached.runs += level.runs;
            reached.squares += level.squares;
            reached.players += level.players;
            let (y, n) = (level.stopped, reached.runs);
            let share = (n > 0).then_some(y as f64 / n as f64);
            let bounds = share.map(|share| {
                // The sum over players of (y - share n) squared.
                let residual = level.stopped_squares as f64 - 2.0 * share * level.products as f64
                    + share * share * reached.squares as f64;
                let all = players as f64;
                let variance = (players > 1)
                    .then(|| all / (all - 1.0) * residual.max(0.0) / n as f64 / n as f64);
                interval((y, n), reached.players, players, campaign, variance)
            });
            WallRow {
                value: value_of(*at),
                reached: n,
                reached_share: n as f64 / total as f64,
                stopped: y,
                share,
                low: bounds.map(|b| b.0),
                high: bounds.map(|b| b.1),
            }
        })
        .collect();
    rows.reverse();
    rows
}

/// The quantiles of waits by the Kaplan-Meier estimate, from how many of each
/// length ended and how many were cut off.
fn waits(lengths: &BTreeMap<u64, (u64, u64)>) -> Waits {
    let count: u64 = lengths.values().map(|(ended, cut)| ended + cut).sum();
    let mut at_risk = count;
    let mut going = 1.0;
    // The share of waits that have ended by each length at which any did.
    let mut ended_by = Vec::new();
    for (&length, &(ended, cut)) in lengths {
        if ended > 0 {
            going *= 1.0 - ended as f64 / at_risk as f64;
            ended_by.push((length, 1.0 - going));
        }
        at_risk -= ended + cut;
    }
    Waits {
        count,
        cut_off: lengths.values().map(|&(_, cut)| cut).sum(),
        longest: lengths.keys().next_back().copied().unwrap_or(0),
        quantiles: Quantiles::from_percent(|percent| {
            let wanted = f64::from(percent) / 100.0 - 1e-12;
            let found = ended_by.iter().find(|&&(_, share)| share >= wanted);
            found.map(|&(length, _)| length)
        }),
    }
}

/// The signals of each policy.
pub(super) fn reports(
    tallies: &[&Tally],
    players: u64,
    campaign: u64,
    runs: u64,
) -> Vec<PolicySignals> {
    let walls = || tallies.iter().filter_map(|tally| tally.wall.as_ref());
    let values: BTreeSet<i64> = walls()
        .flat_map(|wall| wall.levels.keys().copied())
        .collect();
    let too_many = values.len() > WALL || walls().any(|wall| wall.too_many);
    tallies
        .iter()
        .map(|&tally| PolicySignals {
            losses: tally.losses.as_ref().map(|margins| Losses {
                margin: margins.summary(players),
                near: near(tally, players),
            }),
            wall: tally
                .wall
                .as_ref()
                .filter(|_| !too_many)
                .map(|own| wall(&own.levels, &values, players, campaign, runs)),
            waits: tally.waits.as_ref().map(waits),
        })
        .collect()
}

/// The differences between each pair of policies, in order. `reports` are
/// those of the policies, for their shares of wins.
pub(super) fn gaps(tallies: &[&Tally], reports: &[PolicyReport]) -> Vec<Gap> {
    let mut gaps = Vec::new();
    for (i, first) in tallies.iter().enumerate() {
        for (j, second) in tallies.iter().enumerate().skip(i + 1) {
            let (Some(a), Some(b)) = (&first.gaps, &second.gaps) else {
                continue;
            };
            let (policy, other) = (&reports[i], &reports[j]);
            gaps.push(Gap {
                policy: policy.policy.clone(),
                other: other.policy.clone(),
                win: first.wanted.win.map(|win| {
                    let own = |report: &PolicyReport| {
                        let win = &report.outcomes[win];
                        (win.share, win.low, win.high)
                    };
                    win_gap(&a.all, &b.all, own(policy), own(other))
                }),
                progress: first.wanted.progress.map(|_| progress_gap(&a.all, &b.all)),
            });
        }
    }
    gaps
}

/// Newcombe's interval for the difference of paired shares, from the share and
/// interval of each.
fn win_gap(
    a: &[Group],
    b: &[Group],
    (p1, l1, u1): (f64, f64, f64),
    (p2, l2, u2): (f64, f64, f64),
) -> Difference {
    // How alike the two are, group by group. Scaled by the runs, the residuals
    // are whole numbers, so that none that should be 0 is not.
    let residuals = |groups: &[Group]| -> Vec<f64> {
        let runs: i128 = groups.iter().map(|g| i128::from(g.runs)).sum();
        let wins: i128 = groups.iter().map(|g| i128::from(g.wins)).sum();
        let residual = |g: &Group| i128::from(g.wins) * runs - wins * i128::from(g.runs);
        groups.iter().map(|g| residual(g) as f64).collect()
    };
    let (r1, r2) = (residuals(a), residuals(b));
    let dot = |x: &[f64], y: &[f64]| x.iter().zip(y).map(|(x, y)| x * y).sum::<f64>();
    let scale = (dot(&r1, &r1) * dot(&r2, &r2)).sqrt();
    let phi = if scale > 0.0 {
        (dot(&r1, &r2) / scale).clamp(-1.0, 1.0)
    } else {
        0.0
    };
    newcombe(phi, (p1, l1, u1), (p2, l2, u2))
}

/// Newcombe's interval for the difference of two shares that are `phi` alike.
pub(super) fn newcombe(
    phi: f64,
    (p1, l1, u1): (f64, f64, f64),
    (p2, l2, u2): (f64, f64, f64),
) -> Difference {
    // Not below 0, save by rounding.
    let root = |x: f64, y: f64| (x * x - 2.0 * phi * x * y + y * y).max(0.0).sqrt();
    let difference = p1 - p2;
    let low = difference - root(p1 - l1, u2 - p2);
    let high = difference + root(u1 - p1, p2 - l2);
    Difference {
        difference,
        low: Some(low.max(-1.0)),
        high: Some(high.min(1.0)),
    }
}

/// The difference in the mean of `progress`, from the differences of the
/// groups.
fn progress_gap(a: &[Group], b: &[Group]) -> Difference {
    let runs: u64 = a.iter().map(|g| g.runs).sum();
    let mean = |groups: &[Group]| groups.iter().map(|g| g.progress).sum::<f64>() / runs as f64;
    let (m1, m2) = (mean(a), mean(b));
    let squares: f64 = a
        .iter()
        .zip(b)
        .map(|(x, y)| {
            let runs = x.runs as f64;
            let apart = (x.progress - m1 * runs) - (y.progress - m2 * runs);
            apart * apart
        })
        .sum();
    let difference = m1 - m2;
    let groups = a.len() as f64;
    let bounds = (a.len() > 1).then(|| {
        let variance = groups / (groups - 1.0) * squares / runs as f64 / runs as f64;
        normal(difference, variance)
    });
    Difference {
        difference,
        low: bounds.map(|b| b.0),
        high: bounds.map(|b| b.1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kaplan_meier_of_a_small_table() {
        // Ten waits, as (ended, cut off) by length. At 1, 2 of 10 end, which leaves 0.8. 2 are cut
        // off at 2. So 6 reach 3, with the one cut off there. 3 of them end: 0.4. 2 reach 5 and 1
        // ends: 0.2.
        let table = BTreeMap::from([(1, (2, 0)), (2, (0, 2)), (3, (3, 1)), (5, (1, 1))]);
        let found = waits(&table);
        assert_eq!((found.count, found.cut_off, found.longest), (10, 4, 5));
        let q = found.quantiles;
        assert_eq!(
            [q.p5, q.p25, q.p50, q.p75, q.p95],
            [Some(1), Some(3), Some(3), Some(5), None]
        );
        let nothing = waits(&BTreeMap::new());
        assert_eq!((nothing.count, nothing.longest), (0, 0));
        assert_eq!(nothing.quantiles.p5, None);
        // All cut off: nothing is known beyond that they are longer.
        let cut = waits(&BTreeMap::from([(4, (0, 3))]));
        assert_eq!((cut.longest, cut.quantiles.p5), (4, None));
    }
}
