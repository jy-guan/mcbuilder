//! Events, the stacks of statuses, and calls of modules.

use super::random::Dice;
use super::run::{Run, Snapshot, problem};
use super::{Count, Effect, Kind, Model, ModuleChance, Reaction, Spot};
use crate::error::Error;
use crate::formula::{CompiledCall, ItemId, Stack};
use crate::module::{Call, Cause, ChanceCall, EffectCall, Queued, Session, StackView};
use crate::project::{Origin, Scalar};

impl<'g> Run<'g> {
    /// An effect other than `set` and `add`.
    // Never inlined: it leads back to `apply`, and would slow down the rest.
    #[inline(never)]
    pub(super) fn perform(
        &mut self,
        effect: &Effect,
        item: Option<ItemId>,
        depth: u32,
    ) -> Result<(), Error> {
        match effect {
            Effect::Change(_) => unreachable!("changes are applied directly"),
            Effect::Emit { event, origin } => self.emit(*event, depth, origin),
            Effect::Gain { status } => self.gain(*status, depth),
            Effect::Module(call) => self.run_module(call, item, depth),
            Effect::Move { to, origin } => {
                let item = item.expect("only a picked item is moved");
                self.move_picked(item, *to, origin)
            }
            Effect::MoveAll {
                from,
                to,
                condition,
                origin,
            } => match condition {
                Some(condition) => self.move_some(*from, *to, condition, origin),
                None => self.move_all(*from, *to, origin),
            },
            Effect::Use { ability } => {
                let item = item.expect("only a picked item is used");
                self.use_ability(*ability, item, depth)
            }
            Effect::Count(count) => self.count(count, item.expect("a counter has an item")),
        }
    }

    /// Raises an event from effects at `depth`: items react, then the stacks
    /// held now, and then those count towards their expiry.
    fn emit(&mut self, event: usize, depth: u32, origin: &Origin) -> Result<(), Error> {
        let model = self.model;
        if depth >= model.event_depth {
            let most = model.event_depth;
            let message = format!("events are nested more than {most} deep");
            return Err(problem(origin, message));
        }
        let depth = depth + 1;
        let reactions = &model.events[event];
        // Stacks gained from here on neither react to this event nor count it.
        // Those that end are only marked, so these positions stay good.
        let held = self.snapshot.state.stacks.len();
        if self.log.is_some() {
            self.log_event(event);
        }

        if !reactions.items.is_empty() {
            // What `item` meant to whatever raised the event.
            let outer = self.spot;
            for &collection in &model.active {
                // No effect of a reaction moves items.
                for index in 0..self.snapshot.state.collections[collection].len() {
                    let item = self.snapshot.state.collections[collection][index];
                    for reaction in &reactions.items[item.0] {
                        // Set each time, as a reaction may raise events too.
                        self.spot = Spot::At(collection, index);
                        self.react(reaction, Some(item), None, depth)?;
                    }
                }
            }
            self.spot = outer;
        }
        if !reactions.statuses.is_empty() {
            for index in 0..held {
                let status = self.snapshot.state.stacks[index].status;
                for reaction in &reactions.statuses[status] {
                    if self.snapshot.state.stacks[index].ended {
                        break;
                    }
                    self.react(reaction, None, Some(status), depth)?;
                }
            }
        }

        if !reactions.metrics.is_empty() {
            self.record(&reactions.metrics)?;
        }

        self.counted.clear();
        for stack in &mut self.snapshot.state.stacks[..held] {
            if !stack.ended && model.statuses[stack.status].expires == event {
                stack.left = stack.left.saturating_sub(1);
                if !self.counted.contains(&stack.status) {
                    self.counted.push(stack.status);
                }
            }
        }
        for index in 0..self.counted.len() {
            self.stack(self.counted[index], Cause::Count)?;
        }
        if self.log.is_some() {
            self.log_leave();
        }
        if depth == 1 {
            self.compact();
        }
        Ok(())
    }

