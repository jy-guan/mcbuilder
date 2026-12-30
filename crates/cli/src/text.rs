//! Results for a person to read.

use mcbuilder_engine::report::{
    Chance, ChildPolicy, ChoiceReport, Combo, CombosPolicy, CombosReport, Difference, ExactBasis,
    ExactReport, ExactSummary, Found, HIGHER_LIMIT, Matched, Measure, MetricReport, NodePolicy,
    Opened, OptionsReport, Quantiles, Report, Searched, Signals, Spread, StateHere, Summary,
    TestedChoice, TreeInfo, TreeStep, ValueShare, Waits,
};
use mcbuilder_engine::runtime::{Counters, Odds, Trace, Value, What};

use crate::results::{Asked, Node};

/// The most values of a metric whose shares are shown.
const VALUES: usize = 12;

/// Columns, the first aligned left and the rest right, with lines of their own
/// among the rows.
#[derive(Default)]
struct Table {
    rows: Vec<Row>,
    /// Whether to move exact chances to rows of their own when the table is too wide.
    split: bool,
}

enum Row {
    Cells(Vec<String>),
    Line(String),
}

impl Table {
    fn row(&mut self, cells: Vec<String>) {
        self.rows.push(Row::Cells(cells));
    }

    fn write(&self, out: &mut String) {
        let split = self.split && self.width() > SPLIT;
        let mut rows = Vec::with_capacity(self.rows.len());
        for row in &self.rows {
            match row {
                Row::Cells(cells) if split => {
                    let (sampled, exact) = split_exact(cells);
                    rows.push(Row::Cells(sampled));
                    rows.extend(exact.map(Row::Cells));
                }
                Row::Cells(cells) => rows.push(Row::Cells(cells.clone())),
                Row::Line(line) => rows.push(Row::Line(line.clone())),
            }
        }
        let mut widths: Vec<usize> = Vec::new();
        for row in &rows {
            let Row::Cells(cells) = row else { continue };
            widths.resize(widths.len().max(cells.len()), 0);
            for (width, cell) in widths.iter_mut().zip(cells) {
                *width = (*width).max(cell.chars().count());
            }
        }
        for row in &rows {
            let line = match row {
                Row::Line(line) => line.clone(),
                Row::Cells(cells) => {
                    let mut line = String::new();
                    for (index, (cell, &width)) in cells.iter().zip(&widths).enumerate() {
                        if index == 0 {
                            line.push_str(&format!("{cell:<width$}"));
                        } else {
                            line.push_str(&format!("  {cell:>width$}"));
                        }
                    }
                    line
                }
            };
            out.push_str(line.trim_end());
            out.push('\n');
        }
    }

    /// The width that the cells take.
    fn width(&self) -> usize {
        let mut widths: Vec<usize> = Vec::new();
        for row in &self.rows {
            let Row::Cells(cells) = row else { continue };
            widths.resize(widths.len().max(cells.len()), 0);
            for (width, cell) in widths.iter_mut().zip(cells) {
                *width = (*width).max(cell.chars().count());
            }
        }
        widths.iter().map(|width| width + 2).sum()
    }
}

/// Splits each cell at its exact chance, which goes to a row of its own. `None` if no cell has one.
fn split_exact(cells: &[String]) -> (Vec<String>, Option<Vec<String>>) {
    let parts: Vec<(&str, Option<&str>)> = cells
        .iter()
        .map(|cell| match cell.split_once(" = ") {
            Some((sampled, exact)) => (sampled, Some(exact)),
            None => (cell.as_str(), None),
        })
        .collect();
    let sampled = parts.iter().map(|part| part.0.to_string()).collect();
    let exact = parts.iter().any(|part| part.1.is_some()).then(|| {
        let exact = |part: &(&str, Option<&str>)| {
            part.1
                .map_or_else(String::new, |exact| format!("= {exact}"))
        };
        parts.iter().map(exact).collect()
    });
    (sampled, exact)
}

/// A whole number with its thousands separated.
pub(crate) fn count(number: u64) -> String {
    thousands(&number.to_string())
}

