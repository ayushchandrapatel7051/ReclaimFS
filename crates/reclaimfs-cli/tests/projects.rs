//! Runs `reclaimfs projects` on a small Cargo project, and checks how the commands that scan follow
//! the settings. What is shared with `scan`, Ctrl-C for example, is tested with `scan`.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs::File;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Output;

use common::{Fixture, reclaimfs, stderr};
use serde_json::Value;

const MIB: usize = 1024 * 1024;

/// A Cargo project with build output, and a folder for the settings next to what is scanned.
struct Sample {
    fixture: Fixture,
}

impl Sample {
    fn new(name: &str) -> Self {
        let fixture = Fixture::new(name);
        fixture.directory("data/cli-tool/target/debug");
        fixture.file("data/cli-tool/Cargo.toml", 1);
        fixture.file("data/cli-tool/Cargo.lock", 1);
        fixture.file("data/cli-tool/target/.rustc_info.json", 1);
        fixture.file("data/cli-tool/target/debug/cli-tool", MIB);
        Self { fixture }
    }

    fn data(&self) -> PathBuf {
        self.fixture.path().join("data")
    }

    fn settings_file(&self) -> PathBuf {
        self.fixture.path().join("config/reclaimfs/config.toml")
    }

    fn settings(&self, text: &str) {
        self.fixture.directory("config/reclaimfs");
        let mut file = File::create_new(self.settings_file()).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn run(&self, command: &str, path: &Path, arguments: &[&str]) -> Output {
        reclaimfs()
            .env("XDG_CONFIG_HOME", self.fixture.path().join("config"))
            .arg(command)
            .arg(path)
            .args(arguments)
            .output()
            .unwrap()
    }

    fn projects(&self, arguments: &[&str]) -> Output {
        self.run("projects", &self.data(), arguments)
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

/// The findings of all projects and those without one.
fn findings(value: &Value) -> Vec<&Value> {
    let in_projects = value["projects"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|project| project["findings"].as_array().unwrap());
    in_projects
        .chain(value["findings"].as_array().unwrap())
        .collect()
}

#[test]
fn build_output_is_found_and_nothing_is_changed() {
    let sample = Sample::new("projects-found");
    let output = sample.projects(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    let text = stdout(&output);
    assert!(text.contains("Rust build output  "), "{text}");
    assert!(text.contains(" can be freed at low risk, "), "{text}");
    assert!(!text.contains("left out"), "{text}");

    let value = json(&sample.projects(&["--json", "--threads", "1"]));
    assert_eq!(value["root"], sample.data().to_str().unwrap());
    assert_eq!(value["excludedCount"], 0);
    let found = findings(&value);
    assert_eq!(found.len(), 1, "{value}");
    let target = sample.data().join("cli-tool/target");
    assert_eq!(found[0]["path"], target.to_str().unwrap());
    assert_eq!(found[0]["risk"], "low");
    assert_eq!(found[0]["restoration"]["command"], "cargo build");
    assert_eq!(found[0]["cleanup"], "cargo clean");
    assert!(target.join("debug/cli-tool").exists());

    let totals = stdout(&sample.projects(&["--top", "0"]));
    assert_eq!(totals.lines().count(), 2, "{totals}");
}

#[test]
fn every_command_that_scans_leaves_out_what_the_settings_say() {
    let sample = Sample::new("projects-excluded");
    sample.settings("exclude = [\"target\"]\n");
    let line = format!(
        "1 file or folder was left out, as set in {}.\n",
        sample.settings_file().display()
    );
    for command in ["scan", "large", "projects"] {
        let output = sample.run(command, &sample.data(), &[]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let text = stdout(&output);
        assert!(text.ends_with(&line), "{command}: {text}");

        let value = json(&sample.run(command, &sample.data(), &["--json"]));
        assert_eq!(value["excludedCount"], 1, "{command}: {value}");
    }
    let text = stdout(&sample.projects(&[]));
    assert!(!text.contains("Rust build output"), "{text}");
}

#[test]
fn a_broken_settings_file_ends_the_command_before_the_scan() {
    let sample = Sample::new("projects-broken-settings");
    sample.settings("exclud = [\"target\"]\n");
    for command in ["scan", "large", "projects"] {
        let output = sample.run(command, &sample.data(), &[]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert_eq!(stdout(&output), "");
        let message = stderr(&output);
        let start = format!(
            "reclaimfs: {} is not valid: ",
            sample.settings_file().display()
        );
        assert!(message.starts_with(&start), "{message}");
    }
}

#[test]
fn nothing_in_a_kept_folder_is_suggested_for_removal() {
    let sample = Sample::new("projects-kept");
    let project = sample.data().join("cli-tool");
    sample.settings(&format!("keep = [\"{}\"]\n", project.display()));
    let output = sample.projects(&["--json"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let value = json(&output);
    let found = findings(&value);
    assert_eq!(found.len(), 1, "{value}");
    assert_eq!(found[0]["risk"], "protected");
    assert_eq!(value["lowRisk"]["bytes"], 0);
    assert_eq!(value["reclaimable"]["bytes"], 0);
    assert!(stdout(&sample.projects(&[])).contains("  protected  Rust build output  "));
}

#[test]
fn help_says_what_is_looked_for_and_that_nothing_changes() {
    let output = reclaimfs().args(["projects", "--help"]).output().unwrap();
    let help = stdout(&output);
    for part in [
        "caches of developer tools",
        "Nothing is changed.",
        "[default: 20]",
        "  130  The scan was cancelled",
    ] {
        assert!(help.contains(part), "{help}");
    }
}
