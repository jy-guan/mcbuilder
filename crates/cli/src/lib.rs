//! The mcbuilder command line.
//!
//! This is a library so that a project with custom Rust modules can build its own binary. That
//! binary uses the same entry point as the standard `mcb`.

mod commands;
mod output;
mod progress;
mod results;
mod settings;
mod text;

use std::num::{NonZeroU64, NonZeroUsize};
use std::path::PathBuf;

use clap::{Parser, Subcommand};
use mcbuilder_engine::Registry;
use mcbuilder_engine::report::Search;

use crate::results::{CombosOptions, RunOptions, TraceOptions, TreeOptions};

/// Model scenarios that combine chance and choice.
#[derive(Parser)]
#[command(name = "mcb", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Check a project, and refresh its editor schemas if it is valid.
    Validate {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
    },
    /// Write JSON Schemas for editor drop-downs.
    Schema {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
    },
    /// Simulate many runs and report the statistics.
    Run {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// A policy to follow. You can give it several times. Without it, all of them.
        #[arg(long = "policy", value_name = "NAME")]
        policies: Vec<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// The same seed gives the same results.
        #[arg(long, default_value_t = 1, value_name = "N")]
        seed: u64,
        /// Runs per player.
        #[arg(long, default_value = "1", value_name = "N")]
        campaign: NonZeroU64,
        /// Runs per policy, rounded up to whole campaigns.
        #[arg(long, default_value = "100000", value_name = "N")]
        runs: NonZeroU64,
        /// Threads to use. Without it, one for each processor.
        #[arg(long, value_name = "N")]
        threads: Option<NonZeroUsize>,
    },
    /// Try every option at the choices of many runs, to see what each is worth.
    Options {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// A policy to follow. You can give it several times. Without it, all of them.
        #[arg(long = "policy", value_name = "NAME")]
        policies: Vec<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// The same seed gives the same results.
        #[arg(long, default_value_t = 1, value_name = "N")]
        seed: u64,
        /// Runs per player.
        #[arg(long, default_value = "1", value_name = "N")]
        campaign: NonZeroU64,
        /// Runs per policy, rounded up to whole campaigns. Many more are played
        /// to try the options.
        #[arg(long, default_value = "10000", value_name = "N")]
        runs: NonZeroU64,
        /// Threads to use. Without it, one for each processor.
        #[arg(long, value_name = "N")]
        threads: Option<NonZeroUsize>,
    },
    /// Give runs every pair of items, to see which work together.
    Combos {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// A policy to follow. You can give it several times. Without it, all of them.
        #[arg(long = "policy", value_name = "NAME")]
        policies: Vec<String>,
        /// What to compare, in place of the `measure` of project.yaml: `win`, or
        /// a metric recorded at run_end.
        #[arg(long, value_name = "NAME")]
        measure: Option<String>,
        /// Runs with which every pair is tried first.
        #[arg(long, default_value = "2000", value_name = "N")]
        screen: NonZeroU64,
        /// How many pairs to measure and report.
        #[arg(long, default_value = "10", value_name = "N")]
        top: NonZeroU64,
        /// Runs with which each reported pair is measured, for each policy.
        #[arg(long, default_value = "20000", value_name = "N")]
        runs: NonZeroU64,
        /// The same seed gives the same results.
        #[arg(long, default_value_t = 1, value_name = "N")]
        seed: u64,
        /// Threads to use. Without it, one for each processor.
        #[arg(long, value_name = "N")]
        threads: Option<NonZeroUsize>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Show the paths that runs took, as a tree opened from any node.
    Tree {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// A policy to follow. You can give it several times. Without it, all of them.
        #[arg(long = "policy", value_name = "NAME")]
        policies: Vec<String>,
        /// Runs per policy.
        #[arg(long, default_value = "10000", value_name = "N")]
        runs: NonZeroU64,
        /// The same seed gives the same results.
        #[arg(long, default_value_t = 1, value_name = "N")]
        seed: u64,
        /// Threads to use. Without it, one for each processor.
        #[arg(long, value_name = "N")]
        threads: Option<NonZeroUsize>,
        /// The most states that the exact numbers of one policy hold at once.
        #[arg(long, default_value = "200000", value_name = "N")]
        most: usize,
        /// The node to open, as `graph.node: way > graph.node: way`. Without it, the start. You
        /// can give it several times.
        #[arg(long, value_name = "PATH")]
        open: Vec<String>,
        /// Find the first step of each run at this node, outcome, option or item.
        #[arg(long, value_name = "NAME", conflicts_with_all = ["find", "open", "depth"])]
        search: Option<String>,
        /// With `--search ITEM`, list the paths to where this collection held the item. It changes
        /// only the text: `--json` always has every collection.
        #[arg(
            long = "in",
            value_name = "COLLECTION",
            requires = "search",
            conflicts_with = "find"
        )]
        within: Option<String>,
        /// Find the first step of each run after which this formula is true.
        #[arg(long, value_name = "FORMULA", conflicts_with_all = ["open", "depth"])]
        find: Option<String>,
        /// Show the steps inside this graph, not only how it ended. You can give it several times.
        #[arg(long, value_name = "GRAPH")]
        unfold: Vec<String>,
        /// How many levels to open below the node.
        #[arg(long, default_value_t = 3, value_name = "N")]
        depth: u32,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Work out the exact chances, if the project is small enough.
    Exact {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// A policy to follow. You can give it several times. Without it, all of them.
        #[arg(long = "policy", value_name = "NAME")]
        policies: Vec<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// The most states to follow.
        #[arg(long, default_value_t = 5_000_000, value_name = "N")]
        most: usize,
    },
    /// Explain a single run, step by step.
    Trace {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// The policy to follow. You need it if the project has several.
        #[arg(long, value_name = "NAME")]
        policy: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
        /// The seed of the simulation.
        #[arg(long, default_value_t = 1, value_name = "N")]
        seed: u64,
        /// Runs per player.
        #[arg(long, default_value = "1", value_name = "N")]
        campaign: NonZeroU64,
        /// Which run to explain. The first run is 0.
        #[arg(long, default_value_t = 0, value_name = "N")]
        run: u64,
        /// Items to give the run for free, as `combos` does. Only without campaigns.
        #[arg(long, value_delimiter = ',', value_name = "A,B")]
        grant: Vec<String>,
    },
    /// Serve a project to the web app, until stopped.
    Serve {
        /// The project folder, which holds project.yaml.
        project: PathBuf,
        /// The port on 127.0.0.1. With 0, any free one.
        #[arg(long, default_value_t = 8420, value_name = "N")]
        port: u16,
        /// Threads for each job. Without it, one for each processor.
        #[arg(long, value_name = "N")]
        threads: Option<NonZeroUsize>,
    },
}