    fn react(
        &mut self,
        reaction: &Reaction,
        item: Option<ItemId>,
        status: Option<usize>,
        depth: u32,
    ) -> Result<(), Error> {
        if let Some(condition) = &reaction.condition
            && self.value(condition, item)? == 0.0
        {
            return Ok(());
        }
        if self.log.is_some() {
            self.log_reaction(item, status);
        }
        self.apply(&reaction.effects, item, depth)?;
        if self.log.is_some() {
            self.log_leave();
        }
        Ok(())
    }

    /// Changes a counter of the copy that `item` means.
    fn count(&mut self, count: &Count, item: ItemId) -> Result<(), Error> {
        let Some(slot) = count.slots[item.0] else {
            let item = self.model.item(item).name();
            let message = format!("item '{item}' has no counter '{}'", count.name);
            return Err(problem(&count.origin, message));
        };
        let value = self.value(&count.value, Some(item))?;
        let (collection, index) = match self.spot {
            Spot::At(collection, index) => (collection, index),
            Spot::Picked => self.place.at,
            Spot::New => unreachable!("a copy not yet drawn has no effects"),
        };
        // The changes before this one, so that they are logged first.
        if self.log.is_some() {
            self.log_changes();
        }
        let state = &mut self.snapshot.state;
        let at = index * state.stride + slot;
        let stored = &mut state.counters[collection][at];
        let before = *stored;
        let after = if count.add { before + value } else { value };
        if !after.is_finite() {
            let origin = &count.value.origin;
            return Err(problem(origin, "the result is too large to represent"));
        }
        // Never -0, as for variables.
        *stored = after + 0.0;
        if self.log.is_some() {
            self.log_counter((collection, index), item, &count.name, at);
        }
        Ok(())
    }

    /// Adds a stack of a status.
    fn gain(&mut self, status: usize, depth: u32) -> Result<(), Error> {
        let after = &self.model.statuses[status].after;
        let left = self.value(after, None)?;
        if !(left >= 1.0 && left <= f64::from(u32::MAX) && left.fract() == 0.0) {
            let message = format!(
                "a stack must last a whole number of events from 1 to {}, not {left}",
                u32::MAX
            );
            return Err(problem(&after.origin, message));
        }
        if self.log.is_some() {
            self.log_changes();
        }
        self.snapshot.state.stacks.push(Stack {
            status,
            left: left as u32,
            ended: false,
        });
        if self.log.is_some() {
            self.log_changes();
        }
        self.stack(status, Cause::Gain)?;
        if depth == 0 {
            self.compact();
        }
        Ok(())
    }

    /// Removes the ended stacks, once no event is being handled.
    fn compact(&mut self) {
        if self.log.is_some() {
            self.log_compaction();
        }
        self.snapshot.state.stacks.retain(|stack| !stack.ended);
    }

    /// Lets the stacking module of a status decide what happens to its stacks.
    fn stack(&mut self, status: usize, cause: Cause) -> Result<(), Error> {
        let model = self.model;
        let rule = &model.statuses[status].stacking;
        let values = self.arguments(rule, None)?;
        let own = |stack: &Stack| stack.status == status && !stack.ended;
        let stacks = &mut self.snapshot.state.stacks;
        self.views.clear();
        let views = stacks.iter().filter(|stack| own(stack));
        self.views.extend(views.map(|stack| StackView {
            left: stack.left,
            ended: false,
        }));
        let call = Call {
            model,
            state: &self.snapshot.state,
            item: None,
            with: &rule.with,
            leaves: &rule.leaves,
            values: &values,
        };
        let done = rule.module.stack(&call, cause, &mut self.views);
        done.map_err(|message| failed(rule, message))?;
        let stacks = self.snapshot.state.stacks.iter_mut();
        for (stack, view) in stacks.filter(|stack| own(stack)).zip(&self.views) {
            stack.left = view.left;
            stack.ended = view.ended;
        }
        Ok(())
    }

