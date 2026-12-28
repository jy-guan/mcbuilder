//! The built-in `table` module. It uses nothing that a project's own modules
//! cannot.

use crate::formula::Parameter;
use crate::module::{ChanceCall, Input, Module, Shape, Use};

/// Each target has its own weights.
pub(crate) struct Table;

impl Module for Table {
    fn inputs(&self) -> Vec<Input> {
        let weights = Shape::Outcomes(Box::new(Parameter::Number.into()));
        vec![
            Input::required("target", Parameter::Text),
            Input::required("odds", Shape::Map(Box::new(weights))),
        ]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        let (Some(target), Some(odds)) = (call.text("target"), call.get("odds")) else {
            return Err("needs 'target' and 'odds'".to_string());
        };
        let Some(weights) = odds.get(target) else {
            return Err(format!("no odds for '{target}'"));
        };
        for (outcome, weight) in weights.entries() {
            call.weigh(outcome, weight.number().unwrap_or_default());
        }
        Ok(())
    }
}
