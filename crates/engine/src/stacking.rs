//! The built-in stacking modules. They use nothing that the modules of a project cannot use.

use crate::formula::Parameter;
use crate::module::{Call, Cause, Input, Module, StackView, Use};

/// Each stack ends when its own countdown runs out.
pub(crate) struct Separate;

impl Module for Separate {
    fn inputs(&self) -> Vec<Input> {
        Vec::new()
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }

    fn stack(&self, _: &Call, _: Cause, stacks: &mut [StackView]) -> Result<(), String> {
        for stack in stacks {
            stack.ended = stack.left == 0;
        }
        Ok(())
    }
}

/// Stacks that have run out stay until every stack has, unless `when` is false.
pub(crate) struct Together;

impl Module for Together {
    fn inputs(&self) -> Vec<Input> {
        vec![Input::optional("when", Parameter::Boolean)]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Stacking]
    }

    fn stack(&self, call: &Call, cause: Cause, stacks: &mut [StackView]) -> Result<(), String> {
        if call.boolean("when") == Some(false) {
            return Separate.stack(call, cause, stacks);
        }
        if stacks.iter().all(|stack| stack.left == 0) {
            for stack in stacks {
                stack.ended = true;
            }
        }
        Ok(())
    }
}
