//! Runs the real binary: scans are remembered, listed and compared.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::process::{Command, Output};

use common::{Fixture, isolate, reclaimfs, stderr};
use serde_json::Value;

/// Above what a snapshot records of a file.
const LARGE: usize = 17 * 1024 * 1024;
const MIB: usize = 1024 * 1024;
/// No daylight saving, and not a whole number of hours from UTC.
const ZONE: &str = "Asia/Kolkata";

/// A folder to scan and, beside it, a home directory with the settings and the database.
struct Sample {
    fixture: Fixture,
}

impl Sample {
    fn new(name: &str) -> Self {
        let fixture = Fixture::new(name);
        fixture.directory("data/web-app");
        fixture.file("data/web-app/bundle.js", 2 * MIB);
        fixture.directory("home");
        Self { fixture }
    }

    fn data(&self) -> PathBuf {
        self.fixture.path().join("data")
    }

    fn home(&self) -> PathBuf {
        self.fixture.path().join("home")
    }

    fn database(&self) -> PathBuf {
        self.home().join("data/reclaimfs/reclaimfs.db")
    }

    fn command(&self) -> Command {
        let mut command = reclaimfs();
        isolate(&mut command, &self.home()).env("TZ", ZONE);
        command
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.command().args(arguments).output().unwrap()
    }

    /// Runs `scan`, `large` or another command that scans the folder.
    fn scanning(&self, command: &str, arguments: &[&str]) -> Output {
        self.command()
            .arg(command)
            .arg(self.data())
            .args(arguments)
            .output()
            .unwrap()
    }

    /// The text of a command that has nothing to complain about.
    fn text(&self, arguments: &[&str]) -> String {
        success(self.run(arguments))
    }

    fn scan(&self) -> String {
        success(self.scanning("scan", &[]))
    }

    /// The earlier scans, newest first.
    fn listed(&self) -> Vec<Value> {
        serde_json::from_str(&self.text(&["snapshots", "--json"])).unwrap()
    }

    fn ids(&self) -> Vec<i64> {
        let id = |snapshot: &Value| snapshot["id"].as_i64().unwrap();
        self.listed().iter().map(id).collect()
    }
}

fn success(output: Output) -> String {
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
    String::from_utf8(output.stdout).unwrap()
}

/// The exit code and the message of a command that fails without output.
fn failure(output: &Output) -> (Option<i32>, String) {
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    (output.status.code(), stderr(output))
}

#[expect(
    clippy::disallowed_methods,
    reason = "removes a file that the test created itself"
)]
fn remove_file(path: PathBuf) {
    fs::remove_file(path).unwrap();
}

#[test]
fn scan_says_how_the_folder_has_changed_since_the_scan_before() {
    let sample = Sample::new("since");
    let first = sample.scan();
    assert!(!first.contains("reclaimfs compare"), "{first}");

    sample.fixture.file("data/model.bin", LARGE);
    let second = sample.scan();
    let line = second.lines().last().unwrap();
    assert!(line.starts_with("17.0 MiB more than on "), "{second}");
    assert!(
        line.ends_with(". To see what has grown: reclaimfs compare 1 2"),
        "{second}"
    );

    let third = sample.scan();
    let line = third.lines().last().unwrap();
    assert!(line.starts_with("The same size as on "), "{third}");

    remove_file(sample.data().join("model.bin"));
    let fourth = sample.scan();
    let line = fourth.lines().last().unwrap();
    assert!(line.starts_with("17.0 MiB less than on "), "{fourth}");
    assert!(line.ends_with("reclaimfs compare 3 4"), "{fourth}");

    let json = success(sample.scanning("scan", &["--json"]));
    serde_json::from_str::<Value>(&json).unwrap();
}

#[test]
fn every_command_that_scans_remembers_it_and_says_nothing_about_it() {
    let sample = Sample::new("every-command");
    for (scans, command) in ["large", "projects", "duplicates", "large"]
        .iter()
        .enumerate()
    {
        let text = success(sample.scanning(command, &[]));
        assert!(!text.contains("reclaimfs compare"), "{command}: {text}");
        assert_eq!(sample.ids().len(), scans + 1, "{command}");
    }
}

