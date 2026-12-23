//! Runs the real binary on small trees.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io::{self, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use common::{Fixture, reclaimfs, stderr};
use serde_json::Value;

const SIGINT: i32 = 2;
/// No step of the Ctrl-C tests takes anywhere near this long, unless something is wrong.
const PATIENCE: Duration = Duration::from_secs(30);

fn scan(path: &Path, arguments: &[&str]) -> Output {
    reclaimfs()
        .arg("scan")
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

/// What `du` counts too: the allocated bytes of the entry itself.
fn blocks(path: &Path) -> u64 {
    fs::symlink_metadata(path).unwrap().blocks() * 512
}

fn fields(object: &Value) -> BTreeSet<&str> {
    object
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect()
}

/// A directory, two files of different sizes and a symlink.
fn small_tree(name: &str) -> Fixture {
    let tree = Fixture::new(name);
    tree.directory("web-app");
    tree.file("web-app/bundle.js", 1024 * 1024);
    tree.file("model.bin", 256 * 1024);
    tree.file("notes.txt", 1);
    symlink("notes.txt", tree.path().join("link")).unwrap();
    tree
}

fn small_tree_bytes(tree: &Fixture) -> u64 {
    [
        "",
        "web-app",
        "web-app/bundle.js",
        "model.bin",
        "notes.txt",
        "link",
    ]
    .iter()
    .map(|name| blocks(&tree.path().join(name)))
    .sum()
}

/// The names in the order in which the table lists them.
fn names(table: &str) -> Vec<&str> {
    table
        .lines()
        .skip(1)
        .take_while(|line| !line.is_empty())
        .map(|line| line.split_once("%  ").unwrap().1)
        .collect()
}

#[test]
fn table_lists_the_largest_entries_first() {
    let tree = small_tree("table");
    let output = scan(tree.path(), &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");

    let table = stdout(&output);
    assert!(table.lines().next().unwrap().ends_with("SIZE  SHARE  NAME"));
    assert_eq!(
        names(&table),
        ["web-app/", "model.bin", "notes.txt", "link@"],
        "{table}",
    );
    let total = table.lines().last().unwrap();
    assert!(
        total.contains(" in 4 files and 2 directories, scanned in "),
        "{total}"
    );
}

#[test]
fn what_top_cuts_off_is_summed_without_the_scanned_directory() {
    let tree = Fixture::new("more");
    tree.file("large", 1024 * 1024);
    tree.file("small-1", 1);
    tree.file("small-2", 1);
    let small = blocks(&tree.path().join("small-1")) + blocks(&tree.path().join("small-2"));
    // The directory's own blocks would show up in the sum if they were counted as an item.
    assert!(blocks(tree.path()) > 0 && small < 1024 * 1024);

    let table = stdout(&scan(tree.path(), &["--top", "1"]));
    let rows: Vec<&str> = table.lines().collect();
    assert!(rows[1].ends_with("  large"), "{table}");
    let expected = format!("{}.0 KiB", small / 1024);
    assert_eq!(small % 1024, 0, "the block size is not a multiple of 1 KiB");
    assert!(rows[2].trim_start().starts_with(&expected), "{table}");
    assert!(rows[2].ends_with("  2 more items"), "{table}");
    assert_eq!(rows[3], "");
}

#[test]
fn top_0_prints_only_the_total() {
    let tree = small_tree("top-0");
    let output = scan(tree.path(), &["--top", "0"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));

    let text = stdout(&output);
    assert_eq!(text.lines().count(), 1, "{text}");
    assert!(text.contains(" in 4 files and 2 directories, "), "{text}");
}

#[test]
fn json_has_the_documented_fields_and_exact_byte_counts() {
    let tree = small_tree("json");
    let output = scan(tree.path(), &["--json", "--top", "2", "--threads", "256"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let report = json(&output);

    let documented = BTreeSet::from([
        "root",
        "allocatedBytes",
        "apparentBytes",
        "fileCount",
        "directoryCount",
        "complete",
        "unreadableCount",
        "unreadable",
        "excludedCount",
        "volume",
        "vanishedCount",
        "largest",
        "elapsedMs",
    ]);
    assert_eq!(fields(&report), documented);
    assert_eq!(report["root"], tree.path().to_str().unwrap());
    assert_eq!(report["allocatedBytes"], small_tree_bytes(&tree));
    assert_eq!(report["apparentBytes"], 1024 * 1024 + 256 * 1024 + 1 + 9);
    assert_eq!(report["complete"], true);

    let largest = report["largest"].as_array().unwrap();
    assert_eq!(largest.len(), 2);
    let documented = BTreeSet::from([
        "name",
        "kind",
        "allocatedBytes",
        "apparentBytes",
        "fileCount",
        "modified",
        "complete",
        "hardLinked",
        "countedElsewhere",
        "boundary",
        "mounted",
    ]);
    assert_eq!(fields(&largest[0]), documented);
    assert_eq!(largest[0]["name"], "web-app");
    assert_eq!(largest[1]["name"], "model.bin");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "locks and unlocks a directory of this test's own fixture"
)]
fn an_unreadable_directory_exits_with_3() {
    let tree = Fixture::new("unreadable");
    let locked = tree.directory("locked");
    tree.file("locked/hidden", 4096);
    fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();
    let may_read_anyway = fs::read_dir(&locked).is_ok();

    let table = scan(tree.path(), &[]);
    let as_json = scan(tree.path(), &["--json"]);
    // A reader that has gone does not make the result complete.
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let closed_pipe = reclaimfs()
        .arg("scan")
        .arg(tree.path())
        .stdout(writer)
        .output()
        .unwrap();
    // Before any assertion, so that the fixture can be removed even if one fails.
    fs::set_permissions(&locked, Permissions::from_mode(0o700)).unwrap();
    assert!(!may_read_anyway, "this test cannot run as root");

    let warning = format!(
        "reclaimfs: 1 directory could not be read, so the real size is larger:\n  \
         {}: Permission denied (os error 13)\n",
        locked.display(),
    );
    for output in [&table, &as_json, &closed_pipe] {
        assert_eq!(output.status.code(), Some(3), "{}", stderr(output));
        assert_eq!(stderr(output), warning);
    }
    let text = stdout(&table);
    assert!(text.lines().nth(1).unwrap().starts_with('>'), "{text}");
    assert!(
        text.lines().last().unwrap().starts_with("At least "),
        "{text}"
    );
    assert_eq!(json(&as_json)["complete"], false);
    assert_eq!(json(&as_json)["unreadableCount"], 1);
    assert_eq!(
        fields(&json(&as_json)["unreadable"][0]),
        BTreeSet::from(["path", "reason"]),
    );
}

#[test]
fn a_missing_path_and_a_file_exit_with_1() {
    let tree = Fixture::new("wrong-path");
    let file = tree.file("file", 1);
    let cases = [
        (
            tree.path().join("missing\x1b[2J"),
            "reclaimfs: could not open ",
            "missing\\u{1b}[2J: No such file or directory (os error 2)\n",
        ),
        (file, "reclaimfs: ", "file is not a directory\n"),
    ];
    for (path, start, end) in cases {
        let output = scan(&path, &[]);
        assert_eq!(output.status.code(), Some(1));
        assert_eq!(stdout(&output), "");
        let message = stderr(&output);
        assert!(
            message.starts_with(start) && message.ends_with(end),
            "{message}"
        );
    }
}

#[test]
fn invalid_scan_arguments_exit_with_2() {
    for arguments in [
        &["scan"][..],
        &["scan", ".", "--threads", "0"],
        &["scan", ".", "--threads", "257"],
        &["scan", ".", "--top", "-1"],
    ] {
        let output = reclaimfs().args(arguments).output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    }
}

#[test]
fn help_lists_the_exit_codes() {
    for arguments in [&["--help"][..], &["scan", "--help"]] {
        let help = stdout(&reclaimfs().args(arguments).output().unwrap());
        for code in ["  3  The scan finished", "  130  The scan was cancelled"] {
            assert!(help.contains(code), "{help}");
        }
    }
}

#[test]
fn a_path_that_is_not_utf8_can_be_scanned() {
    let tree = Fixture::new("not-utf8");
    let name = OsStr::from_bytes(b"ml-lab-\xff");
    let directory = tree.directory(name);
    tree.file(Path::new(name).join(OsStr::from_bytes(b"data\n\xfe")), 1);

    let output = scan(&directory, &[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(names(&stdout(&output)), ["data\\n\u{fffd}"]);

    let report = json(&scan(&directory, &["--json"]));
    assert!(
        report["root"]
            .as_str()
            .unwrap()
            .ends_with("/ml-lab-\u{fffd}")
    );
}

/// A scan that is stopped with its process still running when the test ends would stay forever.
struct Running(Child);

impl Running {
    fn signal(&self, signal: &str) {
        let status = Command::new("kill")
            .args([signal, &self.0.id().to_string()])
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// Stops every thread of the process. Returns false if it has already ended.
    fn stop(&mut self) -> bool {
        self.signal("-STOP");
        let tasks = format!("/proc/{}/task", self.0.id());
        let started = Instant::now();
        loop {
            if self.0.try_wait().unwrap().is_some() {
                return false;
            }
            // The state follows the name, which is in parentheses.
            let states: Vec<char> = fs::read_dir(&tasks)
                .unwrap()
                .filter_map(|task| fs::read_to_string(task.ok()?.path().join("stat")).ok())
                .filter_map(|stat| stat.rsplit_once(") ")?.1.chars().next())
                .collect();
            if !states.is_empty() && states.iter().all(|&state| state == 'T') {
                return true;
            }
            assert!(started.elapsed() < PATIENCE, "did not stop: {states:?}");
        }
    }

    /// Whether the process has a directory below `tree` open, which only a walk in progress does.
    fn is_reading(&self, tree: &Path) -> bool {
        fs::read_dir(format!("/proc/{}/fd", self.0.id()))
            .unwrap()
            .filter_map(|descriptor| fs::read_link(descriptor.ok()?.path()).ok())
            .any(|target| target.starts_with(tree))
    }

    /// Whether a signal to the process has not been delivered yet.
    fn has_pending_signal(&self) -> bool {
        let status = fs::read_to_string(format!("/proc/{}/status", self.0.id())).unwrap();
        status
            .lines()
            .filter_map(|line| line.strip_prefix("ShdPnd:"))
            .any(|mask| u64::from_str_radix(mask.trim(), 16).unwrap() & (1 << (SIGINT - 1)) != 0)
    }

    fn wait(&mut self) -> std::process::ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(started.elapsed() < PATIENCE, "did not end");
            thread::sleep(Duration::from_millis(10));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Many files in several directories, so that a scan takes long enough to be caught in the middle.
fn large_tree(name: &str) -> Fixture {
    let tree = Fixture::new(name);
    for directory in 0..40 {
        let directory = tree.directory(format!("directory-{directory}"));
        for file in 0..500 {
            File::create_new(directory.join(format!("file-{file}"))).unwrap();
        }
    }
    tree
}

#[test]
fn ctrl_c_during_the_scan_exits_with_130() {
    let tree = large_tree("cancel");
    for command in ["scan", "large", "projects"] {
        // The process is stopped and looked at, and only interrupted if it is provably still walking.
        // Its signal handler is set up before the walk starts, so from then on the outcome is certain.
        let mut caught = None;
        for _attempt in 0..20 {
            let mut child = Running(
                reclaimfs()
                    .arg(command)
                    .arg(tree.path())
                    .args(["--threads", "1"])
                    .stdout(Stdio::piped())
                    .stderr(Stdio::piped())
                    .spawn()
                    .unwrap(),
            );
            while child.stop() {
                if child.is_reading(tree.path()) {
                    caught = Some(child);
                    break;
                }
                child.signal("-CONT");
                thread::sleep(Duration::from_micros(200));
            }
            if caught.is_some() {
                break;
            }
        }
        let mut child = caught.expect("no scan could be stopped while it was walking");
        child.signal("-INT");
        child.signal("-CONT");

        assert_eq!(child.wait().code(), Some(130));
        let (mut out, mut err) = (String::new(), String::new());
        child
            .0
            .stdout
            .take()
            .unwrap()
            .read_to_string(&mut out)
            .unwrap();
        child
            .0
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut err)
            .unwrap();
        assert_eq!(out, "");
        assert_eq!(err, "reclaimfs: the scan was cancelled\n");
        // Nor is it remembered for later comparisons.
        assert!(!common::no_home().join("data").exists(), "{command}");
    }
}

#[test]
fn a_second_ctrl_c_ends_the_process_at_once() {
    // Enough entries for a report that is larger than the buffers on the way to the reader.
    let tree = Fixture::new("cancel-twice");
    for file in 0..2000 {
        File::create_new(tree.path().join(format!("file-{file}"))).unwrap();
    }
    let mut child = Running(
        reclaimfs()
            .arg("scan")
            .arg(tree.path())
            .args(["--json", "--top", "2000"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    // The first byte shows that the scan is over and the report is being written. The rest of it
    // is larger than the pipe, so the process now waits for a reader that does not come.
    let mut first = [0];
    child
        .0
        .stdout
        .as_mut()
        .unwrap()
        .read_exact(&mut first)
        .unwrap();

    child.signal("-INT");
    let started = Instant::now();
    while child.has_pending_signal() {
        assert!(started.elapsed() < PATIENCE, "the signal was not delivered");
    }
    assert!(child.0.try_wait().unwrap().is_none(), "one Ctrl-C ended it");

    child.signal("-INT");
    assert_eq!(child.wait().signal(), Some(SIGINT));
}
