//! The built-in `spatial` module: an aim point with random spread, resolved to a
//! region. It uses nothing that a project's own modules cannot.

use std::f64::consts::TAU;

use crate::formula::Parameter;
use crate::module::{ChanceCall, Given, Input, Module, Shape, Use};

/// Picks a point near the aim and weighs the outcome whose region holds it.
pub(crate) struct Spatial;

impl Module for Spatial {
    fn inputs(&self) -> Vec<Input> {
        let number = |name| Input::required(name, Parameter::Number);
        let angle = |name| Input::optional(name, Parameter::Number);
        let point = || Shape::Fields(vec![number("x"), number("y")]);
        let list = |shape| Shape::List(Box::new(shape));
        let band = Shape::Fields(vec![number("to"), number("weight")]);
        let hits = Shape::OneOf(vec![
            Input::optional("focus", Parameter::Number),
            Input::optional("bands", list(band)),
        ]);
        let spread = Shape::Fields(vec![
            number("size"),
            Input::optional("outline", list(Parameter::Number.into())),
            Input::required("hits", hits),
        ]);
        let circle = Shape::Fields(vec![number("x"), number("y"), number("radius")]);
        let ring = Shape::Fields(vec![
            number("x"),
            number("y"),
            number("inner"),
            number("outer"),
            angle("from"),
            angle("to"),
        ]);
        let region = Shape::OneOf(vec![
            Input::optional("circle", circle),
            Input::optional("polygon", list(point())),
            Input::optional("ring", ring),
        ]);
        vec![
            Input::required("aim", point()),
            Input::required("spread", spread),
            Input::required("regions", Shape::Outcomes(Box::new(list(region)))),
            Input::required("outside", Shape::Outcome),
        ]
    }

    fn uses(&self) -> Vec<Use> {
        vec![Use::Chance]
    }

    fn chance(&self, call: &mut ChanceCall) -> Result<(), String> {
        let aim = input(call, "aim")?;
        let (x, y) = (field(aim, "x")?, field(aim, "y")?);
        let spread = input(call, "spread")?;
        let regions = input(call, "regions")?;
        let outside = call.text("outside").ok_or("needs 'outside'")?;
        let (dx, dy) = landing(call, spread)?;
        let outcome = hit(regions, x + dx, y + dy)?;
        call.weigh(outcome.unwrap_or(outside), 1.0);
        Ok(())
    }
}

/// An entry that the load has already checked.
fn input<'a>(call: &ChanceCall<'a>, name: &str) -> Result<Given<'a>, String> {
    call.get(name).ok_or_else(|| format!("needs '{name}'"))
}

fn part<'a>(given: Given<'a>, name: &str) -> Result<Given<'a>, String> {
    given.get(name).ok_or_else(|| format!("needs '{name}'"))
}

fn field(given: Given, name: &str) -> Result<f64, String> {
    part(given, name)?
        .number()
        .ok_or_else(|| format!("'{name}' needs a number"))
}

/// Where a shot lands, from the aim point.
fn landing(call: &mut ChanceCall, spread: Given) -> Result<(f64, f64), String> {
    let size = field(spread, "size")?;
    if size < 0.0 {
        return Err(format!("spread.size cannot be negative: {size}"));
    }
    let outline = spread.get("outline");
    let largest = outline.map(largest).transpose()?;
    let hits = part(spread, "hits")?;
    let hits = Hits::read(hits)?;
    if size == 0.0 {
        return Ok((0.0, 0.0));
    }

    let (angle, reach) = match (outline, largest) {
        (Some(outline), Some(largest)) => {
            let (angle, reach) = direction(call, outline, largest);
            (angle, reach * largest)
        }
        _ => (call.random() * TAU, 1.0),
    };
    let distance = hits.distance(call) * reach * size;
    if !distance.is_finite() {
        return Err("spread.size and spread.outline reach too far".to_string());
    }
    let (sin, cos) = angle.sin_cos();
    Ok((distance * cos, distance * sin))
}

