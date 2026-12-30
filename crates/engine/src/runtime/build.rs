//! Turns a project into a [`Model`].

use indexmap::{IndexMap, IndexSet};

use super::{
    Ability, Action, Change, Count, Draw, Effect, EndOutcome, Event, Formula, Item, Kind, Metric,
    Model, ModuleChance, Node, NodeId, Outcome, Pick, Policy, Reaction, Return, Scores, Signals,
    Status, grants::Granting, random,
};
use crate::check::{Place, counter_problem, misplaced, outcomes};
use crate::error::Error;
use crate::formula::{
    CompiledCall, Compiler, Expected, ItemId, Registry, Scope, counter_slots, new_counters,
};
use crate::module::Use;
use crate::project::{self, CallNext, Lasts, NodeKind, Origin, Project, Ref, Value, VarType};

impl Model {
    /// Builds a valid project. `registry` holds the Rust functions and modules
    /// it may use, as in [`load`](crate::load).
    ///
    /// Reports everything that stops a run of the project.
    pub fn new(project: &Project, registry: &Registry) -> Result<Model, Vec<Error>> {
        let mut builder = Builder {
            project,
            compiler: Compiler::new(project, registry),
            graphs: IndexMap::new(),
            abilities: IndexMap::new(),
            errors: Vec::new(),
        };
        builder.index_graphs();
        builder.model(registry)
    }
}

/// What other nodes need to know about a graph.
struct Graph<'a> {
    /// The id of each node.
    nodes: IndexMap<&'a str, NodeId>,
    entry: Option<NodeId>,
    outcomes: IndexSet<&'a str>,
    /// Whether it can end without an outcome.
    unnamed: bool,
}

struct Builder<'a> {
    project: &'a Project,
    compiler: Compiler<'a>,
    graphs: IndexMap<&'a str, Graph<'a>>,
    /// Each ability name, with what each item does under it.
    abilities: IndexMap<String, Vec<Option<Ability>>>,
    errors: Vec<Error>,
}

fn origin(file: &str, path: impl Into<String>) -> Origin {
    Origin {
        file: file.into(),
        path: path.into(),
        line: 0,
    }
}

impl<'a> Builder<'a> {
    fn report(&mut self, origin: &Origin, message: impl Into<String>) {
        self.errors.push(Error {
            file: origin.file.to_string(),
            path: origin.path.clone(),
            line: Some(origin.line).filter(|&line| line > 0),
            message: message.into(),
        });
    }

    /// Numbers the nodes of all graphs, in order.
    fn index_graphs(&mut self) {
        let project = self.project;
        let mut count = 0;
        for (id, graph) in &project.graphs {
            let nodes: IndexMap<&str, NodeId> = graph
                .nodes
                .keys()
                .enumerate()
                .map(|(index, name)| (name.as_str(), NodeId(count + index)))
                .collect();
            count += nodes.len();
            let entry = match &graph.entry {
                Some(entry) => self.node_in(&nodes, entry),
                None => {
                    self.report(&origin(&graph.file, "entry"), "missing 'entry'");
                    None
                }
            };
            let (outcomes, unnamed) = outcomes(graph);
            let graph = Graph {
                nodes,
                entry,
                outcomes,
                unnamed,
            };
            self.graphs.insert(id, graph);
        }
    }

    fn node_in(&mut self, nodes: &IndexMap<&str, NodeId>, name: &Ref) -> Option<NodeId> {
        let node = nodes.get(name.name.as_str()).copied();
        if node.is_none() {
            self.report(&name.origin, format!("no node called '{}'", name.name));
        }
        node
    }