#[test]
fn a_scan_is_not_remembered_when_the_user_says_so() {
    let sample = Sample::new("no-snapshot");
    for command in ["scan", "large", "projects", "duplicates"] {
        success(sample.scanning(command, &["--no-snapshot"]));
    }
    // Not even created, except by the search for duplicates, which keeps its hashes there.
    assert_eq!(sample.listed(), Vec::<Value>::new());

    let sample = Sample::new("setting");
    sample.fixture.directory("home/config/reclaimfs");
    let settings = sample
        .fixture
        .path()
        .join("home/config/reclaimfs/config.toml");
    File::create_new(settings)
        .unwrap()
        .write_all(b"snapshots = false\n")
        .unwrap();
    sample.scan();
    let second = sample.scan();
    assert!(!second.contains("reclaimfs compare"), "{second}");
    assert!(!sample.database().exists());
}

#[test]
fn a_scan_that_cannot_be_saved_is_shown_all_the_same() {
    let sample = Sample::new("unwritable");
    // A file where the directory of the database belongs. Permissions would not stop root.
    sample.fixture.file("home/data", 1);
    let output = sample.scanning("scan", &[]);
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(text.contains("web-app/"), "{text}");
    let problem = stderr(&output);
    assert!(
        problem.starts_with("reclaimfs: this scan was not remembered: "),
        "{problem}"
    );
    assert_eq!(problem.lines().count(), 1, "{problem}");
}

#[test]
fn a_closed_pipe_does_not_keep_the_scan_from_being_remembered() {
    let sample = Sample::new("closed-pipe");
    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let status = sample
        .command()
        .arg("scan")
        .arg(sample.data())
        .stdout(writer)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(0));
    assert_eq!(sample.ids(), [1]);
}

#[test]
fn earlier_scans_are_listed_newest_first() {
    let sample = Sample::new("list");
    assert_eq!(
        sample.text(&["snapshots"]),
        "There is no earlier scan yet. reclaimfs scan <PATH> saves one.\n"
    );
    assert_eq!(sample.listed(), Vec::<Value>::new());

    sample.scan();
    sample.fixture.file("data/model.bin", LARGE);
    sample.scan();

    let table = sample.text(&["snapshots"]);
    let lines: Vec<&str> = table.lines().collect();
    assert_eq!(lines.len(), 3, "{table}");
    assert!(lines[0].trim_start().starts_with("ID"), "{table}");
    assert!(lines[1].trim_start().starts_with("2 "), "{table}");
    assert!(lines[1].contains("+17.0 MiB"), "{table}");
    assert!(
        lines[1].ends_with(sample.data().to_str().unwrap()),
        "{table}"
    );

    let listed = sample.listed();
    assert_eq!(listed[0]["previousId"], 1);
    let size = |index: usize| listed[index]["allocatedBytes"].as_i64().unwrap();
    assert_eq!(listed[0]["changeBytes"], size(0) - size(1));
    assert_eq!(listed[0]["changeExact"], true);
    assert_eq!(listed[1]["changeBytes"], Value::Null);

    // The date is that of the zone of the user.
    let taken_at = listed[0]["takenAt"].as_i64().unwrap();
    let date = Command::new("date")
        .env("TZ", ZONE)
        .args(["-d", &format!("@{taken_at}"), "+%Y-%m-%d %H:%M"])
        .output()
        .unwrap();
    let date = String::from_utf8(date.stdout).unwrap();
    assert!(lines[1].contains(date.trim_end()), "{date} {table}");
}

#[test]
fn the_list_of_one_folder_resolves_it_as_a_scan_does() {
    let sample = Sample::new("folder");
    sample.scan();
    let other = sample.fixture.directory("ml-lab");
    success(sample.run(&["scan", other.to_str().unwrap()]));
    let link = sample.fixture.path().join("link");
    symlink(sample.fixture.path(), &link).unwrap();
    let of = |folder: &str| {
        let folder = link.join(folder);
        sample.text(&["snapshots", "--folder", folder.to_str().unwrap()])
    };

    let table = of("data");
    assert_eq!(table.lines().count(), 2, "{table}");
    assert!(table.ends_with("/data\n"), "{table}");

    // The folder may be gone by now.
    let moved = sample.fixture.path().join("moved-away");
    #[expect(
        clippy::disallowed_methods,
        reason = "moves a directory that the test created itself"
    )]
    fs::rename(&other, moved).unwrap();
    assert!(of("ml-lab").ends_with("/ml-lab\n"));
    let none = of("cli-tool");
    assert!(none.starts_with("There is no earlier scan of "), "{none}");
}