/// Checks all the values of an outline and returns the largest.
fn largest(outline: Given) -> Result<f64, String> {
    let mut largest = None::<f64>;
    for (index, value) in outline.list().enumerate() {
        let value = value.number().unwrap_or_default();
        if value < 0.0 {
            return Err(format!(
                "spread.outline[{index}] cannot be negative: {value}"
            ));
        }
        largest = Some(largest.map_or(value, |l| l.max(value)));
    }
    match largest {
        None => Err("spread.outline needs at least one value".to_string()),
        Some(0.0) => Err("spread.outline needs a value above 0".to_string()),
        Some(largest) => Ok(largest),
    }
}

/// An angle, and how far the outline reaches that way as a part of `largest`.
///
/// Shots land evenly over the area. So a direction is as likely as the square of its reach: the
/// module picks angles evenly, and keeps them that often.
fn direction(call: &mut ChanceCall, outline: Given, largest: f64) -> (f64, f64) {
    let count = outline.list().count();
    let value = |index| {
        let given = outline.list().nth(index);
        given.and_then(Given::number).unwrap_or_default() / largest
    };
    loop {
        let turn = call.random();
        let place = turn * count as f64;
        // Rounding can take `place` to `count`.
        let index = (place as usize).min(count - 1);
        let (from, to) = (value(index), value((index + 1) % count));
        let reach = from + (to - from) * (place - index as f64);
        if call.random() < reach * reach {
            return (turn * TAU, reach);
        }
    }
}

/// Where in the spread shots land.
enum Hits<'a> {
    Focus(f64),
    Bands(Given<'a>, f64),
}

impl<'a> Hits<'a> {
    /// Checks the numbers, so that a bad one is reported whatever is rolled.
    fn read(hits: Given<'a>) -> Result<Self, String> {
        if let Some(focus) = hits.get("focus") {
            let focus = focus.number().unwrap_or_default();
            if focus < 0.0 {
                return Err(format!("spread.hits.focus cannot be negative: {focus}"));
            }
            return Ok(Self::Focus(focus));
        }
        let bands = part(hits, "bands")?;
        let (mut from, mut total) = (0.0, 0.0);
        for (index, band) in bands.list().enumerate() {
            let (to, weight) = (field(band, "to")?, field(band, "weight")?);
            let place = format!("spread.hits.bands[{index}]");
            if !(to > from && to <= 1.0) {
                return Err(format!(
                    "{place}.to must be above {from} and at most 1, not {to}"
                ));
            }
            if weight < 0.0 {
                return Err(format!("{place}.weight cannot be negative: {weight}"));
            }
            from = to;
            total += weight;
        }
        if from == 0.0 {
            Err("spread.hits.bands needs at least one band".to_string())
        } else if total == 0.0 {
            Err("the weights of spread.hits.bands are all zero".to_string())
        } else if !total.is_finite() {
            Err("the weights of spread.hits.bands are too large to add up".to_string())
        } else {
            Ok(Self::Bands(bands, total))
        }
    }

    /// The distance from the aim, as a part of the reach that way.
    fn distance(&self, call: &mut ChanceCall) -> f64 {
        match *self {
            Self::Focus(focus) => {
                let left = 1.0 - call.random();
                (1.0 - left.powf(1.0 / (focus + 1.0))).sqrt()
            }
            Self::Bands(bands, total) => {
                let mut left = call.random() * total;
                let (mut inner, mut picked) = (0.0, (0.0, 0.0));
                for band in bands.list() {
                    let value = |name| band.get(name).and_then(Given::number).unwrap_or_default();
                    let (to, weight) = (value("to"), value("weight"));
                    if weight > 0.0 {
                        // Kept, since rounding can leave a sliver beyond the last.
                        picked = (inner, to);
                        if left < weight {
                            break;
                        }
                        left -= weight;
                    }
                    inner = to;
                }
                let (from, to) = picked;
                let square = from * from + call.random() * (to * to - from * from);
                square.sqrt()
            }
        }
    }
}

