//! The `spatial` module, against hit rates worked out by hand.

mod common;

use std::f64::consts::PI;
use std::num::NonZeroUsize;

use mcbuilder_engine::Registry;
use mcbuilder_engine::runtime::{Model, Unsolved};

use crate::common::{Small, near};

const RUNS: u64 = 200_000;

/// One shot, which ends with the outcome `gold`, `red` or `miss`.
fn shot(aim: &str, spread: &str, regions: &str) -> Model {
    Small {
        nodes: &nodes(aim, spread, regions),
        ..Small::default()
    }
    .build()
}

fn nodes(aim: &str, spread: &str, regions: &str) -> String {
    format!(
        "  a:
    type: chance
    module: spatial
    with:
      aim: {aim}
      spread: {spread}
      regions: {regions}
      outside: miss
    outcomes:
      gold: {{ next: gold }}
      red: {{ next: red }}
      miss: {{ next: miss }}
  gold: {{ type: end, outcome: gold }}
  red: {{ type: end, outcome: red }}
  miss: {{ type: end, outcome: miss }}
"
    )
}

/// How many runs end in each outcome: gold, red and miss.
fn counts(model: &Model, runs: u64, threads: usize) -> [u64; 3] {
    common::simulate(
        model,
        None,
        8,
        runs,
        NonZeroUsize::new(threads).unwrap(),
        || [0u64; 3],
        |counts, snapshot| {
            let index = match model.outcome(snapshot.end().unwrap()) {
                Some("gold") => 0,
                Some("red") => 1,
                _ => 2,
            };
            counts[index] += 1;
        },
        |counts, part| {
            for (count, part) in counts.iter_mut().zip(part) {
                *count += part;
            }
        },
    )
    .unwrap()
}

const ORIGIN: &str = "{ x: 0, y: 0 }";

/// Asserts how often a shot at the origin is gold.
#[track_caller]
fn hits(spread: &str, region: &str, chance: f64) {
    let regions = format!("{{ gold: [{region}] }}");
    let model = shot(ORIGIN, spread, &regions);
    near(counts(&model, RUNS, 4)[0], RUNS, chance);
}

fn circle(radius: f64) -> String {
    format!("{{ circle: {{ x: 0, y: 0, radius: {radius} }} }}")
}

#[test]
fn a_centred_circle_matches_the_closed_form() {
    // 1 - (1 - (a/S)^2)^(f + 1), with a/S = 1/2: 1/4, 7/16 and 175/256.
    for (focus, chance) in [(0, 0.25), (1, 0.4375), (3, 175.0 / 256.0)] {
        let spread = format!("{{ size: 2, hits: {{ focus: {focus} }} }}");
        hits(&spread, &circle(1.0), chance);
        // A constant outline is a circle, at its multiple of the size.
        let spread = format!("{{ size: 1, outline: [2, 2, 2, 2, 2], hits: {{ focus: {focus} }} }}");
        hits(&spread, &circle(1.0), chance);
    }
}

#[test]
fn banded_hits_are_even_within_each_ring() {
    let spread = "{ size: 1, hits: { bands: [{ to: 0.4, weight: 60 }, { to: 1, weight: 40 }] } }";
    // Inside the first band: a quarter of its area.
    hits(spread, &circle(0.2), 0.6 * 0.25);
    hits(spread, &circle(0.4), 0.6);
    // And (0.7^2 - 0.4^2) / (1 - 0.4^2) of the second.
    hits(spread, &circle(0.7), 0.6 + 0.4 * 0.33 / 0.84);
    // A band of weight 0 is never hit, and the last need not reach the edge.
    let spread = "{ size: 1, hits: { bands: [{ to: 0.4, weight: 0 }, { to: 0.8, weight: 1 }] } }";
    hits(spread, &circle(0.4), 0.0);
    hits(spread, &circle(0.8), 1.0);
}

#[test]
fn an_offset_aim_covers_the_overlap() {
    // Two circles of radius 1 with centres 1 apart share 2 pi / 3 - sqrt(3) / 2.
    let regions = format!("{{ gold: [{}] }}", circle(1.0));
    let model = shot(
        "{ x: 1, y: 0 }",
        "{ size: 1, hits: { focus: 0 } }",
        &regions,
    );
    let lens = 2.0 * PI / 3.0 - 3f64.sqrt() / 2.0;
    near(counts(&model, RUNS, 4)[0], RUNS, lens / PI);
}