    /// The value of each formula of a module's `with`.
    fn arguments(&self, call: &CompiledCall, item: Option<ItemId>) -> Result<Vec<f64>, Error> {
        let mut values = Vec::with_capacity(call.leaves.len());
        self.evaluate(call, item, &mut values)?;
        Ok(values)
    }

    /// Writes [`Run::arguments`] into a buffer, in place of what it held.
    fn evaluate(
        &self,
        call: &CompiledCall,
        item: Option<ItemId>,
        values: &mut Vec<f64>,
    ) -> Result<(), Error> {
        let env = self.env(item);
        values.clear();
        for leaf in &call.leaves {
            let value = leaf.value.eval(&env);
            values.push(value.map_err(|fault| fault.at(&leaf.origin))?);
        }
        Ok(())
    }

    /// Runs a module of a `do` list, then applies what it queued.
    fn run_module(
        &mut self,
        rule: &CompiledCall,
        item: Option<ItemId>,
        depth: u32,
    ) -> Result<(), Error> {
        let values = self.arguments(rule, item)?;
        let node = self.snapshot.node.0;
        let traced = self.log.is_some();
        let mut call = EffectCall {
            session: session(
                self.model,
                &self.snapshot,
                &mut self.dice,
                node,
                rule,
                &values,
                item,
                traced,
            ),
            queued: Vec::new(),
        };
        let done = rule.module.effects(&mut call);
        let (queued, wrong) = (call.queued, call.session.problem);
        if let Some(notes) = call.session.notes {
            self.log_notes(&rule.name, notes);
        }
        self.finished(rule, done, wrong)?;
        for effect in queued {
            match effect {
                Queued::Set { variable, value } => {
                    self.store(variable, false, value);
                }
                Queued::Add { variable, value } => {
                    if !self.store(variable, true, value) {
                        return Err(failed(rule, "the result is too large to represent"));
                    }
                }
                Queued::Emit(event) => self.emit(event, depth, &rule.origin)?,
                Queued::Gain(status) => self.gain(status, depth)?,
            }
        }
        Ok(())
    }

    /// Lets a module weigh the outcomes of the current node. It fills `weights`, and returns their
    /// total.
    #[inline(never)]
    pub(super) fn weigh_by_module(&mut self, chance: &ModuleChance) -> Result<f64, Error> {
        let rule = &chance.rule;
        // A buffer that stays. A new buffer each time made ten threads half as fast. It is lost if
        // something fails, which ends the run.
        let mut values = std::mem::take(&mut self.values);
        self.evaluate(rule, None, &mut values)?;
        self.weights.clear();
        self.weights.resize(chance.outcomes.len(), 0.0);
        let node = self.snapshot.node.0;
        let traced = self.log.is_some();
        let mut call = ChanceCall {
            session: session(
                self.model,
                &self.snapshot,
                &mut self.dice,
                node,
                rule,
                &values,
                None,
                traced,
            ),
            outcomes: &chance.names,
            weights: &mut self.weights,
        };
        let done = rule.module.chance(&mut call);
        let wrong = call.session.problem;
        if let Some(notes) = call.session.notes {
            self.log_notes(&rule.name, notes);
        }
        self.values = values;
        self.finished(rule, done, wrong)?;
        let total: f64 = self.weights.iter().sum();
        if total == 0.0 {
            Err(failed(rule, "the weights are all zero"))
        } else if !total.is_finite() {
            Err(failed(rule, "the weights are too large to add up"))
        } else {
            Ok(total)
        }
    }

    /// Whether a module that may roll did all it set out to do.
    fn finished(
        &self,
        rule: &CompiledCall,
        done: Result<(), String>,
        wrong: Option<String>,
    ) -> Result<(), Error> {
        // Checked first: with made-up numbers, an error of the module means nothing.
        if matches!(self.dice, Dice::Refused(_)) {
            let name = &rule.name;
            let message =
                format!("module '{name}' uses randomness, so the project can only be simulated");
            return Err(problem(&rule.origin, message));
        }
        done.and(wrong.map_or(Ok(()), Err))
            .map_err(|message| failed(rule, message))
    }
}

