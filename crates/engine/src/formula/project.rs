//! Checking every formula of a project. This is the one place that lists where
//! formulas can be written.

use std::collections::HashSet;

use super::{Compiler, Expected, ItemId, Registry, Scope, Type, compile, parse};
use crate::check::choice_nodes;
use crate::error::Error;
use crate::load::Broken;
use crate::module::Use;
use crate::project::{
    Effect, Modifier, ModuleCall, Node, NodeKind, Origin, Policy, Project, Ref, Value,
};

pub(crate) fn check_project(
    errors: &mut Vec<Error>,
    project: &Project,
    registry: &Registry,
    broken: &HashSet<Broken>,
) {
    let mut walk = Walk {
        errors,
        project,
        compiler: Compiler::with_broken(project, registry, broken.clone()),
    };
    walk.run();
}

struct Walk<'a, 'e> {
    errors: &'e mut Vec<Error>,
    project: &'a Project,
    compiler: Compiler<'a>,
}

impl Walk<'_, '_> {
    fn report(&mut self, origin: &Origin, message: String) {
        self.errors.push(Error {
            file: origin.file.to_string(),
            path: origin.path.clone(),
            line: Some(origin.line).filter(|&line| line > 0),
            message,
        });
    }

    /// Checks a value if it is a formula. Plain values are checked where they
    /// are read.
    fn value(&mut self, value: &Value, scope: Scope, expected: &Expected) {
        let Value::Formula(formula) = value else {
            return;
        };
        let (_, errors) = compile::compile(&mut self.compiler, &formula.source, scope, expected);
        for message in errors {
            self.report(&formula.origin, message);
        }
    }

    /// Checks only that a formula can be parsed, where nothing says what it
    /// may refer to.
    fn syntax(&mut self, value: &Value) {
        if let Value::Formula(formula) = value
            && let Err(message) = parse::parse(&formula.source)
        {
            self.report(&formula.origin, message);
        }
    }

    fn run(&mut self) {
        let project = self.project;
        for (index, item) in project.items.values().enumerate() {
            let scope = Scope::Owner(ItemId(index));
            self.modifiers(&item.modifiers, scope);
            for ability in item.abilities.values() {
                self.condition(&ability.condition, scope);
                self.effects(&ability.effects, scope);
            }
        }
        for status in project.statuses.values() {
            self.modifiers(&status.modifiers, Scope::NoItem);
            if let Some(expires) = &status.expires {
                self.value(&expires.after, Scope::NoItem, &Expected::Number);
            }
            if let Some(stacking) = &status.stacking {
                self.module(stacking, Use::Stacking, Scope::NoItem, &[]);
            }
        }
        for graph in project.graphs.values() {
            for node in graph.nodes.values() {
                self.node(node);
            }
        }
        self.policies();
        for metric in project.metrics.values() {
            if let Some(value) = &metric.value {
                self.value(value, Scope::NoItem, &Expected::NumberOrBoolean);
            }
            if let Some(by) = &metric.by {
                self.value(by, Scope::NoItem, &Expected::Any);
            }
        }
        self.signals();
    }

    /// `progress` and `margin` must be numbers. A formula that is wrong anyway
    /// is left to the metric's own error.
    fn signals(&mut self) {
        let project = self.project;
        let Some(signals) = &project.signals else {
            return;
        };
        for reference in [&signals.progress, &signals.margin].into_iter().flatten() {
            let metric = project.metrics.get(&reference.name);
            let boolean = match metric.and_then(|metric| metric.value.as_ref()) {
                Some(Value::Boolean(_)) => true,
                Some(Value::Formula(formula)) => {
                    let expected = Expected::NumberOrBoolean;
                    let (compiled, errors) = compile::compile(
                        &mut self.compiler,
                        &formula.source,
                        Scope::NoItem,
                        &expected,
                    );
                    errors.is_empty() && compiled.is_some_and(|c| c.ty == Type::Boolean)
                }
                _ => false,
            };
            if boolean {
                let name = &reference.name;
                let message = format!("'{name}' is true or false, and a number is needed");
                self.report(&reference.origin, message);
            }
        }
    }