fn thousands(digits: &str) -> String {
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

/// A number to about 4 significant digits, whole numbers in full.
fn number(value: f64) -> String {
    digits(value, 4)
}

/// An exact chance as a percentage, to about 5 significant digits.
fn exact_percent(share: f64) -> String {
    format!("{}%", digits(share * 100.0, 5))
}

/// A number to about `figures` significant digits, whole numbers in full.
fn digits(value: f64, figures: i32) -> String {
    let size = value.abs();
    if !value.is_finite() {
        return "-".to_string();
    }
    if size >= 1e15 || (size != 0.0 && size < 1e-4) {
        return format!("{value:.3e}");
    }
    let decimals = if value.fract() == 0.0 {
        0
    } else {
        (figures - 1 - size.log10().floor() as i32).max(0) as usize
    };
    let mut digits = format!("{size:.decimals$}");
    if digits.contains('.') {
        let end = digits.trim_end_matches('0').trim_end_matches('.').len();
        digits.truncate(end);
    }
    let (whole, part) = digits.split_at(digits.find('.').unwrap_or(digits.len()));
    let sign = if value < 0.0 { "-" } else { "" };
    format!("{sign}{}{part}", thousands(whole))
}

fn maybe(value: Option<f64>) -> String {
    value.map_or("-".to_string(), number)
}

fn percent(share: f64) -> String {
    if share.is_finite() {
        format!("{}%", number(share * 100.0))
    } else {
        "-".to_string()
    }
}

/// A share with its interval.
fn share(share: f64, low: f64, high: f64) -> String {
    let (low, high) = (number(low * 100.0), number(high * 100.0));
    format!("{} [{low}, {high}]", percent(share))
}

/// An outcome, which `end` nodes need not have.
fn outcome(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or("(no outcome)")
}

fn heading(project: &Option<String>) -> &str {
    project.as_deref().unwrap_or("Project")
}

fn policy(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or("share")
}

/// The rows of the outcomes, one column for each policy. `ends` gives the node and outcome of each
/// `end` node. An outcome with several nodes has them listed under it.
fn outcomes(
    table: &mut Table,
    outcome_names: Vec<&Option<String>>,
    ends: Vec<(&str, &Option<String>)>,
    policies: usize,
    of_outcome: impl Fn(usize, usize) -> String,
    of_end: impl Fn(usize, usize) -> String,
) {
    for (index, name) in outcome_names.into_iter().enumerate() {
        let mut row = vec![outcome(name).to_string()];
        row.extend((0..policies).map(|p| of_outcome(p, index)));
        table.row(row);
        let nodes: Vec<usize> = (0..ends.len()).filter(|&e| ends[e].1 == name).collect();
        if nodes.len() > 1 {
            for end in nodes {
                let mut row = vec![format!("  at {}", ends[end].0)];
                row.extend((0..policies).map(|p| of_end(p, end)));
                table.row(row);
            }
        }
    }
}

pub(crate) fn report(report: &Report) -> String {
    let mut out = format!(
        "{}: {} runs of each policy, seed {}",
        heading(&report.project),
        count(report.runs),
        report.seed
    );
    if report.campaign > 1 {
        out.push_str(&format!(", campaigns of {}", count(report.campaign)));
    }
    out.push_str("\nShares are shown with their 95% intervals.\n\n");

    let policies = &report.policies;
    let mut table = Table::default();
    let mut head = vec!["Outcome".to_string()];
    head.extend(policies.iter().map(|p| policy(&p.policy).to_string()));
    table.row(head);
    let first = &policies[0];
    outcomes(
        &mut table,
        first.outcomes.iter().map(|o| &o.outcome).collect(),
        first.ends.iter().map(|e| (&*e.node, &e.outcome)).collect(),
        policies.len(),
        |p, i| {
            let o = &policies[p].outcomes[i];
            share(o.share, o.low, o.high)
        },
        |p, i| {
            let e = &policies[p].ends[i];
            share(e.share, e.low, e.high)
        },
    );
    table.write(&mut out);
    if let Some(names) = &report.signals {
        signals(&mut out, report, names);
    }

    for policy in policies {
        if policy.first.is_empty() && policy.metrics.is_empty() && policy.choices.is_empty() {
            continue;
        }
        out.push('\n');
        if let Some(name) = &policy.policy {
            out.push_str(&format!("=== {name} ===\n"));
        }
        if !policy.first.is_empty() {
            let mut table = Table::default();
            table.row(cells(&[
                "Runs until first",
                "players who saw it",
                "5%",
                "25%",
                "50%",
                "75%",
                "95%",
            ]));
            for first in &policy.first {
                let mut row = vec![
                    outcome(&first.outcome).to_string(),
                    share(first.reached, first.low, first.high),
                ];
                let beyond = format!(">{}", count(report.campaign));
                row.extend(five(&first.quantiles).map(|q| q.map_or_else(|| beyond.clone(), count)));
                table.row(row);
            }
            table.write(&mut out);
        }
        if !policy.metrics.is_empty() {
            if !policy.first.is_empty() {
                out.push('\n');
            }
            metrics(&mut out, &policy.metrics);
        }
        if !policy.choices.is_empty() {
            if !policy.first.is_empty() || !policy.metrics.is_empty() {
                out.push('\n');
            }
            choices(&mut out, &policy.choices);
        }
    }
    out
}

/// The name of an option. A pass has none.
fn option(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or("(pass)")
}

/// How often the options of each choice node were available and taken.
fn choices(out: &mut String, choices: &[ChoiceReport]) {
    out.push_str("Choices: available as a share of visits, taken of the times available\n");
    for choice in choices {
        out.push_str(&format!(
            "\n{}: reached by {} runs, {} visits, {} open\n",
            choice.node,
            count(choice.runs),
            count(choice.visits),
            count(choice.open)
        ));
        let mut table = Table::default();
        table.row(cells(&["option", "available", "taken"]));
        for found in &choice.options {
            let of = |part: u64, whole: u64| percent(part as f64 / whole as f64);
            table.row(vec![
                option(&found.option).to_string(),
                of(found.available, choice.visits),
                of(found.taken, found.available),
            ]);
        }
        table.write(out);
    }
}

pub(crate) fn options(report: &OptionsReport) -> String {
    let mut out = format!(
        "{}: every option tried, {} runs of each policy, seed {}",
        heading(&report.project),
        count(report.runs),
        report.seed
    );
    if report.campaign > 1 {
        out.push_str(&format!(", campaigns of {}", count(report.campaign)));
    }
    out.push_str(
        "\nDifferences are from the policy's own choice at the same moments, with their 95% \
         intervals.\n",
    );
    // `win` and the `progress` of the signals, or everything without either.
    let key = |measure: &Measure| {
        measure.of == "outcome" || Some(&measure.measure) == report.progress.as_ref()
    };
    let mut shown: Vec<usize> = (0..report.measures.len())
        .filter(|&i| key(&report.measures[i]))
        .collect();
    if shown.is_empty() {
        shown = (0..report.measures.len()).collect();
    }
    if report.policies.iter().all(|p| p.choices.is_empty()) {
        out.push_str("\nThe project has no choice nodes, so there is nothing to try.\n");
        return out;
    }
    for policy in &report.policies {
        out.push('\n');
        if let Some(name) = &policy.policy {
            out.push_str(&format!("=== {name} ===\n"));
        }
        for (index, choice) in policy.choices.iter().enumerate() {
            if index > 0 {
                out.push('\n');
            }
            tested(&mut out, &report.measures, &shown, choice);
        }
    }
    out
}

/// The tests of one node, a part of a table for each measure shown.
fn tested(out: &mut String, measures: &[Measure], shown: &[usize], choice: &TestedChoice) {
    if choice.tests == 0 {
        out.push_str(&format!(
            "{}: not tested, as no run had something to choose here\n",
            choice.node
        ));
        return;
    }
    let share = |measure: &Measure| measure.kind == "boolean";
    let own: Vec<String> = shown
        .iter()
        .map(|&i| {
            let value = mean(Some(choice.own[i].mean), share(&measures[i]));
            format!("{} {value}", measures[i].measure)
        })
        .collect();
    out.push_str(&format!(
        "{}: {} tests. The policy's own choice: {}\n",
        choice.node,
        count(choice.tests),
        own.join(", ")
    ));
    let mut table = Table::default();
    for &i in shown {
        let measure = &measures[i];
        let (value, apart, scale) = if share(measure) {
            ("share", "difference, points", 100.0)
        } else {
            ("mean", "difference", 1.0)
        };
        table.row(cells(&[
            &measure.measure,
            "tests",
            "own",
            value,
            apart,
            "highest",
        ]));
        for found in &choice.options {
            let mut row = vec![
                format!("  {}", option(&found.option)),
                count(found.tests),
                found.own.map_or("-".to_string(), percent),
            ];
            match found.results.get(i) {
                Some(result) => row.extend([
                    mean(Some(result.mean), share(measure)),
                    difference(&result.difference, scale),
                    percent(result.highest),
                ]),
                None => row.extend(["-", "-", "-"].map(str::to_string)),
            }
            table.row(row);
        }
    }
    table.write(out);
}

/// A difference in a measure, in points for a share.
fn apart(found: &Option<Difference>, boolean: bool) -> String {
    let scale = if boolean { 100.0 } else { 1.0 };
    found
        .as_ref()
        .map_or("-".to_string(), |found| difference(found, scale))
}

/// The same without its interval.
fn point(found: Option<&Difference>, boolean: bool) -> String {
    let scale = if boolean { 100.0 } else { 1.0 };
    found.map_or("-".to_string(), |found| signed(found.difference * scale))
}

pub(crate) fn combos(report: &CombosReport) -> String {
    let measure = &report.measure;
    let boolean = measure.kind == "boolean";
    let mut out = format!(
        "{}: pairs of items by {}, {} runs for each, seed {}\n",
        heading(&report.project),
        measure.measure,
        count(report.runs),
        report.seed
    );
    let given = match &report.at {
        Some(at) => format!("before {at}"),
        None => "when a run begins".to_string(),
    };
    out.push_str(&format!(
        "{} items tried, {} pairs, given into {} {given}.\n",
        report.items.len(),
        count(report.tried),
        report.into
    ));
    if report.screen > 0 {
        let kept = match report.top {
            1 => "the highest".to_string(),
            top => format!(
                "the {} highest and {} lowest",
                count(top.div_ceil(2)),
                count(top / 2)
            ),
        };
        out.push_str(&format!(
            "All were tried with {} runs, and {kept} measured again.\n",
            count(report.screen)
        ));
    }
    let unit = if boolean { ", in points" } else { "" };
    out.push_str(&format!(
        "Combo is both - A - B + neither{unit}. Its 95% intervals hold for a policy's pairs at \
         once.\nA, B and both are from a run with neither. Held: the share of normal runs that \
         held both.\n"
    ));
    for policy in &report.policies {
        out.push('\n');
        if let Some(name) = &policy.policy {
            out.push_str(&format!("=== {name} ===\n"));
        }
        combo_policy(&mut out, report, policy);
    }
    out
}

/// What the pairs of one policy did.
fn combo_policy(out: &mut String, report: &CombosReport, policy: &CombosPolicy) {
    let boolean = report.measure.kind == "boolean";
    let normal = match &policy.normal {
        Some(found) => {
            let value = mean(Some(found.mean), boolean);
            let bounds = match (found.low, found.high) {
                (Some(low), Some(high)) => {
                    let scale = if boolean { 100.0 } else { 1.0 };
                    format!(" [{}, {}]", number(low * scale), number(high * scale))
                }
                _ => String::new(),
            };
            format!("Normal {} {value}{bounds}", report.measure.measure)
        }
        None => "No run got the items".to_string(),
    };
    let mut line = normal;
    if policy.granted > 0 && policy.granted < report.runs {
        line.push_str(&format!(". {} runs got the items", count(policy.granted)));
    }
    line.push('.');
    if let Some(could_miss) = policy.could_miss {
        let scale = if boolean { 100.0 } else { 1.0 };
        let mut missed = format!(
            "Screening could miss combos up to {}",
            signed(could_miss.above * scale)
        );
        if let Some(below) = could_miss.below {
            missed.push_str(&format!(", and down to {}", signed(below * scale)));
        }
        if boolean {
            missed.push_str(" points");
        }
        missed.push('.');
        // On a line of its own where both would make too long a one.
        let fits = line.chars().count() + 1 + missed.chars().count() <= 100;
        line.push(if fits { ' ' } else { '\n' });
        line.push_str(&missed);
    }
    out.push_str(&line);
    out.push('\n');
    if policy.pairs.is_empty() {
        return;
    }
    let mut table = Table::default();
    table.row(cells(&[
        "pair", "combo", "A alone", "B alone", "both", "held",
    ]));
    // Long names take a line of their own, so that the table stays narrow.
    let name = |pair: &Combo| pair.items.join(" + ");
    let numbers = |pair: &Combo| {
        let alone = |side: usize| point(pair.alone.as_ref().map(|alone| &alone[side]), boolean);
        [
            apart(&pair.combo, boolean),
            alone(0),
            alone(1),
            point(pair.both.as_ref(), boolean),
            percent(pair.held.share),
        ]
    };
    let widest = |of: &dyn Fn(&Combo) -> usize| policy.pairs.iter().map(of).max().unwrap_or(0);
    let names = widest(&|pair| name(pair).chars().count());
    // Each column is as wide as its widest cell, or its head, and two apart.
    let heads = [5, 7, 7, 4, 4];
    let values: usize = (0..5)
        .map(|column| {
            let cell = widest(&|pair| numbers(pair)[column].chars().count());
            2 + cell.max(heads[column])
        })
        .sum();
    let own_line = names + values > 100;
    for pair in &policy.pairs {
        let first = if own_line {
            table.rows.push(Row::Line(name(pair)));
            String::new()
        } else {
            name(pair)
        };
        table.row([first].into_iter().chain(numbers(pair)).collect());
    }
    table.write(out);
}

/// A table with one column for each policy.
fn compared(report: &Report, title: String) -> Table {
    let mut table = Table::default();
    let mut head = vec![title];
    head.extend(
        report
            .policies
            .iter()
            .map(|p| policy(&p.policy).to_string()),
    );
    table.row(head);
    table
}

/// The signals that compare the policies, each if it is reported.
fn signals(out: &mut String, report: &Report, names: &Signals) {
    let policies: Vec<_> = report
        .policies
        .iter()
        .filter_map(|p| p.signals.as_ref())
        .collect();
    let Some(first) = policies.first() else {
        return;
    };
    let mut write = |table: Table| {
        out.push('\n');
        table.write(out);
    };
    let percents = ["5%", "25%", "50%", "75%", "95%"];
    if first.losses.is_some() {
        let margin = names.margin.as_deref().unwrap_or_default();
        let mut table = compared(report, format!("Lost runs: {margin}"));
        let losses = || policies.iter().filter_map(|p| p.losses.as_ref());
        for (index, label) in percents.into_iter().enumerate() {
            let mut row = vec![label.to_string()];
            row.extend(losses().map(|l| maybe(five(&l.margin.quantiles).nth(index).flatten())));
            table.row(row);
        }
        if let Some(near) = names.near {
            let mut row = vec![format!("within {} of winning", number(near))];
            row.extend(losses().map(|l| {
                let near = l.near.as_ref();
                near.map_or("-".to_string(), |n| share(n.share, n.low, n.high))
            }));
            table.row(row);
        }
        write(table);
    }
    if let (Some(_), Some(progress)) = (&names.win, &names.progress) {
        if let Some(rows) = &first.wall {
            let title = format!("Lost at each {progress}, of the runs that reached it");
            let mut table = compared(report, title);
            for (index, row) in rows.iter().enumerate() {
                let mut cells = vec![number(row.value)];
                cells.extend(policies.iter().map(|p| {
                    let row = p.wall.as_ref().map(|wall| &wall[index]);
                    match row.and_then(|r| Some((r.share?, r.low?, r.high?))) {
                        Some((value, low, high)) => share(value, low, high),
                        None => "-".to_string(),
                    }
                }));
                table.row(cells);
            }
            write(table);
        } else {
            let mut table = Table::default();
            table.rows.push(Row::Line(format!(
                "There are over 50 values of {progress}, so it is not shown where runs end: use \
                 a coarser metric, such as \"floor({progress} / 100)\"."
            )));
            write(table);
        }
    }
    if first.waits.is_some() {
        let mut table = compared(report, "Runs from one win to the next".to_string());
        let waits = || policies.iter().filter_map(|p| p.waits.as_ref());
        for (index, label) in percents.into_iter().enumerate() {
            let mut row = vec![label.to_string()];
            row.extend(waits().map(|w| wait(w, index)));
            table.row(row);
        }
        write(table);
    }
    if !report.gaps.is_empty() {
        let mut table = Table::default();
        let mut head = vec!["Gaps".to_string()];
        let first = &report.gaps[0];
        if first.win.is_some() {
            head.push("win, points".to_string());
        }
        if first.progress.is_some() {
            head.push(names.progress.clone().unwrap_or_default());
        }
        table.row(head);
        for gap in &report.gaps {
            let pair = format!("{} - {}", policy(&gap.policy), policy(&gap.other));
            let mut row = vec![pair];
            row.extend(gap.win.iter().map(|win| difference(win, 100.0)));
            row.extend(
                gap.progress
                    .iter()
                    .map(|progress| difference(progress, 1.0)),
            );
            table.row(row);
        }
        write(table);
    }
}

/// One quantile of the waits.
fn wait(waits: &Waits, index: usize) -> String {
    match five(&waits.quantiles).nth(index).flatten() {
        _ if waits.count == 0 => "-".to_string(),
        Some(runs) => count(runs),
        None => format!(">{}", count(waits.longest)),
    }
}

/// A number with its sign, unless it is 0.
fn signed(value: f64) -> String {
    let sign = if value > 0.0 { "+" } else { "" };
    format!("{sign}{}", number(value))
}

/// A difference with its interval, if it has one.
fn difference(found: &Difference, scale: f64) -> String {
    let value = signed(found.difference * scale);
    match (found.low, found.high) {
        (Some(low), Some(high)) => {
            format!(
                "{value} [{}, {}]",
                signed(low * scale),
                signed(high * scale)
            )
        }
        _ => value,
    }
}

fn cells(cells: &[&str]) -> Vec<String> {
    cells.iter().map(|cell| cell.to_string()).collect()
}

fn five<T: Copy>(quantiles: &Quantiles<T>) -> impl Iterator<Item = T> {
    let q = quantiles;
    [q.p5, q.p25, q.p50, q.p75, q.p95].into_iter()
}

/// The shares of each value, if they are few.
fn values(table: &mut Table, values: &Option<Vec<ValueShare>>, boolean: bool) {
    let Some(values) = values else { return };
    if values.is_empty() || values.len() > VALUES {
        return;
    }
    let shown: Vec<String> = values
        .iter()
        .map(|v| {
            let value = if boolean {
                (v.value != 0.0).to_string()
            } else {
                number(v.value)
            };
            format!("{value}: {}", percent(v.share))
        })
        .collect();
    table
        .rows
        .push(Row::Line(format!("  values  {}", shown.join(", "))));
}

/// A value of `by`, or of a variable.
fn group(value: &Value) -> String {
    match value {
        Value::Number(n) => number(*n),
        Value::Boolean(b) => b.to_string(),
        Value::Text(text) => text.clone(),
    }
}

/// The mean of a boolean is a share.
fn mean(value: Option<f64>, boolean: bool) -> String {
    match value {
        Some(value) if boolean => percent(value),
        value => maybe(value),
    }
}

fn metrics(out: &mut String, metrics: &[MetricReport<Summary>]) {
    let mut table = Table::default();
    table.row(cells(&[
        "Metric",
        "count",
        "mean",
        "95% of mean",
        "sd",
        "min",
        "5%",
        "25%",
        "50%",
        "75%",
        "95%",
        "max",
    ]));
    for metric in metrics {
        let boolean = metric.kind == "boolean";
        let row = |label: String, s: &Summary| {
            let interval = match (s.low, s.high) {
                (Some(low), Some(high)) if boolean => {
                    format!("[{}, {}]", number(low * 100.0), number(high * 100.0))
                }
                (Some(low), Some(high)) => format!("[{}, {}]", number(low), number(high)),
                _ => "-".to_string(),
            };
            let mut row = vec![
                label,
                count(s.count),
                mean(s.mean, boolean),
                interval,
                maybe(s.sd),
                maybe(s.min),
            ];
            row.extend(five(&s.quantiles).map(maybe));
            row.push(maybe(s.max));
            row
        };
        table.row(row(metric.metric.clone(), &metric.all));
        values(&mut table, &metric.all.values, boolean);
        for by in &metric.by {
            table.row(row(format!("  by {}", group(&by.group)), &by.summary));
        }
        // With one outcome, this would repeat the whole.
        if metric.outcomes.len() > 1 {
            for part in metric.outcomes.iter().filter(|o| o.summary.count > 0) {
                let label = format!("  outcome {}", outcome(&part.outcome));
                table.row(row(label, &part.summary));
            }
        }
    }
    table.write(out);
}

pub(crate) fn exact(report: &ExactReport) -> String {
    let mut out = format!("{}: exact chances\n\n", heading(&report.project));
    let policies = &report.policies;
    let mut table = Table::default();
    let mut head = vec!["Outcome".to_string()];
    head.extend(policies.iter().map(|p| policy(&p.policy).to_string()));
    table.row(head);
    let first = &policies[0];
    outcomes(
        &mut table,
        first.outcomes.iter().map(|o| &o.outcome).collect(),
        first.ends.iter().map(|e| (&*e.node, &e.outcome)).collect(),
        policies.len(),
        |p, i| percent(policies[p].outcomes[i].share),
        |p, i| percent(policies[p].ends[i].share),
    );
    if policies.iter().any(|p| p.unfinished > 0.0) {
        let mut row = vec!["unfinished".to_string()];
        row.extend(policies.iter().map(|p| percent(p.unfinished)));
        table.row(row);
    }
    let mut row = vec!["states followed".to_string()];
    row.extend(policies.iter().map(|p| count(p.states as u64)));
    table.row(row);
    table.write(&mut out);

    for policy in policies {
        if policy.metrics.is_empty() {
            continue;
        }
        out.push('\n');
        if let Some(name) = &policy.policy {
            out.push_str(&format!("=== {name} ===\n"));
        }
        exact_metrics(&mut out, &policy.metrics);
    }
    out
}

fn exact_metrics(out: &mut String, metrics: &[MetricReport<ExactSummary>]) {
    let mut table = Table::default();
    table.row(cells(&[
        "Metric", "chance", "mean", "sd", "min", "5%", "25%", "50%", "75%", "95%", "max",
    ]));
    for metric in metrics {
        let boolean = metric.kind == "boolean";
        let row = |label: String, chance: Option<f64>, s: &ExactSummary| {
            let mut row = vec![
                label,
                chance.map_or(String::new(), percent),
                mean(s.mean, boolean),
                maybe(s.sd),
                maybe(s.min),
            ];
            row.extend(five(&s.quantiles).map(maybe));
            row.push(maybe(s.max));
            row
        };
        table.row(row(metric.metric.clone(), None, &metric.all));
        values(&mut table, &metric.all.values, boolean);
        for by in &metric.by {
            let label = format!("  by {}", group(&by.group));
            table.row(row(label, by.share, &by.summary));
        }
        if metric.outcomes.len() > 1 {
            for part in &metric.outcomes {
                if part.share == Some(0.0) {
                    continue;
                }
                let label = format!("  outcome {}", outcome(&part.outcome));
                table.row(row(label, part.share, &part.summary));
            }
        }
    }
    table.write(out);
}

fn odds(option: &Odds) -> String {
    let detail = match (option.chance, option.score) {
        _ if !option.available => "unavailable".to_string(),
        (Some(chance), _) => percent(chance),
        (None, score) => format!("score {}", maybe(score)),
    };
    format!("{} ({detail})", option.name)
}

fn list(names: &[String]) -> String {
    format!("[{}]", names.join(", "))
}

/// The items of a collection, each with its counters.
fn held(names: &[String], counters: &[Counters]) -> String {
    let shown: Vec<String> = names
        .iter()
        .enumerate()
        .map(|(index, name)| match counters.get(index) {
            Some(Counters(counters)) if !counters.is_empty() => {
                let counters: Vec<String> = counters
                    .iter()
                    .map(|(counter, value)| format!("{counter} {}", number(*value)))
                    .collect();
                format!("{name} ({})", counters.join(", "))
            }
            _ => name.clone(),
        })
        .collect();
    list(&shown)
}

fn decision(kind: &str, options: &[Odds], picked: &str) -> String {
    let options: Vec<String> = options.iter().map(odds).collect();
    format!("{kind}: {} -> {picked}", options.join(", "))
}

fn entry(what: &What) -> String {
    match what {
        What::Chance { options, picked } => decision("chance", options, picked),
        What::Choice { options, picked } => decision("choice", options, picked),
        What::Draw {
            from,
            into,
            kept,
            items,
            counters,
        } => {
            let from = from.as_ref().map(|from| format!(" from {from}"));
            let from = from.unwrap_or_default();
            let how = if *kept == 0 { " into" } else { ", adding to" };
            format!("draw{from}{how} {into}: {}", held(items, counters))
        }
        What::Grant { items, to } => format!("given {} in {to}", items.join(", ")),
        What::Event { event } => format!("event {event}"),
        What::Item { item } => format!("item {item}"),
        What::Ability { item, ability } => format!("item {item} uses {ability}"),
        What::Status { status } => format!("status {status}"),
        What::Note { module, text } => format!("{module}: {text}"),
        What::Change { variable, from, to } => {
            format!("{variable}: {} -> {}", group(from), group(to))
        }
        What::Collection {
            collection,
            from,
            to,
            from_counters,
            to_counters,
        } => {
            let from = held(from, from_counters);
            format!("{collection}: {from} -> {}", held(to, to_counters))
        }
        What::Counter {
            collection,
            index,
            item,
            counter,
            from,
            to,
        } => {
            let place = index + 1;
            let (from, to) = (number(*from), number(*to));
            format!("{item} (number {place} in {collection}): {counter} {from} -> {to}")
        }
        What::Gained { status, left } => format!("gained {status}, {left} to go"),
        What::Counted { status, from, to } => format!("{status} stack: {from} -> {to} to go"),
        What::Ended { status } => format!("{status} stack ended"),
        What::Record { metric, value, by } => {
            let by = by.as_ref().map(|by| format!(" (by {})", group(by)));
            let by = by.unwrap_or_default();
            format!("record {metric} = {}{by}", group(value))
        }
    }
}

pub(crate) fn trace(trace: &Trace) -> String {
    let mut out = format!("{}: run {}", heading(&trace.project), trace.run);
    if let Some(policy) = &trace.policy {
        out.push_str(&format!(", policy {policy}"));
    }
    out.push_str(&format!(", seed {}", trace.seed));
    if trace.campaign > 1 {
        out.push_str(&format!(", campaigns of {}", count(trace.campaign)));
    }
    out.push('\n');
    if !trace.start.is_empty() {
        out.push_str("\nAt the start:\n");
        for (collection, items) in &trace.start {
            let counters = trace.start_counters.get(collection);
            let counters = counters.map_or(&[][..], Vec::as_slice);
            out.push_str(&format!("   {collection}: {}\n", held(items, counters)));
        }
    }
    for (number, step) in trace.steps.iter().enumerate() {
        out.push_str(&format!("\n{}. {}\n", number + 1, step.node));
        for event in &step.events {
            let indent = 3 + 2 * event.depth as usize;
            out.push_str(&format!("{:indent$}{}\n", "", entry(&event.what)));
        }
    }
    out.push('\n');
    if let Some(ungiven) = &trace.ungiven {
        let (items, into) = (ungiven.items.join(", "), &ungiven.into);
        let why = match &ungiven.at {
            None => format!("'{into}' had no room for them when it began"),
            Some(at) => format!("it never visited {at} with room for them in '{into}'"),
        };
        out.push_str(&format!("The run was never given {items}: {why}.\n"));
    }
    match (&trace.error, &trace.end) {
        (Some(error), _) => out.push_str(&format!("Failed: {error}\n")),
        (None, end) => {
            let end = end.as_deref().unwrap_or_default();
            out.push_str(&format!("Ended at {end}"));
            if let Some(outcome) = &trace.outcome {
                out.push_str(&format!(", outcome {outcome}"));
            }
            out.push('\n');
        }
    }
    out
}

/// The width that the lines of a tree aim to stay within.
const WIDTH: usize = 100;

/// A tree wider than this has its exact chances on lines of their own.
const SPLIT: usize = 120;

/// The most items of a collection that are named.
const HELD: usize = 5;

/// One line of a tree: a label and a cell for each policy, or text alone.
enum Branch {
    Cells(String, Vec<String>),
    Line(String),
}

fn one_decimal(share: f64) -> String {
    format!("{:.1}", share * 100.0)
}

/// A chance with its interval and number of runs.
fn chance(chance: &Chance) -> String {
    format!(
        "{}% ({}–{}) {}",
        one_decimal(chance.share),
        one_decimal(chance.low),
        one_decimal(chance.high),
        count(chance.runs)
    )
}

/// A chance of runs, and the exact one beside it. Without runs, only the exact one is of use.
fn beside(sampled: &Chance, found: Option<f64>) -> String {
    match found {
        Some(share) if sampled.runs == 0 => format!("0 runs = {}", exact_percent(share)),
        Some(share) => format!("{} = {}", chance(sampled), exact_percent(share)),
        None => chance(sampled),
    }
}

/// The cell of a step of a child.
fn step_cell(numbers: &ChildPolicy) -> String {
    let found = numbers.exact.map(|e| e.step);
    match &numbers.step {
        Some(step) if step.runs > 0 => beside(step, found),
        Some(step) if found.is_some_and(|share| share > 0.0) => beside(step, found),
        _ => "not taken".to_string(),
    }
}

/// What the exact numbers of a node follow from, for one policy.
fn basis(held: &NodePolicy) -> Vec<String> {
    let exact = &held.exact;
    let states = |states: usize| {
        let noun = if states == 1 { "state" } else { "states" };
        format!("{} {noun}", count(states as u64))
    };
    let mut lines = vec![match &exact.basis {
        // An empty spread: the policy never takes the path.
        ExactBasis::Start { states: 0 } | ExactBasis::Shared { states: 0, .. } => {
            "Exact: no run can get here".to_string()
        }
        ExactBasis::Start { states: found } => {
            format!("Exact from the start, {}", states(*found))
        }
        ExactBasis::Shared { at, why, runs, .. } => {
            let at = if at.is_empty() {
                "the start".to_string()
            } else {
                TreeStep::path_text(at)
            };
            let all = if *runs == 1 {
                "the only run was".to_string()
            } else {
                format!("all {} runs were", count(*runs))
            };
            format!("Exact from {at}, where {all} in one state: {}", raised(why))
        }
        ExactBasis::None { why } => format!("Not exact: {}", raised(why)),
    }];
    if exact.unfinished > 0.0 {
        lines.push(format!(
            "No next step within the step limit: {}",
            exact_percent(exact.unfinished)
        ));
    }
    lines
}

/// Whether the spread is not empty. Where it is, the basis says all there is.
fn reachable(held: &NodePolicy) -> bool {
    !matches!(
        held.exact.basis,
        ExactBasis::Start { states: 0 } | ExactBasis::Shared { states: 0, .. }
    )
}

/// A reason why numbers are not exact, with how to raise the limit of states if it is that.
fn raised(why: &str) -> String {
    why.replace(
        HIGHER_LIMIT,
        &format!("{HIGHER_LIMIT} (raise it with --most)"),
    )
}

/// Why what follows is not exact, for each policy that has a reason. It is said once if it is the
/// same for all.
fn unsolved(policies: &[NodePolicy], names: &[Option<String>]) -> Vec<String> {
    let line = |why: &str| format!("What follows is not exact: {}", raised(why));
    let mut found = policies.iter().filter(|held| reachable(held));
    let first = found.next().and_then(|held| held.exact.unsolved.as_ref());
    if let Some(why) = first
        && found.all(|held| held.exact.unsolved.as_ref() == Some(why))
    {
        return vec![line(why)];
    }
    let each = policies.iter().zip(names);
    let each = each.filter(|(held, _)| reachable(held));
    each.filter_map(|(held, name)| {
        let why = line(held.exact.unsolved.as_ref()?);
        Some(match name {
            Some(name) => format!("{name}: {why}"),
            None => why,
        })
    })
    .collect()
}

/// Words on lines of at most [`WIDTH`], all but the first indented.
fn prose(out: &mut String, text: &str) {
    let mut line = String::new();
    for word in text.split(' ') {
        if !line.trim().is_empty() && line.chars().count() + 1 + word.chars().count() > WIDTH {
            out.push_str(&format!("{line}\n"));
            line = "  ".to_string();
        } else if !line.is_empty() {
            line.push(' ');
        }
        line.push_str(word);
    }
    out.push_str(&format!("{line}\n"));
}

/// Parts joined by `separator` on lines of at most [`WIDTH`], each indented.
fn wrapped(out: &mut String, indent: &str, parts: &[String], separator: &str) {
    let mut line = String::new();
    for part in parts {
        let width = indent.len() + line.chars().count() + separator.len() + part.chars().count();
        if !line.is_empty() && width > WIDTH {
            out.push_str(&format!("{indent}{line}{}\n", separator.trim_end()));
            line.clear();
        }
        if !line.is_empty() {
            line.push_str(separator);
        }
        line.push_str(part);
    }
    if !line.is_empty() {
        out.push_str(&format!("{indent}{line}\n"));
    }
}

fn state(out: &mut String, indent: &str, state: &StateHere) {
    let variables: Vec<String> = state
        .variables
        .iter()
        .map(|held| {
            let name = &held.variable;
            match &held.spread {
                Spread::Same { value } => format!("{name} {}", group(value)),
                Spread::Numbers { mean, min, max } => {
                    let (mean, min, max) = (number(*mean), number(*min), number(*max));
                    format!("{name} {mean} ({min}–{max})")
                }
                Spread::Booleans { share } => format!("{name} true in {}", percent(*share)),
                Spread::Texts { values } => {
                    let values: Vec<String> = values
                        .iter()
                        .map(|v| format!("{} {}", v.value, percent(v.share)))
                        .collect();
                    format!("{name} {}", values.join(" or "))
                }
            }
        })
        .collect();
    wrapped(out, indent, &variables, "; ");
    for held in &state.collections {
        let mut items: Vec<String> = held
            .items
            .iter()
            .take(HELD)
            .map(|item| format!("{} {}", item.item, percent(item.share)))
            .collect();
        if held.items.len() > HELD {
            items.push(format!("{} more", held.items.len() - HELD));
        }
        if items.is_empty() {
            items.push("nothing".to_string());
        }
        items[0] = format!("{}: {}", held.collection, items[0]);
        wrapped(out, indent, &items, ", ");
    }
    let statuses: Vec<String> = state
        .statuses
        .iter()
        .map(|held| format!("{} {}", held.status, percent(held.share)))
        .collect();
    if !statuses.is_empty() {
        out.push_str(&format!("{indent}statuses: {}\n", statuses.join(", ")));
    }
}

/// The lines of the children shown below a node, and of theirs.
fn branches(lines: &mut Vec<Branch>, node: &Node, level: usize, depth: u32) {
    if depth == 0 {
        return;
    }
    let indent = "  ".repeat(level);
    let children = node.opened.children.iter().zip(&node.below).enumerate();
    for (index, (child, below)) in children.filter(|(_, (child, _))| child.shown) {
        let cells = child.policies.iter().map(step_cell);
        let label = format!("{indent}{}", TreeStep::path_text(&child.chain));
        lines.push(Branch::Cells(label, cells.collect()));
        if let Some(below) = below {
            branches(lines, below, level + 1, depth - 1);
        }
        // A sibling of the child, since its path holds only the steps before the choice.
        untaken(lines, &node.opened, Some(index), level);
    }
    let others = &node.opened.others;
    if others.children > 0 {
        let shares: Vec<String> = others
            .policies
            .iter()
            .map(|p| match p.share {
                Some(share) => format!("{}%", one_decimal(share)),
                None => "-".to_string(),
            })
            .collect();
        let noun = if others.children == 1 {
            "other"
        } else {
            "others"
        };
        lines.push(Branch::Line(format!(
            "{indent}{} {noun}: {}",
            count(others.children as u64),
            shares.join(", ")
        )));
    }
    untaken(lines, &node.opened, None, level);
}

/// The lines of the ways not taken at a child, or with no `child`, at the node itself. Each says
/// the steps from the node, or from the start for one before it.
fn untaken(lines: &mut Vec<Branch>, node: &Opened, child: Option<usize>, level: usize) {
    let indent = "  ".repeat(level);
    let base = node.path.len() + node.chain.len();
    for one in node.untaken.iter().filter(|one| one.child == child) {
        let from = if one.path.len() > base { base } else { 0 };
        let label = format!("{indent}{}", TreeStep::path_text(&one.path[from..]));
        let cells = one.policies.iter().map(|&could| match could {
            0 => "-".to_string(),
            could => format!("could: {}", count(could)),
        });
        lines.push(Branch::Cells(label, cells.collect()));
    }
}

/// What a forced step changes, a line for each policy with runs.
fn what_if(out: &mut String, info: &TreeInfo, policies: &[NodePolicy]) {
    if policies.iter().all(|held| held.what_if.is_none()) {
        return;
    }
    out.push_str("\nWhat the force changes, for the same runs\n");
    let progress = info.progress.as_deref().unwrap_or("progress");
    for (held, name) in policies.iter().zip(&info.policies) {
        let Some(what) = &held.what_if else { continue };
        let mut parts = vec![format!(
            "could take it: {} of {}",
            count(what.runs),
            count(what.stood)
        )];
        let found = [
            (&what.win, "win points", 100.0),
            (&what.progress, progress, 1.0),
        ];
        parts.extend(found.into_iter().filter_map(|(change, name, scale)| {
            Some(format!("{name} {}", difference(change.as_ref()?, scale)))
        }));
        let name = name.as_deref().map(|name| format!("{name}: "));
        prose(
            out,
            &format!("{}{}", name.unwrap_or_default(), parts.join(", ")),
        );
    }
}

/// Writes lines with the cells in columns after the labels. A label too long
/// for that has a line of its own, and its cells follow on the next.
fn columns(out: &mut String, lines: &[Branch], split: bool) {
    let mut widths: Vec<usize> = Vec::new();
    let mut label_width = 0;
    for line in lines {
        let Branch::Cells(label, cells) = line else {
            continue;
        };
        label_width = label_width.max(label.chars().count());
        widths.resize(widths.len().max(cells.len()), 0);
        for (width, cell) in widths.iter_mut().zip(cells) {
            *width = (*width).max(cell.chars().count());
        }
    }
    let cells_width: usize = widths.iter().map(|width| width + 2).sum();
    if split && cells_width + 24 > SPLIT {
        let mut apart = Vec::with_capacity(lines.len());
        for line in lines {
            match line {
                Branch::Line(text) => apart.push(Branch::Line(text.clone())),
                Branch::Cells(label, cells) => {
                    let (sampled, exact) = split_exact(cells);
                    apart.push(Branch::Cells(label.clone(), sampled));
                    apart.extend(exact.map(|exact| Branch::Cells(String::new(), exact)));
                }
            }
        }
        return columns(out, &apart, false);
    }
    let label_width = label_width.min(WIDTH.saturating_sub(cells_width).max(24));
    for line in lines {
        let text = match line {
            Branch::Line(text) => text.clone(),
            Branch::Cells(label, cells) => {
                let mut text = label.clone();
                if label.chars().count() > label_width {
                    out.push_str(&text);
                    out.push('\n');
                    text.clear();
                }
                let mut text = format!("{text:<label_width$}");
                for (cell, &width) in cells.iter().zip(&widths) {
                    text.push_str(&format!("  {cell:>width$}"));
                }
                text
            }
        };
        out.push_str(text.trim_end());
        out.push('\n');
    }
}

/// A row for each outcome and metric of how the runs of a node end.
fn follows_rows(table: &mut Table, policies: &[NodePolicy]) {
    // Every policy that gets here has the same outcomes and metrics.
    let sampled = policies.iter().find_map(|p| p.follows.as_ref());
    let solved = policies.iter().find_map(|p| p.exact.follows.as_ref());
    let outcomes: Vec<&Option<String>> = match (sampled, solved) {
        (Some(follows), _) => follows.outcomes.iter().map(|o| &o.outcome).collect(),
        (None, Some(follows)) => follows.outcomes.iter().map(|o| &o.outcome).collect(),
        (None, None) => Vec::new(),
    };
    let metrics: Vec<&String> = match (sampled, solved) {
        (Some(follows), _) => follows.metrics.iter().map(|m| &m.metric).collect(),
        (None, Some(follows)) => follows.metrics.iter().map(|m| &m.metric).collect(),
        (None, None) => Vec::new(),
    };
    let with_exact = |found: String, exact: Option<String>| match exact {
        Some(exact) => format!("{found} = {exact}"),
        None => found,
    };
    for (index, name) in outcomes.into_iter().enumerate() {
        let mut row = vec![outcome(name).to_string()];
        row.extend(policies.iter().map(|p| {
            let found = p.follows.as_ref().map_or("-".to_string(), |follows| {
                let o = &follows.outcomes[index];
                share(o.share, o.low, o.high)
            });
            let solved = p.exact.follows.as_ref();
            with_exact(
                found,
                solved.map(|f| exact_percent(f.outcomes[index].share)),
            )
        }));
        table.row(row);
    }
    for (index, metric) in metrics.into_iter().enumerate() {
        let mut row = vec![format!("{metric} (mean)")];
        row.extend(policies.iter().map(|p| {
            let found = p.follows.as_ref().map_or("-".to_string(), |follows| {
                let m = &follows.metrics[index];
                match (m.low, m.high) {
                    (Some(low), Some(high)) => {
                        format!("{} [{}, {}]", number(m.mean), number(low), number(high))
                    }
                    _ => number(m.mean),
                }
            });
            let solved = p.exact.follows.as_ref();
            let mean = solved.and_then(|f| f.metrics[index].mean);
            with_exact(found, mean.map(|mean| digits(mean, 5)))
        }));
        table.row(row);
    }
}

/// The lines that say what a tree is of.
fn tree_heading(info: &TreeInfo) -> String {
    let unfolded = if info.unfolded.is_empty() {
        "none".to_string()
    } else {
        info.unfolded.join(", ")
    };
    format!(
        "{}: {} runs of each policy, seed {}\nPolicies: {}. Unfolded: {unfolded}.\n\n",
        heading(&info.project),
        count(info.runs),
        info.seed,
        info.policies
            .iter()
            .map(|p| p.as_deref().unwrap_or("(none)"))
            .collect::<Vec<_>>()
            .join(", ")
    )
}

/// The name of each policy of a tree, at the head of its columns.
fn tree_names(info: &TreeInfo) -> Vec<String> {
    let names = info.policies.iter();
    names.map(|p| policy(p).to_string()).collect()
}

/// The nodes asked for, each in turn.
pub(crate) fn tree(info: &TreeInfo, asked: &[Asked], depth: u32) -> String {
    let mut out = tree_heading(info);
    for (index, one) in asked.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }
        match one {
            Asked::Node(node) => tree_node(&mut out, info, node, depth),
            Asked::Lost { path, error } => {
                out.push_str(&format!("At {}\n", TreeStep::path_text(path)));
                prose(&mut out, &error.to_string());
            }
        }
    }
    out
}

