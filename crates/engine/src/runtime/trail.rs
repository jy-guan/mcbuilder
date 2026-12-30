//! The steps of a run, as the tree of [`Model::tree`] sees them.
//!
//! A step is the way that a run took out of a node with more than one way. A [`Run`] carries a
//! [`Trail`] only on request, like the [`Log`](super::trace::Log) of a trace, so that the
//! simulation pays next to nothing for it.
//!
//! Every graph except the start graph is folded unless you name it. A call into a folded graph is
//! one step, taken on return, and nothing inside it is a step. Which nodes add a step follows from
//! the model alone ([`Rules`]). So you can stop a run just before its next step, save it, and
//! continue from there.

use std::collections::HashMap;
use std::mem::{size_of, size_of_val};
use std::sync::Arc;

use super::run::{Run, Snapshot};
use super::{Action, Draw, Model, NodeId, PolicyId, Return};
use crate::error::{Error, suggestion};
use crate::formula::{ItemId, State};

/// How a run left a node.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Way {
    /// The position of the outcome, option or picked item (the number of items for a pass). Or that
    /// of the outcome of the called graph, or of the node that a `check` goes on to.
    Index(u32),
    /// The items drawn, in the order of their names.
    Items(Box<[u32]>),
    /// The end of the run.
    End,
}

/// One step: the node and the way taken.
pub(crate) type StepKey = (NodeId, Way);

/// A way that no run takes, for a name that stands for none.
pub(crate) const NO_WAY: Way = Way::Index(u32::MAX);

/// What of a model decides its steps, for one choice of graphs to unfold.
pub(crate) struct Rules {
    /// The nodes that add a step, when reached outside every folded graph.
    stops: Vec<bool>,
    /// The `call` nodes into a folded graph.
    folds: Vec<bool>,
    /// The names of the ways of each node that has a list of them.
    names: Vec<Vec<String>>,
}

impl Rules {
    /// Unfolds these graphs. An error gives one that there is not, and those
    /// there are.
    pub fn new(model: &Model, unfold: &[String]) -> Result<Self, (String, Vec<String>)> {
        let mut graphs: Vec<&str> = Vec::new();
        for node in &model.nodes {
            if !graphs.contains(&node.graph.as_str()) {
                graphs.push(&node.graph);
            }
        }
        if let Some(unknown) = unfold.iter().find(|name| !graphs.contains(&name.as_str())) {
            let known = graphs.iter().map(ToString::to_string).collect();
            return Err((unknown.clone(), known));
        }
        let start = &model.nodes[model.entry.0].graph;
        let folded = |graph: &String| graph != start && !unfold.contains(graph);
        let items = || model.items.iter().map(|item| item.name.clone());
        let mut stops = Vec::with_capacity(model.nodes.len());
        let mut folds = vec![false; model.nodes.len()];
        let mut names = Vec::with_capacity(model.nodes.len());
        for (index, node) in model.nodes.iter().enumerate() {
            let open = !folded(&node.graph);
            let mut listed = Vec::new();
            let stop = match &node.action {
                Action::Effect { .. } => false,
                Action::Check { cases, otherwise } => {
                    open && cases.iter().any(|(_, target)| target != otherwise)
                }
                Action::Chance { .. } | Action::Module(_) | Action::Choice { .. } => {
                    listed.clone_from(&node.options);
                    open && node.options.len() > 1
                }
                Action::Pick(_) => {
                    listed = items().chain(["pass".to_string()]).collect();
                    open
                }
                Action::Draw(_) => open,
                Action::Call { entry, next } => {
                    let called = &model.nodes[entry.0].graph;
                    folds[index] = folded(called);
                    if let Return::ByOutcome(targets) = next {
                        listed = model.outcome_names(called, targets.len());
                    }
                    open && folds[index] && listed.len() > 1
                }
                Action::End { .. } => node.graph == *start,
            };
            stops.push(stop);
            names.push(listed);
        }
        Ok(Self {
            stops,
            folds,
            names,
        })
    }
}

