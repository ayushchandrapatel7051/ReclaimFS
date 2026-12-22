//! Small trees for the tests that run the binary.

#![expect(
    clippy::unwrap_used,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{self, Output};

/// A new directory under `CARGO_TARGET_TMPDIR`, which is removed again when the test is done.
/// `/tmp` is often a tmpfs, where directories occupy no blocks.
pub(crate) struct Fixture(PathBuf);

impl Fixture {
    pub(crate) fn new(name: &str) -> Self {
        let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", process::id()));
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

pub(crate) fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}
