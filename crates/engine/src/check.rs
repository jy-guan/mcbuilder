//! Checks across definitions: names resolve, types agree, nodes are reachable.

use std::collections::{HashSet, VecDeque};

use indexmap::{IndexMap, IndexSet};

use crate::error::{Error, suggestion};
use crate::formula::{ItemId, Scope};
use crate::load::{Broken, Kind};
use crate::project::{
    CallNext, Combos, Effect, Graph, Modifier, Node, NodeKind, Origin, Policy, Project, Ref,
    Scalar, Scores, Value, VarType,
};

pub(crate) fn check(errors: &mut Vec<Error>, project: &Project, broken: &HashSet<Broken>) {
    let mut check = Check {
        errors,
        project,
        broken,
    };
    check.run();
}

/// Where a list of effects is, which decides what it may hold.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// A modifier's `do`.
    Modifier,
    /// The `do` of a node, or of an outcome or option, other than a pick.
    Node,
    Pick,
    Ability,
}

/// The effects that cannot be where they are, and why.
pub(crate) fn misplaced(place: Place, effects: &[Effect]) -> Vec<(&Ref, &'static str)> {
    let (mut moved, mut used) = (false, false);
    let mut problems = Vec::new();
    for effect in effects {
        match effect {
            Effect::Move { to } => {
                if !matches!(place, Place::Pick | Place::Ability) {
                    let message =
                        "'move: item' is only allowed in a pick node's 'do' and in an ability";
                    problems.push((to, message));
                } else if moved {
                    problems.push((to, "an item can only be moved once"));
                }
                moved = true;
            }
            Effect::MoveAll {
                from,
                to,
                condition,
            } => {
                if place == Place::Modifier {
                    let message = "'move: all' cannot be used in a modifier, which runs while \
                                   collections are walked";
                    problems.push((from, message));
                } else if from.name == to.name && condition.is_none() {
                    let message = "'from' and 'to' are the same collection, which needs an 'if'";
                    problems.push((to, message));
                }
            }
            Effect::Use(name) => {
                if place != Place::Pick {
                    problems.push((name, "'use' is only allowed in a pick node's 'do'"));
                } else if used {
                    problems.push((name, "an item can only be used once"));
                }
                used = true;
            }
            _ => {}
        }
    }
    problems
}

/// What stops `item.name` being changed where `item` means `scope`. `items`
/// says whether every item file was read.
pub(crate) fn counter_problem(
    project: &Project,
    name: &str,
    scope: Scope,
    items: bool,
) -> Option<String> {
    let owner = match scope {
        Scope::NoItem => {
            return Some(format!(
                "there is no item here, so 'item.{name}' cannot be changed"
            ));
        }
        Scope::AnyItem => None,
        Scope::Owner(item) => project.items.get_index(item.0),
    };
    let all = project.items.values();
    if all.clone().any(|item| item.attrs.contains_key(name)) {
        return Some(format!(
            "'{name}' is an attribute, which cannot change: only counters can"
        ));
    }
    let known: IndexSet<&str> = all
        .flat_map(|item| item.counters.keys().map(String::as_str))
        .collect();
    if !known.contains(name) {
        let hint = suggestion(name, known.iter().copied());
        return items.then(|| format!("no item has a counter '{name}'{hint}"));
    }
    let (owner, item) = owner?;
    let has = item.counters.contains_key(name);
    (!has).then(|| format!("'{owner}' has no counter '{name}'"))
}

struct Check<'a> {
    errors: &'a mut Vec<Error>,
    project: &'a Project,
    broken: &'a HashSet<Broken>,
}

