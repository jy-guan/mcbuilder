//! A plain tree of YAML values that remembers where each one was written.
//!
//! The project is read from this tree by hand, not through derived
//! deserializers, so that every problem in a file can be reported at once.

use std::fmt;

use serde::de::{Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_saphyr::options::DuplicateKeyPolicy;
use serde_saphyr::{Options, Spanned};

/// A value and its location.
pub(crate) type Node = Spanned<Yaml>;

/// A YAML value. Quoted and block scalars are always `Text`.
pub(crate) enum Yaml {
    Null,
    Bool(bool),
    Number(f64),
    Text(String),
    List(Vec<Node>),
    /// Pairs in file order, duplicates included.
    Map(Vec<(Node, Node)>),
}

/// Parses one document. An error carries its message and line.
pub(crate) fn parse(text: &str) -> Result<Node, (String, Option<u32>)> {
    let options: Options = serde_saphyr::options! {
        // Duplicates are reported with the other errors instead.
        duplicate_keys: DuplicateKeyPolicy::PassThrough,
        // YAML 1.2: only `true` and `false` are booleans.
        strict_booleans: true,
        // Projects nest about ten deep. Much deeper input can overflow a 2 MB thread stack.
        budget: serde_saphyr::budget! { max_depth: 32 },
    };
    serde_saphyr::from_str_with_options(text, options).map_err(|error| {
        let line = error.location().map(|at| line_of(at.line()));
        let message = error.without_snippet().to_string();
        // The line is shown separately.
        let message = match message.rfind(" at line ") {
            Some(end) => message[..end].to_string(),
            None => message,
        };
        (message, line)
    })
}

/// Converts a line number from the parser.
pub(crate) fn line_of(line: u64) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

impl<'de> Deserialize<'de> for Yaml {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct YamlVisitor;

        impl<'de> Visitor<'de> for YamlVisitor {
            type Value = Yaml;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an ordinary YAML value")
            }

            fn visit_bool<E>(self, v: bool) -> Result<Yaml, E> {
                Ok(Yaml::Bool(v))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Yaml, E> {
                Ok(Yaml::Number(v as f64))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Yaml, E> {
                Ok(Yaml::Number(v as f64))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Yaml, E> {
                Ok(Yaml::Number(v))
            }

            fn visit_str<E>(self, v: &str) -> Result<Yaml, E> {
                Ok(Yaml::Text(v.to_string()))
            }

            fn visit_unit<E>(self) -> Result<Yaml, E> {
                Ok(Yaml::Null)
            }

            fn visit_none<E>(self) -> Result<Yaml, E> {
                Ok(Yaml::Null)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Yaml, A::Error> {
                let mut list = Vec::new();
                while let Some(item) = seq.next_element()? {
                    list.push(item);
                }
                Ok(Yaml::List(list))
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Yaml, A::Error> {
                let mut pairs = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    pairs.push(pair);
                }
                Ok(Yaml::Map(pairs))
            }
        }

        deserializer.deserialize_any(YamlVisitor)
    }
}
