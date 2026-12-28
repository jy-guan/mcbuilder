//! Turning a project into a [`Game`].

use indexmap::{IndexMap, IndexSet};

use super::{
    Action, Effect, EndOutcome, Formula, Game, Kind, Node, NodeId, Outcome, Return, random,
};
use crate::check::outcomes;
use crate::error::Error;
use crate::formula::{Compiler, Expected, Registry, Scope};
use crate::model::{self, CallNext, NodeKind, Origin, Project, Ref, Value, VarType};

impl Game {
    /// Builds a valid project. `registry` holds the Rust functions its formulas
    /// may call, as in [`load`](crate::load).
    ///
    /// Reports everything that stops the project from running, including
    /// features that cannot be simulated yet.
    pub fn new(project: &Project, registry: &Registry) -> Result<Game, Vec<Error>> {
        let mut builder = Builder {
            project,
            compiler: Compiler::new(project, registry),
            graphs: IndexMap::new(),
            errors: Vec::new(),
        };
        builder.index_graphs();
        builder.game()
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

    fn unsupported(&mut self, origin: &Origin, what: &str) {
        self.report(origin, format!("'{what}' cannot be simulated yet"));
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

    fn game(mut self) -> Result<Game, Vec<Error>> {
        let project = self.project;
        let variables = self.variables();
        let entry = self.start();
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
                }));
            }
        }
        let nodes: Option<Vec<Node>> = nodes.into_iter().collect();
        let mut start = self.compiler.start_state();
        // As for values stored during a run: no -0.
        for value in &mut start.variables {
            *value += 0.0;
        }
        match (entry, nodes) {
            (Some(entry), Some(nodes)) if self.errors.is_empty() => Ok(Game {
                nodes,
                entry,
                start,
                variables,
                texts: self.compiler.texts().map(str::to_string).collect(),
                limit: project.limits.steps,
            }),
            _ => Err(self.errors),
        }
    }

    fn variables(&mut self) -> IndexMap<String, Kind> {
        let project = self.project;
        let file = project.files.state.first().map_or("game.yaml", |f| f);
        let mut kinds = IndexMap::new();
        for (name, variable) in &project.variables {
            let place = origin(file, format!("variables.{name}"));
            if variable.start.is_none() {
                self.report(&place, "missing 'start'");
            }
            let kind = match &variable.ty {
                VarType::Number => Kind::Number,
                VarType::Boolean => Kind::Boolean,
                VarType::Text { .. } => Kind::Text,
                VarType::Invalid => {
                    self.report(&place, "missing or unknown 'type'");
                    Kind::Number
                }
            };
            kinds.insert(name.clone(), kind);
        }
        kinds
    }

    /// The first node of a run.
    fn start(&mut self) -> Option<NodeId> {
        let Some(start) = &self.project.start else {
            self.report(&origin("game.yaml", "start"), "missing 'start'");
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

    /// The node a link of graph `id` leads to; `place` is the node it is on.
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
    fn action(&mut self, id: &str, node: &'a model::Node) -> Option<Action> {
        let place = &node.origin;
        match &node.kind {
            NodeKind::Effect { effects, next } => {
                let effects = self.effects(effects);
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
                    effects: self.effects(effects)?,
                })
            }
            NodeKind::Draw { .. } => {
                self.unsupported(place, "draw");
                None
            }
            NodeKind::Choice { options, .. } => {
                self.unsupported(place, "choice");
                for option in options.values() {
                    self.unsupported_effects(&option.effects);
                }
                None
            }
            NodeKind::Pick { effects, .. } => {
                self.unsupported(place, "pick");
                self.unsupported_effects(effects);
                None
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
        module: Option<&model::ModuleCall>,
        outcomes: &IndexMap<String, model::Outcome>,
        next: Option<&Ref>,
    ) -> Option<Action> {
        if let Some(call) = module {
            self.unsupported(&call.module.origin, "module");
            for outcome in outcomes.values() {
                self.unsupported_effects(&outcome.effects);
            }
            return None;
        }
        if outcomes.is_empty() {
            self.report(place, "needs at least one outcome");
            return None;
        }
        // Checked even if every outcome has its own.
        let default = match next {
            Some(next) => Some(self.link(id, Some(next), place)?),
            None => None,
        };
        let built: Vec<_> = outcomes
            .values()
            .map(|outcome| {
                let weight =
                    self.formula(outcome.weight.as_ref(), &Expected::Number, place, "weight");
                let effects = self.effects(&outcome.effects);
                let next = match (&outcome.next, default) {
                    (None, Some(default)) => Some(default),
                    (own, _) => self.link(id, own.as_ref(), place),
                };
                Some(Outcome {
                    weight: weight?,
                    effects: effects?,
                    next: next?,
                })
            })
            .collect();
        Some(Action::Chance {
            outcomes: built.into_iter().collect::<Option<_>>()?,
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
        // A plain value has no origin of its own.
        let origin = match value {
            Value::Formula(formula) => &formula.origin,
            _ => place,
        };
        match self.compiler.compile_value(value, Scope::NoItem, expected) {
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

    fn effects(&mut self, effects: &[model::Effect]) -> Option<Vec<Effect>> {
        let built: Vec<_> = effects.iter().map(|effect| self.effect(effect)).collect();
        built.into_iter().collect()
    }

    fn effect(&mut self, effect: &model::Effect) -> Option<Effect> {
        let (variable, value, origin, add) = match effect {
            model::Effect::Set {
                variable,
                to,
                to_origin,
            } => (variable, to, to_origin, false),
            model::Effect::Add {
                variable,
                by,
                by_origin,
            } => (variable, by, by_origin, true),
            _ => {
                self.unsupported_effect(effect);
                return None;
            }
        };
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
        let value = self.formula(Some(value), &expected, origin, "value")?;
        Some(Effect {
            variable: index,
            add,
            value,
        })
    }

    fn unsupported_effects(&mut self, effects: &[model::Effect]) {
        for effect in effects {
            self.unsupported_effect(effect);
        }
    }

    /// Reports the effect unless it can be simulated.
    fn unsupported_effect(&mut self, effect: &model::Effect) {
        let (what, origin) = match effect {
            model::Effect::Set { .. } | model::Effect::Add { .. } => return,
            model::Effect::Emit(event) => ("emit", &event.origin),
            model::Effect::Gain(status) => ("gain", &status.origin),
            model::Effect::Move { to } => ("move", &to.origin),
            model::Effect::Module(call) => ("module", &call.module.origin),
        };
        self.unsupported(origin, what);
    }
}
