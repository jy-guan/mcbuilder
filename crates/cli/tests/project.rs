//! The `validate` and `schema` commands, run on copies of the Tower example.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn mcb(command: &str, folder: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mcb"))
        .arg(command)
        .arg(folder)
        .output()
        .unwrap()
}

/// A copy of Tower in a folder that is removed afterwards.
struct Project(PathBuf);

impl Project {
    fn new(name: &str) -> Self {
        let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        let _ = fs::remove_dir_all(&root);
        let tower = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/tower");
        for folder in ["", "graphs"] {
            fs::create_dir_all(root.join(folder)).unwrap();
            for entry in fs::read_dir(tower.join(folder)).unwrap() {
                let entry = entry.unwrap();
                if entry.file_type().unwrap().is_file() {
                    fs::copy(entry.path(), root.join(folder).join(entry.file_name())).unwrap();
                }
            }
        }
        Self(root)
    }

    fn edit(&self, file: &str, from: &str, to: &str) {
        let path = self.0.join(file);
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        fs::write(path, text.replacen(from, to, 1)).unwrap();
    }

    fn mcb(&self, command: &str) -> Output {
        mcb(command, &self.0)
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.0.join(file)).unwrap()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn validate_reports_success_and_creates_nothing() {
    let project = Project::new("valid");
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(text(&output.stdout).starts_with("Tower: valid (3 graphs, 5 items, 1 status,"));
    assert!(output.stderr.is_empty());
    assert!(!project.0.join(".mcb").exists());
    assert!(!project.0.join(".vscode").exists());
}

#[test]
fn schema_writes_schemas_and_settings() {
    let project = Project::new("created");
    assert_eq!(project.mcb("schema").status.code(), Some(0));
    assert!(project.0.join(".mcb/schema/items.schema.json").is_file());
    let settings: serde_json::Value =
        serde_json::from_str(&project.read(".vscode/settings.json")).unwrap();
    for (schema, files) in settings["yaml.schemas"].as_object().unwrap() {
        assert!(project.0.join(schema).is_file(), "{schema}");
        assert!(project.0.join(files[0].as_str().unwrap()).is_file());
    }
    assert_eq!(settings["yaml.schemas"].as_object().unwrap().len(), 9);
}

#[test]
fn validate_lists_every_error_and_writes_nothing() {
    let project = Project::new("broken");
    project.edit("graphs/climb.yaml", "next: at_top", "next: at_topp");
    project.edit("items.yaml", "event: strike", "event: strik");
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    let errors = text(&output.stderr);
    assert!(errors.contains("items.yaml: whetstone.modifiers[0].event: "));
    assert!(errors.contains("graphs/climb.yaml: nodes.reward.next: "));
    assert!(errors.ends_with("2 errors\n"), "{errors}");
    assert!(!project.0.join(".mcb").exists());
    assert!(!project.0.join(".vscode").exists());
}

#[test]
fn a_missing_project_fails() {
    let project = Project::new("missing");
    let output = mcb("validate", &project.0.join("nowhere"));
    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).starts_with("project.yaml: cannot read the file: "));
}

#[test]
fn a_project_with_the_old_main_file_says_to_rename_it() {
    let project = Project::new("old_name");
    fs::rename(project.0.join("project.yaml"), project.0.join("game.yaml")).unwrap();
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        text(&output.stderr),
        "game.yaml: the main file is now called project.yaml: rename game.yaml to project.yaml\n\
         1 error\n"
    );
}

#[test]
fn schema_works_despite_validation_errors() {
    let project = Project::new("half_edited");
    project.edit("graphs/climb.yaml", "next: at_top", "next: at_topp");
    let output = project.mcb("schema");

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(text(&output.stderr).contains("1 error;"));
    assert!(project.0.join(".mcb/schema/project.schema.json").is_file());
}

#[test]
fn schema_needs_readable_files() {
    let project = Project::new("unreadable");
    fs::remove_file(project.0.join("state.yaml")).unwrap();
    let output = project.mcb("schema");

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("state.yaml: cannot read the file"));
    assert!(!project.0.join(".mcb").exists());
}

#[test]
fn existing_settings_are_not_overwritten() {
    let project = Project::new("settings");
    fs::create_dir(project.0.join(".vscode")).unwrap();
    let mine = "{\n  // mine\n  \"editor.tabSize\": 2,\n}\n";
    fs::write(project.0.join(".vscode/settings.json"), mine).unwrap();

    let output = project.mcb("schema");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(project.read(".vscode/settings.json"), mine);
    let printed = text(&output.stdout);
    assert!(printed.contains("left unchanged"), "{printed}");
    assert!(printed.contains("\"yaml.schemas\""), "{printed}");
}

