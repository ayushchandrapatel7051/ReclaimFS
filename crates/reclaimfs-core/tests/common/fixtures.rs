//! The trees of the fixture table in `PLAN.md`. Each one is built in a new directory of its own, which
//! is removed again when the [`Tree`] is dropped.

use std::ffi::OsStr;
use std::fs::{self, File, Permissions};
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use rustix::fs::{CWD, Mode, mkfifoat};

/// Number of files in [`Fixture::Wide`].
pub(crate) const WIDE_FILES: u32 = 100_000;

/// Directories in each of the two chains of [`Fixture::Deep`]. With names of [`DEEP_NAME`] bytes one
/// chain stays below the 4,096 bytes that a path may have, and both together exceed it.
pub(crate) const DEEP_CHAIN: usize = 15;
const DEEP_NAME: usize = 200;

/// The fixtures that need no mounts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fixture {
    Plain,
    HardLinks,
    Sparse,
    Symlinks,
    Unreadable,
    OddNames,
    Special,
    Deep,
    Wide,
}

/// A directory tree for one test.
pub(crate) struct Tree {
    /// Holds everything of this tree, also what lies outside the scanned directory.
    directory: PathBuf,
    /// The directory to scan.
    root: PathBuf,
    /// Directories without permissions, which have to get them back before they can be removed.
    locked: Vec<PathBuf>,
}

impl Tree {
    /// Creates an empty tree. The label only helps to tell the directories apart.
    pub(crate) fn new(label: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);

        // Not under /tmp, which is often a tmpfs, where directories occupy no blocks. CI names a folder on
        // each filesystem in turn.
        let parent = std::env::var_os("RECLAIMFS_TEST_TREES")
            .map_or_else(|| PathBuf::from(env!("CARGO_TARGET_TMPDIR")), PathBuf::from);
        let parent = fs::canonicalize(parent).unwrap();
        let directory = loop {
            let number = NEXT.fetch_add(1, Ordering::Relaxed);
            let directory = parent.join(format!("{label}-{}-{number}", process::id()));
            match fs::create_dir(&directory) {
                Ok(()) => break directory,
                // Left behind by an earlier process with the same id.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => panic!("could not create {}: {error}", directory.display()),
            }
        };
        let root = directory.join("tree");
        fs::create_dir(&root).unwrap();
        Self {
            directory,
            root,
            locked: Vec::new(),
        }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// Creates a directory and its parents below the root.
    pub(crate) fn directory(&self, path: impl AsRef<Path>) {
        fs::create_dir_all(self.root.join(path)).unwrap();
    }

    /// Creates a file of `length` bytes below the root, in a directory that exists.
    pub(crate) fn file(&self, path: impl AsRef<Path>, length: usize) {
        write_file(&self.root.join(path), length);
    }

    /// Creates a file with this text, and the directories around it. A path that ends in a slash stands
    /// for an empty directory.
    pub(crate) fn text(&self, path: &str, text: &str) {
        let full = self.root.join(path);
        if path.ends_with('/') {
            fs::create_dir_all(full).unwrap();
            return;
        }
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        let mut file = File::create_new(full).unwrap();
        file.write_all(text.as_bytes()).unwrap();
        file.sync_all().unwrap();
    }

    /// Gives a file another name. Both paths are below the root.
    pub(crate) fn hard_link(&self, file: impl AsRef<Path>, name: impl AsRef<Path>) {
        fs::hard_link(self.root.join(file), self.root.join(name)).unwrap();
    }

    /// Builds one of the fixtures.
    pub(crate) fn build(fixture: Fixture) -> Self {
        let mut tree = Self::new(&format!("{fixture:?}"));
        match fixture {
            Fixture::Plain => tree.plain(),
            Fixture::HardLinks => tree.hard_links(),
            Fixture::Sparse => tree.sparse(),
            Fixture::Symlinks => tree.symlinks(),
            Fixture::Unreadable => tree.unreadable(),
            Fixture::OddNames => tree.odd_names(),
            Fixture::Special => tree.special(),
            Fixture::Deep => tree.deep(),
            Fixture::Wide => tree.wide(),
        }
        tree
    }