/// What a call that may roll is given, at node `node`.
#[allow(clippy::too_many_arguments)]
fn session<'a>(
    model: &'a Model,
    snapshot: &'a Snapshot,
    dice: &'a mut Dice,
    node: usize,
    rule: &'a CompiledCall,
    values: &'a [f64],
    item: Option<ItemId>,
    traced: bool,
) -> Session<'a> {
    // The solver keeps no visit counts, and rolls nothing.
    let visit = snapshot.visits.get(node).map_or(0, |count| count - 1);
    Session {
        call: Call {
            model,
            state: &snapshot.state,
            item,
            with: &rule.with,
            leaves: &rule.leaves,
            values,
        },
        visit: (
            snapshot.seed,
            snapshot.run,
            model.nodes[node].identity,
            visit,
        ),
        dice,
        problem: None,
        notes: traced.then(Vec::new),
    }
}

/// A module's error, at where it is used.
fn failed(rule: &CompiledCall, message: impl std::fmt::Display) -> Error {
    problem(&rule.origin, format!("module '{}': {message}", rule.name))
}

/// Resolves the effects that modules queue. The errors say what is wrong.
impl Model {
    fn variable_named(&self, name: &str) -> Result<(usize, &Kind), String> {
        let found = self.variables.get_full(name);
        let (index, _, kind) = found.ok_or_else(|| format!("no variable called '{name}'"))?;
        Ok((index, kind))
    }

    pub(crate) fn set_to(&self, name: &str, value: &Scalar) -> Result<Queued, String> {
        let (variable, kind) = self.variable_named(name)?;
        let value = match (kind, value) {
            (Kind::Number, Scalar::Number(n)) => finite(*n)?,
            (Kind::Boolean, Scalar::Boolean(b)) => f64::from(u8::from(*b)),
            (Kind::Text(allowed), Scalar::Text(text)) => {
                let mut allowed = allowed.iter();
                let symbol = allowed.find(|&&symbol| self.texts[symbol as usize] == *text);
                f64::from(*symbol.ok_or_else(|| format!("'{name}' cannot be '{text}'"))?)
            }
            (kind, _) => {
                let needs = match kind {
                    Kind::Number => "a number",
                    Kind::Boolean => "a boolean",
                    Kind::Text(_) => "text",
                };
                return Err(format!("'{name}' needs {needs}"));
            }
        };
        Ok(Queued::Set { variable, value })
    }

    pub(crate) fn add_to(&self, name: &str, by: f64) -> Result<Queued, String> {
        let (variable, kind) = self.variable_named(name)?;
        if !matches!(kind, Kind::Number) {
            return Err(format!(
                "'add' needs a number variable, and '{name}' is not one"
            ));
        }
        let value = finite(by)?;
        Ok(Queued::Add { variable, value })
    }

    pub(crate) fn emitting(&self, event: &str) -> Result<Queued, String> {
        let found = self.events.get_index_of(event);
        // `run_end` is not among them: it cannot be raised.
        let found = found.ok_or_else(|| format!("no event called '{event}' can be raised"))?;
        Ok(Queued::Emit(found))
    }

    pub(crate) fn gaining(&self, status: &str) -> Result<Queued, String> {
        let found = self.statuses.get_index_of(status);
        let found = found.ok_or_else(|| format!("no status called '{status}'"))?;
        Ok(Queued::Gain(found))
    }
}

/// A number as it is stored: finite, and never -0.
fn finite(value: f64) -> Result<f64, String> {
    if value.is_finite() {
        Ok(value + 0.0)
    } else {
        Err(format!("{value} is not a finite number"))
    }
}