#[test]
fn removed_graphs_lose_their_schemas_and_output_is_stable() {
    let project = Project::new("removed");
    assert!(project.mcb("schema").status.success());
    let before = project.read(".mcb/schema/graph/graphs/climb.yaml.schema.json");
    assert!(project.mcb("schema").status.success());
    assert_eq!(
        before,
        project.read(".mcb/schema/graph/graphs/climb.yaml.schema.json")
    );

    project.edit("project.yaml", ", graphs/shop.yaml", "");
    assert!(project.mcb("schema").status.success());
    assert!(
        !project
            .0
            .join(".mcb/schema/graph/graphs/shop.yaml.schema.json")
            .exists()
    );
}

const ITEMS_SCHEMA: &str = ".mcb/schema/items.schema.json";
const SETTINGS: &str = ".vscode/settings.json";

#[test]
fn validate_refreshes_existing_schemas_despite_errors() {
    let project = Project::new("refresh");
    assert!(project.mcb("schema").status.success());
    project.edit("project.yaml", "fight_end]", "fight_end, new_event]");
    project.edit("graphs/climb.yaml", "next: at_top", "next: at_topp");
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "{}", text(&output.stdout));
    assert!(project.read(ITEMS_SCHEMA).contains("new_event"));
}

#[test]
fn validate_refreshes_quietly_and_does_not_create_settings() {
    let project = Project::new("quiet");
    assert!(project.mcb("schema").status.success());
    fs::remove_dir_all(project.0.join(".vscode")).unwrap();
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(text(&output.stdout).lines().count(), 1);
    assert!(!project.0.join(".vscode").exists());
}

#[test]
fn a_failed_refresh_is_a_failure() {
    let project = Project::new("unwritable");
    assert!(project.mcb("schema").status.success());
    // A folder where a schema file belongs cannot be written over.
    fs::remove_file(project.0.join(ITEMS_SCHEMA)).unwrap();
    fs::create_dir(project.0.join(ITEMS_SCHEMA)).unwrap();
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(1));
    assert!(text(&output.stderr).contains("cannot write the schemas"));
}

/// Adds a fourth graph, which needs its own mapping.
fn add_graph(project: &Project) {
    project.edit(
        "project.yaml",
        "graphs/shop.yaml]",
        "graphs/shop.yaml, graphs/rest.yaml]",
    );
    let graph = "id: rest\nentry: done\nnodes:\n  done: { type: end }\n";
    fs::write(project.0.join("graphs/rest.yaml"), graph).unwrap();
}

#[test]
fn our_own_settings_follow_new_graphs() {
    for command in ["schema", "validate"] {
        let project = Project::new(&format!("own_settings_{command}"));
        assert!(project.mcb("schema").status.success());
        add_graph(&project);
        let output = project.mcb(command);

        assert!(output.status.success());
        assert!(project.read(SETTINGS).contains("graphs/rest.yaml"));
        assert!(!text(&output.stdout).contains("left unchanged"));
    }
}

#[test]
fn settings_with_anything_else_in_them_are_left_alone() {
    let project = Project::new("edited_settings");
    assert!(project.mcb("schema").status.success());
    let mine = project
        .read(SETTINGS)
        .replacen('{', "{\n  \"editor.tabSize\": 2,", 1);
    fs::write(project.0.join(SETTINGS), &mine).unwrap();

    // Nothing to say while every file is still mapped.
    let output = project.mcb("validate");
    assert_eq!(text(&output.stdout).lines().count(), 1);

    add_graph(&project);
    let output = project.mcb("validate");
    assert!(output.status.success());
    assert!(text(&output.stdout).contains("left unchanged"));
    assert!(text(&output.stdout).contains("graphs/rest.yaml"));
    assert_eq!(project.read(SETTINGS), mine);
}

#[test]
fn validate_reports_formula_errors() {
    let project = Project::new("formula");
    project.edit("graphs/climb.yaml", "\"floor == 5\"", "\"flor == 5\"");
    let output = project.mcb("validate");

    assert_eq!(output.status.code(), Some(1));
    let errors = text(&output.stderr);
    assert!(
        errors
            .starts_with("graphs/climb.yaml: nodes.at_top.cases[0].if: no variable called 'flor'"),
        "{errors}"
    );
    assert!(errors.ends_with("1 error\n"), "{errors}");
}
