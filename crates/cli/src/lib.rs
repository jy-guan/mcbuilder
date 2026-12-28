//! The mcbuilder command line.
//!
//! This is a library so that a project with custom Rust modules can build its
//! own binary around the same entry point as the standard `mcb`.

mod commands;
mod settings;

use std::path::PathBuf;

use clap::{Parser, Subcommand};

/// Model games of chance and choice.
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
        /// The project folder, which holds game.yaml.
        project: PathBuf,
    },
    /// Write JSON Schemas for editor drop-downs.
    Schema {
        /// The project folder, which holds game.yaml.
        project: PathBuf,
    },
}

/// Runs the command line using the arguments of the current process.
///
/// Exits the process on `--help`, `--version` or invalid arguments, and with
/// status 1 if the command fails.
pub fn run() {
    let succeeded = match Cli::parse().command {
        Command::Validate { project } => commands::validate(&project),
        Command::Schema { project } => commands::schema(&project),
    };
    if !succeeded {
        std::process::exit(1);
    }
}