#[test]
fn an_irregular_outline_is_hit_evenly_over_its_area() {
    // It reaches 1 along +x, 2 along +y, and 1 the other ways. Between two of these the area is
    // (a*a + ab + b*b) / 3, times half the angle. This gives 7/3 in each quarter beside +y and 1 in
    // the others, so 20/3 in all.
    let spread = "{ size: 1, outline: [1, 2, 1, 1], hits: { focus: 0 } }";
    // The area is pi/4 * 20/3 = 5 pi / 3, and the circle's is pi.
    hits(spread, &circle(1.0), 0.6);
    let half = |x0: i32, y0: i32, x1: i32, y1: i32| {
        format!(
            "{{ polygon: [{{ x: {x0}, y: {y0} }}, {{ x: {x1}, y: {y0} }}, \
             {{ x: {x1}, y: {y1} }}, {{ x: {x0}, y: {y1} }}] }}"
        )
    };
    // Above and right of the aim: (7 + 7) / 20, anticlockwise from +x.
    hits(spread, &half(-9, 0, 9, 9), 0.7);
    hits(spread, &half(0, -9, 9, 9), 0.5);
    // The last value runs back to the first.
    let spread = "{ size: 1, outline: [1, 1, 1, 2], hits: { focus: 0 } }";
    hits(spread, &half(-9, -9, 9, 0), 0.7);
    // Zeros are never reached.
    let spread = "{ size: 1, outline: [1, 0, 0, 0], hits: { focus: 0 } }";
    hits(spread, &half(0, -9, 9, 9), 1.0);
}

#[test]
fn polygons_and_sectors_cover_their_area() {
    let spread = "{ size: 1, hits: { focus: 0 } }";
    let triangle = "{ polygon: [{ x: 0, y: 0 }, { x: 1, y: 0 }, { x: 0, y: 1 }] }";
    hits(spread, triangle, 0.5 / PI);
    // A square with a notch, taken out by the even-odd rule.
    let notched = "{ polygon: [{ x: -0.5, y: -0.5 }, { x: 0.5, y: -0.5 }, { x: 0.5, y: 0.5 }, \
                   { x: 0, y: 0 }, { x: -0.5, y: 0.5 }] }";
    hits(spread, notched, 0.75 / PI);
    // A ring from 0.5 to 1 is 3/4 of the circle.
    let sector = |from: i32, to: i32| {
        format!("{{ ring: {{ x: 0, y: 0, inner: 0.5, outer: 1, from: {from}, to: {to} }} }}")
    };
    hits(spread, &sector(350, 10), 0.75 * 20.0 / 360.0);
    hits(spread, &sector(350, 370), 0.75 * 20.0 / 360.0);
    hits(spread, &sector(10, 350), 0.75 * 340.0 / 360.0);
    hits(spread, &sector(90, 0), 0.75 * 270.0 / 360.0);
    hits(spread, &sector(0, 360), 0.75);
    hits(spread, &sector(-90, 900), 0.75);
    hits(
        spread,
        "{ ring: { x: 0, y: 0, inner: 0.5, outer: 1 } }",
        0.75,
    );
    // Sectors are measured anticlockwise, so this is the quarter above and left.
    let spread = "{ size: 1, outline: [1, 2, 1, 1], hits: { focus: 0 } }";
    let quarter = "{ ring: { x: 0, y: 0, inner: 0, outer: 9, from: 90, to: 180 } }";
    hits(spread, quarter, 0.35);
}

#[test]
fn the_first_region_that_holds_the_point_wins() {
    let spread = "{ size: 2, hits: { focus: 0 } }";
    let small_first = format!("{{ gold: [{}], red: [{}] }}", circle(1.0), circle(2.0));
    let found = counts(&shot(ORIGIN, spread, &small_first), RUNS, 4);
    near(found[0], RUNS, 0.25);
    assert_eq!(found[1], RUNS - found[0]);
    let large_first = format!("{{ red: [{}], gold: [{}] }}", circle(2.0), circle(1.0));
    let found = counts(&shot(ORIGIN, spread, &large_first), 1000, 1);
    assert_eq!(found, [0, 1000, 0]);
}