impl Rules {
    /// The outermost `call` of a folded graph among these, and how deep the calls were just after
    /// it.
    fn inside(&self, calls: &[NodeId]) -> Option<(NodeId, usize)> {
        let found = calls.iter().position(|call| self.folds[call.0]);
        found.map(|index| (calls[index], index + 1))
    }

    /// Whether a run that stands at this snapshot is at a stop: just before the node of its next
    /// step. The run has not ended.
    pub(super) fn stops_at(&self, model: &Model, snapshot: &Snapshot) -> bool {
        let inside = self.inside(&snapshot.calls).is_some();
        self.stop(model, snapshot.node, inside, snapshot.calls.len())
    }

    fn stop(&self, model: &Model, node: NodeId, inside: bool, calls: usize) -> bool {
        // An `end` of the start graph that returns to a caller is no step.
        let returns = calls > 0 && matches!(model.nodes[node.0].action, Action::End { .. });
        !inside && self.stops[node.0] && !returns
    }
}

impl Snapshot {
    /// About the memory that a copy of it takes.
    pub(crate) fn size(&self) -> usize {
        fn flat<T>(held: &[T]) -> usize {
            size_of_val(held)
        }
        fn nested<T>(held: &[Vec<T>]) -> usize {
            flat(held) + held.iter().map(|inner| flat(inner)).sum::<usize>()
        }
        let state = &self.state;
        size_of::<Self>()
            + flat(&state.variables)
            + nested(&state.collections)
            + nested(&state.counters)
            + flat(&state.stacks)
            + flat(&self.calls)
            + flat(&self.visits)
    }
}

impl Model {
    /// The outcomes of a graph, in the order of their positions.
    fn outcome_names(&self, graph: &str, count: usize) -> Vec<String> {
        let mut names = vec![String::new(); count];
        for node in self.nodes.iter().filter(|node| node.graph == graph) {
            if let Action::End {
                outcome: Some(outcome),
                ..
            } = &node.action
            {
                names[outcome.index].clone_from(&outcome.name);
            }
        }
        names
    }

    /// The graphs that [`Model::tree`] can unfold, in the order of the project:
    /// all but the start graph, which is never folded.
    pub fn unfoldable(&self) -> Vec<String> {
        let start = &self.nodes[self.entry.0].graph;
        let mut graphs: Vec<String> = Vec::new();
        for node in &self.nodes {
            if node.graph != *start && !graphs.contains(&node.graph) {
                graphs.push(node.graph.clone());
            }
        }
        graphs
    }

    /// The graph that the step's node calls, if the call is folded.
    pub(crate) fn step_graph(&self, rules: &Rules, (node, _): &StepKey) -> Option<String> {
        match &self.nodes[node.0].action {
            Action::Call { entry, .. } if rules.folds[node.0] => {
                Some(self.nodes[entry.0].graph.clone())
            }
            _ => None,
        }
    }

    /// The node and way of a step, by name.
    pub(crate) fn step_names(&self, rules: &Rules, (node, way): &StepKey) -> (String, String) {
        let held = &self.nodes[node.0];
        let name = format!("{}.{}", held.graph, held.name);
        let way = match way {
            Way::End => self.outcome(*node).unwrap_or("end").to_string(),
            Way::Items(items) if items.is_empty() => "nothing".to_string(),
            Way::Items(items) => {
                let names: Vec<&str> = items
                    .iter()
                    .map(|&item| self.items[item as usize].name.as_str())
                    .collect();
                names.join(", ")
            }
            &Way::Index(index) => match &held.action {
                Action::Check { .. } => self.nodes[index as usize].name.clone(),
                _ => rules.names[node.0][index as usize].clone(),
            },
        };
        (name, way)
    }

