//! Tells the YAML extension of VS Code which schema describes which file.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

use mcbuilder_engine::SchemaFile;
use serde_json::{Map, Value, json};

use crate::output::say;

const KEY: &str = "yaml.schemas";

/// How much [`associate`] may do and say.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Create the settings file if there is none, and explain the outcome.
    Create,
    /// Never create it, and speak only if the user has something to do.
    Refresh,
}

/// Associates the schemas with their files in `.vscode/settings.json`.
///
/// It rewrites a current file only if the file holds nothing but our own mappings. Otherwise it
/// leaves the file alone and prints any mappings that the file lacks.
pub(crate) fn associate(
    folder: &Path,
    schemas_at: &str,
    schemas: &[SchemaFile],
    mode: Mode,
) -> io::Result<()> {
    let mappings: Map<String, Value> = schemas
        .iter()
        .filter(|schema| !schema.applies_to.is_empty())
        .map(|schema| {
            let path = format!("{schemas_at}/{}", schema.path);
            (path, json!(schema.applies_to))
        })
        .collect();
    let wanted = format!("{:#}\n", json!({ KEY: mappings }));
    let verbose = mode == Mode::Create;

    let path = folder.join(".vscode").join("settings.json");
    match fs::read_to_string(&path) {
        Ok(existing) if is_ours(&existing, schemas_at) => {
            if existing != wanted {
                fs::write(&path, &wanted)?;
                if verbose {
                    say!("Updated {}", path.display());
                }
            } else if verbose {
                say!("{} already maps the schemas.", path.display());
            }
        }
        Ok(existing) if maps_all(&existing, &mappings) => {
            if verbose {
                say!("{} already maps the schemas.", path.display());
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if !verbose {
                return Ok(());
            }
            fs::create_dir_all(folder.join(".vscode"))?;
            // Never replaces a file that appeared since it was looked for.
            fs::File::create_new(&path)?.write_all(wanted.as_bytes())?;
            say!("Created {}", path.display());
        }
        // Someone else's settings, or a file that cannot be read as text.
        Ok(_) | Err(_) => {
            // Without the outer braces, ready to paste into the object.
            let inner = wanted.trim_end();
            let inner = inner
                .strip_prefix('{')
                .and_then(|s| s.strip_suffix('}'))
                .unwrap_or(inner);
            say!(
                "{} was left unchanged. Add these mappings to it:{}",
                path.display(),
                inner.trim_end()
            );
        }
    }
    if verbose {
        say!(
            "For drop-downs, install the Red Hat YAML extension and open {} itself in VS Code.",
            folder.display()
        );
    }
    Ok(())
}

/// Whether the settings are strict JSON that holds only mappings to our schemas, so that a rewrite
/// loses nothing of the user's.
fn is_ours(settings: &str, schemas_at: &str) -> bool {
    let Ok(Value::Object(settings)) = serde_json::from_str(settings) else {
        return false;
    };
    let ours = format!("{schemas_at}/");
    settings.len() == 1
        && settings
            .get(KEY)
            .and_then(Value::as_object)
            .is_some_and(|mappings| mappings.keys().all(|path| path.starts_with(&ours)))
}

/// Whether the settings already associate every file with its schema.
fn maps_all(settings: &str, wanted: &Map<String, Value>) -> bool {
    let Ok(settings) = serde_json::from_str::<Value>(&plain_json(settings)) else {
        return false;
    };
    let Some(present) = settings.get(KEY).and_then(Value::as_object) else {
        return false;
    };
    let trim = |path: &str| path.trim_start_matches("./").to_string();
    wanted.iter().all(|(schema, files)| {
        let Some((_, value)) = present.iter().find(|(key, _)| trim(key) == *schema) else {
            return false;
        };
        let has = |file: &Value| match value {
            Value::Array(values) => values.contains(file),
            single => single == file,
        };
        files.as_array().is_some_and(|files| files.iter().all(has))
    })
}

/// Removes the comments and extra commas at the ends of lists that VS Code allows in settings.
fn plain_json(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    while let Some(c) = chars.next() {
        if in_string {
            out.push(c);
            match c {
                '\\' => out.extend(chars.next()),
                '"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match (c, chars.peek()) {
            ('/', Some('/')) => while chars.next_if(|&c| c != '\n').is_some() {},
            ('/', Some('*')) => {
                chars.next();
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            ('}' | ']', _) => {
                let end = out.trim_end().len();
                if out[..end].ends_with(',') {
                    out.remove(end - 1);
                }
                out.push(c);
            }
            _ => {
                in_string = c == '"';
                out.push(c);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owns_only_plain_settings_that_map_our_schemas() {
        let ours = r#"{ "yaml.schemas": { ".mcb/schema/a.json": ["a.yaml"] } }"#;
        assert!(is_ours(ours, ".mcb/schema"));
        for theirs in [
            r#"{ "yaml.schemas": { ".mcb/schema/a.json": [] }, "editor.tabSize": 2 }"#,
            r#"{ "yaml.schemas": { "other.json": ["a.yaml"] } }"#,
            r#"{ "yaml.schemas": {} } // mine"#,
            r#"{ "yaml.schemas": [] }"#,
            "{}",
            "",
        ] {
            assert!(!is_ours(theirs, ".mcb/schema"), "{theirs}");
        }
    }

    #[test]
    fn reads_settings_with_comments_and_trailing_commas() {
        let settings = r#"{
            // a comment
            "editor.rulers": [80,],
            /* another */
            "yaml.schemas": { "./a.json": "x//y.yaml", },
        }"#;
        let wanted = json!({ "a.json": ["x//y.yaml"] });
        assert!(maps_all(settings, wanted.as_object().unwrap()));
        let other = json!({ "a.json": ["z.yaml"] });
        assert!(!maps_all(settings, other.as_object().unwrap()));
    }
}
