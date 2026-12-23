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
use serde_json::{Value, json};

const MIB: usize = 1024 * 1024;

/// Runs a command in a sandbox with additional mounts.
fn bwrap(mounts: &[&OsStr], command: &[&OsStr]) -> Output {
    let mut bwrap = Command::new("bwrap");
    bwrap
        .args(["--dev-bind", "/", "/"])
        .args(mounts)
        .arg("--")
        .args(command)
        .env("LC_ALL", "C");
    let output = common::isolate(&mut bwrap, &common::no_home())
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    output
}

/// The GNU version of a tool, which some distributions install with `gnu` in front of its name.
fn gnu(tool: &'static str, renamed: &'static str) -> &'static str {
    if Command::new(renamed).arg("--version").output().is_ok() {
        renamed
    } else {
        tool
    }
}

/// The command for GNU `du`, up to the path.
fn du_command<'a>(arguments: &[&'a OsStr], tree: &'a Path) -> Vec<&'a OsStr> {
    let du = gnu("du", "gnudu");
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

/// What the mount table of the sandbox says is mounted at `path`, in the shape of the report.
fn mounted_at(mounts: &[&OsStr], path: &Path) -> Value {
    let output = bwrap(mounts, &["cat".as_ref(), "/proc/self/mountinfo".as_ref()]);
    let table = String::from_utf8_lossy(&output.stdout);
    // The last line for a path is the mount that covers the others.
    let line = table
        .lines()
        .rfind(|line| line.split(' ').nth(4).map(Path::new) == Some(path))
        .unwrap();
    let (_, file_system) = line.split_once(" - ").unwrap();
    let mut fields = file_system.split(' ');
    let file_system = fields.next().unwrap();
    let device = fields.next().unwrap();
    json!({ "device": device, "fileSystem": file_system })
}

/// Scans `path` inside the sandbox.
fn scan(mounts: &[&OsStr], path: &Path) -> Value {
    let output = bwrap(
        mounts,
        &[
            env!("CARGO_BIN_EXE_reclaimfs").as_ref(),
            "scan".as_ref(),
            "--json".as_ref(),
            path.as_os_str(),
        ],
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Scans `tree` inside the sandbox and compares the totals with `du`. `mount_point` must be directly
/// inside the tree.
fn scan_matches_du(mounts: &[&OsStr], tree: &Path, mount_point: &Path) -> Value {
    let report = scan(mounts, tree);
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
    assert_eq!(mounted["mounted"], mounted_at(mounts, mount_point));
    for other in report["largest"].as_array().unwrap() {
        if other["name"] != name {
            assert_eq!(other["mounted"], Value::Null, "{report}");
        }
    }
    // The fixtures are not a whole filesystem.
    assert_eq!(report["volume"], Value::Null);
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
    assert_eq!(
        entry(&report, "tmp")["mounted"],
        json!({ "device": "tmpfs", "fileSystem": "tmpfs" }),
    );
    assert_eq!(entry(&report, "file")["mounted"], Value::Null);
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

#[test]
#[ignore = "needs bwrap"]
fn the_last_of_two_mounts_is_the_one_that_is_named() {
    let fixture = Fixture::new("covered-mount");
    let source = fixture.directory("data");
    let mount_point = fixture.directory("twice");
    let mounts = [
        "--bind".as_ref(),
        source.as_os_str(),
        mount_point.as_os_str(),
        "--tmpfs".as_ref(),
        mount_point.as_os_str(),
    ];

    let report = scan_matches_du(&mounts, fixture.path(), &mount_point);

    assert_eq!(entry(&report, "twice")["mounted"]["fileSystem"], "tmpfs");
}

#[test]
#[ignore = "needs bwrap"]
fn a_whole_filesystem_shows_what_the_scan_did_not_find() {
    let fixture = Fixture::new("whole-filesystem");
    let mount_point = fixture.directory("disk");
    let folder = mount_point.join("folder");
    let mounts = ["--tmpfs".as_ref(), mount_point.as_os_str()];
    // One file that a scan finds, and one that is deleted while the shell still holds it open. Both
    // are on the tmpfs, which exists only inside the sandbox.
    let fill = r#"mkdir "$0/folder" &&
        head -c 1048576 /dev/zero >"$0/folder/file" &&
        head -c 2097152 /dev/zero >"$0/open" &&
        exec 3<"$0/open" && rm "$0/open" && exec "$@""#;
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
    let scan = |path: &Path| -> Value {
        let output = filled(&[
            env!("CARGO_BIN_EXE_reclaimfs").as_ref(),
            "scan".as_ref(),
            "--json".as_ref(),
            path.as_os_str(),
        ]);
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let used = filled(&[
        gnu("df", "gnudf").as_ref(),
        "-B1".as_ref(),
        "--output=used".as_ref(),
        mount_point.as_os_str(),
    ]);
    let used = String::from_utf8_lossy(&used.stdout);
    let used: u64 = used.lines().nth(1).unwrap().trim().parse().unwrap();

    let report = scan(&mount_point);

    let found = report["allocatedBytes"].as_u64().unwrap();
    assert_eq!(
        report["volume"],
        json!({ "usedBytes": used, "missingBytes": used - found }),
    );
    assert_eq!(found, MIB as u64);
    assert_eq!(used - found, 2 * MIB as u64);
    assert_eq!(scan(&folder)["volume"], Value::Null);
}

#[test]
#[ignore = "needs bwrap"]
fn a_part_of_a_filesystem_is_not_a_whole_volume() {
    let fixture = Fixture::new("part-mount");
    let source = fixture.directory("data");
    fixture.file("data/file", 4096);
    let mount_point = fixture.directory("data-again");
    let mounts = [
        "--bind".as_ref(),
        source.as_os_str(),
        mount_point.as_os_str(),
    ];

    let report = scan(&mounts, &mount_point);

    assert_eq!(report["fileCount"], 1);
    assert_eq!(report["volume"], Value::Null);
}