    /// The step that these names stand for, or `None` if there is no such
    /// node. A way that the node does not have gives a step that no run takes.
    pub(crate) fn step_key(&self, rules: &Rules, node: &str, way: &str) -> Option<StepKey> {
        let (graph, name) = node.split_once('.')?;
        let index = self
            .nodes
            .iter()
            .position(|n| n.graph == graph && n.name == name)?;
        let position = |found: Option<usize>| found.map_or(NO_WAY, |i| Way::Index(i as u32));
        let held = &self.nodes[index];
        let way = match &held.action {
            Action::End { .. } => {
                let found = self.outcome(NodeId(index)).unwrap_or("end") == way;
                if found { Way::End } else { NO_WAY }
            }
            Action::Draw(_) if way == "nothing" => Way::Items(Box::default()),
            Action::Draw(_) => {
                let items: Option<Vec<u32>> = way
                    .split(',')
                    .map(|name| {
                        let name = name.trim();
                        let found = self.items.iter().position(|item| item.name == name);
                        found.map(|i| i as u32)
                    })
                    .collect();
                items.map_or(NO_WAY, |items| Way::Items(self.by_name(items)))
            }
            Action::Check { .. } => position(
                self.nodes
                    .iter()
                    .position(|n| n.graph == graph && n.name == way),
            ),
            _ => position(rules.names[index].iter().position(|name| name == way)),
        };
        Some((NodeId(index), way))
    }

    /// The names of the ways of a `choice` node, for one that is forced. `None` if it is no
    /// choice.
    pub(crate) fn choice_ways(&self, NodeId(node): NodeId) -> Option<Vec<&str>> {
        match &self.nodes[node].action {
            Action::Choice { .. } => Some(
                self.nodes[node]
                    .options
                    .iter()
                    .map(String::as_str)
                    .collect(),
            ),
            Action::Pick(_) => {
                let items = self.items.iter().map(|item| item.name.as_str());
                Some(items.chain(["pass"]).collect())
            }
            _ => None,
        }
    }

    /// The end of a run that carries on from a snapshot, and what it records at `run_end`.
    pub(crate) fn finish(&self, from: Snapshot) -> Result<(NodeId, Vec<f64>), Error> {
        // What a finished run records is worked out from its state alone.
        let finished = from.finished;
        let mut run = self.resume(from);
        while run.step()? {}
        if finished {
            run.record(&self.end_metrics)?;
        }
        let records = &run.records()[run.records().len() - self.end_metrics.len()..];
        let values = records.iter().map(|record| record.value).collect();
        Ok((run.snapshot.node, values))
    }

    fn by_name(&self, mut items: Vec<u32>) -> Box<[u32]> {
        items.sort_unstable_by_key(|&item| &self.items[item as usize].name);
        items.into_boxed_slice()
    }
}

/// What a name of [`Model::named`] stands for.
pub(crate) struct Named {
    name: String,
    /// The node of this name.
    pub node: Option<NodeId>,
    /// Whether a way of some node has this name, items apart.
    pub way: bool,
    pub item: Option<ItemId>,
    /// Why some of what it names can never be a step.
    pub notes: Vec<String>,
}

impl Named {
    /// Whether this step, or the state after it, is what was named. There is no step at the start.
    pub fn matches(
        &self,
        model: &Model,
        rules: &Rules,
        step: Option<&StepKey>,
        state: &State,
    ) -> bool {
        let taken = step.is_some_and(|key| {
            Some(key.0) == self.node
                || (self.way && model.way_is(rules, key, &self.name))
                || self.item.is_some_and(|item| model.way_takes(key, item))
        });
        taken
            || self
                .item
                .is_some_and(|item| state.collections.iter().any(|held| held.contains(&item)))
    }
}

/// Where a node can be a step.
enum Reach {
    /// It adds steps.
    Step,
    /// It is in this folded graph, or behind it.
    Folded(String),
    /// It has one way out, or is in a graph that nothing calls.
    Never,
}

impl Model {
    /// Whether the way of a step has this name. An item of a draw is not a way.
    fn way_is(&self, rules: &Rules, (node, way): &StepKey, name: &str) -> bool {
        match way {
            Way::End => self.outcome(*node).unwrap_or("end") == name,
            Way::Items(items) => items.is_empty() && name == "nothing",
            &Way::Index(index) => match &self.nodes[node.0].action {
                Action::Check { .. } => self.nodes[index as usize].name == name,
                _ => rules.names[node.0][index as usize] == name,
            },
        }
    }