    fn model(mut self, registry: &Registry) -> Result<Model, Vec<Error>> {
        let project = self.project;
        let variables = self.variables();
        let entry = self.start();
        let mut events: IndexMap<String, Event> = project
            .events
            .iter()
            .map(|name| (name.clone(), Event::default()))
            .collect();
        let items = self.items(&mut events);
        let statuses = self.statuses(&mut events);
        let policies = self.policies();
        let (metrics, end_metrics) = self.metrics(&mut events);
        let signals = self.signals(&metrics);
        let combos = self.combos();
        let mut nodes = Vec::new();
        for (id, graph) in &project.graphs {
            for (name, node) in &graph.nodes {
                let action = self.action(id, node);
                nodes.push(action.map(|action| Node {
                    graph: id.clone(),
                    name: name.clone(),
                    origin: node.origin.clone(),
                    identity: random::identity(id, name),
                    action,
                    notes: 0,
                    options: match &node.kind {
                        NodeKind::Chance { outcomes, .. } => outcomes.keys().cloned().collect(),
                        NodeKind::Choice { options, .. } => options.keys().cloned().collect(),
                        _ => Vec::new(),
                    },
                }));
            }
        }
        let mut nodes: Option<Vec<Node>> = nodes.into_iter().collect();
        let mut choices = Vec::new();
        let mut notes = 0;
        for (index, node) in nodes.iter_mut().flatten().enumerate() {
            let width = match &node.action {
                Action::Choice { options, .. } => options.len(),
                Action::Pick(_) => items.len() + 1,
                _ => continue,
            };
            node.notes = notes;
            notes += 2 * width + 1;
            choices.push(NodeId(index));
        }
        let mut start = self.compiler.start_state();
        // As for values stored during a run: no -0.
        for value in &mut start.variables {
            *value += 0.0;
        }
        match (entry, nodes, statuses) {
            (Some(entry), Some(nodes), Some(statuses)) if self.errors.is_empty() => Ok(Model {
                source: Box::new((project.clone(), registry.clone())),
                nodes,
                entry,
                choices,
                notes,
                start,
                variables,
                texts: self.compiler.texts().map(str::to_string).collect(),
                limit: project.limits.steps,
                event_depth: project.limits.event_depth,
                items,
                new_counters: new_counters(project),
                counter_names: project
                    .items
                    .values()
                    .map(|item| item.counters.keys().cloned().collect())
                    .collect(),
                abilities: self.abilities,
                collections: project.collections.keys().cloned().collect(),
                capacities: project.collections.values().map(|c| c.capacity).collect(),
                active: (0..)
                    .zip(project.collections.values())
                    .filter(|(_, collection)| collection.active)
                    .map(|(index, _)| index)
                    .collect(),
                events,
                statuses,
                policies,
                name: project.name.clone(),
                metrics,
                end_metrics,
                signals,
                combos,
                lasting_variables: project
                    .variables
                    .values()
                    .map(|variable| variable.lasts == Lasts::Campaign)
                    .collect(),
                lasting_collections: project
                    .collections
                    .values()
                    .map(|collection| collection.lasts == Lasts::Campaign)
                    .collect(),
            }),
            _ => Err(self.errors),
        }
    }

    fn variables(&mut self) -> IndexMap<String, Kind> {
        let project = self.project;
        let file = project.files.state.first().map_or("project.yaml", |f| f);
        let mut kinds = IndexMap::new();
        for (name, variable) in &project.variables {
            let place = origin(file, format!("variables.{name}"));
            if variable.start.is_none() {
                self.report(&place, "missing 'start'");
            }
            let kind = match &variable.ty {
                VarType::Number => Kind::Number,
                VarType::Boolean => Kind::Boolean,
                VarType::Text { values } => {
                    let symbols = values.iter().map(|value| self.compiler.symbol(value));
                    Kind::Text(symbols.collect())
                }
                VarType::Invalid => {
                    self.report(&place, "missing or unknown 'type'");
                    Kind::Number
                }
            };
            kinds.insert(name.clone(), kind);
        }
        kinds
    }

    /// Every item, with its modifiers filed under their events.
    fn items(&mut self, events: &mut IndexMap<String, Event>) -> Vec<Item> {
        let project = self.project;
        let count = project.items.len();
        let mut items = Vec::with_capacity(count);
        for name in project
            .items
            .values()
            .flat_map(|item| item.abilities.keys())
        {
            let none = || std::iter::repeat_with(|| None).take(count).collect();
            self.abilities.entry(name.clone()).or_insert_with(none);
        }
        for (index, (name, item)) in project.items.iter().enumerate() {
            let scope = Scope::Owner(ItemId(index));
            for (event, reaction) in self.reactions(&item.modifiers, scope, events) {
                let reactions = &mut events[event].items;
                reactions.resize_with(count, Vec::new);
                reactions[index].push(reaction);
            }
            for (name, ability) in &item.abilities {
                let condition = match &ability.condition {
                    Some(value) => self
                        .scoped(value, scope, &Expected::Boolean, &ability.origin)
                        .map(Some),
                    None => Some(None),
                };
                let effects = self.effects(&ability.effects, scope, Place::Ability);
                if let (Some(condition), Some(effects)) = (condition, effects) {
                    self.abilities[name.as_str()][index] = Some(Ability { condition, effects });
                }
            }
            let attrs = item.attrs.iter();
            items.push(Item {
                name: name.clone(),
                tags: item.tags.clone(),
                attrs: attrs
                    .map(|(name, (value, _))| (name.clone(), value.clone()))
                    .collect(),
            });
        }
        items
    }

