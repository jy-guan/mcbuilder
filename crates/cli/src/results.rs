//! The `run`, `options`, `exact` and `trace` commands.

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::Path;

use mcbuilder_engine::Registry;
use mcbuilder_engine::report::{ExactError, OptionsError, PolicyError, ReportError};
use mcbuilder_engine::runtime::{Game, Plan, PolicyId, Unsolved};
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
    let Some((game, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let (plan, progress) = planned(options, policies.len());
    let report = game.report_policies(&plan, &policies, |runs| progress.add(runs));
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
    let Some((game, policies)) = prepare(registry, folder, &options.policies) else {
        return false;
    };
    let (plan, progress) = planned(options, policies.len());
    let report = game.options_report(&plan, &policies, |runs| progress.add(runs));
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
    match game.choose_policies(names) {
        Ok(policies) => Some((game, policies)),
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
