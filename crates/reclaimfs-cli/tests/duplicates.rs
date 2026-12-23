//! Runs `reclaimfs duplicates` on small trees. What it shares with `scan`, Ctrl-C for example, is
//! tested with `scan`.
//!
//! The amounts are those of a filesystem where files do not share disk space, such as ext4. On Btrfs
//! or XFS they can be unknown.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Write};
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::process::{Command, Output};

use common::{Fixture, isolate, reclaimfs, stderr};
use serde_json::Value;

const KIB: usize = 1024;
const MIB: usize = 1024 * KIB;
const LAST_LINE: &str =
    "Nothing was removed or changed. reclaimfs clean --copy can move an extra copy to the trash.\n";

/// A folder to search and, beside it, a home directory with the settings and the database.
struct Sample {
    fixture: Fixture,
}

impl Sample {
    fn new(name: &str) -> Self {
        let fixture = Fixture::new(name);
        fixture.directory("data");
        fixture.directory("home/config/reclaimfs");
        Self { fixture }
    }

    fn data(&self) -> PathBuf {
        self.fixture.path().join("data")
    }

    fn home(&self) -> PathBuf {
        self.fixture.path().join("home")
    }

    /// A file below `data` that consists of one byte, written to the disk.
    fn file(&self, name: &str, byte: u8, length: usize) -> PathBuf {
        let path = self.data().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create_new(&path).unwrap();
        file.write_all(&vec![byte; length]).unwrap();
        file.sync_all().unwrap();
        path
    }

    fn settings(&self, text: &str) {
        let path = self.home().join("config/reclaimfs/config.toml");
        let mut file = File::create_new(path).unwrap();
        file.write_all(text.as_bytes()).unwrap();
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = reclaimfs();
        isolate(&mut command, &self.home())
            .arg("duplicates")
            .arg(self.data())
            .args(arguments);
        command
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments).output().unwrap()
    }

    /// The text of a search that has nothing to complain about.
    fn text(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        assert_eq!(stderr(&output), "");
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, arguments: &[&str]) -> Value {
        let mut all = vec!["--json"];
        all.extend(arguments);
        serde_json::from_str(&self.text(&all)).unwrap()
    }
}

/// Two groups: three files of 2 MiB and two of 1 MiB. One file has the length of those two but other
/// content, and one is too short for the usual limit.
fn two_groups(name: &str) -> Sample {
    let sample = Sample::new(name);
    for file in ["ml-lab/model.bin", "ml-lab/model-copy.bin", "old/model.bin"] {
        sample.file(file, 1, 2 * MIB);
    }
    sample.file("web-app/video.mp4", 2, MIB);
    sample.file("video.mp4", 2, MIB);
    sample.file("other.bin", 3, MIB);
    sample.file("web-app/small.bin", 4, 100 * KIB);
    sample.file("small.bin", 4, 100 * KIB);
    sample
}

fn fields(value: &Value) -> BTreeSet<&str> {
    let object = value.as_object().unwrap();
    object.keys().map(String::as_str).collect()
}

#[test]
fn text_gives_the_result_and_then_the_groups_that_free_the_most() {
    let sample = two_groups("duplicates-text");
    let data = sample.data().display().to_string();
    let expected = format!(
        "2 groups with 5 files have the same content. 5.0 MiB comes back if one file of each \
         group stays.

Frees 4.0 MiB: 3 files of 2.0 MiB each
  {data}/ml-lab/model-copy.bin
  {data}/ml-lab/model.bin
  {data}/old/model.bin

Frees 1.0 MiB: 2 files of 1.0 MiB each
  {data}/video.mp4
  {data}/web-app/video.mp4

{LAST_LINE}"
    );
    assert_eq!(sample.text(&[]), expected);
    // A second search, which can use what the first one has remembered.
    assert_eq!(sample.text(&[]), expected);
}

