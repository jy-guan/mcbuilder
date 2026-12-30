//! Reads the files of a project into the model.

mod graph;
mod items;
mod policies;
pub(crate) mod reader;
pub(crate) mod state;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use indexmap::IndexMap;

use self::reader::{At, Reader};
use crate::check;
use crate::error::Error;
use crate::formula::{self, Registry};
use crate::project::{Combos, Limits, Project, Signals};
use crate::schema::{self, SchemaFile};
use crate::yaml::{self, Node};

const MAIN_FILE: &str = "project.yaml";

/// What [`MAIN_FILE`] was once called, only to say so.
const OLD_MAIN_FILE: &str = "game.yaml";

/// The deepest that `limits.event_depth` may allow.
const MAX_DEPTH: u32 = 100;

/// The kinds of included file, in load order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    State,
    Items,
    Statuses,
    Graphs,
    Policies,
    Metrics,
}

impl Kind {
    const ALL: [Kind; 6] = [
        Kind::State,
        Kind::Items,
        Kind::Statuses,
        Kind::Graphs,
        Kind::Policies,
        Kind::Metrics,
    ];

    fn key(self) -> &'static str {
        match self {
            Kind::State => "state",
            Kind::Items => "items",
            Kind::Statuses => "statuses",
            Kind::Graphs => "graphs",
            Kind::Policies => "policies",
            Kind::Metrics => "metrics",
        }
    }
}

/// What the load of a project gives, valid or not.
#[derive(Debug)]
pub struct Loaded {
    project: Project,
    errors: Vec<Error>,
    /// A file could not be read or parsed, so some names are unknown.
    incomplete: bool,
    modules: schema::Modules,
}

impl Loaded {
    /// Every problem found. It is empty for a valid project.
    pub fn errors(&self) -> &[Error] {
        &self.errors
    }

    /// The project, if it is valid.
    pub fn into_project(self) -> Result<Project, Vec<Error>> {
        if self.errors.is_empty() {
            Ok(self.project)
        } else {
            Err(self.errors)
        }
    }

    /// JSON Schemas built from the project's names, for editor completion.
    ///
    /// Invalid definitions and unresolved names do not prevent this. Returns
    /// `None` if a file could not be read or parsed, since names would be
    /// missing from the schemas.
    pub fn schemas(&self) -> Option<Vec<SchemaFile>> {
        (!self.incomplete).then(|| schema::generate(&self.project, &self.modules))
    }
}

/// Reads and validates a project, with every formula in it.
///
/// `registry` holds the Rust functions and modules that the project may use besides the built-in
/// ones. A project that needs none takes `Registry::default()`. `read` returns the text of a file,
/// or says why it cannot. It gets the `/`-separated path of the file, relative to the project
/// folder. The load only asks for `project.yaml` and the files that it includes, all inside the
/// folder.
pub fn load(registry: &Registry, mut read: impl FnMut(&str) -> Result<String, String>) -> Loaded {
    let mut loader = Loader {
        reader: Reader::default(),
        project: Project::default(),
        broken: HashSet::new(),
        incomplete: false,
        order: vec![MAIN_FILE.to_string()],
    };
    loader.load(&mut read);
    let Loader {
        mut reader,
        project,
        broken,
        incomplete,
        order,
    } = loader;
    check::check(&mut reader.errors, &project, &broken);
    formula::check_project(&mut reader.errors, &project, registry, &broken);

    let mut errors = reader.errors;
    let position: HashMap<&str, usize> = order
        .iter()
        .enumerate()
        .map(|(index, file)| (file.as_str(), index))
        .collect();
    // The load reads a mapping twice if its type decides its fields.
    let mut seen = HashSet::new();
    errors.retain(|e| seen.insert(e.to_string()));
    errors.sort_by_key(|e| (position.get(e.file.as_str()).copied(), e.line));
    Loaded {
        project,
        errors,
        incomplete,
        modules: schema::Modules::new(registry),
    }
}