    /// Every status, with its modifiers filed under their events.
    fn statuses(
        &mut self,
        events: &mut IndexMap<String, Event>,
    ) -> Option<IndexMap<String, Status>> {
        let project = self.project;
        let file = project.files.statuses.first().map_or("project.yaml", |f| f);
        let count = project.statuses.len();
        let mut statuses = IndexMap::new();
        let mut whole = true;
        for (index, (name, status)) in project.statuses.iter().enumerate() {
            for (event, reaction) in self.reactions(&status.modifiers, Scope::NoItem, events) {
                let reactions = &mut events[event].statuses;
                reactions.resize_with(count, Vec::new);
                reactions[index].push(reaction);
            }
            let place = origin(file, name.clone());
            let Some(expires) = &status.expires else {
                self.report(&place, "missing 'expires'");
                whole = false;
                continue;
            };
            let expiry = self.event(&expires.event, events);
            let after = self.formula(
                Some(&expires.after),
                &Expected::Number,
                &origin(file, format!("{name}.expires.after")),
                "after",
            );
            // A status without one uses `separate` in the same way.
            let separate = project::ModuleCall {
                module: Ref {
                    name: "separate".to_string(),
                    origin: place,
                },
                with: IndexMap::new(),
            };
            let call = status.stacking.as_ref().unwrap_or(&separate);
            let stacking = self.module(call, Use::Stacking, Scope::NoItem, &[]);
            match (expiry, after, stacking) {
                (Some(expires), Some(after), Some(stacking)) => {
                    let status = Status {
                        expires,
                        after,
                        stacking,
                    };
                    statuses.insert(name.clone(), status);
                }
                _ => whole = false,
            }
        }
        whole.then_some(statuses)
    }

    /// The modifiers of an item or status, each with its event.
    fn reactions(
        &mut self,
        modifiers: &[project::Modifier],
        scope: Scope,
        events: &IndexMap<String, Event>,
    ) -> Vec<(usize, Reaction)> {
        let mut reactions = Vec::new();
        for modifier in modifiers {
            // Every modifier was read from a file that says where it is.
            let Some(event) = &modifier.event else {
                self.report(
                    &origin("project.yaml", "events"),
                    "a modifier has no 'event'",
                );
                continue;
            };
            let place = &event.origin;
            let event = self.event(event, events);
            let condition = match &modifier.condition {
                Some(value) => self
                    .scoped(value, scope, &Expected::Boolean, place)
                    .map(Some),
                None => Some(None),
            };
            let effects = self.effects(&modifier.effects, scope, Place::Modifier);
            if let (Some(event), Some(condition), Some(effects)) = (event, condition, effects) {
                reactions.push((event, Reaction { condition, effects }));
            }
        }
        reactions
    }

    /// Every policy, with its scores filed under their nodes.
    fn policies(&mut self) -> IndexMap<String, Policy> {
        let project = self.project;
        let file = project.files.policies.first().map_or("project.yaml", |f| f);
        let mut policies = IndexMap::new();
        for (name, policy) in &project.policies {
            let policy = match policy {
                project::Policy::Random => Policy::Random,
                project::Policy::Weighted {
                    origin: place,
                    scores,
                } => Policy::Weighted(self.scores(place, scores)),
                project::Policy::Invalid => {
                    let place = origin(file, name.clone());
                    self.report(&place, "this policy could not be read");
                    Policy::Random
                }
            };
            policies.insert(name.clone(), policy);
        }
        policies
    }