impl Check<'_> {
    fn error(&mut self, origin: &Origin, message: impl Into<String>) {
        self.errors.push(Error {
            file: origin.file.to_string(),
            path: origin.path.clone(),
            line: Some(origin.line).filter(|&line| line > 0),
            message: message.into(),
        });
    }

    /// Reports `reference` unless it is one of `known`.
    fn resolve<'n>(
        &mut self,
        reference: &Ref,
        what: &str,
        known: impl Iterator<Item = &'n str> + Clone,
    ) {
        let name = reference.name.as_str();
        if !known.clone().any(|k| k == name) {
            let hint = suggestion(name, known);
            self.error(
                &reference.origin,
                format!("no {what} called '{name}'{hint}"),
            );
        }
    }

    fn known(&self, kind: Kind) -> bool {
        !self.broken.contains(&Broken::Kind(kind))
    }

    fn event(&mut self, reference: &Ref) {
        if !self.broken.contains(&Broken::Events) {
            let events = self.project.events.iter().map(String::as_str);
            self.resolve(reference, "event", events);
        }
    }

    fn collection(&mut self, reference: &Ref) {
        if self.known(Kind::State) {
            let names = self.project.collections.keys().map(String::as_str);
            self.resolve(reference, "collection", names);
        }
    }

    fn graph_name(&mut self, reference: &Ref) {
        if self.known(Kind::Graphs) {
            let ids = graphs_with_ids(self.project).map(|(id, _)| id);
            self.resolve(reference, "graph", ids);
        }
    }

    fn run(&mut self) {
        let project = self.project;
        if let Some(start) = &project.start {
            self.graph_name(start);
        }
        for (index, item) in project.items.values().enumerate() {
            let scope = Scope::Owner(ItemId(index));
            self.modifiers(&item.modifiers, scope);
            for ability in item.abilities.values() {
                self.effects(&ability.effects, Place::Ability, scope);
            }
        }
        self.starting_items();
        self.attribute_types();
        for status in project.statuses.values() {
            self.modifiers(&status.modifiers, Scope::NoItem);
            if let Some(expires) = &status.expires {
                self.event(&expires.event);
            }
        }
        for graph in project.graphs.values() {
            self.graph(graph);
        }
        for policy in project.policies.values() {
            if let Policy::Weighted { origin, scores } = policy {
                self.scores(origin, scores);
            }
        }
        for metric in project.metrics.values() {
            if let Some(at) = &metric.at
                && at.name != "run_end"
                && !self.broken.contains(&Broken::Events)
            {
                let events = project.events.iter().map(String::as_str);
                self.resolve(at, "event", events.chain(["run_end"]));
            }
        }
        self.signals();
        self.combos();
    }

    /// The names of `combos`, and whether there is something to try.
    fn combos(&mut self) {
        let project = self.project;
        let Some(combos) = &project.combos else {
            return;
        };
        if let Some(into) = &combos.into {
            self.collection(into);
        }
        if self.known(Kind::Items) {
            self.combo_items(combos);
        }
        if let Some(at) = &combos.at {
            if self.known(Kind::Graphs) {
                let nodes: Vec<String> = graphs_with_ids(project)
                    .flat_map(|(id, graph)| {
                        graph.nodes.keys().map(move |node| format!("{id}.{node}"))
                    })
                    .collect();
                self.resolve(at, "node", nodes.iter().map(String::as_str));
            }
        } else if let Some(into) = &combos.into {
            self.combo_room(into);
        }
        self.combo_measure(combos);
    }

    /// Two items must be left to try.
    fn combo_items(&mut self, combos: &Combos) {
        let items = &self.project.items;
        let count = match &combos.tag {
            None => items.len(),
            Some(tag) => {
                let tags: IndexSet<&str> = items
                    .values()
                    .flat_map(|item| item.tags.iter().map(String::as_str))
                    .collect();
                if !tags.contains(tag.name.as_str()) {
                    self.resolve(tag, "tag", tags.iter().copied());
                    return;
                }
                let tagged = items.values().filter(|item| item.tags.contains(&tag.name));
                tagged.count()
            }
        };
        if count < 2 {
            let origin = combos
                .tag
                .as_ref()
                .map_or(&combos.origin, |tag| &tag.origin);
            let message = format!("needs at least two items to try, and there are {count}");
            self.error(origin, message);
        }
    }

    /// Without `at`, two items must fit beside those held at the start.
    fn combo_room(&mut self, into: &Ref) {
        let Some(collection) = self.project.collections.get(&into.name) else {
            return;
        };
        let Some(capacity) = collection.capacity else {
            return;
        };
        let held = collection.start.iter();
        let held = held.fold(0u32, |held, &(_, count)| held.saturating_add(count));
        if capacity.saturating_sub(held) < 2 {
            let name = &into.name;
            let message = format!(
                "'{name}' holds at most {capacity}, with {held} at the start, so two more do \
                 not fit when a run begins; say where to give them with 'at'"
            );
            self.error(&into.origin, message);
        }
    }

    fn combo_measure(&mut self, combos: &Combos) {
        let project = self.project;
        let signals = project.signals.as_ref();
        let win = signals.is_some_and(|signals| signals.win.is_some());
        let Some(measure) = &combos.measure else {
            // Not `win`, which never means a metric of that name.
            let progress = signals.and_then(|signals| signals.progress.as_ref());
            if !win && progress.is_none_or(|progress| progress.name == "win") {
                let message = "needs 'measure': 'signals' has neither 'win' nor 'progress'";
                self.error(&combos.origin, message);
            }
            return;
        };
        let name = &measure.name;
        if name == "win" {
            if !win {
                self.error(&measure.origin, "'win' needs 'signals' with 'win'");
            }
        } else if self.known(Kind::Metrics) {
            match project.metrics.get(name) {
                None => {
                    let names = project.metrics.keys().map(String::as_str);
                    self.resolve(measure, "metric", names);
                }
                Some(metric) if metric.at.as_ref().is_some_and(|at| at.name != "run_end") => {
                    let message =
                        format!("'measure' needs a metric at run_end, and '{name}' is not");
                    self.error(&measure.origin, message);
                }
                Some(_) => {}
            }
        }
    }

    /// The names of `signals`. Their metrics' types are checked with the
    /// formulas.
    fn signals(&mut self) {
        let project = self.project;
        let Some(signals) = &project.signals else {
            return;
        };
        if let Some(win) = &signals.win {
            self.winning_outcome(win);
        }
        if !self.known(Kind::Metrics) {
            return;
        }
        let names = || project.metrics.keys().map(String::as_str);
        let at_end = [("progress", &signals.progress), ("margin", &signals.margin)];
        for (field, reference) in at_end {
            let Some(reference) = reference else { continue };
            let Some(metric) = project.metrics.get(&reference.name) else {
                self.resolve(reference, "metric", names());
                continue;
            };
            if metric.at.as_ref().is_some_and(|at| at.name != "run_end") {
                let name = &reference.name;
                let message = format!("'{field}' needs a metric at run_end, and '{name}' is not");
                self.error(&reference.origin, message);
            }
        }
        if let Some(power) = &signals.power {
            match project.metrics.get(&power.name) {
                None => self.resolve(power, "metric", names()),
                Some(metric) if metric.by.is_none() => {
                    let name = &power.name;
                    let message =
                        format!("'power' needs a metric with 'by', and '{name}' has none");
                    self.error(&power.origin, message);
                }
                Some(_) => {}
            }
        }
    }

    fn winning_outcome(&mut self, win: &Ref) {
        if !self.known(Kind::Graphs) {
            return;
        }
        let project = self.project;
        let start = project.start.as_ref();
        let Some(graph) = start.and_then(|start| project.graphs.get(&start.name)) else {
            return;
        };
        // An unreadable node might be an end.
        let whole = graph
            .nodes
            .values()
            .all(|node| !matches!(node.kind, NodeKind::Invalid));
        if whole {
            let (outcomes, _) = outcomes(graph);
            self.resolve(win, "outcome", outcomes.iter().copied());
        }
    }

    fn modifiers(&mut self, modifiers: &[Modifier], scope: Scope) {
        for modifier in modifiers {
            if let Some(event) = &modifier.event {
                self.event(event);
            }
            self.effects(&modifier.effects, Place::Modifier, scope);
        }
    }

    fn starting_items(&mut self) {
        if !self.known(Kind::Items) {
            return;
        }
        let project = self.project;
        for collection in project.collections.values() {
            for (item, _) in &collection.start {
                let names = project.items.keys().map(String::as_str);
                self.resolve(item, "item", names);
            }
        }
    }

    /// An ability that is used must be one that some item has.
    fn ability(&mut self, name: &Ref) {
        if self.known(Kind::Items) {
            let items = self.project.items.values();
            let names: IndexSet<&str> = items
                .flat_map(|item| item.abilities.keys().map(String::as_str))
                .collect();
            let wanted = name.name.as_str();
            if !names.contains(wanted) {
                let hint = suggestion(wanted, names.iter().copied());
                self.error(
                    &name.origin,
                    format!("no item has an ability '{wanted}'{hint}"),
                );
            }
        }
    }

    fn effects(&mut self, effects: &[Effect], place: Place, scope: Scope) {
        for (at, message) in misplaced(place, effects) {
            self.error(&at.origin, message);
        }
        for effect in effects {
            match effect {
                Effect::Set {
                    variable,
                    to,
                    to_origin,
                } => self.assign(variable, to, to_origin, false, scope),
                Effect::Add {
                    variable,
                    by,
                    by_origin,
                } => self.assign(variable, by, by_origin, true, scope),
                Effect::Emit(event) => self.event(event),
                // Checked with the formulas, which have the registry.
                Effect::Module(_) => {}
                Effect::Gain(status) => {
                    if self.known(Kind::Statuses) {
                        let names = self.project.statuses.keys().map(String::as_str);
                        self.resolve(status, "status", names);
                    }
                }
                Effect::Move { to } => self.collection(to),
                Effect::MoveAll { from, to, .. } => {
                    self.collection(from);
                    self.collection(to);
                }
                Effect::Use(name) => self.ability(name),
            }
        }
    }

    /// Checks the target of `set` or `add`, and any plain value given to it.
    fn assign(&mut self, variable: &Ref, value: &Value, origin: &Origin, add: bool, scope: Scope) {
        if let Some(counter) = variable.name.strip_prefix("item.") {
            let project = self.project;
            let items = self.known(Kind::Items);
            if let Some(message) = counter_problem(project, counter, scope, items) {
                self.error(&variable.origin, message);
            } else if !matches!(value, Value::Formula(_) | Value::Number(_)) {
                let name = &variable.name;
                self.error(origin, format!("'{name}' needs a number or a formula"));
            }
            return;
        }
        if !self.known(Kind::State) {
            return;
        }
        let project = self.project;
        let Some(target) = project.variables.get(&variable.name) else {
            let names = project.variables.keys().map(String::as_str);
            self.resolve(variable, "variable", names);
            return;
        };
        let name = &variable.name;
        if add && !matches!(target.ty, VarType::Number | VarType::Invalid) {
            let message = format!("'add' needs a number variable, and '{name}' is not one");
            self.error(&variable.origin, message);
            return;
        }
        let wanted = match (&target.ty, value) {
            (_, Value::Formula(_)) | (VarType::Invalid, _) => return,
            (VarType::Number, Value::Number(_)) | (VarType::Boolean, Value::Boolean(_)) => return,
            (VarType::Number, _) => "a number or a formula",
            (VarType::Boolean, _) => "true, false or a formula",
            (VarType::Text { .. }, _) => "a formula, such as \"'text'\"",
        };
        self.error(origin, format!("'{name}' needs {wanted}"));
    }

    fn attribute_types(&mut self) {
        let project = self.project;
        for item in project.items.values() {
            for (name, (_, origin)) in &item.counters {
                if project
                    .items
                    .values()
                    .any(|other| other.attrs.contains_key(name))
                {
                    let message =
                        format!("'{name}' is an attribute too: a counter needs a name of its own");
                    self.error(origin, message);
                }
            }
        }
        let mut seen: IndexMap<&str, (&'static str, &str)> = IndexMap::new();
        for (item_name, item) in &project.items {
            for (attr, (value, origin)) in &item.attrs {
                let kind = match value {
                    Scalar::Number(_) => "a number",
                    Scalar::Boolean(_) => "a boolean",
                    Scalar::Text(_) => "text",
                };
                let &mut (first, owner) = seen.entry(attr).or_insert((kind, item_name));
                if first != kind {
                    let message = format!("'{attr}' is {kind} here but {first} on '{owner}'");
                    self.error(origin, message);
                }
            }
        }
    }

    fn graph(&mut self, graph: &Graph) {
        let nodes = || graph.nodes.keys().map(String::as_str);
        if let Some(entry) = &graph.entry {
            self.resolve(entry, "node", nodes());
        }
        // Reachability means little while an edge leads nowhere.
        let mut whole = graph
            .entry
            .as_ref()
            .is_some_and(|entry| graph.nodes.contains_key(&entry.name));
        for node in graph.nodes.values() {
            for target in targets(node) {
                self.resolve(target, "node", nodes());
                whole &= graph.nodes.contains_key(&target.name);
            }
            whole &= !matches!(
                node.kind,
                NodeKind::Invalid
                    | NodeKind::Call {
                        next: CallNext::Invalid,
                        ..
                    }
            );
            self.node(node);
        }
        if whole {
            self.reachable(graph);
        }
    }

    fn node(&mut self, node: &Node) {
        match &node.kind {
            NodeKind::Effect { effects, .. } | NodeKind::End { effects, .. } => {
                self.effects(effects, Place::Node, Scope::NoItem);
            }
            NodeKind::Chance { outcomes, .. } => {
                for outcome in outcomes.values() {
                    self.effects(&outcome.effects, Place::Node, Scope::NoItem);
                }
            }
            NodeKind::Choice { options, .. } => {
                for option in options.values() {
                    self.effects(&option.effects, Place::Node, Scope::NoItem);
                }
            }
            NodeKind::Draw {
                from,
                count,
                into,
                exclude,
                ..
            } => {
                for collection in from.iter().chain(into).chain(exclude) {
                    self.collection(collection);
                }
                if let (Some(from), Some(into)) = (from, into)
                    && from.name == into.name
                {
                    let message = "cannot draw from the collection drawn into";
                    self.error(&from.origin, message);
                }
                if let Some(into) = into {
                    self.room(node, *count, into);
                }
            }
            NodeKind::Pick { from, effects, .. } => {
                if let Some(from) = from {
                    self.collection(from);
                }
                self.effects(effects, Place::Pick, Scope::AnyItem);
            }
            NodeKind::Call { graph, next } => {
                if let Some(graph) = graph {
                    self.graph_name(graph);
                    if let Some(called) = self.project.graphs.get(&graph.name) {
                        self.call_next(&graph.name, called, next);
                    }
                }
            }
            NodeKind::Check { .. } | NodeKind::Invalid => {}
        }
    }

    /// A draw must fit in the collection it fills.
    fn room(&mut self, node: &Node, count: u32, into: &Ref) {
        let collection = self.project.collections.get(&into.name);
        if let Some(capacity) = collection.and_then(|c| c.capacity)
            && count > capacity
        {
            let origin = Origin {
                path: format!("{}.draw.count", node.origin.path),
                ..into.origin.clone()
            };
            let name = &into.name;
            let message = format!("cannot draw {count}: '{name}' holds at most {capacity}");
            self.error(&origin, message);
        }
    }

    /// A map of outcomes must cover exactly the ways the called graph can end.
    fn call_next(&mut self, name: &str, called: &Graph, next: &CallNext) {
        let CallNext::ByOutcome { targets, origin } = next else {
            return;
        };
        // An unreadable node might be an end.
        if called
            .nodes
            .values()
            .any(|node| matches!(node.kind, NodeKind::Invalid))
        {
            return;
        }
        let (outcomes, unnamed) = outcomes(called);
        if unnamed {
            let message = format!(
                "graph '{name}' can end without an outcome, so 'next' must be a single node"
            );
            self.error(origin, message);
        }
        for (outcome, target) in targets {
            if !outcomes.contains(outcome.as_str()) {
                let hint = suggestion(outcome, outcomes.iter().copied());
                let message = format!("graph '{name}' has no outcome '{outcome}'{hint}");
                self.error(&target.origin, message);
            }
        }
        for outcome in outcomes {
            if !targets.contains_key(outcome) {
                let message = format!("no node for outcome '{outcome}' of graph '{name}'");
                self.error(origin, message);
            }
        }
    }

    fn reachable(&mut self, graph: &Graph) {
        let Some(entry) = &graph.entry else {
            return;
        };
        let mut seen = HashSet::from([entry.name.as_str()]);
        let mut queue = VecDeque::from([entry.name.as_str()]);
        while let Some(name) = queue.pop_front() {
            for target in graph.nodes.get(name).into_iter().flat_map(edges) {
                if seen.insert(&target.name) {
                    queue.push_back(&target.name);
                }
            }
        }
        for (name, node) in &graph.nodes {
            if !seen.contains(name.as_str()) {
                let message = format!("'{name}' cannot be reached from '{}'", entry.name);
                self.error(&node.origin, message);
            }
        }
    }

    fn scores(&mut self, all: &Origin, scores: &IndexMap<String, Scores>) {
        if !self.known(Kind::Graphs) {
            return;
        }
        let choices = choice_nodes(self.project);
        for (key, scores) in scores {
            let Some(options) = choices.get(key.as_str()) else {
                let hint = suggestion(key, choices.keys().map(String::as_str));
                let message = format!("'{key}' is not a choice node, as 'graph.node'{hint}");
                // A node that could not be read may well be a choice.
                if !self.unreadable(key) {
                    self.error(&scores.origin, message);
                }
                continue;
            };
            for (option, value) in &scores.options {
                if options.contains(&option.as_str()) {
                    continue;
                }
                let origin = Origin {
                    path: format!("{}.{option}", scores.origin.path),
                    line: match value {
                        Value::Formula(formula) => formula.origin.line,
                        _ => scores.origin.line,
                    },
                    file: scores.origin.file.clone(),
                };
                if option == "note" && matches!(value, Value::Formula(_)) {
                    continue;
                }
                let hint = suggestion(option, options.iter().copied());
                self.error(&origin, format!("'{key}' has no option '{option}'{hint}"));
            }
            for option in options {
                if !scores.options.contains_key(*option) {
                    let message = format!("no score for option '{option}'");
                    self.error(&scores.origin, message);
                }
            }
        }
        for key in choices.keys().filter(|key| !scores.contains_key(*key)) {
            self.error(all, format!("no scores for choice node '{key}'"));
        }
    }

    fn unreadable(&self, key: &str) -> bool {
        key.split_once('.')
            .and_then(|(graph, node)| self.project.graphs.get(graph)?.nodes.get(node))
            .is_some_and(|node| matches!(node.kind, NodeKind::Invalid))
    }
}