/// What was unreadable, so that uses of its names are not reported as unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Broken {
    Events,
    Kind(Kind),
}

struct Loader {
    reader: Reader,
    project: Project,
    broken: HashSet<Broken>,
    incomplete: bool,
    order: Vec<String>,
}

impl Loader {
    fn parse(
        &mut self,
        file: &str,
        read: &mut impl FnMut(&str) -> Result<String, String>,
    ) -> Option<Node> {
        let (message, line) = match read(file) {
            Ok(text) => match yaml::parse(&text) {
                Ok(node) => return Some(node),
                Err((message, line)) => (format!("invalid YAML: {message}"), line),
            },
            Err(reason) => (format!("cannot read the file: {reason}"), None),
        };
        self.incomplete = true;
        self.reader.errors.push(Error {
            file: file.to_string(),
            path: String::new(),
            line,
            message,
        });
        None
    }

    fn load(&mut self, read: &mut impl FnMut(&str) -> Result<String, String>) {
        let mut unread = false;
        let parsed = self.parse(MAIN_FILE, &mut |file| {
            read(file).inspect_err(|_| unread = true)
        });
        let Some(node) = parsed else {
            if unread && read(OLD_MAIN_FILE).is_ok() {
                self.renamed();
            }
            return;
        };
        let root = At::root(&node, Arc::from(MAIN_FILE));
        let includes = self.main_file(&root);

        let mut declared = state::Declared::new();
        // Where each name was first defined, to report repeats across files.
        let mut defined: HashMap<(Kind, String), String> = HashMap::new();
        for (kind, file) in includes {
            self.order.push(file.clone());
            let Some(node) = self.parse(&file, read) else {
                self.broken.insert(Broken::Kind(kind));
                continue;
            };
            let root = At::root(&node, Arc::from(file.as_str()));
            let reader = &mut self.reader;
            let project = &mut self.project;
            match kind {
                Kind::State => state::read(reader, &root, project, &mut declared),
                Kind::Graphs => graph_file(reader, &root, project),
                Kind::Items => merge(
                    reader,
                    &root,
                    kind,
                    &mut defined,
                    &mut project.items,
                    items::item,
                ),
                Kind::Statuses => merge(
                    reader,
                    &root,
                    kind,
                    &mut defined,
                    &mut project.statuses,
                    items::status,
                ),
                Kind::Policies => merge(
                    reader,
                    &root,
                    kind,
                    &mut defined,
                    &mut project.policies,
                    policies::policy,
                ),
                Kind::Metrics => merge(
                    reader,
                    &root,
                    kind,
                    &mut defined,
                    &mut project.metrics,
                    policies::metric,
                ),
            }
        }
    }

    /// Says to rename the old main file, in place of the report that the new one cannot be read.
    fn renamed(&mut self) {
        self.reader.errors = vec![Error {
            file: OLD_MAIN_FILE.to_string(),
            path: String::new(),
            line: None,
            message: format!(
                "the main file is now called {MAIN_FILE}: rename {OLD_MAIN_FILE} to {MAIN_FILE}"
            ),
        }];
    }