    /// Every metric, filed under its event, and those recorded at `run_end`.
    fn metrics(&mut self, events: &mut IndexMap<String, Event>) -> (Vec<Metric>, Vec<usize>) {
        let project = self.project;
        let file = project.files.metrics.first().map_or("project.yaml", |f| f);
        let mut metrics = Vec::new();
        let mut at_end = Vec::new();
        for (name, metric) in &project.metrics {
            let place = origin(file, name.clone());
            let index = metrics.len();
            let value = self.formula(
                metric.value.as_ref(),
                &Expected::NumberOrBoolean,
                &origin(file, format!("{name}.value")),
                "value",
            );
            let by = match &metric.by {
                Some(by) => {
                    let place = origin(file, format!("{name}.by"));
                    self.scoped(by, Scope::NoItem, &Expected::Any, &place)
                        .map(Some)
                }
                None => Some(None),
            };
            let Some(at) = &metric.at else {
                self.report(&place, "missing 'at'");
                continue;
            };
            let filed = if at.name == "run_end" {
                &mut at_end
            } else {
                let Some(event) = self.event(at, events) else {
                    continue;
                };
                &mut events[event].metrics
            };
            if let (Some(value), Some(by)) = (value, by) {
                filed.push(index);
                metrics.push(Metric {
                    name: name.clone(),
                    at: at.name.clone(),
                    value,
                    by,
                });
            }
        }
        (metrics, at_end)
    }

    /// The `combos` block, resolved.
    fn combos(&mut self) -> Option<Granting> {
        let project = self.project;
        let combos = project.combos.as_ref()?;
        let into = combos.into.as_ref().and_then(|into| {
            let found = project.collections.get_index_of(&into.name);
            if found.is_none() {
                self.report(
                    &into.origin,
                    format!("no collection called '{}'", into.name),
                );
            }
            found
        });
        let at = match &combos.at {
            Some(at) => {
                let found = at
                    .name
                    .split_once('.')
                    .and_then(|(graph, node)| self.graphs.get(graph)?.nodes.get(node).copied());
                if found.is_none() {
                    self.report(&at.origin, format!("no node called '{}'", at.name));
                }
                Some(found?)
            }
            None => None,
        };
        let tag = combos.tag.as_ref();
        let items: Vec<ItemId> = (project.items.values().enumerate())
            .filter(|(_, item)| tag.is_none_or(|tag| item.tags.contains(&tag.name)))
            .map(|(index, _)| ItemId(index))
            .collect();
        let signals = project.signals.as_ref();
        let measure = match &combos.measure {
            Some(measure) => Some(measure.name.clone()),
            None if signals.is_some_and(|s| s.win.is_some()) => Some("win".to_string()),
            None => signals
                .and_then(|s| s.progress.as_ref())
                .map(|progress| progress.name.clone()),
        };
        if measure.is_none() || items.len() < 2 {
            self.report(&combos.origin, "there is nothing for 'combos' to compare");
        }
        Some(Granting {
            into: into?,
            at,
            items,
            measure: measure?,
        })
    }

    /// The names of `signals`, as positions.
    fn signals(&mut self, metrics: &[Metric]) -> Option<Signals> {
        let project = self.project;
        let signals = project.signals.as_ref()?;
        let win = signals.win.as_ref().and_then(|win| {
            let start = project.start.as_ref()?;
            let graph = project.graphs.get(&start.name)?;
            let mut seen: IndexSet<Option<&str>> = IndexSet::new();
            for node in graph.nodes.values() {
                if let NodeKind::End { outcome, .. } = &node.kind {
                    seen.insert(outcome.as_deref());
                }
            }
            let found = seen.get_index_of(&Some(win.name.as_str()));
            if found.is_none() {
                self.report(&win.origin, format!("no outcome called '{}'", win.name));
            }
            Some((found?, win.name.clone()))
        });
        let mut metric = |reference: &Option<Ref>| {
            let reference = reference.as_ref()?;
            let name = &reference.name;
            let found = metrics.iter().position(|metric| metric.name == *name);
            // A metric that could not be built is reported already.
            if found.is_none() && !project.metrics.contains_key(name) {
                self.report(&reference.origin, format!("no metric called '{name}'"));
            }
            found
        };
        Some(Signals {
            win,
            progress: metric(&signals.progress),
            margin: metric(&signals.margin),
            near: signals.near,
            power: metric(&signals.power),
        })
    }

