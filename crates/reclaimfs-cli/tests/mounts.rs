//! Mount points inside the scanned tree. `bwrap` builds them without root, and they exist only for
//! the processes inside it.
//!
//! GNU `du` in the same sandbox says what the right numbers are.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::{Command, Output};

use common::{Fixture, stderr};
use serde_json::Value;

const MIB: usize = 1024 * 1024;

/// Runs a command in a sandbox with additional mounts.
fn bwrap(mounts: &[&OsStr], command: &[&OsStr]) -> Output {
    let output = Command::new("bwrap")
        .args(["--dev-bind", "/", "/"])
        .args(mounts)
        .arg("--")
        .args(command)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    output
}

/// The command for GNU `du`, which some distributions install as `gnudu`, up to the path.
fn du_command<'a>(arguments: &[&'a OsStr], tree: &'a Path) -> Vec<&'a OsStr> {
    let du = if Command::new("gnudu").arg("--version").output().is_ok() {
        "gnudu"
    } else {
        "du"
    };
    let mut command: Vec<&OsStr> = vec![du.as_ref(), "-s".as_ref(), "-B1".as_ref()];
    command.extend(arguments);
    command.push(tree.as_os_str());
    command
}

/// The number at the start of what `du -s` printed.
fn total(output: &Output) -> u64 {
    let text = String::from_utf8_lossy(&output.stdout);
    text.split_whitespace().next().unwrap().parse().unwrap()
}

fn du(mounts: &[&OsStr], tree: &Path, arguments: &[&OsStr]) -> u64 {
    total(&bwrap(mounts, &du_command(arguments, tree)))
}

/// `du -x`, leaving out what is mounted at `excluded`.
fn reference(mounts: &[&OsStr], tree: &Path, excluded: &Path, apparent: bool) -> u64 {
    let mut exclude = OsString::from("--exclude=");
    exclude.push(excluded);
    let mut arguments: Vec<&OsStr> = vec!["-x".as_ref(), &exclude];
    if apparent {
        arguments.push("--apparent-size".as_ref());
    }
    du(mounts, tree, &arguments)
}

/// The entry of the report's largest ones that has this name.
fn entry<'a>(report: &'a Value, name: &str) -> &'a Value {
    let largest = report["largest"].as_array().unwrap();
    largest.iter().find(|entry| entry["name"] == name).unwrap()
}

/// Scans `tree` inside the sandbox and compares the totals with `du`. `mount_point` must be directly
/// inside the tree.
fn scan_matches_du(mounts: &[&OsStr], tree: &Path, mount_point: &Path) -> Value {
    let output = bwrap(
        mounts,
        &[
            env!("CARGO_BIN_EXE_reclaimfs").as_ref(),
            "scan".as_ref(),
            "--json".as_ref(),
            tree.as_os_str(),
        ],
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["allocatedBytes"],
        reference(mounts, tree, mount_point, false),
    );
    assert_eq!(
        report["apparentBytes"],
        reference(mounts, tree, mount_point, true),
    );

    let name = mount_point.file_name().unwrap().to_str().unwrap();
    let mounted = entry(&report, name);
    assert_eq!(mounted["boundary"], "mountPoint", "{report}");
    assert_eq!(mounted["allocatedBytes"], 0);
    report
}

#[test]
#[ignore = "needs bwrap"]
fn bind_mount() {
    let fixture = Fixture::new("bind-mount");
    let source = fixture.directory("data");
    fixture.file("data/file", MIB);
    let mount_point = fixture.directory("data-again");
    let mounts = [
        "--bind".as_ref(),
        source.as_os_str(),
        mount_point.as_os_str(),
    ];

    let report = scan_matches_du(&mounts, fixture.path(), &mount_point);

    assert_eq!(report["fileCount"], 1);
    // The device number is the same on both sides, so `du -x` alone enters the mount.
    let plain = du(&mounts, fixture.path(), &["-x".as_ref()]);
    let without = reference(&mounts, fixture.path(), &mount_point, false);
    assert!(plain >= without + MIB as u64, "{plain} {without}");
}

#[test]
#[ignore = "needs bwrap"]
fn other_filesystem() {
    let fixture = Fixture::new("other-filesystem");
    fixture.file("file", 4096);
    let mount_point = fixture.directory("tmp");
    let mounts = ["--tmpfs".as_ref(), mount_point.as_os_str()];
    // The tmpfs exists only inside one sandbox, so every command there first puts a file on it.
    let fill = r#"head -c 1048576 /dev/zero >"$0/file" && exec "$@""#;
    let filled = |command: &[&OsStr]| {
        let mut all: Vec<&OsStr> = vec![
            "sh".as_ref(),
            "-c".as_ref(),
            fill.as_ref(),
            mount_point.as_os_str(),
        ];
        all.extend(command);
        bwrap(&mounts, &all)
    };
    let du_total = |arguments: &[&str]| {
        let arguments: Vec<&OsStr> = arguments.iter().map(OsStr::new).collect();
        total(&filled(&du_command(&arguments, fixture.path())))
    };

    let output = filled(&[
        env!("CARGO_BIN_EXE_reclaimfs").as_ref(),
        "scan".as_ref(),
        "--json".as_ref(),
        fixture.path().as_os_str(),
    ]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();

    assert_eq!(report["allocatedBytes"], du_total(&["-x"]));
    assert_eq!(
        report["apparentBytes"],
        du_total(&["-x", "--apparent-size"])
    );
    assert_eq!(report["fileCount"], 1);
    assert_eq!(entry(&report, "tmp")["boundary"], "mountPoint", "{report}");
    assert!(du_total(&[]) >= du_total(&["-x"]) + MIB as u64);
}

#[test]
#[ignore = "needs bwrap"]
fn a_file_mounted_over_another() {
    let outside = Fixture::new("file-mount-source");
    let source = outside.file("large", MIB);
    let fixture = Fixture::new("file-mount");
    fixture.file("file", 4096);
    let mount_point = fixture.file("covered", 1);
    let mounts = [
        "--bind".as_ref(),
        source.as_os_str(),
        mount_point.as_os_str(),
    ];

    let report = scan_matches_du(&mounts, fixture.path(), &mount_point);

    assert_eq!(report["fileCount"], 1);
    let plain = du(&mounts, fixture.path(), &["-x".as_ref()]);
    let without = reference(&mounts, fixture.path(), &mount_point, false);
    assert!(plain >= without + MIB as u64, "{plain} {without}");
}
