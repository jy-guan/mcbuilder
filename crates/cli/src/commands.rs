//! The subcommands, and the file access the engine leaves to its caller.

use std::fs;
use std::io;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::thread;

use mcbuilder_engine::project::Project;
use mcbuilder_engine::{Error, Loaded, Registry, SchemaFile, load};

use crate::output::{complain, print, say};
use crate::settings::{self, Mode};

/// Schema folder, relative to the project.
const SCHEMAS: &str = ".mcb/schema";

pub(crate) fn load_project(registry: &Registry, folder: &Path) -> Loaded {
    load(registry, |file| read_file(folder, file))
}

fn read_file(folder: &Path, file: &str) -> Result<String, String> {
    let path = folder.join(file);
    // A read of a pipe or device could block for ever.
    let metadata = fs::metadata(&path).map_err(|e| e.to_string())?;
    if !metadata.is_file() {
        return Err("not a file".to_string());
    }
    fs::read_to_string(path).map_err(|e| e.to_string())
}

/// Serves the project until the process is stopped, so it returns only if the
/// server could not start.
pub(crate) fn serve(
    registry: Registry,
    folder: PathBuf,
    port: u16,
    threads: Option<NonZeroUsize>,
) -> bool {
    // Its contents may be wrong, because the app shows them until you fix them. A folder with only
    // the old main file also gets a server, so that the load can say to rename the file.
    let main = |file| folder.join(file).is_file();
    if !main("project.yaml") && !main("game.yaml") {
        let folder = folder.display();
        complain!("error: there is no project in {folder}: it has no project.yaml");
        return false;
    }
    let read = move |file: &str| read_file(&folder, file);
    let listening = |address| {
        let line = format!("Listening on http://{address}\n");
        // The process that started it may wait to read this.
        print(&line);
    };
    let served = mcbuilder_server::serve(registry, read, port, threads_or_all(threads), listening);
    if let Err(error) = &served {
        complain!("error: cannot serve on port {port}: {error}");
    }
    served.is_ok()
}

/// The threads asked for, or one for each processor.
pub(crate) fn threads_or_all(threads: Option<NonZeroUsize>) -> NonZeroUsize {
    threads
        .or_else(|| thread::available_parallelism().ok())
        .unwrap_or(NonZeroUsize::MIN)
}

/// Returns whether the command succeeded, as [`schema`] does.
///
/// A project with errors still gets new versions of its current schemas. So one mistake does not
/// leave the editor to reject newly added names. This creates nothing, which keeps this command
/// safe to run in CI.
pub(crate) fn validate(registry: &Registry, folder: &Path) -> bool {
    let loaded = load_project(registry, folder);
    let schemas = loaded.schemas();
    let valid = match loaded.into_project() {
        Ok(project) => {
            say!("{}", summary(&project, folder));
            true
        }
        Err(errors) => {
            report_errors(&errors);
            false
        }
    };
    let written = match schemas {
        Some(schemas) if folder.join(SCHEMAS).is_dir() => {
            finish(write(folder, &schemas, Mode::Refresh))
        }
        _ => true,
    };
    valid && written
}

pub(crate) fn schema(registry: &Registry, folder: &Path) -> bool {
    let loaded = load_project(registry, folder);
    let Some(schemas) = loaded.schemas() else {
        report_errors(loaded.errors());
        complain!("Schemas were not written: fix the files that cannot be read first.");
        return false;
    };
    let count = loaded.errors().len();
    if count > 0 {
        let errors = plural(count, "error", "errors");
        complain!("Note: the project has {errors}; run `mcb validate` to see them.");
    }
    finish(write(folder, &schemas, Mode::Create))
}

fn finish(result: io::Result<()>) -> bool {
    if let Err(error) = &result {
        complain!("error: cannot write the schemas: {error}");
    }
    result.is_ok()
}

pub(crate) fn report_errors(errors: &[Error]) {
    for error in errors {
        complain!("{error}");
    }
    complain!("{}", plural(errors.len(), "error", "errors"));
}

fn plural(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

fn summary(project: &Project, folder: &Path) -> String {
    let title = project
        .name
        .clone()
        .unwrap_or_else(|| folder.display().to_string());
    let counts = [
        plural(project.graphs.len(), "graph", "graphs"),
        plural(project.items.len(), "item", "items"),
        plural(project.statuses.len(), "status", "statuses"),
        plural(project.policies.len(), "policy", "policies"),
        plural(project.metrics.len(), "metric", "metrics"),
    ];
    format!("{title}: valid ({})", counts.join(", "))
}

fn write(folder: &Path, schemas: &[SchemaFile], mode: Mode) -> io::Result<()> {
    let target = folder.join(SCHEMAS);
    // Graph schemas are named after graph files, so drop those of removed ones.
    match fs::remove_dir_all(target.join("graph")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    for schema in schemas {
        let path = target.join(&schema.path);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, &schema.content)?;
    }
    if mode == Mode::Create {
        say!("Schemas written to {}", target.display());
    }
    settings::associate(folder, SCHEMAS, schemas, mode)
}