fn tree_node(out: &mut String, info: &TreeInfo, node: &Node, depth: u32) {
    let opened = &node.opened;
    let names = tree_names(info);
    if opened.path.is_empty() {
        out.push_str("At the start\n");
    } else {
        out.push_str(&format!("At {}\n", TreeStep::path_text(&opened.path)));
    }
    if !opened.chain.is_empty() {
        let chain = TreeStep::path_text(&opened.chain);
        out.push_str(&format!("Every run first takes: {chain}\n"));
    }
    for (held, name) in opened.policies.iter().zip(&info.policies) {
        for line in basis(held) {
            match name {
                Some(name) => prose(out, &format!("{name}: {line}")),
                None => prose(out, &line),
            }
        }
    }
    for line in unsolved(&opened.policies, &info.policies) {
        prose(out, &line);
    }
    out.push('\n');

    let mut table = Table {
        split: true,
        ..Table::default()
    };
    let mut head = vec![String::new()];
    head.extend(names.iter().cloned());
    table.row(head);
    let policies = &opened.policies;
    let mut here = vec!["get here".to_string()];
    here.extend(policies.iter().map(|p| beside(&p.here, p.exact.here)));
    table.row(here);
    follows_rows(&mut table, policies);
    table.write(out);
    what_if(out, info, policies);
    for gap in &opened.gaps {
        let progress = info.progress.as_deref().unwrap_or("progress");
        let found = [
            (&gap.win, "win points", 100.0),
            (&gap.progress, progress, 1.0),
            (&gap.here, "here points", 100.0),
        ];
        let found: Vec<String> = found
            .into_iter()
            .filter_map(|(gap, name, scale)| {
                Some(format!("{name} {}", difference(gap.as_ref()?, scale)))
            })
            .collect();
        if !found.is_empty() {
            let (name, other) = (policy(&gap.policy), policy(&gap.other));
            out.push_str(&format!("{name} less {other}: {}\n", found.join(", ")));
        }
    }

    let states = policies.iter().zip(&info.policies);
    let states: Vec<_> = states
        .filter_map(|(held, name)| Some((held.state.as_ref()?, name)))
        .collect();
    let alike = states.windows(2).all(|two| two[0].0 == two[1].0);
    for (found, name) in states.iter().take(if alike { 1 } else { states.len() }) {
        match name {
            // Said once if it is the same for all.
            Some(name) if !alike || info.policies.len() == 1 => {
                out.push_str(&format!("\nState here, {name}\n"));
            }
            _ => out.push_str("\nState here\n"),
        }
        state(out, "  ", found);
    }

    if depth == 0 {
        return;
    }
    if opened.children.is_empty() {
        out.push_str("\nEvery run has ended here.\n");
        return;
    }
    out.push_str(
        "\nThe chance of each step (95% interval) and its runs, and after \"=\" its exact \
         chance.\nA node's path is its line and those it is indented under, joined with \" > \".\n\
         A line with 'force' plays the same runs again with that option: give its path to --open.\
         \n\n",
    );
    let mut lines = vec![Branch::Cells(String::new(), names)];
    branches(&mut lines, node, 0, depth);
    columns(out, &lines, true);
}