#[test]
fn at_size_0_a_shot_lands_on_the_aim_and_edges_belong() {
    let spread = "{ size: 0, hits: { focus: 0 } }";
    let square = "{ polygon: [{ x: 0, y: 0 }, { x: 2, y: 0 }, { x: 2, y: 2 }, { x: 0, y: 2 }] }";
    let ring = "{ ring: { x: 0, y: 0, inner: 1, outer: 2, from: 0, to: 90 } }";
    let cases = [
        (1.0, 0.0, "{ circle: { x: 0, y: 0, radius: 1 } }", true),
        (3.0, 4.0, "{ circle: { x: 0, y: 0, radius: 5 } }", true),
        (1.0, 0.001, "{ circle: { x: 0, y: 0, radius: 1 } }", false),
        (0.0, 0.0, square, true),
        (1.0, 0.0, square, true),
        (2.0, 1.5, square, true),
        (2.001, 1.0, square, false),
        (1.0, 0.0, ring, true),
        (0.0, 2.0, ring, true),
        (-1.0, 0.0, ring, false),
        (0.5, 0.0, ring, false),
        (
            0.0,
            0.0,
            "{ ring: { x: 0, y: 0, inner: 0, outer: 1, from: 9, to: 10 } }",
            true,
        ),
        (
            -1.0,
            0.0,
            "{ ring: { x: 0, y: 0, inner: 0, outer: 1, from: 180, to: 181 } }",
            true,
        ),
    ];
    for (x, y, region, inside) in cases {
        let aim = format!("{{ x: {x}, y: {y} }}");
        let model = shot(&aim, spread, &format!("{{ gold: [{region}] }}"));
        // Nothing is rolled, so this can be solved.
        let solution = model
            .solve(model.start(None, 0, 0).into_snapshot(), 10)
            .unwrap();
        let gold = solution.chance(|end| model.outcome(end.node) == Some("gold"));
        assert_eq!(gold, f64::from(u8::from(inside)), "{x}, {y} in {region}");
    }
}

#[test]
fn a_spread_cannot_be_solved() {
    let regions = format!("{{ gold: [{}] }}", circle(1.0));
    let model = shot(ORIGIN, "{ size: 1, hits: { focus: 0 } }", &regions);
    let solved = model.solve(model.start(None, 0, 0).into_snapshot(), 10);
    assert!(matches!(solved, Err(Unsolved::Random(_))));
}

#[test]
fn shots_are_the_same_on_any_number_of_threads() {
    let regions = format!("{{ gold: [{}], red: [{}] }}", circle(0.5), circle(1.0));
    let spread = "{ size: 2, outline: [1, 2, 1, 0.5], \
                  hits: { bands: [{ to: 0.5, weight: 1 }, { to: 1, weight: 1 }] } }";
    let model = shot("{ x: 0.3, y: -0.2 }", spread, &regions);
    assert_eq!(counts(&model, 20_000, 1), counts(&model, 20_000, 8));
}

