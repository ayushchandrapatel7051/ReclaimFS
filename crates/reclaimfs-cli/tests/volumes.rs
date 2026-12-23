//! Runs the real binary against the volumes of the machine the tests run on.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

#[allow(dead_code, reason = "no test here needs a tree of files")]
mod common;

use std::collections::BTreeSet;
use std::io;
use std::process::{Command, Stdio};

use common::stderr;
use serde_json::Value;

fn reclaimfs(arguments: &[&str]) -> Command {
    let mut command = common::reclaimfs();
    command.args(arguments);
    command
}

fn volumes_as_json() -> Vec<Value> {
    let output = reclaimfs(&["volumes", "--json"]).output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    serde_json::from_slice(&output.stdout).unwrap()
}

fn fields(object: &Value) -> BTreeSet<&str> {
    let object = object.as_object().unwrap();
    object.keys().map(String::as_str).collect()
}

/// One column of what `df` says about the filesystem that holds `path`.
fn df(column: &str, path: &str) -> String {
    let output = Command::new("df")
        .args(["-B1", &format!("--output={column}"), "--", path])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines().nth(1).unwrap().trim().to_owned()
}

#[test]
fn agrees_with_df() {
    let volumes = volumes_as_json();

    // The root filesystem is on a disk, except in containers and live systems.
    let root = df("source", "/");
    if root.starts_with("/dev/") && !root.starts_with("/dev/loop") {
        let listed = volumes.iter().any(|volume| volume["device"] == *root);
        assert!(listed, "{root} is missing");
    }

    // Used and available space can change between the two commands. The total does not.
    for volume in &volumes {
        let total = df("size", volume["mountPoint"].as_str().unwrap());
        let capacity = &volume["capacity"];
        if !capacity.is_null() {
            assert_eq!(capacity["totalBytes"].to_string(), total, "{volume}");
        }
    }
}

#[test]
fn json_has_the_documented_fields_and_the_sizes_add_up() {
    for volume in &volumes_as_json() {
        let documented = BTreeSet::from([
            "mountPoint",
            "device",
            "fileSystem",
            "readOnly",
            "capacity",
            "problem",
        ]);
        assert_eq!(fields(volume), documented);
        assert!(volume["mountPoint"].as_str().unwrap().starts_with('/'));
        assert!(volume["readOnly"].is_boolean());

        // Either the size is known, or the reason why it is not.
        let capacity = &volume["capacity"];
        if capacity.is_null() {
            assert!(volume["problem"].is_string(), "{volume}");
            continue;
        }
        assert!(volume["problem"].is_null(), "{volume}");
        let documented =
            BTreeSet::from(["totalBytes", "usedBytes", "availableBytes", "reservedBytes"]);
        assert_eq!(fields(capacity), documented);
        let bytes = |field: &str| capacity[field].as_u64().unwrap();
        assert_eq!(
            bytes("totalBytes"),
            bytes("usedBytes") + bytes("availableBytes") + bytes("reservedBytes"),
        );
    }
}

#[test]
fn table_is_the_default() {
    let output = reclaimfs(&["volumes"]).output().unwrap();
    assert!(output.status.success(), "{}", stderr(&output));

    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("DEVICE") || text == "No mounted volumes found.\n");
}

#[test]
fn a_closed_pipe_is_not_an_error() {
    for arguments in [&["volumes"][..], &["volumes", "--json"]] {
        let (reader, writer) = io::pipe().unwrap();
        // With the reader gone before the start, every write fails with EPIPE.
        drop(reader);
        let output = reclaimfs(arguments).stdout(writer).output().unwrap();
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
    }
}

#[test]
fn output_that_cannot_be_written_exits_with_1() {
    // Every write to /dev/full fails because the device is always full.
    let mut shell = Command::new("sh");
    shell
        .args(["-c", r#"exec "$0" volumes >/dev/full"#])
        .arg(env!("CARGO_BIN_EXE_reclaimfs"))
        .stdout(Stdio::null());
    let output = common::isolate(&mut shell, &common::no_home())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(
        stderr(&output).starts_with("reclaimfs: could not write the output: "),
        "{}",
        stderr(&output),
    );
}

#[test]
fn invalid_arguments_exit_with_2() {
    for arguments in [
        &[][..],
        &["no-such-command"],
        &["volumes", "--no-such-flag"],
    ] {
        let output = reclaimfs(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    }
}
