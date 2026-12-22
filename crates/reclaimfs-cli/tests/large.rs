//! Runs `reclaimfs large` on small trees. What it shares with `scan`, Ctrl-C for example, is tested
//! with `scan`.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::collections::BTreeSet;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;
use std::process::{Command, Output};

use common::{Fixture, stderr};
use serde_json::Value;

const MIB: usize = 1024 * 1024;

fn large(path: &Path, arguments: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_reclaimfs"))
        .arg("large")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn json(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap()
}

fn blocks(path: &Path) -> u64 {
    fs::symlink_metadata(path).unwrap().blocks() * 512
}

/// Two files of 1 MiB or more at different depths, one of them with a second name, and a small one.
fn tree(name: &str) -> Fixture {
    let tree = Fixture::new(name);
    tree.directory("ml-lab/models");
    tree.file("ml-lab/models/weights.bin", 3 * MIB);
    tree.file("video.mp4", 2 * MIB);
    tree.file("notes.txt", 1);
    fs::hard_link(
        tree.path().join("video.mp4"),
        tree.path().join("ml-lab/video-link.mp4"),
    )
    .unwrap();
    tree
}

#[test]
fn table_lists_files_from_the_minimum_size_on() {
    let tree = tree("large-table");
    let output = large(tree.path(), &["--min-size", "1M"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");

    let text = stdout(&output);
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].ends_with("SIZE  PATH"), "{text}");
    let weights = tree.path().join("ml-lab/models/weights.bin");
    assert!(
        lines[1].ends_with(&format!("  {}", weights.display())),
        "{text}"
    );
    assert!(lines[2].ends_with(" (hard-linked)"), "{text}");
    assert_eq!(lines[3], "", "{text}");
    assert!(
        lines[4].starts_with("2 files of 1.0 MiB or more use "),
        "{text}"
    );

    let first = stdout(&large(tree.path(), &["--min-size", "1M", "--top", "1"]));
    assert_eq!(first.lines().nth(2), Some("and 1 more file"), "{first}");
}

#[test]
fn the_default_minimum_is_100_mib_and_top_0_prints_only_the_total() {
    let tree = tree("large-defaults");
    assert_eq!(
        stdout(&large(tree.path(), &[])),
        "No file uses 100.0 MiB or more.\n"
    );
    let total = stdout(&large(tree.path(), &["--min-size", "1M", "--top", "0"]));
    assert_eq!(total.lines().count(), 1, "{total}");
    assert!(total.starts_with("2 files of "), "{total}");
}

#[test]
fn json_has_the_documented_fields_and_exact_byte_counts() {
    let tree = tree("large-json");
    let output = large(tree.path(), &["--json", "--min-size", "1MiB", "--top", "1"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let found = json(&output);
    let fields = |value: &Value| -> BTreeSet<String> {
        value.as_object().unwrap().keys().cloned().collect()
    };
    let named = |names: &[&str]| -> BTreeSet<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    };

    assert_eq!(
        fields(&found),
        named(&[
            "root",
            "minBytes",
            "complete",
            "unreadableCount",
            "count",
            "allocatedBytes",
            "files",
        ])
    );
    let weights = tree.path().join("ml-lab/models/weights.bin");
    assert_eq!(found["root"], tree.path().to_str().unwrap());
    assert_eq!(found["minBytes"], MIB);
    assert_eq!(found["complete"], true);
    assert_eq!(found["unreadableCount"], 0);
    assert_eq!(found["count"], 2);
    assert_eq!(
        found["allocatedBytes"],
        blocks(&weights) + blocks(&tree.path().join("video.mp4"))
    );

    let files = found["files"].as_array().unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(
        fields(&files[0]),
        named(&[
            "path",
            "allocatedBytes",
            "apparentBytes",
            "modified",
            "hardLinked",
        ])
    );
    assert_eq!(files[0]["path"], weights.to_str().unwrap());
    assert_eq!(files[0]["allocatedBytes"], blocks(&weights));
    assert_eq!(files[0]["apparentBytes"], 3 * MIB);
    assert_eq!(
        files[0]["modified"],
        fs::metadata(&weights).unwrap().mtime()
    );
    assert_eq!(files[0]["hardLinked"], false);
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "locks and unlocks a directory of this test's own fixture"
)]
fn an_unreadable_directory_exits_with_3() {
    let tree = tree("large-unreadable");
    let locked = tree.directory("locked");
    fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();
    let may_read_anyway = fs::read_dir(&locked).is_ok();

    let table = large(tree.path(), &["--min-size", "1M"]);
    let as_json = large(tree.path(), &["--min-size", "1M", "--json"]);
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let closed_pipe = Command::new(env!("CARGO_BIN_EXE_reclaimfs"))
        .arg("large")
        .arg(tree.path())
        .stdout(writer)
        .output()
        .unwrap();
    // Before any assertion, so that the fixture can be removed even if one fails.
    fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();
    assert!(!may_read_anyway, "this test cannot run as root");

    for output in [&table, &as_json, &closed_pipe] {
        assert_eq!(output.status.code(), Some(3), "{}", stderr(output));
        assert!(
            stderr(output).contains(&format!("  {}: Permission denied", locked.display())),
            "{}",
            stderr(output)
        );
    }
    assert!(
        stdout(&table).contains("\nAt least 2 files of 1.0 MiB or more use at least "),
        "{}",
        stdout(&table)
    );
    assert_eq!(json(&as_json)["complete"], false);
    assert_eq!(json(&as_json)["unreadableCount"], 1);
}

#[test]
fn a_missing_path_exits_with_1() {
    let tree = Fixture::new("large-missing");
    let output = large(&tree.path().join("missing"), &[]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(stdout(&output), "");
}

#[test]
fn a_size_that_cannot_be_read_exits_with_2_and_shows_an_example() {
    for size in ["big", "-1M", "1.5", "99999999999999999999T", ""] {
        let output = large(Path::new("."), &["--min-size", size]);
        assert_eq!(output.status.code(), Some(2), "{size:?}");
        assert!(
            stderr(&output).contains("such as 500"),
            "{}",
            stderr(&output)
        );
    }
}

#[test]
fn help_explains_the_sizes_and_lists_the_exit_codes() {
    let help = stdout(&large(Path::new("--help"), &[]));
    for part in [
        "powers of 1024",
        "[default: 100M]",
        "  3  The scan finished",
    ] {
        assert!(help.contains(part), "{help}");
    }
}
