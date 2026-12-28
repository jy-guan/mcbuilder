//! The `run`, `exact` and `trace` commands.

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::Path;
use std::thread;

use mcbuilder_engine::Registry;
use mcbuilder_engine::report::{ExactError, ReportError};
use mcbuilder_engine::runtime::{Game, Plan, PolicyId, Unsolved};
use serde::Serialize;

use crate::commands::{load_project, report_errors};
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
    let Some((game, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let campaign = options.campaign;
    let threads = options
        .threads
        .or_else(|| thread::available_parallelism().ok())
        .unwrap_or(NonZeroUsize::MIN);
    let players = options.runs.get().div_ceil(campaign.get());
    let total = players
        .saturating_mul(campaign.get())
        .saturating_mul(policies.len() as u64);
    let progress = Progress::new("runs", Some(total));
    let mut all = None;
    for policy in policies {
        let plan = Plan {
            policy,
            seed: options.seed,
            players,
            campaign,
            threads,
        };
        let report = match game.report(&plan, |runs| progress.add(runs)) {
            Ok(report) => report,
            Err(error) => {
                progress.finish();
                failed(&game, folder, &plan, &error);
                return false;
            }
        };
        match &mut all {
            None => all = Some(report),
            Some(all) => all.policies.extend(report.policies),
        }
    }
    progress.finish();
    let report = all.expect("at least one policy");
    output(options.json, &report, || text::report(&report))
}

fn failed(game: &Game, folder: &Path, plan: &Plan, error: &ReportError) {
    let ReportError::Failed(failure) = error else {
        complain!("error: {error}");
        return;
    };
    let policy = plan.policy.map(|id| name_of(game, id));
    let under = policy.map(|name| format!(" under policy '{name}'"));
    complain!(
        "error: run {}{} failed: {}",
        failure.run,
        under.unwrap_or_default(),
        failure.error
    );
    let program = std::env::args_os().next().unwrap_or_else(|| "mcb".into());
    let policy = policy.map(|name| format!(" --policy {name}"));
    complain!(
        "To see what happened:\n  {} trace {}{} --seed {} --run {} --campaign {}",
        quoted(&program.to_string_lossy()),
        quoted(&folder.to_string_lossy()),
        policy.unwrap_or_default(),
        plan.seed,
        failure.run,
        plan.campaign
    );
}

pub(crate) fn exact(
    registry: &Registry,
    folder: &Path,
    policies: &[String],
    json: bool,
    most: usize,
) -> bool {
    let Some((game, policies)) = prepare(registry, folder, policies) else {
        return false;
    };
    let progress = Progress::new("states followed", None);
    let mut followed = 0;
    let mut all = None;
    for policy in policies {
        let solved = game.report_exact(policy, most, |states| {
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
}

pub(crate) fn trace(registry: &Registry, folder: &Path, options: &TraceOptions) -> bool {
    let names: Vec<String> = options.policy.iter().cloned().collect();
    let Some((game, policies)) = prepare(registry, folder, &names) else {
        return false;
    };
    let [policy] = policies[..] else {
        let names: Vec<&str> = game.policies().collect();
        complain!("error: choose a policy with --policy: {}", names.join(", "));
        return false;
    };
    let trace = game.trace(policy, options.seed, options.run, options.campaign);
    output(options.json, &trace, || text::trace(&trace))
}

/// Loads and builds a project, and finds the policies asked for, or all of
/// them. A project without any has one, which is no policy.
fn prepare(
    registry: &Registry,
    folder: &Path,
    names: &[String],
) -> Option<(Game, Vec<Option<PolicyId>>)> {
    let project = match load_project(registry, folder).into_project() {
        Ok(project) => project,
        Err(errors) => {
            report_errors(&errors);
            return None;
        }
    };
    let game = match Game::new(&project, registry) {
        Ok(game) => game,
        Err(errors) => {
            report_errors(&errors);
            return None;
        }
    };
    let known: Vec<&str> = game.policies().collect();
    let asked = if names.is_empty() {
        known.iter().map(|name| name.to_string()).collect()
    } else {
        names.to_vec()
    };
    let mut policies = Vec::new();
    for name in &asked {
        let Some(policy) = game.policy(name) else {
            if known.is_empty() {
                complain!("error: no policy called '{name}': the project has none");
            } else {
                let known = known.join(", ");
                complain!("error: no policy called '{name}'; the project has: {known}");
            }
            return None;
        };
        policies.push(Some(policy));
    }
    if policies.is_empty() {
        policies.push(None);
    }
    Some((game, policies))
}

fn name_of(game: &Game, id: PolicyId) -> &str {
    let mut names = game.policies();
    names
        .find(|name| game.policy(name) == Some(id))
        .expect("a policy of the game")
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