/// [`run_with`] the built-in modules only.
pub fn run() {
    run_with(Registry::default());
}

/// Runs the command line using the arguments of the current process. `registry`
/// holds the functions and modules that projects may use.
///
/// Exits the process on `--help`, `--version` or invalid arguments, and with
/// status 1 if the command fails.
pub fn run_with(registry: Registry) {
    let succeeded = match Cli::parse().command {
        Command::Validate { project } => commands::validate(&registry, &project),
        Command::Schema { project } => commands::schema(&registry, &project),
        Command::Run {
            project,
            policies,
            json,
            seed,
            campaign,
            runs,
            threads,
        } => {
            let options = RunOptions {
                policies,
                json,
                seed,
                campaign,
                runs,
                threads,
            };
            results::run(&registry, &project, &options)
        }
        Command::Options {
            project,
            policies,
            json,
            seed,
            campaign,
            runs,
            threads,
        } => {
            let options = RunOptions {
                policies,
                json,
                seed,
                campaign,
                runs,
                threads,
            };
            results::options(&registry, &project, &options)
        }
        Command::Combos {
            project,
            policies,
            measure,
            screen,
            top,
            runs,
            seed,
            threads,
            json,
        } => {
            let options = CombosOptions {
                policies,
                measure,
                screen,
                top,
                runs,
                seed,
                threads,
                json,
            };
            results::combos(&registry, &project, &options)
        }
        Command::Tree {
            project,
            policies,
            runs,
            seed,
            threads,
            most,
            open,
            search,
            within,
            find,
            unfold,
            depth,
            json,
        } => {
            let search = search.map(Search::Name).or(find.map(Search::Formula));
            let options = TreeOptions {
                policies,
                runs,
                seed,
                threads,
                most,
                open,
                search,
                within,
                unfold,
                depth,
                json,
            };
            results::tree(&registry, &project, &options)
        }
        Command::Exact {
            project,
            policies,
            json,
            most,
        } => results::exact(&registry, &project, &policies, json, most),
        Command::Trace {
            project,
            policy,
            json,
            seed,
            campaign,
            run,
            grant,
        } => {
            let options = TraceOptions {
                policy,
                json,
                seed,
                campaign,
                run,
                grant,
            };
            results::trace(&registry, &project, &options)
        }
        Command::Serve {
            project,
            port,
            threads,
        } => commands::serve(registry, project, port, threads),
    };
    if !succeeded {
        std::process::exit(1);
    }
}
