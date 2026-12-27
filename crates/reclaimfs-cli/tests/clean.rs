//! Runs `clean`, `history`, `restore` and `purge` on small projects, with a pseudo terminal where
//! a person would type. Everything, the trash too, lies in a directory that the test creates.

#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use common::{Fixture, isolate, stderr};
use rustix::pty::{OpenptFlags, grantpt, ioctl_tiocgptpeer, openpt, unlockpt};
use serde_json::Value;

/// Longer than any step takes, so that a test fails instead of hanging.
const PATIENCE: Duration = Duration::from_secs(60);

/// Two projects with packages that can be installed again.
struct Sample {
    fixture: Fixture,
}

impl Sample {
    fn new(name: &str) -> Self {
        let fixture = Fixture::new(name);
        fixture.directory("home");
        for project in ["web-app", "cli-tool"] {
            fixture.directory(format!("data/{project}/node_modules/b"));
            let write = |path: &str, text: &str| {
                let path = fixture.path().join(format!("data/{project}/{path}"));
                File::create_new(path)
                    .unwrap()
                    .write_all(text.as_bytes())
                    .unwrap();
            };
            write(
                "package.json",
                r#"{"name": "a", "dependencies": {"b": "1.0.0"}}"#,
            );
            write(
                "package-lock.json",
                r#"{"lockfileVersion": 3, "packages": {}}"#,
            );
            write(
                "node_modules/.package-lock.json",
                r#"{"packages": {"node_modules/b": {}}}"#,
            );
            write("node_modules/b/package.json", r#"{"name": "b"}"#);
            write("node_modules/b/index.js", &"0".repeat(20_000));
        }
        Self { fixture }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.fixture.path().join(path)
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_reclaimfs"));
        isolate(&mut command, &self.path("home"));
        // Next to the data, so that the trash is on the same mount and in the fixture.
        command
            .env("XDG_DATA_HOME", self.path("share"))
            .current_dir(self.fixture.path())
            .args(arguments);
        command
    }

    /// Without a terminal.
    fn run(&self, arguments: &[&str]) -> Output {
        self.command(arguments)
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    fn at_terminal(&self, arguments: &[&str]) -> Terminal {
        Terminal::start(self.command(arguments))
    }

    /// Approves what the command shows, and returns all that it wrote and its exit code.
    fn approve(&self, arguments: &[&str]) -> (String, Option<i32>) {
        let mut terminal = self.at_terminal(arguments);
        let code = terminal.code();
        terminal.send(&format!("{code}\n"));
        terminal.finish()
    }

    fn history(&self) -> Vec<Value> {
        let output = self.run(&["history", "--json"]);
        assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
        let value: Value = serde_json::from_slice(&output.stdout).unwrap();
        value["items"].as_array().unwrap().clone()
    }

    fn has_modules(&self) -> [bool; 2] {
        ["web-app", "cli-tool"].map(|project| {
            self.path(&format!("data/{project}/node_modules/b/index.js"))
                .exists()
        })
    }
}

/// A program with a pseudo terminal as its input and output.
struct Terminal {
    child: Child,
    keyboard: File,
    screen: Receiver<Vec<u8>>,
    written: Vec<u8>,
}

impl Terminal {
    fn start(mut command: Command) -> Self {
        let flags = OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC;
        let ours = openpt(flags).unwrap();
        grantpt(&ours).unwrap();
        unlockpt(&ours).unwrap();
        let theirs = File::from(ioctl_tiocgptpeer(&ours, flags).unwrap());
        let child = command
            .stdin(theirs.try_clone().unwrap())
            .stdout(theirs.try_clone().unwrap())
            .stderr(theirs)
            .spawn()
            .unwrap();
        // It holds our copies of their side, and the end is only seen once they are closed.
        drop(command);
        let keyboard = File::from(ours);
        let mut reader = keyboard.try_clone().unwrap();
        let (sender, screen) = mpsc::channel();
        thread::spawn(move || {
            let mut buffer = [0; 4096];
            // Reading fails once the program has closed its side.
            while let Ok(length @ 1..) = reader.read(&mut buffer) {
                if sender.send(buffer[..length].to_vec()).is_err() {
                    break;
                }
            }
        });
        Self {
            child,
            keyboard,
            screen,
            written: Vec::new(),
        }
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.written).replace('\r', "")
    }

    /// Waits for the question and returns the code in it.
    fn code(&mut self) -> String {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let text = self.text();
            if let Some((_, rest)) = text.split_once("Type ")
                && text.ends_with(": ")
            {
                return rest.split(' ').next().unwrap().to_owned();
            }
            let left = deadline.saturating_duration_since(Instant::now());
            match self.screen.recv_timeout(left) {
                Ok(bytes) => self.written.extend(bytes),
                Err(error) => panic!("no question ({error}): {text}"),
            }
        }
    }