    /// Whether the way of a step is a pick of this item, or a draw that has it.
    fn way_takes(&self, (node, way): &StepKey, item: ItemId) -> bool {
        match way {
            Way::End => false,
            Way::Items(items) => items.contains(&(item.0 as u32)),
            &Way::Index(index) => {
                matches!(self.nodes[node.0].action, Action::Pick(_)) && index as usize == item.0
            }
        }
    }

    /// The names of the ways out of a node, items apart.
    fn way_names(&self, node: NodeId) -> Vec<String> {
        let held = &self.nodes[node.0];
        match &held.action {
            Action::Effect { .. } => Vec::new(),
            Action::Chance { .. } | Action::Module(_) | Action::Choice { .. } => {
                held.options.clone()
            }
            Action::Check { cases, otherwise } => cases
                .iter()
                .map(|(_, target)| target)
                .chain([otherwise])
                .map(|target| self.nodes[target.0].name.clone())
                .collect(),
            Action::Pick(_) => vec!["pass".to_string()],
            Action::Draw(_) => vec!["nothing".to_string()],
            Action::Call { entry, next } => match next {
                Return::One(_) => Vec::new(),
                Return::ByOutcome(targets) => {
                    self.outcome_names(&self.nodes[entry.0].graph, targets.len())
                }
            },
            Action::End { .. } => vec![self.outcome(node).unwrap_or("end").to_string()],
        }
    }

    /// The graphs that a run can reach, each with the folded graph on the way to it, if every way
    /// there has one.
    fn behind(&self, rules: &Rules) -> HashMap<&str, Option<&str>> {
        let start = self.nodes[self.entry.0].graph.as_str();
        let mut found = HashMap::from([(start, None)]);
        let mut next = vec![start];
        while let Some(graph) = next.pop() {
            let behind = found[graph];
            for (index, node) in self.nodes.iter().enumerate() {
                let Action::Call { entry, .. } = &node.action else {
                    continue;
                };
                if node.graph != graph {
                    continue;
                }
                let called = self.nodes[entry.0].graph.as_str();
                let behind = behind.or(rules.folds[index].then_some(called));
                let better = match found.get(called) {
                    None => true,
                    Some(before) => before.is_some() && behind.is_none(),
                };
                if better {
                    found.insert(called, behind);
                    next.push(called);
                }
            }
        }
        found
    }

    /// Finds what a name stands for: a node, as `graph.node` or a bare name that one graph has, a
    /// way out of a node, or an item. The error says that it is none of these.
    pub(crate) fn named(&self, rules: &Rules, name: &str) -> Result<Named, String> {
        let full = |index: usize| {
            let node = &self.nodes[index];
            format!("{}.{}", node.graph, node.name)
        };
        let all = 0..self.nodes.len();
        let mut nodes: Vec<usize> = all.clone().filter(|&i| full(i) == name).collect();
        if nodes.is_empty() {
            nodes = all
                .clone()
                .filter(|&i| self.nodes[i].name == name)
                .collect();
        }
        let ways: Vec<usize> = all
            .clone()
            .filter(|&i| self.way_names(NodeId(i)).iter().any(|way| way == name))
            .collect();
        let item = self.items.iter().position(|item| item.name == name);
        let mut notes = Vec::new();
        let node = match nodes[..] {
            [] => None,
            [node] => Some(node),
            _ => {
                let each: Vec<String> = nodes.iter().map(|&i| format!("'{}'", full(i))).collect();
                let message = format!(
                    "several graphs have a node called '{name}': write {}",
                    each.join(" or ")
                );
                if ways.is_empty() && item.is_none() {
                    return Err(message);
                }
                notes.push(message);
                None
            }
        };
        if node.is_none() && ways.is_empty() && item.is_none() {
            let mut known: Vec<String> = all
                .clone()
                .flat_map(|i| {
                    let mut known = self.way_names(NodeId(i));
                    known.extend([full(i), self.nodes[i].name.clone()]);
                    known
                })
                .collect();
            known.extend(self.items.iter().map(|item| item.name.clone()));
            let hint = suggestion(name, known.iter().map(String::as_str));
            return Err(format!(
                "no node, outcome, option or item is called '{name}'{hint}"
            ));
        }
        let behind = self.behind(rules);
        let reach = |index: usize| match behind.get(self.nodes[index].graph.as_str()) {
            Some(Some(folded)) => Reach::Folded((*folded).to_string()),
            Some(None) if rules.stops[index] => Reach::Step,
            _ => Reach::Never,
        };
        let mut note = |what: &str, found: &[usize]| {
            if found.iter().any(|&i| matches!(reach(i), Reach::Step)) {
                return;
            }
            let folded = found.iter().find_map(|&i| match reach(i) {
                Reach::Folded(graph) => Some(graph),
                _ => None,
            });
            notes.push(match folded {
                Some(graph) => format!(
                    "{what} is inside the folded graph `{graph}`: unfold it to find its steps."
                ),
                None => format!("{what} adds no step, since no run has a second way there."),
            });
        };
        if let Some(node) = node {
            note(&format!("`{}`", full(node)), &[node]);
        }
        if !ways.is_empty() {
            note(&format!("The way `{name}`"), &ways);
        }
        Ok(Named {
            name: name.to_string(),
            node: node.map(NodeId),
            way: !ways.is_empty(),
            item: item.map(ItemId),
            notes,
        })
    }
}