#[test]
fn scans_can_be_pinned_and_removed() {
    let sample = Sample::new("pin");
    sample.scan();
    sample.scan();
    sample.scan();
    let pinned = || -> Vec<bool> {
        sample
            .listed()
            .iter()
            .map(|snapshot| snapshot["pinned"].as_bool().unwrap())
            .collect()
    };

    assert_eq!(
        sample.text(&["snapshots", "pin", "1", "3"]),
        "Pinned scan 1. It stays until you remove it.\n\
         Pinned scan 3. It stays until you remove it.\n"
    );
    assert_eq!(pinned(), [true, false, true]);
    assert_eq!(
        sample.text(&["snapshots", "unpin", "3"]),
        "Unpinned scan 3. It can be thinned out again.\n"
    );
    assert_eq!(pinned(), [false, false, true]);

    // An unknown id does not stop the others.
    let output = sample.run(&["snapshots", "remove", "1", "9", "2"]);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "Removed the record of scan 1. No file was deleted.\n\
         Removed the record of scan 2. No file was deleted.\n"
    );
    assert_eq!(
        stderr(&output),
        "reclaimfs: there is no earlier scan 9. reclaimfs snapshots lists them\n"
    );
    assert_eq!(sample.ids(), [3]);
    assert!(sample.data().join("web-app/bundle.js").exists());

    let invalid = sample.run(&["snapshots", "pin", "web-app"]);
    assert_eq!(invalid.status.code(), Some(2));
}

#[test]
fn compare_shows_what_has_changed_in_either_order() {
    let sample = Sample::new("compare");
    sample.fixture.file("data/old.bin", LARGE);
    sample.scan();
    remove_file(sample.data().join("old.bin"));
    sample.fixture.directory("data/ml-lab");
    sample.fixture.file("data/ml-lab/model.bin", 2 * LARGE);
    sample.fixture.file("data/ml-lab/train.log", LARGE);
    sample.scan();

    let text = sample.text(&["compare", "1", "2"]);
    for expected in [
        "(scans 1 and 2)",
        "\nWhat has grown\n",
        "\nWhat has shrunk\n",
        "\nNew large files (not there or small before): 2 files, 51.0 MiB\n",
        "/data/ml-lab/model.bin\n",
        "\nLarge files that are gone (deleted or small now): 1 file, 17.0 MiB\n",
        "/data/old.bin\n",
        "\nGrowing log files: 1 file\n",
        "/data/ml-lab/train.log (new or small before)\n",
    ] {
        assert!(text.contains(expected), "{expected:?} is not in:\n{text}");
    }
    assert_eq!(sample.text(&["compare", "2", "1"]), text);
    // Without a second one, the newest is taken.
    assert_eq!(sample.text(&["compare", "1"]), text);
    let top = sample.text(&["compare", "1", "--top", "1"]);
    assert!(top.contains("model.bin\nand 1 more\n"), "{top}");

    let json: Value = serde_json::from_str(&sample.text(&["compare", "2", "1", "--json"])).unwrap();
    assert_eq!(json["before"]["id"], 1);
    assert_eq!(json["after"]["id"], 2);
    assert_eq!(json["newFiles"]["count"], 2);
    assert!(json["grownBytes"].as_u64().unwrap() >= 3 * LARGE as u64);
}

#[test]
fn compare_says_when_nothing_changed() {
    let sample = Sample::new("unchanged");
    sample.scan();
    sample.scan();
    let text = sample.text(&["compare", "1"]);
    assert!(
        text.starts_with("Nothing has changed in size in "),
        "{text}"
    );
    assert_eq!(text.lines().count(), 1, "{text}");
}

#[test]
fn compare_says_why_it_cannot() {
    let sample = Sample::new("cannot");
    sample.scan();
    let fails = |arguments: &[&str], message: &str| {
        let expected = (Some(1), format!("reclaimfs: {message}\n"));
        assert_eq!(failure(&sample.run(arguments)), expected, "{arguments:?}");
    };
    fails(
        &["compare", "1"],
        "there is no other scan of this folder to compare 1 with yet",
    );
    fails(
        &["compare", "1", "1"],
        "scan 1 cannot be compared with itself",
    );
    fails(
        &["compare", "1", "7"],
        "there is no earlier scan 7. reclaimfs snapshots lists them",
    );

    sample.scan();
    fails(
        &["compare", "2"],
        "scan 2 is the newest of its folder. Name an earlier one too: reclaimfs compare 1 2",
    );
    let other = sample.fixture.directory("cli-tool");
    success(sample.run(&["scan", other.to_str().unwrap()]));
    fails(
        &["compare", "1", "3"],
        "scans 1 and 3 cannot be compared: they are of different folders",
    );
}