/// What a search of the runs found.
/// What a search found. With `within`, the paths are those to where that collection held the item.
pub(crate) fn found(info: &TreeInfo, found: &Found, within: Option<&str>) -> String {
    let mut out = tree_heading(info);
    match &found.search {
        Searched::Name { name, matched } => {
            let matched: Vec<&str> = matched
                .iter()
                .map(|what| match what {
                    Matched::Node => "a node",
                    Matched::Way => "an outcome or option",
                    Matched::Item => "an item",
                })
                .collect();
            let matched = matched.join(" and ");
            prose(
                &mut out,
                &format!("Search for the name '{name}': {matched}."),
            );
        }
        Searched::Formula { formula } => {
            prose(&mut out, &format!("Search for the formula: {formula}"));
        }
    }
    for note in &found.notes {
        prose(&mut out, note);
    }
    out.push('\n');
    let mut lines = vec![Branch::Cells(String::new(), tree_names(info))];
    let shares = |policies: &[Chance]| policies.iter().map(chance).collect();
    lines.push(Branch::Cells(
        "runs that found it".to_string(),
        shares(&found.policies),
    ));
    for held in &found.held {
        let label = format!("in {}", held.collection);
        lines.push(Branch::Cells(label, shares(&held.policies)));
    }
    let mut note = None;
    let (mut paths, mut others) = (&found.paths, &found.others);
    let mut heading = "The path to the first step found".to_string();
    if paths.is_empty() {
        note = Some("No run found it.".to_string());
    } else if let Some(within) = within {
        match found.held.iter().find(|held| held.collection == within) {
            Some(held) => {
                (paths, others) = (&held.paths, &held.others);
                heading = format!("The path to the first step after which '{within}' held it");
            }
            None => note = Some(format!("No run had it in '{within}'.")),
        }
    }
    if let Some(note) = note {
        columns(&mut out, &lines, false);
        out.push_str(&format!("\n{note}\n"));
        return out;
    }
    lines.push(Branch::Line(String::new()));
    lines.push(Branch::Line(format!(
        "{heading}, most likely first. Each can be given to --open."
    )));
    for path in paths {
        let label = if path.path.is_empty() {
            "(the start)".to_string()
        } else {
            TreeStep::path_text(&path.path)
        };
        let cells = path.policies.iter();
        let cells = cells.map(|found| found.as_ref().map_or("-".to_string(), chance));
        lines.push(Branch::Cells(label, cells.collect()));
    }
    if others.paths > 0 {
        let shares: Vec<String> = others
            .runs
            .iter()
            .map(|&runs| format!("{}%", one_decimal(runs as f64 / info.runs as f64)))
            .collect();
        let noun = if others.paths == 1 { "path" } else { "paths" };
        lines.push(Branch::Line(format!(
            "{} other {noun}: {}",
            count(others.paths as u64),
            shares.join(", ")
        )));
    }
    columns(&mut out, &lines, false);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_about_four_digits() {
        for (value, shown) in [
            (0.0, "0"),
            (7.0, "7"),
            (-1234567.0, "-1,234,567"),
            (2.0 / 3.0, "0.6667"),
            (-2.5, "-2.5"),
            (1234.56, "1,235"),
            (11.283, "11.28"),
            (0.0001234567, "0.0001235"),
            (1.5e-7, "1.500e-7"),
            (1e300, "1.000e300"),
            (f64::NAN, "-"),
        ] {
            assert_eq!(number(value), shown);
        }
        assert_eq!(count(100_000), "100,000");
        assert_eq!(share(0.11283, 0.1109, 0.1148), "11.28% [11.09, 11.48]");
    }

    #[test]
    fn shows_a_note_after_the_name_of_its_module() {
        let note = What::Note {
            module: "poker_deal".to_string(),
            text: "dealt K♠".to_string(),
        };
        assert_eq!(entry(&note), "poker_deal: dealt K♠");
    }
}