/// What a run keeps to tell its steps.
pub(super) struct Trail {
    rules: Arc<Rules>,
    /// The outermost call into a folded graph that the run is inside, and how
    /// deep the calls were just after it.
    inside: Option<(NodeId, usize)>,
    /// The last step taken.
    step: Option<StepKey>,
}

impl Trail {
    pub(super) fn new(rules: &Arc<Rules>) -> Self {
        Self {
            rules: Arc::clone(rules),
            inside: None,
            step: None,
        }
    }

    /// Stands at a snapshot, as if the run had got there.
    pub(super) fn stand(&mut self, snapshot: &Snapshot) {
        self.inside = self.rules.inside(&snapshot.calls);
        self.step = None;
    }

    /// The step noted since the last call, if any.
    pub(super) fn take_step(&mut self) -> Option<StepKey> {
        self.step.take()
    }

    fn note(&mut self, node: NodeId, way: Way) {
        if self.inside.is_none() && self.rules.stops[node.0] {
            self.step = Some((node, way));
        }
    }

    /// Notes what a `draw` added.
    pub(super) fn note_drawn(&mut self, model: &Model, node: NodeId, drawn: &[ItemId]) {
        let drawn: Vec<u32> = drawn.iter().map(|&ItemId(item)| item as u32).collect();
        let drawn = model.by_name(drawn);
        self.note(node, Way::Items(drawn));
    }
}

impl Run<'_> {
    /// Notes the way out of node `id`, after it ran and left nothing to pick. A weighted policy
    /// notes its choices when it makes them.
    #[inline(never)]
    pub(super) fn trail_moved(&mut self, id: NodeId) {
        let model = self.model;
        let snapshot = &self.snapshot;
        let Some(trail) = &mut self.trail else {
            return;
        };
        match &model.nodes[id.0].action {
            Action::Check { .. } => trail.note(id, Way::Index(snapshot.node.0 as u32)),
            Action::Call { .. } if trail.inside.is_none() && trail.rules.folds[id.0] => {
                trail.inside = Some((id, snapshot.calls.len()));
            }
            Action::End { outcome, .. } => match trail.inside {
                Some((call, depth)) if snapshot.calls.len() < depth => {
                    trail.inside = None;
                    let index = outcome.as_ref().map_or(0, |outcome| outcome.index);
                    trail.note(call, Way::Index(index as u32));
                }
                _ if snapshot.finished => trail.note(id, Way::End),
                _ => {}
            },
            _ => {}
        }
    }

    /// Notes the option or outcome taken at node `id`.
    #[inline(never)]
    pub(super) fn trail_way(&mut self, id: NodeId, index: usize) {
        if let Some(trail) = &mut self.trail {
            trail.note(id, Way::Index(index as u32));
        }
    }

    /// Notes what `pick` node `id` will take: the item at `place` of the collection `from`, or a
    /// pass if `place` is beyond its end.
    #[inline(never)]
    pub(super) fn trail_picked(&mut self, id: NodeId, from: usize, place: usize) {
        let held = &self.snapshot.state.collections[from];
        let pass = self.model.items.len();
        let item = held.get(place).map_or(pass, |item| item.0);
        self.trail_way(id, item);
    }

    /// Notes what `draw` added after the first `kept` items.
    #[inline(never)]
    pub(super) fn trail_drawn(&mut self, id: NodeId, draw: &Draw, kept: usize) {
        let drawn = &self.snapshot.state.collections[draw.into][kept..];
        if let Some(trail) = &mut self.trail {
            trail.note_drawn(self.model, id, drawn);
        }
    }
}

