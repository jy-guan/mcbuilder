//! Keeps `web/src/api/types.ts` in step with the types that are sent.

use std::any::TypeId;
use std::collections::{BTreeMap, HashSet};
use std::{env, fs};

use mcbuilder_engine::report::{Found, Opened};
use ts_rs::{Config, TS, TypeVisitor};

use crate::api::{Asked, OpenRequest, Overview, Refused, SearchRequest};
use crate::jobs::View;

/// Writes the file and does not compare it.
const UPDATE: &str = "MCB_UPDATE_TYPES";

const PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../web/src/api/types.ts");

const HEADER: &str = "// Generated from the Rust types by crates/server/src/types.rs. Do not edit.
// To update it:
//   MCB_UPDATE_TYPES=1 cargo test -p mcbuilder-server --locked types
";

/// The declarations of the types visited, and of all that they use.
struct Declared {
    config: Config,
    seen: HashSet<TypeId>,
    by_name: BTreeMap<String, String>,
}

impl TypeVisitor for Declared {
    fn visit<T: TS + 'static + ?Sized>(&mut self) {
        if !self.seen.insert(TypeId::of::<T>()) {
            return;
        }
        T::visit_generics(self);
        if T::output_path().is_none() {
            return;
        }
        let docs = T::docs().unwrap_or_default();
        let declaration = format!("{docs}export {}\n", T::decl(&self.config));
        self.by_name.insert(T::ident(&self.config), declaration);
        T::visit_dependencies(self);
    }
}

fn generate() -> String {
    let mut declared = Declared {
        config: Config::new().with_large_int("number"),
        seen: HashSet::new(),
        by_name: BTreeMap::new(),
    };
    declared.visit::<Overview<'static>>();
    declared.visit::<Asked>();
    declared.visit::<View<'static>>();
    declared.visit::<Refused>();
    declared.visit::<OpenRequest>();
    declared.visit::<Opened>();
    declared.visit::<SearchRequest>();
    declared.visit::<Found>();
    let declarations: Vec<String> = declared.by_name.into_values().collect();
    format!("{HEADER}\n{}", declarations.join("\n"))
}

#[test]
fn the_web_app_has_the_types_that_are_sent() {
    let generated = generate();
    if env::var_os(UPDATE).is_some() {
        fs::write(PATH, &generated).unwrap();
        return;
    }
    let held = fs::read_to_string(PATH).unwrap_or_default();
    assert!(
        held.replace("\r\n", "\n") == generated,
        "web/src/api/types.ts is out of date; update it with\n  \
         {UPDATE}=1 cargo test -p mcbuilder-server --locked types"
    );
}