    /// Reads `project.yaml` and returns the files to include.
    fn main_file(&mut self, root: &At) -> Vec<(Kind, String)> {
        let reader = &mut self.reader;
        let allowed = [
            "version", "name", "start", "include", "events", "limits", "signals", "combos",
        ];
        let Some(fields) = reader.fields(root, &allowed) else {
            self.incomplete = true;
            return Vec::new();
        };
        if let Some(at) = reader.required(&fields, "version")
            && !matches!(at.node.value, yaml::Yaml::Number(1.0))
        {
            reader.error(&at, "must be 1, the only format version");
        }
        self.project.name = fields.get("name").and_then(|at| reader.text(&at));
        self.project.start = reader
            .required(&fields, "start")
            .and_then(|at| reader.reference(&at));

        if let Some(at) = fields.get("events") {
            let entries = reader.list(&at);
            if entries.is_empty() && !matches!(at.node.value, yaml::Yaml::List(_)) {
                self.broken.insert(Broken::Events);
            }
            for at in entries {
                let Some(event) = reader.name(&at) else {
                    continue;
                };
                if event == "run_end" {
                    reader.error(&at, "'run_end' is built in and cannot be declared");
                } else if self.project.events.contains(&event) {
                    reader.error(&at, format!("'{event}' is listed twice"));
                } else {
                    self.project.events.push(event);
                }
            }
        }

        if let Some(at) = fields.get("limits")
            && let Some(limits) = reader.fields(&at, &["steps", "event_depth"])
        {
            let default = Limits::default();
            let mut limit = |name, fallback| {
                limits
                    .get(name)
                    .and_then(|at| reader.positive(&at))
                    .unwrap_or(fallback)
            };
            self.project.limits = Limits {
                steps: limit("steps", default.steps),
                event_depth: limit("event_depth", default.event_depth),
            };
            // Nested events use the program's stack, which is not endless.
            if self.project.limits.event_depth > MAX_DEPTH
                && let Some(at) = limits.get("event_depth")
            {
                reader.error(&at, format!("cannot be more than {MAX_DEPTH}"));
            }
        }

        if let Some(at) = fields.get("signals") {
            self.project.signals = signals(reader, &at);
        }
        if let Some(at) = fields.get("combos") {
            self.project.combos = combos(reader, &at);
        }

        self.includes(&fields)
    }

    fn includes(&mut self, main: &reader::Fields) -> Vec<(Kind, String)> {
        let reader = &mut self.reader;
        let keys = Kind::ALL.map(Kind::key);
        let include = reader
            .required(main, "include")
            .and_then(|at| reader.fields(&at, &keys));
        let Some(include) = include else {
            self.incomplete = true;
            return Vec::new();
        };

        let mut files: Vec<(Kind, String)> = Vec::new();
        for kind in Kind::ALL {
            let at = match kind {
                Kind::State | Kind::Graphs => reader.required(&include, kind.key()),
                _ => include.get(kind.key()),
            };
            let Some(at) = at else {
                if matches!(kind, Kind::State | Kind::Graphs) {
                    self.broken.insert(Broken::Kind(kind));
                }
                continue;
            };
            let entries = if at.is_text() {
                vec![at.clone()]
            } else {
                reader.list(&at)
            };
            if entries.is_empty() {
                if matches!(kind, Kind::State | Kind::Graphs) {
                    reader.error(&at, "needs at least one file");
                }
                self.broken.insert(Broken::Kind(kind));
            }
            for at in entries {
                let path = reader.text(&at).and_then(|path| match normalize(&path) {
                    Ok(path) => Some(path),
                    Err(message) => {
                        reader.error(&at, message);
                        None
                    }
                });
                match path {
                    Some(path) if path == MAIN_FILE || files.iter().any(|(_, f)| *f == path) => {
                        reader.error(&at, format!("'{path}' is already part of the project"));
                        // Unless this kind already has the file, its names are missing.
                        if !files.contains(&(kind, path)) {
                            self.broken.insert(Broken::Kind(kind));
                        }
                    }
                    Some(path) => files.push((kind, path)),
                    None => {
                        self.incomplete = true;
                        self.broken.insert(Broken::Kind(kind));
                    }
                }
            }
        }

        for (kind, path) in &files {
            let list = match kind {
                Kind::State => &mut self.project.files.state,
                Kind::Items => &mut self.project.files.items,
                Kind::Statuses => &mut self.project.files.statuses,
                Kind::Graphs => &mut self.project.files.graphs,
                Kind::Policies => &mut self.project.files.policies,
                Kind::Metrics => &mut self.project.files.metrics,
            };
            list.push(path.clone());
        }
        files
    }
}