#[test]
fn bad_numbers_name_their_entry() {
    let good_spread = "{ size: 1, hits: { focus: 0 } }";
    let good = circle(1.0);
    let hits = |hits: &str| format!("{{ size: 1, hits: {hits} }}");
    let bands = |bands: &str| hits(&format!("{{ bands: [{bands}] }}"));
    let outline =
        |outline: &str| format!("{{ size: 1, outline: [{outline}], hits: {{ focus: 0 }} }}");
    let spreads = [
        (
            "{ size: -1, hits: { focus: 0 } }".to_string(),
            "spread.size cannot be negative: -1",
        ),
        (outline(""), "spread.outline needs at least one value"),
        (outline("1, -1"), "spread.outline[1] cannot be negative: -1"),
        (outline("0, 0"), "spread.outline needs a value above 0"),
        (
            "{ size: \"1\", outline: [\"1\"], hits: { focus: \"0 - 1\" } }".to_string(),
            "spread.hits.focus cannot be negative: -1",
        ),
        (bands(""), "spread.hits.bands needs at least one band"),
        (
            bands("{ to: 0, weight: 1 }"),
            "spread.hits.bands[0].to must be above 0 and at most 1, not 0",
        ),
        (
            bands("{ to: 0.5, weight: 1 }, { to: 0.5, weight: 1 }"),
            "spread.hits.bands[1].to must be above 0.5 and at most 1, not 0.5",
        ),
        (
            bands("{ to: 1.5, weight: 1 }"),
            "spread.hits.bands[0].to must be above 0 and at most 1, not 1.5",
        ),
        (
            bands("{ to: 1, weight: -1 }"),
            "spread.hits.bands[0].weight cannot be negative: -1",
        ),
        (
            bands("{ to: 1, weight: 0 }"),
            "the weights of spread.hits.bands are all zero",
        ),
        (
            bands("{ to: 0.5, weight: 1e308 }, { to: 1, weight: 1e308 }"),
            "the weights of spread.hits.bands are too large to add up",
        ),
        (
            "{ size: 1e308, outline: [10], hits: { focus: 0 } }".to_string(),
            "spread.size and spread.outline reach too far",
        ),
    ];
    let shapes = [
        (
            "{ circle: { x: 0, y: 0, radius: -1 } }",
            "circle.radius cannot be negative: -1",
        ),
        (
            "{ ring: { x: 0, y: 0, inner: -1, outer: 1 } }",
            "ring.inner cannot be negative: -1",
        ),
        (
            "{ ring: { x: 0, y: 0, inner: 2, outer: 1 } }",
            "ring.outer cannot be less than inner: 1",
        ),
        (
            "{ polygon: [{ x: 0, y: 0 }, { x: 1, y: 0 }] }",
            "polygon needs at least 3 corners, not 2",
        ),
    ];
    let fails = |spread: &str, regions: &str, message: &str| {
        let model = shot(ORIGIN, spread, regions);
        let error = model.start(None, 0, 0).finish().unwrap_err();
        assert_eq!(error.message, format!("module 'spatial': {message}"));
        assert_eq!(error.path, "nodes.a.module");
    };
    for (spread, message) in spreads {
        fails(&spread, &format!("{{ gold: [{good}] }}"), message);
    }
    for (shape, message) in shapes {
        // Checked even if an earlier region already holds the point.
        let regions = format!("{{ gold: [{}], red: [{shape}] }}", circle(9.0));
        fails(good_spread, &regions, &format!("regions.red[0].{message}"));
    }
}

#[test]
fn wrong_entries_of_spatial_do_not_load() {
    let good = nodes(
        ORIGIN,
        "{ size: 1, hits: { focus: 0 } }",
        "{ gold: [{ circle: { x: 0, y: 0, radius: 1 } }] }",
    );
    let errors = |from: &str, to: &str| -> Vec<String> {
        assert!(good.contains(from));
        let nodes = good.replace(from, to);
        let loaded = Small {
            nodes: &nodes,
            ..Small::default()
        }
        .load(&Registry::default());
        loaded.errors().iter().map(ToString::to_string).collect()
    };
    let cases = [
        (
            "radius: 1",
            "radus: 1",
            &[
                "nodes.a.with.regions.gold[0].circle.radus: unknown field 'radus' (did you mean 'radius'?)",
                "nodes.a.with.regions.gold[0].circle: missing field 'radius'",
            ][..],
        ),
        (
            "outside: miss",
            "outside: mis",
            &["nodes.a.with.outside: this node has no outcome 'mis' (did you mean 'miss'?)"],
        ),
        (
            "gold: [",
            "gld: [",
            &["nodes.a.with.regions.gld: this node has no outcome 'gld' (did you mean 'gold'?)"],
        ),
        (
            "radius: 1",
            "radius: [1]",
            &[
                "nodes.a.with.regions.gold[0].circle.radius: expected a number or a formula, found a list",
            ],
        ),
        (
            "      outside: miss\n",
            "",
            &["nodes.a.module: module 'spatial' needs 'outside' in 'with'"],
        ),
    ];
    for (from, to, expected) in cases {
        let found = errors(from, to);
        assert_eq!(found.len(), expected.len(), "{to}: {found:#?}");
        for (error, expected) in found.iter().zip(expected) {
            let expected = format!("main.yaml: {expected} (line ");
            assert!(error.starts_with(&expected), "{to}: {found:#?}");
        }
    }
}