/// Every node name a node mentions.
fn targets(node: &Node) -> Vec<&Ref> {
    let mut targets = edges(node);
    // A node-level `next` that every branch overrides is not an edge, but must
    // still name a node.
    if let NodeKind::Chance { next, .. } | NodeKind::Choice { next, .. } = &node.kind
        && let Some(next) = next
        && !targets.iter().any(|t| std::ptr::eq(*t, next))
    {
        targets.push(next);
    }
    targets
}

/// The nodes that can follow a node.
fn edges(node: &Node) -> Vec<&Ref> {
    /// Branches with their own target, plus the default if any branch uses it.
    fn branches<'a>(
        own: impl Iterator<Item = &'a Option<Ref>> + Clone,
        default: &'a Option<Ref>,
    ) -> Vec<&'a Ref> {
        let used = own.clone().any(Option::is_none);
        own.flatten()
            .chain(default.iter().filter(|_| used))
            .collect()
    }

    match &node.kind {
        NodeKind::Effect { next, .. } | NodeKind::Draw { next, .. } => next.iter().collect(),
        NodeKind::Check { cases, otherwise } => cases
            .iter()
            .filter_map(|case| case.next.as_ref())
            .chain(otherwise)
            .collect(),
        NodeKind::Chance { outcomes, next, .. } => {
            branches(outcomes.values().map(|o| &o.next), next)
        }
        NodeKind::Choice { options, next } => branches(options.values().map(|o| &o.next), next),
        NodeKind::Pick { next, pass, .. } => next.iter().chain(pass).collect(),
        NodeKind::Call { next, .. } => match next {
            CallNext::One(next) => vec![next],
            CallNext::ByOutcome { targets, .. } => targets.values().collect(),
            CallNext::Invalid => Vec::new(),
        },
        NodeKind::End { .. } | NodeKind::Invalid => Vec::new(),
    }
}

