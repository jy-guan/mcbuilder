//! Loading the project, as it is now.

use std::hash::{DefaultHasher, Hash, Hasher};

use mcbuilder_engine::{Error, Game, Registry, load};
use serde::Serialize;

/// A project as its files were when they were read.
pub(crate) struct Project {
    /// Of the names and contents of the files that loading asked for.
    pub fingerprint: String,
    pub name: Option<String>,
    pub game: Result<Game, Vec<Error>>,
    /// Empty if there are errors.
    pub metrics: Vec<Metric>,
}

#[derive(Serialize)]
#[cfg_attr(any(test, feature = "ts"), derive(ts_rs::TS))]
#[cfg_attr(any(test, feature = "ts"), ts(rename = "ProjectMetric"))]
pub(crate) struct Metric {
    pub metric: String,
    pub at: String,
}

impl Project {
    pub fn load(registry: &Registry, read: &dyn Fn(&str) -> Result<String, String>) -> Self {
        let mut hasher = DefaultHasher::new();
        let loaded = load(registry, |file| {
            let text = read(file);
            (file, &text).hash(&mut hasher);
            text
        });
        let mut name = None;
        let mut metrics = Vec::new();
        let game = loaded.into_project().and_then(|project| {
            name.clone_from(&project.name);
            let game = Game::new(&project, registry)?;
            metrics = project
                .metrics
                .iter()
                .filter_map(|(name, metric)| {
                    Some(Metric {
                        metric: name.clone(),
                        at: metric.at.as_ref()?.name.clone(),
                    })
                })
                .collect();
            Ok(game)
        });
        Self {
            fingerprint: format!("{:016x}", hasher.finish()),
            name,
            game,
            metrics,
        }
    }
}