    /// The scores of one weighted policy, in the order of [`NodeId`].
    fn scores(
        &mut self,
        place: &Origin,
        scores: &IndexMap<String, project::Scores>,
    ) -> Vec<Option<Scores>> {
        let project = self.project;
        let mut by_node = Vec::new();
        for (id, graph) in &project.graphs {
            for (name, node) in &graph.nodes {
                let options: Vec<(&str, Scope)> = match &node.kind {
                    NodeKind::Choice { options, .. } => options
                        .keys()
                        .map(|option| (option.as_str(), Scope::NoItem))
                        .collect(),
                    NodeKind::Pick { .. } => {
                        vec![("pick", Scope::AnyItem), ("pass", Scope::NoItem)]
                    }
                    _ => {
                        by_node.push(None);
                        continue;
                    }
                };
                let key = format!("{id}.{name}");
                let Some(scores) = scores.get(&key) else {
                    self.report(place, format!("no scores for choice node '{key}'"));
                    by_node.push(None);
                    continue;
                };
                let formulas: Vec<_> = options
                    .into_iter()
                    .map(|(option, scope)| {
                        let Some(value) = scores.options.get(option) else {
                            let message = format!("no score for option '{option}'");
                            self.report(&scores.origin, message);
                            return None;
                        };
                        self.scoped(value, scope, &Expected::Number, &scores.origin)
                    })
                    .collect();
                let formulas: Option<Vec<Formula>> = formulas.into_iter().collect();
                by_node.push(formulas.and_then(|formulas| {
                    if !matches!(node.kind, NodeKind::Pick { .. }) {
                        return Some(Scores::Options(formulas));
                    }
                    let [pick, pass] = <[Formula; 2]>::try_from(formulas).ok()?;
                    Some(Scores::Pick { pick, pass })
                }));
            }
        }
        by_node
    }

    fn event(&mut self, name: &Ref, events: &IndexMap<String, Event>) -> Option<usize> {
        let event = events.get_index_of(name.name.as_str());
        if event.is_none() {
            self.report(&name.origin, format!("no event called '{}'", name.name));
        }
        event
    }

    fn module(
        &mut self,
        call: &project::ModuleCall,
        used: Use,
        scope: Scope,
        outcomes: &[&str],
    ) -> Option<CompiledCall> {
        match self.compiler.compile_call(call, used, scope, outcomes) {
            Ok(call) => Some(call),
            Err(problems) => {
                for (origin, message) in problems {
                    self.report(&origin, message);
                }
                None
            }
        }
    }

    /// The first node of a run.
    fn start(&mut self) -> Option<NodeId> {
        let Some(start) = &self.project.start else {
            self.report(&origin("project.yaml", "start"), "missing 'start'");
            return None;
        };
        self.graph(start)?.entry
    }