#[test]
fn json_has_the_documented_fields_and_exact_byte_counts() {
    let sample = two_groups("duplicates-json");
    let found = sample.json(&[]);
    assert_eq!(
        fields(&found),
        BTreeSet::from([
            "root",
            "complete",
            "unreadableDirectoryCount",
            "excludedCount",
            "minBytes",
            "groupCount",
            "fileCount",
            "reclaimable",
            "groups",
            "leftOutBytes",
            "unreadableCount",
            "changedCount",
            "readBytes",
            "elapsedMs",
            "storeProblem",
        ])
    );
    assert_eq!(found["root"], sample.data().to_str().unwrap());
    assert_eq!(found["complete"], true);
    assert_eq!(found["minBytes"], MIB);
    assert_eq!(found["groupCount"], 2);
    assert_eq!(found["fileCount"], 5);
    assert_eq!(found["reclaimable"]["type"], "exact");
    assert_eq!(found["reclaimable"]["bytes"], 5 * MIB);
    assert_eq!(found["storeProblem"], Value::Null);

    let group = &found["groups"][0];
    assert_eq!(
        fields(group),
        BTreeSet::from(["apparentBytes", "reclaimable", "fileCount", "files"])
    );
    assert_eq!(group["apparentBytes"], 2 * MIB);
    assert_eq!(group["reclaimable"]["bytes"], 4 * MIB);
    assert_eq!(group["fileCount"], 3);
    let file = &group["files"][0];
    assert_eq!(
        fields(file),
        BTreeSet::from([
            "path",
            "allocatedBytes",
            "modified",
            "otherNames",
            "otherNameCount",
            "outsideNameCount",
            "sharesSpace",
            "protected",
        ])
    );
    let path = sample.data().join("ml-lab/model-copy.bin");
    let metadata = fs::metadata(&path).unwrap();
    assert_eq!(file["path"], path.to_str().unwrap());
    assert_eq!(file["allocatedBytes"], metadata.blocks() * 512);
    assert_eq!(file["modified"], metadata.mtime());
}

#[test]
fn top_and_min_size_choose_what_is_listed_and_compared() {
    let sample = two_groups("duplicates-limits");
    let first = sample.text(&["--top", "1"]);
    assert!(!first.contains("video.mp4"), "{first}");
    assert!(
        first.contains("\n1 more group is not shown. --top 2 shows all of them.\n"),
        "{first}"
    );
    let total = sample.text(&["--top", "0"]);
    assert_eq!(total.lines().count(), 3, "{total}");
    assert!(total.starts_with("2 groups with 5 files "), "{total}");
    assert_eq!(sample.json(&["--top", "1"])["groups"][1], Value::Null);
    assert_eq!(sample.json(&["--top", "1"])["groupCount"], 2);

    let large = sample.json(&["--min-size", "2M"]);
    assert_eq!(
        (&large["groupCount"], &large["fileCount"]),
        (&1.into(), &3.into())
    );
    let small = sample.json(&["--min-size", "64K"]);
    assert_eq!(
        (&small["groupCount"], &small["fileCount"]),
        (&3.into(), &7.into())
    );
}

#[test]
fn a_size_that_is_too_small_or_cannot_be_read_exits_with_2() {
    let sample = Sample::new("duplicates-sizes");
    for (size, message) in [
        ("63K", "the smallest size that can be compared is 64.0 KiB"),
        ("0", "the smallest size that can be compared is 64.0 KiB"),
        ("big", "such as 500M"),
        ("-1M", "such as 500M"),
    ] {
        let output = sample.run(&["--min-size", size]);
        assert_eq!(output.status.code(), Some(2), "{size}");
        assert!(stderr(&output).contains(message), "{}", stderr(&output));
    }
}

#[test]
fn a_kept_folder_is_noted_and_its_file_is_the_one_that_stays() {
    let sample = Sample::new("duplicates-kept");
    let kept = sample.file("web-app/video.mp4", 1, MIB);
    sample.file("video.mp4", 1, MIB);
    sample.settings(&format!(
        "keep = [\"{}\"]\n",
        kept.parent().unwrap().display()
    ));
    let text = sample.text(&[]);
    assert!(text.contains(" 1.0 MiB comes back "), "{text}");
    assert!(
        text.contains(&format!("\n  {}  (kept)\n", kept.display())),
        "{text}"
    );
}

#[test]
fn names_of_one_file_are_not_copies_of_each_other() {
    let sample = Sample::new("duplicates-hard-links");
    let first = sample.file("a.bin", 1, MIB);
    let second = sample.data().join("b.bin");
    fs::hard_link(&first, &second).unwrap();
    assert!(sample.text(&[]).starts_with("No two files "));

    sample.file("c.bin", 1, MIB);
    let text = sample.text(&[]);
    assert!(
        text.starts_with("2 files have the same content. 1.0 MiB "),
        "{text}"
    );
    assert!(
        text.contains(&format!(
            "\n  {}  (also named {})\n",
            first.display(),
            second.display()
        )),
        "{text}"
    );

    // A name outside of the searched folder keeps the space in use.
    fs::hard_link(&first, sample.fixture.path().join("outside")).unwrap();
    fs::hard_link(
        sample.data().join("c.bin"),
        sample.fixture.path().join("outside-too"),
    )
    .unwrap();
    let text = sample.text(&[]);
    assert!(
        text.contains(
            "\nFrees nothing: 2 files of 1.0 MiB each\n\
             Names outside of the scanned folder keep the space in use.\n"
        ),
        "{text}"
    );
    assert!(
        text.contains("1 name outside of the scanned folder)"),
        "{text}"
    );
}