    fn send(&mut self, keys: &str) {
        self.keyboard.write_all(keys.as_bytes()).unwrap();
    }

    fn interrupt(&self) {
        let pid = rustix::process::Pid::from_child(&self.child);
        rustix::process::kill_process(pid, rustix::process::Signal::INT).unwrap();
    }

    fn finish(mut self) -> (String, Option<i32>) {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.screen.recv_timeout(left) {
                Ok(bytes) => self.written.extend(bytes),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    let _ = self.child.kill();
                    panic!("it did not end: {}", self.text());
                }
            }
        }
        let status = self.child.wait().unwrap();
        (self.text(), status.code())
    }
}

fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

#[test]
fn without_a_terminal_nothing_is_scanned_or_changed() {
    let sample = Sample::new("clean-no-terminal");
    for arguments in [
        &["clean", "data"][..],
        &["restore", "1"],
        &["purge", "1"],
        &["purge", "--all"],
    ] {
        let output = sample.run(arguments);
        assert_eq!(output.status.code(), Some(5), "{arguments:?}");
        assert!(
            stderr(&output).contains("needs a terminal"),
            "{arguments:?}: {}",
            stderr(&output)
        );
        assert!(output.stdout.is_empty(), "{arguments:?}");
    }
    // Not even the database.
    assert!(!exists(&sample.path("share")));
    assert_eq!(sample.has_modules(), [true, true]);
}

#[test]
fn there_is_no_way_around_typing_the_code() {
    let sample = Sample::new("clean-no-way");
    for arguments in [
        &["clean", "data", "--yes"][..],
        &["clean", "data", "--code", "abcde"],
        &["clean", "data", "--json"],
        &["purge", "--all", "--yes"],
        &["purge", "1", "--all"],
        &["purge"],
    ] {
        let output = sample.run(arguments);
        assert_eq!(output.status.code(), Some(2), "{arguments:?}");
    }
    assert_eq!(sample.has_modules(), [true, true]);
}