/// The outcome of the first region that holds a point. Every shape is checked,
/// wherever the point is.
fn hit<'a>(regions: Given<'a>, x: f64, y: f64) -> Result<Option<&'a str>, String> {
    let mut found = None;
    for (outcome, shapes) in regions.entries() {
        for (index, shape) in shapes.list().enumerate() {
            let Some((kind, fields)) = shape.entries().next() else {
                continue;
            };
            let inside = match kind {
                "circle" => circle(fields, x, y),
                "polygon" => polygon(fields, x, y),
                _ => ring(fields, x, y),
            };
            let inside =
                inside.map_err(|wrong| format!("regions.{outcome}[{index}].{kind}{wrong}"))?;
            if inside {
                found.get_or_insert(outcome);
            }
        }
    }
    Ok(found)
}

/// The shapes say what is wrong with the rest of the path, such as
/// `.radius cannot be negative: -1`.
fn length(value: f64, name: &str) -> Result<f64, String> {
    if value < 0.0 {
        Err(format!(".{name} cannot be negative: {value}"))
    } else {
        Ok(value)
    }
}

fn circle(shape: Given, x: f64, y: f64) -> Result<bool, String> {
    let value = |name| field(shape, name).map_err(|e| format!(": {e}"));
    let (dx, dy) = (x - value("x")?, y - value("y")?);
    let radius = length(value("radius")?, "radius")?;
    Ok(dx * dx + dy * dy <= radius * radius)
}

/// Even-odd rule, with the edges inside.
fn polygon(corners: Given, x: f64, y: f64) -> Result<bool, String> {
    let count = corners.list().count();
    if count < 3 {
        return Err(format!(" needs at least 3 corners, not {count}"));
    }
    let point = |corner: Given| -> Result<(f64, f64), String> {
        let value = |name| field(corner, name).map_err(|e| format!(": {e}"));
        Ok((value("x")?, value("y")?))
    };
    let mut last = match corners.list().last() {
        Some(corner) => point(corner)?,
        None => return Ok(false),
    };
    let (mut inside, mut edge) = (false, false);
    for corner in corners.list() {
        let next = point(corner)?;
        let ((ax, ay), (bx, by)) = (last, next);
        let cross = (bx - ax) * (y - ay) - (by - ay) * (x - ax);
        let within = |p: f64, a: f64, b: f64| p >= a.min(b) && p <= a.max(b);
        edge |= cross == 0.0 && within(x, ax, bx) && within(y, ay, by);
        // Whether the edge crosses the ray from the point towards +x.
        if (ay > y) != (by > y) && x < ax + (y - ay) * (bx - ax) / (by - ay) {
            inside = !inside;
        }
        last = next;
    }
    Ok(inside || edge)
}

fn ring(shape: Given, x: f64, y: f64) -> Result<bool, String> {
    let value = |name| field(shape, name).map_err(|e| format!(": {e}"));
    let angle = |name, default| shape.get(name).and_then(Given::number).unwrap_or(default);
    let (dx, dy) = (x - value("x")?, y - value("y")?);
    let inner = length(value("inner")?, "inner")?;
    let outer = value("outer")?;
    if outer < inner {
        return Err(format!(".outer cannot be less than inner: {outer}"));
    }
    let (from, to) = (angle("from", 0.0), angle("to", 360.0));
    let mut width = to - from;
    let square = dx * dx + dy * dy;
    if square < inner * inner || square > outer * outer {
        return Ok(false);
    }
    // The centre has no direction of its own.
    if width >= 360.0 || square == 0.0 {
        return Ok(true);
    }
    if width < 0.0 {
        width = width.rem_euclid(360.0);
    }
    let turned = (dy.atan2(dx).to_degrees() - from).rem_euclid(360.0);
    // A hair before `from` rounds up to a whole turn, and is its edge.
    Ok(turned <= width || turned >= 360.0)
}