#[test]
fn nothing_found_is_said_in_one_sentence() {
    let sample = Sample::new("duplicates-none");
    sample.file("a.bin", 1, MIB);
    sample.file("b.bin", 2, MIB);
    assert_eq!(
        sample.text(&[]),
        format!("No two files of 1.0 MiB or more have the same content.\n\n{LAST_LINE}")
    );
    let found = sample.json(&[]);
    assert_eq!(found["groupCount"], 0);
    assert_eq!(found["groups"], Value::Array(Vec::new()));
}

#[test]
fn folders_of_programs_are_left_out() {
    let sample = Sample::new("duplicates-programs");
    sample.file(".tool/store/package.bin", 1, MIB);
    sample.file("copy.bin", 1, MIB);
    let text = sample.text(&[]);
    assert!(text.starts_with("No two files "), "{text}");
    assert!(
        text.contains(" in folders of programs was left out.\n"),
        "{text}"
    );
    assert!(sample.json(&[])["leftOutBytes"].as_u64().unwrap() >= MIB as u64);
}

#[test]
fn without_a_place_for_the_database_the_search_works_and_warns() {
    let sample = two_groups("duplicates-no-store");
    let without = |arguments: &[&str]| {
        // Neither variable says where the database is, so none can be opened.
        sample
            .command(arguments)
            .env_remove("HOME")
            .env_remove("XDG_DATA_HOME")
            .output()
            .unwrap()
    };
    let output = without(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(
        stderr(&output),
        "reclaimfs: the next search has to read the same files again: could not find the home \
         directory\n\
         reclaimfs: this scan was not remembered: could not find the home directory\n"
    );
    assert!(output.stdout.starts_with(b"2 groups "));

    let found: Value = serde_json::from_slice(&without(&["--json"]).stdout).unwrap();
    assert_eq!(found["storeProblem"], "could not find the home directory");
    assert_eq!(found["groupCount"], 2);
}

#[test]
fn a_database_that_cannot_be_created_is_no_reason_to_stop() {
    let sample = two_groups("duplicates-broken-store");
    // A file stands where the directory of the database should be.
    sample.fixture.directory("home/data");
    File::create_new(sample.home().join("data/reclaimfs")).unwrap();
    let output = sample.run(&[]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let message = stderr(&output);
    assert!(
        message.starts_with("reclaimfs: the next search has to read the same files again: "),
        "{message}"
    );
    // One line for the search, one for the scan that was not remembered.
    assert_eq!(message.lines().count(), 2, "{message}");
    assert!(output.stdout.starts_with(b"2 groups "));
}

#[test]
fn a_missing_path_and_a_file_exit_with_1_and_a_closed_pipe_is_no_error() {
    let sample = two_groups("duplicates-paths");
    for path in [
        sample.data().join("missing"),
        sample.data().join("video.mp4"),
    ] {
        let output = isolate(&mut reclaimfs(), &sample.home())
            .arg("duplicates")
            .arg(&path)
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{}", path.display());
        assert_eq!(output.stdout, b"");
        assert!(stderr(&output).starts_with("reclaimfs: "));
    }

    let (reader, writer) = io::pipe().unwrap();
    drop(reader);
    let output = sample.command(&[]).stdout(writer).output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    assert_eq!(stderr(&output), "");
}

#[test]
fn help_says_what_counts_as_a_duplicate_and_that_nothing_is_removed() {
    let help = |arguments: &[&str]| {
        let output = reclaimfs().args(arguments).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let command = help(&["duplicates", "--help"]);
    for part in [
        "exactly the same content",
        "(hard links)",
        "Folders that belong to programs",
        "Nothing is removed.",
        "[default: 1M]",
        "[default: 20]",
        "  130  The scan was cancelled",
    ] {
        assert!(command.contains(part), "{command}");
    }
    let all = help(&["--help"]);
    let position = |name: &str| all.find(&format!("\n  {name} ")).unwrap();
    assert!(position("large") < position("duplicates"), "{all}");
    assert!(position("duplicates") < position("projects"), "{all}");
}
