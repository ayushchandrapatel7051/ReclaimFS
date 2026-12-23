//! Small trees for the tests that run the binary.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Command, Output};
use std::thread;

/// A new directory under `CARGO_TARGET_TMPDIR`, which is removed again when the test is done.
/// `/tmp` is often a tmpfs, where directories occupy no blocks.
pub(crate) struct Fixture(PathBuf);

impl Fixture {
    pub(crate) fn new(name: &str) -> Self {
        // CI names a folder on each filesystem in turn.
        let parent = std::env::var_os("RECLAIMFS_TEST_TREES")
            .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from);
        let path = parent.join(format!("{name}-{}", process::id()));
        fs::create_dir(&path).unwrap();
        // The binary reports canonical paths.
        Self(fs::canonicalize(path).unwrap())
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn directory(&self, name: impl AsRef<OsStr>) -> PathBuf {
        let path = self.0.join(name.as_ref());
        fs::create_dir_all(&path).unwrap();
        path
    }

    /// A new file of `length` bytes that are written to the disk, since block counts can change
    /// until then.
    #[allow(dead_code, reason = "not every test uses every helper")]
    pub(crate) fn file(&self, name: impl AsRef<OsStr>, length: usize) -> PathBuf {
        let path = self.0.join(name.as_ref());
        let mut file = File::create_new(&path).unwrap();
        file.write_all(&vec![1; length]).unwrap();
        file.sync_all().unwrap();
        path
    }
}

impl Drop for Fixture {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the fixture this test built itself"
    )]
    fn drop(&mut self) {
        // What is left behind is in the target directory.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What stands for the home directory of a test that needs no files in it, one for each test. It is
/// only created if the binary saves something there.
pub(crate) fn no_home() -> PathBuf {
    let test = thread::current()
        .name()
        .unwrap_or("test")
        .replace("::", "-");
    Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("home-{test}-{}", process::id()))
}

/// Keeps the binary away from the settings, the database and the home directory of the developer.
pub(crate) fn isolate<'a>(command: &'a mut Command, home: &Path) -> &'a mut Command {
    command
        .env("HOME", home)
        .env("XDG_CONFIG_HOME", home.join("config"))
        .env("XDG_DATA_HOME", home.join("data"))
}

/// The binary, without anything of the developer.
#[allow(dead_code, reason = "the mount tests start it through bwrap")]
pub(crate) fn reclaimfs() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_reclaimfs"));
    isolate(&mut command, &no_home());
    command
}

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
