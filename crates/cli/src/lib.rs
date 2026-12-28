//! The mcbuilder command line.
//!
//! This is a library so that a project with custom Rust modules can build its
//! own binary around the same entry point as the standard `mcb`.

use clap::Parser;

/// Model games of chance and choice.
#[derive(Parser)]
#[command(name = "mcb", version, arg_required_else_help = true)]
struct Cli {}

/// Runs the command line using the arguments of the current process.
///
/// Exits the process on `--help`, `--version` or invalid arguments.
pub fn run() {
    Cli::parse();
}
