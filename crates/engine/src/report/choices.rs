//! How often the options of each choice node were available and taken.

use serde::Serialize;

use crate::runtime::{ChoiceNode, Model, Run};

/// What a policy did at one `choice` node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChoiceReport {
    /// The graph and name of the node.
    pub node: String,
    /// Runs that reached it.
    pub runs: u64,
    pub visits: u64,
    /// Visits with at least two different options.
    pub open: u64,
    /// In file order: items in the order of the items file, then a pass. It leaves out items that
    /// were never available.
    pub options: Vec<OptionCount>,
}

/// One option of a `choice` node.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct OptionCount {
    /// Its name, or that of the item. `None` for a pass.
    pub option: Option<String>,
    /// Visits at which it was available.
    pub available: u64,
    pub taken: u64,
}

/// The counts of a chunk of a simulation.
pub(super) struct Counts {
    nodes: Vec<ChoiceNode>,
    /// How often each note was made.
    notes: Vec<u64>,
    /// The runs that reached each node, and its visits.
    reached: Vec<(u64, u64)>,
}

impl Counts {
    pub fn new(model: &Model) -> Self {
        let nodes: Vec<ChoiceNode> = model.choice_nodes().collect();
        Self {
            notes: vec![0; model.note_count()],
            reached: vec![(0, 0); nodes.len()],
            nodes,
        }
    }

    /// Adds a finished run.
    pub fn add(&mut self, model: &Model, run: &Run) {
        for &note in run.notes() {
            self.notes[note] += 1;
        }
        for (node, (runs, visits)) in self.nodes.iter().zip(&mut self.reached) {
            let here = model.visits(run.snapshot(), node.id);
            *runs += u64::from(here > 0);
            *visits += u64::from(here);
        }
    }

    pub fn merge(&mut self, other: &Counts) {
        for (mine, theirs) in self.notes.iter_mut().zip(&other.notes) {
            *mine += theirs;
        }
        for (mine, theirs) in self.reached.iter_mut().zip(&other.reached) {
            mine.0 += theirs.0;
            mine.1 += theirs.1;
        }
    }

    /// The report of each node, with the position among its options of each one
    /// that is in it.
    pub fn report(&self, model: &Model) -> Vec<(ChoiceReport, Vec<usize>)> {
        let nodes = self.nodes.iter().zip(&self.reached);
        nodes
            .map(|(node, &(runs, visits))| {
                let notes = &self.notes[node.base..=node.base + 2 * node.width];
                let mut listed = Vec::new();
                let mut options = Vec::new();
                for index in 0..node.width {
                    let name = model.option_name(node, index);
                    // A pass gets no note as available, because it always is.
                    let available = match name {
                        Some(_) => notes[index],
                        None => visits,
                    };
                    if node.pick && name.is_some() && available == 0 {
                        continue;
                    }
                    listed.push(index);
                    options.push(OptionCount {
                        option: name.map(str::to_string),
                        available,
                        taken: notes[node.width + index],
                    });
                }
                let (graph, name) = model.name(node.id);
                let report = ChoiceReport {
                    node: format!("{graph}.{name}"),
                    runs,
                    visits,
                    open: notes[2 * node.width],
                    options,
                };
                (report, listed)
            })
            .collect()
    }
}