/// The outcomes a graph can end with, and whether it can end with none.
pub(crate) fn outcomes(graph: &Graph) -> (IndexSet<&str>, bool) {
    let mut names = IndexSet::new();
    let mut unnamed = false;
    for node in graph.nodes.values() {
        if let NodeKind::End { outcome, .. } = &node.kind {
            match outcome {
                Some(outcome) => {
                    names.insert(outcome.as_str());
                }
                None => unnamed = true,
            }
        }
    }
    (names, unnamed)
}

/// The graphs that can be referred to: all but those stored under their path
/// for want of an id.
fn graphs_with_ids(project: &Project) -> impl Iterator<Item = (&str, &Graph)> + Clone {
    project
        .graphs
        .iter()
        .filter(|(key, graph)| key.as_str() != &*graph.file)
        .map(|(id, graph)| (id.as_str(), graph))
}

/// The options of each choice node, by `graph.node`.
pub(crate) fn choice_nodes(project: &Project) -> IndexMap<String, Vec<&str>> {
    let mut choices = IndexMap::new();
    for (id, graph) in graphs_with_ids(project) {
        for (name, node) in &graph.nodes {
            let options = match &node.kind {
                NodeKind::Choice { options, .. } => options.keys().map(String::as_str).collect(),
                NodeKind::Pick { .. } => vec!["pick", "pass"],
                _ => continue,
            };
            choices.insert(format!("{id}.{name}"), options);
        }
    }
    choices
}