    fn modifiers(&mut self, modifiers: &[Modifier], scope: Scope) {
        for modifier in modifiers {
            self.condition(&modifier.condition, scope);
            self.effects(&modifier.effects, scope);
        }
    }

    fn condition(&mut self, condition: &Option<Value>, scope: Scope) {
        if let Some(condition) = condition {
            self.value(condition, scope, &Expected::Boolean);
        }
    }

    fn effects(&mut self, effects: &[Effect], scope: Scope) {
        for effect in effects {
            match effect {
                Effect::Set { variable, to, .. } => {
                    let expected = self.stored_in(variable);
                    self.value(to, scope, &expected);
                }
                Effect::Add { by, .. } => self.value(by, scope, &Expected::Number),
                Effect::Module(call) => self.module(call, Use::Effects, scope, &[]),
                // `item` means each item of `from`, whoever runs the effect.
                Effect::MoveAll { condition, .. } => self.condition(condition, Scope::AnyItem),
                Effect::Emit(_) | Effect::Gain(_) | Effect::Move { .. } | Effect::Use(_) => {}
            }
        }
    }

    fn stored_in(&self, variable: &Ref) -> Expected {
        if variable.name.starts_with("item.") {
            return Expected::Number;
        }
        self.project
            .variables
            .get(&variable.name)
            .map_or(Expected::Any, |variable| Expected::of(&variable.ty))
    }

    fn module(&mut self, call: &ModuleCall, used: Use, scope: Scope, outcomes: &[&str]) {
        if let Err(problems) = self.compiler.compile_call(call, used, scope, outcomes) {
            for (origin, message) in problems {
                self.report(&origin, message);
            }
        }
    }

    fn node(&mut self, node: &Node) {
        match &node.kind {
            NodeKind::Effect { effects, .. } | NodeKind::End { effects, .. } => {
                self.effects(effects, Scope::NoItem);
            }
            NodeKind::Check { cases, .. } => {
                for case in cases {
                    self.condition(&case.condition, Scope::NoItem);
                }
            }
            NodeKind::Chance {
                module, outcomes, ..
            } => {
                if let Some(call) = module {
                    let names: Vec<&str> = outcomes.keys().map(String::as_str).collect();
                    self.module(call, Use::Chance, Scope::NoItem, &names);
                }
                for outcome in outcomes.values() {
                    if let Some(weight) = &outcome.weight {
                        self.value(weight, Scope::NoItem, &Expected::Number);
                    }
                    self.effects(&outcome.effects, Scope::NoItem);
                }
            }
            NodeKind::Draw { weight, keep, .. } => {
                self.condition(keep, Scope::NoItem);
                if let Some(weight) = weight {
                    self.value(weight, Scope::AnyItem, &Expected::Number);
                }
            }
            NodeKind::Choice { options, .. } => {
                for option in options.values() {
                    self.condition(&option.condition, Scope::NoItem);
                    self.effects(&option.effects, Scope::NoItem);
                }
            }
            NodeKind::Pick {
                condition, effects, ..
            } => {
                self.condition(condition, Scope::AnyItem);
                self.effects(effects, Scope::AnyItem);
            }
            NodeKind::Call { .. } | NodeKind::Invalid => {}
        }
    }

    fn policies(&mut self) {
        let project = self.project;
        let choices = choice_nodes(project);
        for policy in project.policies.values() {
            let Policy::Weighted { scores, .. } = policy else {
                continue;
            };
            for (key, scores) in scores {
                let options = choices.get(key.as_str());
                // Only a `pick` node has a `pick` score that can see the item.
                // If the node is unknown, assume what the option suggests.
                let node = key
                    .split_once('.')
                    .and_then(|(graph, node)| project.graphs.get(graph)?.nodes.get(node));
                let picks = node.is_none_or(|node| matches!(node.kind, NodeKind::Pick { .. }));
                for (option, value) in &scores.options {
                    let known = options.is_some_and(|o| o.contains(&option.as_str()));
                    if !known && option == "note" {
                        continue;
                    }
                    if !known && options.is_some() {
                        self.syntax(value);
                        continue;
                    }
                    let item = picks && option == "pick";
                    let scope = if item { Scope::AnyItem } else { Scope::NoItem };
                    self.value(value, scope, &Expected::Number);
                }
            }
        }
    }
}
