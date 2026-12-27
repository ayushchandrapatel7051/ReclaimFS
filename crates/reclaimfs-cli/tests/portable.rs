//! Runs a copy of the command with a folder `reclaimfs-data` next to it.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

mod common;

use std::fs::{self, File, Permissions};
use std::io::Write;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use common::{Fixture, isolate, stderr};

struct Tool {
    fixture: Fixture,
}

impl Tool {
    #[expect(
        clippy::disallowed_methods,
        reason = "copies the program into the fixture of this test"
    )]
    fn new(name: &str) -> Self {
        let fixture = Fixture::new(name);
        for folder in ["tool", "data", "home"] {
            set_mode(&fixture.directory(folder), 0o755);
        }
        let tool = Self { fixture };
        // A link where possible: a program that was just written cannot always be started at once.
        let built = env!("CARGO_BIN_EXE_reclaimfs");
        if fs::hard_link(built, tool.program()).is_err() {
            fs::copy(built, tool.program()).unwrap();
        }
        tool
    }

    fn path(&self, path: &str) -> PathBuf {
        self.fixture.path().join(path)
    }

    fn program(&self) -> PathBuf {
        self.path("tool/reclaimfs")
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(self.program());
        isolate(&mut command, &self.path("home"));
        command
            .env_remove("APPIMAGE")
            .env_remove("APPDIR")
            .args(arguments);
        command
    }

    fn scan(&self) -> Output {
        self.command(&["scan"])
            .arg(self.path("data"))
            .output()
            .unwrap()
    }

    /// Whether anything was saved where it goes without portable mode.
    fn used_the_home_directory(&self) -> bool {
        self.path("home/data").exists() || self.path("home/config").exists()
    }
}

#[expect(clippy::disallowed_methods, reason = "changes what this test created")]
fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

#[test]
fn everything_that_is_remembered_goes_into_the_folder_next_to_the_program() {
    let tool = Tool::new("portable-used");
    set_mode(&tool.fixture.directory("tool/reclaimfs-data"), 0o700);
    let output = tool.scan();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(tool.path("tool/reclaimfs-data/reclaimfs.db").is_file());
    assert!(!tool.used_the_home_directory());
    let listed = tool.command(&["snapshots"]).output().unwrap();
    let listed = String::from_utf8(listed.stdout).unwrap();
    assert!(listed.contains("data"), "{listed}");
}

#[test]
fn a_database_readable_by_other_accounts_gets_a_warning() {
    let tool = Tool::new("portable-permissions");
    set_mode(&tool.fixture.directory("tool/reclaimfs-data"), 0o700);
    let output = tool.scan();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stderr(&output).contains("other accounts"));
    let database = tool.path("tool/reclaimfs-data/reclaimfs.db");
    set_mode(&database, 0o644);
    let output = tool.scan();
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("other accounts"),
        "{}",
        stderr(&output)
    );
    assert_eq!(
        fs::metadata(database).unwrap().permissions().mode() & 0o777,
        0o644
    );
}

#[test]
fn the_active_settings_cannot_be_selected_as_a_duplicate() {
    for (name, config) in [
        ("portable-keep", "tool/reclaimfs-data"),
        ("xdg-keep", "home/config/reclaimfs"),
    ] {
        let tool = Tool::new(name);
        let folder = tool.fixture.directory(config);
        set_mode(&folder, 0o700);
        let settings = folder.join("config.toml");
        let content = format!("# {}\n", "a".repeat(100_000));
        for path in [&settings, &tool.path("data/backup.toml")] {
            File::create_new(path)
                .unwrap()
                .write_all(content.as_bytes())
                .unwrap();
        }
        let output = tool
            .command(&["clean", "--dry-run", "--json", "--copy"])
            .arg(&settings)
            .arg(tool.fixture.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", stderr(&output));
        let shown: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(shown["items"].as_array().unwrap().len(), 0, "{shown}");
        assert!(
            shown["leftOut"][0]["reasons"]
                .to_string()
                .contains("ReclaimFS"),
            "{shown}"
        );
    }
}

#[test]
fn the_settings_are_read_from_the_folder() {
    let tool = Tool::new("portable-settings");
    let folder = tool.fixture.directory("tool/reclaimfs-data");
    set_mode(&folder, 0o700);
    File::create_new(folder.join("config.toml"))
        .unwrap()
        .write_all(b"nonsense = 1\n")
        .unwrap();
    let output = tool.scan();
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("reclaimfs-data/config.toml is not valid"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_folder_that_must_not_be_used_stops_the_command_and_nothing_is_saved() {
    let tool = Tool::new("portable-refused");
    set_mode(&tool.fixture.directory("elsewhere"), 0o700);
    symlink(tool.path("elsewhere"), tool.path("tool/reclaimfs-data")).unwrap();
    for arguments in [&["snapshots"][..], &["history"]] {
        let output = tool.command(arguments).output().unwrap();
        assert!(!output.status.success(), "{arguments:?}");
        assert!(
            stderr(&output).contains("is a link or not a folder"),
            "{}",
            stderr(&output)
        );
    }
    let output = tool.scan();
    assert!(!output.status.success(), "{}", stderr(&output));
    assert_eq!(fs::read_dir(tool.path("elsewhere")).unwrap().count(), 0);
    assert!(!tool.used_the_home_directory());
    // What needs nothing that is remembered still works.
    let volumes = tool.command(&["volumes"]).output().unwrap();
    assert!(volumes.status.success(), "{}", stderr(&volumes));
}

#[test]
fn the_appimage_of_another_program_is_not_taken_for_ours() {
    let tool = Tool::new("portable-inherited");
    set_mode(&tool.fixture.directory("editor/reclaimfs-data"), 0o700);
    let output = tool
        .command(&["scan"])
        .arg(tool.path("data"))
        .env("APPIMAGE", tool.path("editor/Editor.AppImage"))
        .env("APPDIR", tool.fixture.directory("mounted-editor"))
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let editor = fs::read_dir(tool.path("editor/reclaimfs-data")).unwrap();
    assert_eq!(editor.count(), 0);
    assert!(tool.used_the_home_directory());
}