#[test]
fn a_dry_run_shows_the_preview_and_changes_nothing() {
    let sample = Sample::new("clean-dry-run");
    let output = sample.run(&["clean", "data", "--dry-run"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    for part in [
        "2 folders to move to the trash:",
        "web-app/node_modules\n",
        "cli-tool/node_modules\n",
        "Risk: low",
        "To get it back: run npm ci (downloads)",
        "Freed now: 0 B.",
        "Freed after emptying the trash: ",
    ] {
        assert!(text.contains(part), "{part:?} is missing: {text}");
    }
    assert!(!text.contains("Type "), "{text}");

    let output = sample.run(&["clean", "data", "--dry-run", "--json"]);
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["action"], "trash");
    assert_eq!(value["items"].as_array().unwrap().len(), 2);
    assert_eq!(value["freedNow"]["bytes"], 0);
    assert_eq!(sample.has_modules(), [true, true]);
    assert!(!exists(&sample.path("share/Trash")));
}

#[test]
fn clean_dry_runs_save_neither_snapshots_nor_duplicate_hashes() {
    let sample = Sample::new("clean-dry-metadata");
    sample.fixture.file("data/one.bin", 100_000);
    sample.fixture.file("data/two.bin", 100_000);
    for copy in [false, true] {
        for json in [false, true] {
            for no_snapshot in [false, true] {
                let mut args = vec!["clean", "data", "--dry-run"];
                if copy {
                    args.extend(["--copy", "data/two.bin"]);
                }
                if json {
                    args.push("--json");
                }
                if no_snapshot {
                    args.push("--no-snapshot");
                }
                let output = sample.run(&args);
                assert!(output.status.success(), "{}", stderr(&output));
                assert!(!sample.path("share/reclaimfs").exists(), "{args:?}");
            }
        }
    }
}

#[test]
fn anything_but_the_code_changes_nothing() {
    let sample = Sample::new("clean-refused");
    for keys in [Some("\n"), Some("\x04"), Some("yes\n"), None] {
        let mut terminal = sample.at_terminal(&["clean", "data"]);
        let code = terminal.code();
        if let Some(keys) = keys {
            terminal.send(keys);
        } else {
            // Ctrl-C at the question, after some letters of the code.
            terminal.send(&code[..2]);
            terminal.interrupt();
        }
        let (text, status) = terminal.finish();
        assert_eq!(status, Some(130), "{keys:?}: {text}");
        assert!(text.contains("Nothing was changed."), "{keys:?}: {text}");
        assert_eq!(sample.has_modules(), [true, true], "{keys:?}");
    }
    assert_eq!(sample.history(), Vec::<Value>::new());
}

#[test]
fn what_is_approved_goes_to_the_trash_comes_back_and_is_removed_for_good() {
    let sample = Sample::new("clean-round-trip");
    let (text, status) = sample.approve(&["clean", "data"]);
    assert_eq!(status, Some(0), "{text}");
    assert!(text.contains("to move 2 folders to the trash:"), "{text}");
    assert!(text.contains("Moved 2 folders to the trash:"), "{text}");
    assert!(text.contains("Nothing is free yet."), "{text}");
    assert_eq!(sample.has_modules(), [false, false]);
    assert!(exists(&sample.path("share/Trash/files/node_modules")));

    let history = sample.history();
    assert_eq!(history.len(), 2);
    assert!(history.iter().all(|item| item["whereabouts"] == "inTrash"));
    let id_of = |project: &str| {
        let item = history
            .iter()
            .find(|item| item["path"].as_str().unwrap().contains(project))
            .unwrap();
        item["item"].to_string()
    };
    let (web, cli) = (id_of("web-app"), id_of("cli-tool"));

    // Named twice, shown once.
    let (text, status) = sample.approve(&["restore", &web, &web]);
    assert_eq!(status, Some(0), "{text}");
    assert!(text.contains("to put 1 folder back:"), "{text}");
    assert_eq!(sample.has_modules(), [true, false]);

    let mut terminal = sample.at_terminal(&["purge", "--all"]);
    let code = terminal.code();
    assert!(terminal.text().contains("This cannot be undone."));
    terminal.send(&format!("{code}\n"));
    let (text, status) = terminal.finish();
    assert_eq!(status, Some(0), "{text}");
    assert!(text.contains("Removed 1 folder for good:"), "{text}");
    assert!(!exists(&sample.path("share/Trash/files/node_modules")));
    assert!(!exists(&sample.path("share/Trash/files/node_modules.2")));
    assert_eq!(sample.has_modules(), [true, false]);

    let output = sample.run(&["history"]);
    let text = String::from_utf8(output.stdout).unwrap();
    for (id, now) in [(web, "put back"), (cli, "removed")] {
        let row = text
            .lines()
            .find(|line| line.split_whitespace().next() == Some(&id))
            .unwrap();
        assert!(row.contains(now), "{text}");
    }
}

#[test]
fn what_changed_after_the_preview_is_skipped_and_said() {
    let sample = Sample::new("clean-changed");
    let mut terminal = sample.at_terminal(&["clean", "data"]);
    let code = terminal.code();
    File::create_new(sample.path("data/web-app/node_modules/b/new.js")).unwrap();
    terminal.send(&format!("{code}\n"));
    let (text, status) = terminal.finish();
    assert_eq!(status, Some(4), "{text}");
    assert!(text.contains("Moved 1 folder to the trash:"), "{text}");
    assert!(text.contains("Skipped: "), "{text}");
    assert_eq!(sample.has_modules(), [true, false]);
}

#[test]
fn only_what_is_named_is_taken() {
    let sample = Sample::new("clean-item");
    let (text, status) =
        sample.approve(&["clean", "data", "--item", "data/cli-tool/node_modules/"]);
    assert_eq!(status, Some(0), "{text}");
    assert_eq!(sample.has_modules(), [true, false]);
}

#[test]
fn a_path_that_is_no_finding_is_an_error() {
    let sample = Sample::new("clean-not-an-item");
    std::os::unix::fs::symlink(
        sample.path("data/web-app/node_modules"),
        sample.path("data/link"),
    )
    .unwrap();
    let cases = [
        // The link is what was named, not the folder that it leads to.
        (
            "--item",
            "data/link",
            "is not something that can be cleaned up",
        ),
        (
            "--item",
            "data/web-app",
            "is not something that can be cleaned up",
        ),
        ("--item", "data/nowhere", "was not found"),
        ("--item", "home", "was not found"),
        ("--copy", "data/web-app", "is not a file"),
        (
            "--copy",
            "data/web-app/package.json",
            "is smaller than 64.0 KiB",
        ),
    ];
    for (option, path, expected) in cases {
        let output = sample.run(&["clean", "data", "--dry-run", option, path]);
        assert_eq!(output.status.code(), Some(1), "{option} {path}");
        assert!(
            stderr(&output).contains(expected),
            "{option} {path}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn a_copy_is_searched_for_and_answered() {
    let sample = Sample::new("clean-copy");
    sample.fixture.file("data/one.bin", 100_000);
    sample.fixture.file("data/two.bin", 100_000);
    let output = sample.run(&["clean", "data", "--dry-run", "--copy", "data/two.bin"]);
    assert_eq!(output.status.code(), Some(0), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("data/two.bin"), "{text}");
    // Nothing else was picked along with it.
    assert!(!text.contains("node_modules"), "{text}");
}

#[test]
#[expect(
    clippy::disallowed_methods,
    reason = "changes a file that this test created"
)]
fn a_copy_goes_comes_back_and_is_removed_only_while_the_other_one_stays() {
    let sample = Sample::new("clean-copy-round-trip");
    let (one, two) = (sample.path("data/one.bin"), sample.path("data/two.bin"));
    sample.fixture.file("data/one.bin", 100_000);
    sample.fixture.file("data/two.bin", 100_000);
    let trashed = sample.path("share/Trash/files/two.bin");
    let arguments = ["clean", "data", "--copy", "data/two.bin"];

    let (text, status) = sample.approve(&arguments);
    assert_eq!(status, Some(0), "{text}");
    assert!(text.contains("The copy that stays: "), "{text}");
    assert!(exists(&one) && !exists(&two) && exists(&trashed), "{text}");
    let (text, status) = sample.approve(&["restore", "1"]);
    assert_eq!(status, Some(0), "{text}");
    assert_eq!(fs::read(&two).unwrap(), fs::read(&one).unwrap());

    // A restore has a row of its own, so this is the third.
    let (text, status) = sample.approve(&arguments);
    assert_eq!(status, Some(0), "{text}");
    fs::write(&one, "something else").unwrap();
    let output = sample.run(&["purge", "3", "--dry-run"]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("may be the last"), "{text}");
    assert!(exists(&trashed));

    fs::copy(&trashed, &one).unwrap();
    let (text, status) = sample.approve(&["purge", "3"]);
    assert_eq!(status, Some(0), "{text}");
    assert!(exists(&one) && !exists(&trashed), "{text}");
}

#[test]
fn a_number_that_the_history_does_not_have_is_an_error() {
    let sample = Sample::new("clean-unknown-id");
    for command in ["restore", "purge"] {
        let output = sample.run(&[command, "7", "--dry-run"]);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert!(stderr(&output).contains("there is no item 7"), "{command}");
    }
    let output = sample.run(&["history"]);
    assert_eq!(output.stdout, b"Nothing was cleaned up yet.\n");
}