    fn plain(&self) {
        self.directory("nested/deeper");
        self.file("empty", 0);
        self.file("one-byte", 1);
        self.file("nested/page", 4096);
        self.file("nested/deeper/mebibyte", 1 << 20);
    }

    fn hard_links(&self) {
        self.directory("one");
        self.directory("two");
        self.file("one/original", 1 << 20);
        self.hard_link("one/original", "one/second");
        self.hard_link("one/original", "two/third");
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "extends a new file in a directory of this test"
    )]
    fn sparse(&self) {
        let mut file = File::create_new(self.root.join("huge")).unwrap();
        file.write_all(&[1; 4096]).unwrap();
        file.set_len(1 << 30).unwrap();
        file.sync_all().unwrap();
    }

    fn symlinks(&self) {
        // Large, so that following the link shows in the total.
        write_file(&self.directory.join("outside"), 8 << 20);
        self.directory("nested");
        symlink("..", self.root.join("nested/loop")).unwrap();
        symlink("missing", self.root.join("dangling")).unwrap();
        symlink("../outside", self.root.join("large")).unwrap();
    }

    #[expect(
        clippy::disallowed_methods,
        reason = "locks a directory of this test, and drop unlocks it"
    )]
    fn unreadable(&mut self) {
        self.directory("open");
        self.directory("locked");
        self.file("open/visible", 4096);
        self.file("locked/hidden", 2 << 20);
        let locked = self.root.join("locked");
        fs::set_permissions(&locked, Permissions::from_mode(0o000)).unwrap();
        self.locked.push(locked.clone());
        assert!(
            fs::read_dir(&locked).is_err(),
            "a directory with mode 000 can still be read, so this test would test nothing. Run the \
             tests as a normal user, not as root."
        );
    }

    fn odd_names(&self) {
        let not_utf8 = OsStr::from_bytes(b"not-utf8-\xff");
        let directory = Path::new(OsStr::from_bytes(b"directory-\xfe\xfd"));
        self.directory(directory);
        self.file(not_utf8, 1);
        self.file("two\nlines", 2);
        self.file("n".repeat(255), 3);
        self.file(directory.join(not_utf8), 4);
    }

    fn special(&self) {
        mkfifoat(CWD, self.root.join("fifo"), Mode::RUSR | Mode::WUSR).unwrap();
        // The path of a socket is limited to 108 bytes, so the directory is addressed by its handle.
        let root = File::open(&self.root).unwrap();
        UnixListener::bind(format!("/proc/self/fd/{}/socket", root.as_raw_fd())).unwrap();
    }

    /// No single call accepts a path of more than 4,096 bytes. So two chains are built, each below the
    /// limit, and the second is moved into the deepest directory of the first.
    #[expect(
        clippy::disallowed_methods,
        reason = "moves a directory of this test into another one"
    )]
    fn deep(&self) {
        let name = "d".repeat(DEEP_NAME);
        let chain: PathBuf = std::iter::repeat_n(&name, DEEP_CHAIN).collect();
        let upper = self.root.join(&chain);
        let lower = self.directory.join("lower").join(&chain);
        fs::create_dir_all(&upper).unwrap();
        fs::create_dir_all(&lower).unwrap();
        write_file(&lower.join("bottom"), 100);
        fs::rename(self.directory.join("lower").join(&name), upper.join(&name)).unwrap();
    }

    /// The files are empty, so that nothing has to be flushed.
    fn wide(&self) {
        for number in 0..WIDE_FILES {
            File::create_new(self.root.join(format!("file-{number:06}"))).unwrap();
        }
    }
}

impl Drop for Tree {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        for locked in &self.locked {
            // A failure shows up as a failure to remove the tree.
            let _ = fs::set_permissions(locked, Permissions::from_mode(0o700));
        }
        // Works through directory handles, so it also removes paths beyond the limit.
        if let Err(error) = fs::remove_dir_all(&self.directory) {
            // Panicking here would abort a test that is already failing.
            let _ = writeln!(
                io::stderr(),
                "could not remove {}: {error}",
                self.directory.display()
            );
        }
    }
}

/// Block counts can change until the filesystem has written a file, so it is flushed.
fn write_file(path: &Path, length: usize) {
    let mut file = File::create_new(path).unwrap();
    file.write_all(&vec![1; length]).unwrap();
    file.sync_all().unwrap();
}