    fn graph(&mut self, name: &Ref) -> Option<&Graph<'a>> {
        if !self.graphs.contains_key(name.name.as_str()) {
            self.report(&name.origin, format!("no graph called '{}'", name.name));
        }
        self.graphs.get(name.name.as_str())
    }

    /// The node that a link of graph `id` leads to. `place` is the node with the link.
    fn link(&mut self, id: &str, link: Option<&Ref>, place: &Origin) -> Option<NodeId> {
        let Some(link) = link else {
            self.report(place, "missing 'next'");
            return None;
        };
        let node = self.graphs[id].nodes.get(link.name.as_str()).copied();
        if node.is_none() {
            self.report(&link.origin, format!("no node called '{}'", link.name));
        }
        node
    }

    /// `None` if something is wrong, which has then been reported.
    fn action(&mut self, id: &str, node: &'a project::Node) -> Option<Action> {
        let place = &node.origin;
        match &node.kind {
            NodeKind::Effect { effects, next } => {
                let effects = self.effects(effects, Scope::NoItem, Place::Node);
                let next = self.link(id, next.as_ref(), place);
                Some(Action::Effect {
                    effects: effects?,
                    next: next?,
                })
            }
            NodeKind::Check { cases, otherwise } => {
                let cases: Vec<_> = cases
                    .iter()
                    .map(|case| {
                        let condition =
                            self.formula(case.condition.as_ref(), &Expected::Boolean, place, "if");
                        let next = self.link(id, case.next.as_ref(), place);
                        Some((condition?, next?))
                    })
                    .collect();
                let otherwise = self.link(id, otherwise.as_ref(), place);
                Some(Action::Check {
                    cases: cases.into_iter().collect::<Option<_>>()?,
                    otherwise: otherwise?,
                })
            }
            NodeKind::Chance {
                module,
                outcomes,
                next,
            } => self.chance(id, place, module.as_ref(), outcomes, next.as_ref()),
            NodeKind::Call { graph, next } => self.call(id, place, graph.as_ref(), next),
            NodeKind::End { outcome, effects } => {
                let outcome = outcome.as_ref().map(|name| EndOutcome {
                    name: name.clone(),
                    // Every outcome of the graph is in the set.
                    index: self.graphs[id]
                        .outcomes
                        .get_index_of(name.as_str())
                        .unwrap_or_default(),
                });
                Some(Action::End {
                    outcome,
                    effects: self.effects(effects, Scope::NoItem, Place::Node)?,
                })
            }
            NodeKind::Draw {
                from,
                count,
                into,
                exclude,
                weight,
                keep,
                next,
            } => {
                let into = match into {
                    Some(into) => self.collection(into),
                    None => {
                        self.report(place, "missing 'into'");
                        None
                    }
                };
                let from = match from {
                    Some(from) => self.collection(from).map(Some),
                    None => Some(None),
                };
                let exclude: Vec<_> = exclude.iter().map(|c| self.collection(c)).collect();
                let weight = match weight {
                    Some(value) => self
                        .scoped(value, Scope::AnyItem, &Expected::Number, place)
                        .map(Some),
                    None => Some(None),
                };
                let keep = match keep {
                    Some(value) => self
                        .scoped(value, Scope::NoItem, &Expected::Boolean, place)
                        .map(Some),
                    None => Some(None),
                };
                let next = self.link(id, next.as_ref(), place);
                Some(Action::Draw(Draw {
                    from: from?,
                    count: *count,
                    into: into?,
                    exclude: exclude.into_iter().collect::<Option<_>>()?,
                    weight: weight?,
                    keep: keep?.map(Box::new),
                    next: next?,
                }))
            }
            NodeKind::Choice { options, next } => self.choice(id, place, options, next.as_ref()),
            NodeKind::Pick {
                from,
                condition,
                effects,
                next,
                pass,
            } => {
                let from = match from {
                    Some(from) => self.collection(from),
                    None => {
                        self.report(place, "missing 'from'");
                        None
                    }
                };
                let condition = match condition {
                    Some(value) => self
                        .scoped(value, Scope::AnyItem, &Expected::Boolean, place)
                        .map(Some),
                    None => Some(None),
                };
                let used = effects.iter().find_map(|effect| match effect {
                    project::Effect::Use(name) => self.abilities.get_index_of(&name.name),
                    _ => None,
                });
                let effects = self.effects(effects, Scope::AnyItem, Place::Pick);
                let next = self.link(id, next.as_ref(), place);
                let pass = self.link(id, pass.as_ref(), place);
                Some(Action::Pick(Box::new(Pick {
                    from: from?,
                    condition: condition?,
                    uses: used,
                    effects: effects?,
                    next: next?,
                    pass: pass?,
                })))
            }
            NodeKind::Invalid => {
                self.report(place, "this node could not be read");
                None
            }
        }
    }

    fn chance(
        &mut self,
        id: &str,
        place: &Origin,
        module: Option<&project::ModuleCall>,
        outcomes: &IndexMap<String, project::Outcome>,
        next: Option<&Ref>,
    ) -> Option<Action> {
        if outcomes.is_empty() {
            self.report(place, "needs at least one outcome");
            return None;
        }
        // Checked even if every outcome has its own.
        let default = match next {
            Some(next) => Some(self.link(id, Some(next), place)?),
            None => None,
        };
        let mut weights = Vec::new();
        let built: Vec<_> = outcomes
            .values()
            .map(|outcome| {
                let weight = module.is_none().then(|| {
                    self.formula(outcome.weight.as_ref(), &Expected::Number, place, "weight")
                });
                let branch =
                    self.branch(id, place, &outcome.effects, outcome.next.as_ref(), default);
                if let Some(weight) = weight {
                    weights.push(weight?);
                }
                branch
            })
            .collect();
        let call = module.map(|call| {
            let names: Vec<&str> = outcomes.keys().map(String::as_str).collect();
            self.module(call, Use::Chance, Scope::NoItem, &names)
        });
        let built: Vec<Outcome> = built.into_iter().collect::<Option<_>>()?;
        Some(match call {
            Some(rule) => Action::Module(Box::new(ModuleChance {
                rule: rule?,
                names: outcomes.keys().cloned().collect(),
                outcomes: built,
            })),
            None => Action::Chance {
                weights,
                outcomes: built,
            },
        })
    }

    /// The effects and target of an outcome or option.
    fn branch(
        &mut self,
        id: &str,
        place: &Origin,
        effects: &[project::Effect],
        next: Option<&Ref>,
        default: Option<NodeId>,
    ) -> Option<Outcome> {
        let effects = self.effects(effects, Scope::NoItem, Place::Node);
        let next = match (next, default) {
            (None, Some(default)) => Some(default),
            (own, _) => self.link(id, own, place),
        };
        Some(Outcome {
            effects: effects?,
            next: next?,
        })
    }

    fn choice(
        &mut self,
        id: &str,
        place: &Origin,
        options: &IndexMap<String, project::Choice>,
        next: Option<&Ref>,
    ) -> Option<Action> {
        if options.is_empty() {
            self.report(place, "needs at least one option");
            return None;
        }
        let default = match next {
            Some(next) => Some(self.link(id, Some(next), place)?),
            None => None,
        };
        let built: Vec<_> = options
            .values()
            .map(|option| {
                let condition = match &option.condition {
                    Some(value) => self
                        .scoped(value, Scope::NoItem, &Expected::Boolean, place)
                        .map(Some),
                    None => Some(None),
                };
                let branch = self.branch(id, place, &option.effects, option.next.as_ref(), default);
                Some((condition?, branch?))
            })
            .collect();
        let built: Vec<(Option<Formula>, Outcome)> = built.into_iter().collect::<Option<_>>()?;
        let (conditions, options) = built.into_iter().unzip();
        Some(Action::Choice {
            conditions,
            options,
        })
    }

    fn call(
        &mut self,
        id: &str,
        place: &Origin,
        graph: Option<&Ref>,
        next: &CallNext,
    ) -> Option<Action> {
        let Some(graph) = graph else {
            self.report(place, "missing 'graph'");
            return None;
        };
        let called = self.graph(graph)?;
        let (entry, unnamed) = (called.entry, called.unnamed);
        let outcomes: Vec<&str> = called.outcomes.iter().copied().collect();
        let next = match next {
            CallNext::One(next) => Return::One(self.link(id, Some(next), place)?),
            CallNext::ByOutcome { targets, origin } => {
                if unnamed {
                    let message = format!("graph '{}' can end without an outcome", graph.name);
                    self.report(origin, message);
                    return None;
                }
                let nodes: Vec<_> = outcomes
                    .iter()
                    .map(|&outcome| {
                        let target = targets.get(outcome);
                        if target.is_none() {
                            self.report(origin, format!("no node for outcome '{outcome}'"));
                            return None;
                        }
                        self.link(id, target, place)
                    })
                    .collect();
                Return::ByOutcome(nodes.into_iter().collect::<Option<_>>()?)
            }
            CallNext::Invalid => {
                self.report(place, "missing 'next'");
                return None;
            }
        };
        Some(Action::Call {
            entry: entry?,
            next,
        })
    }

    fn collection(&mut self, name: &Ref) -> Option<usize> {
        let index = self.project.collections.get_index_of(&name.name);
        if index.is_none() {
            self.report(
                &name.origin,
                format!("no collection called '{}'", name.name),
            );
        }
        index
    }

    /// Compiles the value of the field `field` of the node at `place`.
    fn formula(
        &mut self,
        value: Option<&Value>,
        expected: &Expected,
        place: &Origin,
        field: &str,
    ) -> Option<Formula> {
        let Some(value) = value else {
            self.report(place, format!("missing '{field}'"));
            return None;
        };
        self.scoped(value, Scope::NoItem, expected, place)
    }

    /// Compiles a value written at `place`, where `item` means `scope`.
    fn scoped(
        &mut self,
        value: &Value,
        scope: Scope,
        expected: &Expected,
        place: &Origin,
    ) -> Option<Formula> {
        // A plain value has no origin of its own.
        let origin = match value {
            Value::Formula(formula) => &formula.origin,
            _ => place,
        };
        match self.compiler.compile_value(value, scope, expected) {
            Ok(code) => Some(Formula {
                code,
                origin: origin.clone(),
            }),
            Err(messages) => {
                for message in messages {
                    self.report(origin, message);
                }
                None
            }
        }
    }

    fn effects(
        &mut self,
        effects: &[project::Effect],
        scope: Scope,
        place: Place,
    ) -> Option<Vec<Effect>> {
        let misplaced = misplaced(place, effects);
        for (at, message) in &misplaced {
            self.report(&at.origin, *message);
        }
        let built: Vec<_> = effects
            .iter()
            .map(|effect| self.effect(effect, scope))
            .collect();
        let built: Option<Vec<Effect>> = built.into_iter().collect();
        built.filter(|_| misplaced.is_empty())
    }

    fn effect(&mut self, effect: &project::Effect, scope: Scope) -> Option<Effect> {
        let (variable, value, origin, add) = match effect {
            project::Effect::Set {
                variable,
                to,
                to_origin,
            } => (variable, to, to_origin, false),
            project::Effect::Add {
                variable,
                by,
                by_origin,
            } => (variable, by, by_origin, true),
            project::Effect::Emit(event) => {
                let found = self.project.events.iter().position(|e| *e == event.name);
                if found.is_none() {
                    self.report(&event.origin, format!("no event called '{}'", event.name));
                }
                return Some(Effect::Emit {
                    event: found?,
                    origin: event.origin.clone(),
                });
            }
            project::Effect::Gain(status) => {
                let found = self.project.statuses.get_index_of(&status.name);
                if found.is_none() {
                    let message = format!("no status called '{}'", status.name);
                    self.report(&status.origin, message);
                }
                return Some(Effect::Gain { status: found? });
            }
            project::Effect::Module(call) => {
                let call = self.module(call, Use::Effects, scope, &[])?;
                return Some(Effect::Module(Box::new(call)));
            }
            project::Effect::Move { to } => {
                return Some(Effect::Move {
                    to: self.collection(to)?,
                    origin: to.origin.clone(),
                });
            }
            project::Effect::MoveAll {
                from,
                to,
                condition,
            } => {
                let (from_index, to_index) = (self.collection(from), self.collection(to));
                let condition = match condition {
                    // `item` means each item in turn.
                    Some(value) => Some(Box::new(self.scoped(
                        value,
                        Scope::AnyItem,
                        &Expected::Boolean,
                        &to.origin,
                    )?)),
                    None => None,
                };
                return Some(Effect::MoveAll {
                    from: from_index?,
                    to: to_index?,
                    condition,
                    origin: to.origin.clone(),
                });
            }
            project::Effect::Use(name) => {
                let found = self.abilities.get_index_of(&name.name);
                if found.is_none() {
                    let message = format!("no item has an ability '{}'", name.name);
                    self.report(&name.origin, message);
                }
                return Some(Effect::Use { ability: found? });
            }
        };
        if let Some(name) = variable.name.strip_prefix("item.") {
            if let Some(message) = counter_problem(self.project, name, scope, true) {
                self.report(&variable.origin, message);
                return None;
            }
            let value = self.scoped(value, scope, &Expected::Number, origin)?;
            return Some(Effect::Count(Box::new(Count {
                name: name.to_string(),
                slots: counter_slots(self.project, name),
                add,
                value,
                origin: variable.origin.clone(),
            })));
        }
        let Some((index, _, target)) = self.project.variables.get_full(&variable.name) else {
            let message = format!("no variable called '{}'", variable.name);
            self.report(&variable.origin, message);
            return None;
        };
        let expected = if add {
            if target.ty != VarType::Number {
                self.report(&variable.origin, "'add' needs a number variable");
                return None;
            }
            Expected::Number
        } else {
            Expected::of(&target.ty)
        };
        let value = self.scoped(value, scope, &expected, origin)?;
        Some(Effect::Change(Change {
            variable: index,
            add,
            value,
        }))
    }
}