/// The `signals` block, whose names are checked once all files are read.
fn signals(reader: &mut Reader, at: &At) -> Option<Signals> {
    const NAMES: [&str; 5] = ["win", "progress", "margin", "near", "power"];
    let before = reader.errors.len();
    let fields = reader.fields(at, &NAMES)?;
    // Unless something else is wrong with it already.
    if reader.errors.len() == before && !NAMES.iter().any(|name| fields.has(name)) {
        let names = NAMES.join("', '");
        reader.error(at, format!("needs at least one of '{names}'"));
    }
    let mut name = |field| fields.get(field).and_then(|at| reader.reference(&at));
    let (win, progress) = (name("win"), name("progress"));
    let (margin, power) = (name("margin"), name("power"));
    let near = fields.get("near").and_then(|at| {
        if !fields.has("margin") {
            reader.error(&at, "'near' needs 'margin'");
        }
        match at.node.value {
            yaml::Yaml::Number(near) if near >= 0.0 && near.is_finite() => Some(near),
            _ => {
                reader.error(&at, "must be a number, 0 or more");
                None
            }
        }
    });
    Some(Signals {
        win,
        progress,
        margin,
        near,
        power,
    })
}

/// The `combos` block, whose names are checked once all files are read.
fn combos(reader: &mut Reader, at: &At) -> Option<Combos> {
    let fields = reader.fields(at, &["into", "tag", "at", "measure"])?;
    let into = reader
        .required(&fields, "into")
        .and_then(|at| reader.reference(&at));
    let mut name = |field| fields.get(field).and_then(|at| reader.reference(&at));
    Some(Combos {
        origin: at.origin(),
        into,
        tag: name("tag"),
        at: name("at"),
        measure: name("measure"),
    })
}

/// Resolves `.` and `..` in an included path, which must stay in the project.
fn normalize(path: &str) -> Result<String, String> {
    let drive = path.as_bytes().get(1) == Some(&b':');
    if path.starts_with('/') || path.starts_with('\\') || drive {
        return Err(format!("'{path}' must be relative to the project folder"));
    }
    if path.contains('\\') {
        return Err(format!("'{path}' must use '/' between folders"));
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.pop().is_none() {
                    return Err(format!("'{path}' leaves the project folder"));
                }
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err(format!("'{path}' is not a file"));
    }
    Ok(parts.join("/"))
}

/// Adds the definitions of one file to those of its kind.
fn merge<T>(
    reader: &mut Reader,
    root: &At,
    kind: Kind,
    defined: &mut HashMap<(Kind, String), String>,
    into: &mut IndexMap<String, T>,
    mut read: impl FnMut(&mut Reader, &At) -> T,
) {
    for (name, at) in reader.names(root) {
        if let Some(file) = defined.get(&(kind, name.clone())) {
            let message = format!("'{name}' is already defined in {file}");
            reader.error(&at, message);
            continue;
        }
        if kind == Kind::Items && matches!(name.as_str(), "pass" | "nothing") {
            let message = format!(
                "an item cannot be called '{name}', which the tree uses for a pick or draw \
                 that takes no item"
            );
            reader.error(&at, message);
        }
        defined.insert((kind, name.clone()), at.file.to_string());
        let value = read(reader, &at);
        into.insert(name, value);
    }
}

fn graph_file(reader: &mut Reader, root: &At, project: &mut Project) {
    let (id, graph) = graph::read(reader, root);
    let key = match id {
        Some(id) => match project.graphs.get(&id) {
            Some(first) => {
                let message = format!("'{id}' is already defined in {}", first.file);
                let at = reader.entries(root).swap_remove("id");
                reader.error(at.as_ref().unwrap_or(root), message);
                graph.file.to_string()
            }
            None => id,
        },
        // A path cannot be mistaken for an id, which has no dots.
        None => graph.file.to_string(),
    };
    project.graphs.insert(key, graph);
}