/// A run taken from one step to the next. Between them it stands just before
/// the node of its next step, or at its end, which is where it can be saved.
pub(crate) struct Walker<'g> {
    run: Run<'g>,
}

impl<'g> Walker<'g> {
    pub fn new(model: &'g Model, rules: &Arc<Rules>) -> Self {
        let mut run = model.start(None, 0, 0);
        run.keep_apart();
        // Metrics and choices are of no use here.
        run.recording = false;
        run.trail = Some(Box::new(Trail::new(rules)));
        Self { run }
    }

    fn trail(&mut self) -> &mut Trail {
        self.run.trail.as_mut().expect("a walker has a trail")
    }

    /// Starts a run and takes it to its first stop.
    pub fn start(&mut self, policy: Option<PolicyId>, seed: u64, run: u64) -> Result<(), Error> {
        self.run.restart(seed, run);
        self.run.snapshot.policy = policy;
        self.trail().inside = None;
        self.run_to_stop()
    }

    /// Carries on from a stop that was saved.
    pub fn load(&mut self, snapshot: &Snapshot) {
        self.run.snapshot.copy_from(snapshot);
        self.trail().inside = None;
    }

    /// Where the run is.
    pub fn snapshot(&self) -> &Snapshot {
        self.run.snapshot()
    }

    /// Takes the next step and goes on to the stop after it. `None` if the run
    /// has ended.
    pub fn advance(&mut self) -> Result<Option<StepKey>, Error> {
        self.trail().step = None;
        while self.trail().step.is_none() {
            if !self.run.step()? {
                return Ok(None);
            }
        }
        let step = self.trail().step.take();
        self.run_to_stop()?;
        Ok(step)
    }

    /// [`Walker::advance`] with the way of `step` forced, whatever the policy would take. `None`
    /// if the run's next step is not at its node, or it cannot take that way. The run is then of
    /// no further use until another is loaded.
    pub fn force(&mut self, (node, way): &StepKey) -> Result<Option<StepKey>, Error> {
        let &Way::Index(way) = way else {
            return Ok(None);
        };
        if self.run.snapshot.position() != Some(*node) {
            return Ok(None);
        }
        self.trail().step = None;
        self.run.enter(*node)?;
        if !self.run.take_forced(*node, way)? {
            return Ok(None);
        }
        let step = self.trail().step.take();
        self.run_to_stop()?;
        Ok(step)
    }

    /// The `choice` node of the run's next step, with the ways that it could take there put into
    /// `ways`. `None` if its next step is at no choice.
    pub fn offered(&mut self, ways: &mut Vec<u32>) -> Result<Option<NodeId>, Error> {
        ways.clear();
        let Some(node) = self.run.snapshot.position() else {
            return Ok(None);
        };
        Ok(self.run.ways_open(node, ways)?.then_some(node))
    }

    fn run_to_stop(&mut self) -> Result<(), Error> {
        while let Some(node) = self.run.snapshot.position() {
            let calls = self.run.snapshot.calls.len();
            let model = self.run.model;
            let trail = self.trail();
            if trail.rules.stop(model, node, trail.inside.is_some(), calls) {
                break;
            }
            self.run.step()?;
        }
        Ok(())
    }
}
