//! The mcbuilder engine: models games of chance and choice.
//!
//! This crate does no file or network I/O. Callers load project files and pass
//! their contents in: [`load`] asks for each file by its path relative to the
//! project folder.

mod chance;
mod check;
mod error;
pub mod formula;
mod load;
pub mod model;
pub mod module;
pub mod report;
pub mod runtime;
mod schema;
mod spatial;
mod stacking;
mod yaml;

pub use error::Error;
pub use formula::Registry;
pub use load::{Loaded, load};
pub use module::Module;
pub use runtime::Game;
pub use schema::SchemaFile;
