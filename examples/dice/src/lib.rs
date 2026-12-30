//! How a project adds a rule that formulas cannot express. It writes a [`Module`], puts it in a
//! [`Registry`] and builds its own program around `mcb`, as `main.rs` does.

use mcbuilder_engine::Registry;
use mcbuilder_engine::formula::Parameter;
use mcbuilder_engine::module::{ChanceCall, Input, Module, Use};

/// Rolls `dice` six-sided dice: `made` if the best is at least `target`, else
/// `missed`.
///
/// It gives the exact chances and does not roll, so the solver can solve the project.
struct BestDie;

impl Module for BestDie {
    fn inputs(&self) -> Vec<Input> {
        vec![
            Input::required("dice", Parameter::Number),
            Input::required("target", Parameter::Number),
        ]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        let dice = call.number("dice").ok_or("needs 'dice'")?;
        let target = call.number("target").ok_or("needs 'target'")?;
        if !(0.0..=100.0).contains(&dice) || dice.fract() != 0.0 {
            return Err(format!(
                "'dice' must be a whole number up to 100, not {dice}"
            ));
        }
        // Every die must show a face below the target.
        let below = (target.ceil() - 1.0).clamp(0.0, 6.0);
        let missed = (below / 6.0).powi(dice as i32);
        call.weigh("made", 1.0 - missed);
        call.weigh("missed", missed);
        Ok(())
    }
}

/// The built-in modules and this project's own.
pub fn registry() -> Registry {
    let mut registry = Registry::default();
    registry.register_module("best_die", BestDie);
    registry
}
