//! Policy and metric files.

use indexmap::IndexMap;

use super::reader::{At, Reader};
use crate::project::{Metric, Policy, Scores};

pub(super) fn policy(reader: &mut Reader, at: &At) -> Policy {
    let entries = reader.entries(at);
    let kind = entries.get("type").and_then(|at| reader.text(at));
    let allowed: &[&str] = match kind.as_deref() {
        Some("random") => &["type"],
        _ => &["type", "scores"],
    };
    let Some(fields) = reader.fields(at, allowed) else {
        return Policy::Invalid;
    };
    match (kind.as_deref(), reader.required(&fields, "type")) {
        (Some("random"), _) => Policy::Random,
        (Some("weighted"), _) => {
            let mut scores = IndexMap::new();
            let mut origin = at.origin();
            if let Some(at) = reader.required(&fields, "scores") {
                origin = at.origin();
                for (key, at) in reader.entries(&at) {
                    // A note on the whole map; `graph.node` keys have a dot.
                    if key == "note" && at.is_text() {
                        continue;
                    }
                    let mut options = IndexMap::new();
                    for (option, at) in reader.entries(&at) {
                        if let Some(score) = reader.number(&at) {
                            options.insert(option, score);
                        }
                    }
                    let origin = at.origin();
                    scores.insert(key, Scores { origin, options });
                }
            }
            Policy::Weighted { origin, scores }
        }
        (Some(other), Some(at)) => {
            let message = format!("'{other}' is not 'random' or 'weighted'");
            reader.error(&at, message);
            Policy::Invalid
        }
        _ => Policy::Invalid,
    }
}

pub(super) fn metric(reader: &mut Reader, at: &At) -> Metric {
    let mut metric = Metric {
        value: None,
        at: None,
        by: None,
    };
    let Some(fields) = reader.fields(at, &["value", "at", "by"]) else {
        return metric;
    };
    metric.value = reader
        .required(&fields, "value")
        .and_then(|at| reader.value(&at));
    metric.at = reader
        .required(&fields, "at")
        .and_then(|at| reader.reference(&at));
    metric.by = fields.get("by").and_then(|at| reader.value(&at));
    metric
}
