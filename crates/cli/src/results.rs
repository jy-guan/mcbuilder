//! The `run`, `options`, `combos`, `tree`, `exact` and `trace` commands.

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::Path;
use std::sync::Arc;

use mcbuilder_engine::Registry;
use mcbuilder_engine::report::{
    ComboRunError, ComboSettings, CombosError, ExactError, Opened, OptionsError, PolicyError,
    ReportError, Search, Tree, TreeError, TreeInfo, TreeSettings, TreeStep,
};
use mcbuilder_engine::runtime::{Model, Plan, PolicyId, Unsolved};
use serde::Serialize;

use crate::commands::{load_project, report_errors, threads_or_all};
use crate::output::{complain, print};
use crate::progress::Progress;
use crate::text;

/// What `run` was asked to do.
pub(crate) struct RunOptions {
    pub policies: Vec<String>,
    pub json: bool,
    pub seed: u64,
    pub campaign: NonZeroU64,
    pub runs: NonZeroU64,
    pub threads: Option<NonZeroUsize>,
}

pub(crate) fn run(registry: &Registry, folder: &Path, options: &RunOptions) -> bool {
    let Some((model, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let (plan, progress) = planned(options, policies.len());
    let report = model.report_policies(&plan, &policies, |runs| progress.add(runs));
    progress.finish();
    match report {
        Ok(report) => output(options.json, &report, || text::report(&report)),
        Err(error) => {
            failed(folder, &plan, &error);
            false
        }
    }
}

pub(crate) fn options(registry: &Registry, folder: &Path, options: &RunOptions) -> bool {
    let Some((model, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let (plan, progress) = planned(options, policies.len());
    let report = model.options_report(&plan, &policies, |runs| progress.add(runs));
    progress.finish();
    match report {
        Ok(report) => output(options.json, &report, || text::options(&report)),
        Err(OptionsError::Run(error)) => {
            failed(folder, &plan, &error);
            false
        }
        Err(OptionsError::Trial(error)) => {
            complain!("error: {error}");
            complain!(
                "To see the run up to that visit (it is the run as the policy plays it, so what \
                 comes later there differs):"
            );
            complain!(
                "  {}",
                trace_command(folder, &plan, error.name.as_deref(), error.run)
            );
            false
        }
        Err(error @ OptionsError::NothingToMeasure) => {
            complain!("error: {error}");
            false
        }
    }
}

/// What `tree` was asked to do.
pub(crate) struct TreeOptions {
    pub policies: Vec<String>,
    pub runs: NonZeroU64,
    pub seed: u64,
    pub threads: Option<NonZeroUsize>,
    /// The most states of the exact numbers.
    pub most: usize,
    /// The paths of the nodes to open. None is the start.
    pub open: Vec<String>,
    /// What to find in place of opening a node.
    pub search: Option<Search>,
    /// The collection whose paths the text of an item search lists.
    pub within: Option<String>,
    pub unfold: Vec<String>,
    pub depth: u32,
    pub json: bool,
}

/// An opened node and those of its children that are opened too, each at the
/// position of its child.
pub(crate) struct Node {
    pub opened: Opened,
    pub below: Vec<Option<Node>>,
}

/// One of the nodes asked for, or the path of one that no run takes.
pub(crate) enum Asked {
    Node(Node),
    Lost {
        path: Vec<TreeStep>,
        error: TreeError,
    },
}

pub(crate) fn tree(registry: &Registry, folder: &Path, options: &TreeOptions) -> bool {
    let paths: Result<Vec<_>, _> = options
        .open
        .iter()
        .map(|path| TreeStep::parse_path(path))
        .collect();
    let mut paths = match paths {
        Ok(paths) => paths,
        Err(message) => {
            complain!("error: {message}");
            return false;
        }
    };
    if paths.is_empty() {
        paths.push(Vec::new());
    }
    let Some((model, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let runs = options.runs.get();
    let total = runs.saturating_mul(policies.len() as u64);
    let settings = TreeSettings {
        seed: options.seed,
        runs: options.runs,
        threads: threads_or_all(options.threads),
        unfold: options.unfold.clone(),
        states: options.most,
        ..TreeSettings::new(policies)
    };
    // For the command that traces a failed run.
    let plan = Plan {
        policy: None,
        seed: options.seed,
        players: runs,
        campaign: NonZeroU64::MIN,
        threads: settings.threads,
    };
    let fail = |error: TreeError| {
        match error {
            TreeError::Run(error) => failed(folder, &plan, &error),
            error => complain!("error: {error}"),
        }
        false
    };
    let model = Arc::new(model);
    let progress = Progress::new("runs", Some(total));
    let tree = model.tree(settings, |runs| progress.add(runs));
    progress.finish();
    let tree = match tree {
        Ok(tree) => tree,
        Err(error) => return fail(error),
    };
    if let Some(search) = &options.search {
        let progress = Progress::new("runs searched", Some(total));
        let found = tree.search(search, |runs| progress.add(runs));
        progress.finish();
        let found = match found {
            Ok(found) => found,
            Err(error) => return fail(error),
        };
        let within = options.within.as_deref();
        if let (Some(within), Search::Name(name)) = (within, search) {
            if let Err(error) = tree.check_item(name) {
                complain!("error: '--in' needs an item: {error}");
                return false;
            }
            if let Err(error) = tree.check_collection(within) {
                return fail(error);
            }
        }
        let info = tree.info();
        let mut value = serde_json::to_value(&info).expect("plain data");
        value["found"] = serde_json::to_value(&found).expect("plain data");
        return output(options.json, &value, || text::found(&info, &found, within));
    }
    let progress = Progress::new("run steps replayed", None);
    let several = paths.len() > 1;
    let mut asked = Vec::with_capacity(paths.len());
    for path in paths {
        match expand(&tree, &path, options.depth, &progress) {
            Ok(node) => asked.push(Asked::Node(node)),
            // Of several, the rest are still of use.
            Err(error @ TreeError::Untaken { .. }) if several => {
                asked.push(Asked::Lost { path, error });
            }
            Err(error) => {
                progress.finish();
                return fail(error);
            }
        }
    }
    progress.finish();
    print_nodes(&tree.info(), &asked, options)
}

/// Prints the nodes that were asked for. It fails if a path of one is lost.
fn print_nodes(info: &TreeInfo, asked: &[Asked], options: &TreeOptions) -> bool {
    let whole = asked.iter().all(|one| matches!(one, Asked::Node(_)));
    let printed = if options.json {
        let mut value = serde_json::to_value(info).expect("plain data");
        let mut nodes: Vec<serde_json::Value> = asked
            .iter()
            .map(|one| match one {
                Asked::Node(node) => nested(node),
                Asked::Lost { path, error } => {
                    let taken = match error {
                        TreeError::Untaken { taken } => &taken[..],
                        _ => &[],
                    };
                    serde_json::json!({ "path": path, "lost": { "taken": taken } })
                }
            })
            .collect();
        if nodes.len() == 1 {
            value["node"] = nodes.remove(0);
        } else {
            value["nodes"] = nodes.into();
        }
        output(true, &value, String::new)
    } else {
        print(&text::tree(info, asked, options.depth))
    };
    printed && whole
}

/// Opens the node of `path`, and `depth - 1` levels of the children shown
/// below it.
fn expand(
    tree: &Tree,
    path: &[TreeStep],
    depth: u32,
    progress: &Progress,
) -> Result<Node, TreeError> {
    let opened = tree.open(path, |runs| progress.add(runs))?;
    let mut below = Vec::with_capacity(opened.children.len());
    for child in &opened.children {
        let node = if depth > 1 && child.shown && !child.leaf {
            let path = [&opened.path[..], &opened.chain, &child.chain].concat();
            Some(expand(tree, &path, depth - 1, progress)?)
        } else {
            None
        };
        below.push(node);
    }
    Ok(Node { opened, below })
}

/// A node as JSON, with each opened child's node in it.
fn nested(node: &Node) -> serde_json::Value {
    let mut value = serde_json::to_value(&node.opened).expect("plain data");
    for (index, below) in node.below.iter().enumerate() {
        if let Some(below) = below {
            value["children"][index]["node"] = nested(below);
        }
    }
    value
}

/// What `combos` was asked to do.
pub(crate) struct CombosOptions {
    pub policies: Vec<String>,
    pub measure: Option<String>,
    pub screen: NonZeroU64,
    pub top: NonZeroU64,
    pub runs: NonZeroU64,
    pub seed: u64,
    pub threads: Option<NonZeroUsize>,
    pub json: bool,
}

pub(crate) fn combos(registry: &Registry, folder: &Path, options: &CombosOptions) -> bool {
    let Some((model, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let plan = Plan {
        policy: None,
        seed: options.seed,
        players: options.runs.get(),
        campaign: NonZeroU64::MIN,
        threads: threads_or_all(options.threads),
    };
    let settings = ComboSettings {
        screen: options.screen,
        top: options.top,
        measure: options.measure.clone(),
    };
    // What cannot be done is said by the report.
    let work = model.combos_work(plan.players, settings.screen.get(), settings.top.get());
    let total = work.map(|work| work.saturating_mul(policies.len() as u64));
    let progress = Progress::new("runs", total);
    let report = model.combos_report(&plan, &policies, &settings, |runs| progress.add(runs));
    progress.finish();
    match report {
        Ok(report) => output(options.json, &report, || text::combos(&report)),
        Err(CombosError::Run(error)) => {
            complain!("error: {error}");
            complain!("To see what happened:\n  {}", combo_command(folder, &error));
            false
        }
        Err(error) => {
            complain!("error: {error}");
            false
        }
    }
}

/// The command that traces a run of `combos` with what it was given.
fn combo_command(folder: &Path, error: &ComboRunError) -> String {
    let plan = Plan {
        policy: None,
        seed: error.seed,
        players: 1,
        campaign: NonZeroU64::MIN,
        threads: NonZeroUsize::MIN,
    };
    let mut command = trace_command(folder, &plan, error.name.as_deref(), error.run);
    if !error.given.is_empty() {
        command.push_str(&format!(" --grant {}", error.given.join(",")));
    }
    command
}

/// The plan of the runs asked for, and a progress bar for those of all the
/// policies.
fn planned(options: &RunOptions, policies: usize) -> (Plan, Progress) {
    let campaign = options.campaign;
    let players = options.runs.get().div_ceil(campaign.get());
    let total = players
        .saturating_mul(campaign.get())
        .saturating_mul(policies as u64);
    let plan = Plan {
        policy: None,
        seed: options.seed,
        players,
        campaign,
        threads: threads_or_all(options.threads),
    };
    (plan, Progress::new("runs", Some(total)))
}

fn failed(folder: &Path, plan: &Plan, error: &PolicyError) {
    complain!("error: {error}");
    let ReportError::Failed(failure) = &error.error else {
        return;
    };
    let command = trace_command(folder, plan, error.name.as_deref(), failure.run);
    complain!("To see what happened:\n  {command}");
}

/// The command that traces one of the runs of a plan.
fn trace_command(folder: &Path, plan: &Plan, policy: Option<&str>, run: u64) -> String {
    let program = std::env::args_os().next().unwrap_or_else(|| "mcb".into());
    let policy = policy.map(|name| format!(" --policy {name}"));
    format!(
        "{} trace {}{} --seed {} --run {run} --campaign {}",
        quoted(&program.to_string_lossy()),
        quoted(&folder.to_string_lossy()),
        policy.unwrap_or_default(),
        plan.seed,
        plan.campaign
    )
}

pub(crate) fn exact(
    registry: &Registry,
    folder: &Path,
    policies: &[String],
    json: bool,
    most: usize,
) -> bool {
    let Some((model, policies)) = prepare(registry, folder, policies) else {
        return false;
    };
    let progress = Progress::new("states followed", None);
    let mut followed = 0;
    let mut all = None;
    for policy in policies {
        let solved = model.report_exact(policy, most, |states| {
            progress.set(followed + states as u64);
        });
        let report = match solved {
            Ok(report) => report,
            Err(error) => {
                progress.finish();
                complain!("error: {error}");
                let program = std::env::args_os().next().unwrap_or_else(|| "mcb".into());
                let run = format!(
                    "`{} run {}`",
                    quoted(&program.to_string_lossy()),
                    quoted(&folder.to_string_lossy())
                );
                match error {
                    ExactError::Unsolved(Unsolved::TooLarge { .. }) => {
                        complain!("Raise the limit with --most, or simulate it with {run}.");
                    }
                    ExactError::Unsolved(Unsolved::Random(_)) => {
                        complain!("Simulate it with {run}.");
                    }
                    ExactError::Unsolved(Unsolved::Failed(_)) | ExactError::Groups(_) => {}
                }
                return false;
            }
        };
        followed += report.policies[0].states as u64;
        match &mut all {
            None => all = Some(report),
            Some(all) => all.policies.extend(report.policies),
        }
    }
    progress.finish();
    let report = all.expect("at least one policy");
    output(json, &report, || text::exact(&report))
}

/// What `trace` was asked to do.
pub(crate) struct TraceOptions {
    pub policy: Option<String>,
    pub json: bool,
    pub seed: u64,
    pub campaign: NonZeroU64,
    pub run: u64,
    /// Items to give the run.
    pub grant: Vec<String>,
}

pub(crate) fn trace(registry: &Registry, folder: &Path, options: &TraceOptions) -> bool {
    let names: Vec<String> = options.policy.iter().cloned().collect();
    let Some((model, policies)) = prepare(registry, folder, &names) else {
        return false;
    };
    let [policy] = policies[..] else {
        let names: Vec<&str> = model.policies().collect();
        complain!("error: choose a policy with --policy: {}", names.join(", "));
        return false;
    };
    let trace = if options.grant.is_empty() {
        model.trace(policy, options.seed, options.run, options.campaign)
    } else {
        if options.campaign.get() > 1 {
            complain!("error: items can only be given without campaigns: leave out --campaign");
            return false;
        }
        match model.trace_granting(policy, options.seed, options.run, &options.grant) {
            Ok(trace) => trace,
            Err(message) => {
                complain!("error: {message}");
                return false;
            }
        }
    };
    output(options.json, &trace, || text::trace(&trace))
}

/// Loads and builds a project, and finds the policies asked for, or all of
/// them. A project without any has one, which is no policy.
fn prepare(
    registry: &Registry,
    folder: &Path,
    names: &[String],
) -> Option<(Model, Vec<Option<PolicyId>>)> {
    let project = match load_project(registry, folder).into_project() {
        Ok(project) => project,
        Err(errors) => {
            report_errors(&errors);
            return None;
        }
    };
    let model = match Model::new(&project, registry) {
        Ok(model) => model,
        Err(errors) => {
            report_errors(&errors);
            return None;
        }
    };
    match model.choose_policies(names) {
        Ok(policies) => Some((model, policies)),
        Err(message) => {
            complain!("error: {message}");
            None
        }
    }
}

fn output(json: bool, value: &impl Serialize, text: impl FnOnce() -> String) -> bool {
    if !json {
        return print(&text());
    }
    let mut json = serde_json::to_string_pretty(value).expect("plain data");
    json.push('\n');
    print(&json)
}

/// An argument as it can be typed into a shell.
fn quoted(argument: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "_./-+=:,@%".contains(c);
    let plain = |c: char| plain(c) || (cfg!(windows) && c == '\\');
    if !argument.is_empty() && argument.chars().all(plain) {
        argument.to_string()
    } else if cfg!(windows) {
        format!("\"{argument}\"")
    } else {
        format!("'{}'", argument.replace('\'', r"'\''"))
    }
}

#[cfg(test)]
mod tests {
    use super::quoted;

    #[test]
    #[cfg(not(windows))]
    fn quotes_only_what_needs_it() {
        assert_eq!(quoted("examples/tower"), "examples/tower");
        assert_eq!(quoted("my games/a"), "'my games/a'");
        assert_eq!(quoted("it's"), r"'it'\''s'");
        assert_eq!(quoted(""), "''");
    }
}
