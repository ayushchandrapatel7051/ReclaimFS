//! A folder of one test with a home directory, a trash and a journal, and what the tests do with it
//! through the public interface.

#![allow(dead_code, reason = "every test binary uses only a part of it")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    reason = "clippy.toml exempts test functions, but not the helpers they call"
)]

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process;
use std::sync::atomic::{AtomicU32, Ordering};

use reclaimfs_cleanup::{Cleaner, Preview, RunReport};
use reclaimfs_core::detect::{AnalysisOptions, Places, analyse};
use reclaimfs_core::duplicates::{self, SearchOptions};
use reclaimfs_core::plan::{self, Choice, Plan};
use reclaimfs_core::scan::{CancelToken, ScanOptions, scan};
use reclaimfs_core::store::journal::{ItemId, ItemState};

/// A new directory, removed when the test ends. `tree` in it is what gets scanned and measured. The
/// journal and the home trash are next to it, so that they do not count.
pub(crate) struct Folder(PathBuf);

impl Folder {
    /// In `parent`, which decides the filesystem.
    pub(crate) fn new(parent: &Path, label: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = parent.join(format!("{label}-{}-{number}", process::id()));
        fs::create_dir(&path).unwrap();
        let folder = Self(fs::canonicalize(path).unwrap());
        fs::create_dir(folder.tree()).unwrap();
        fs::create_dir_all(folder.path("data/reclaimfs")).unwrap();
        folder
    }

    /// The folder of an earlier call, as another process sees it. It is not removed by this one.
    pub(crate) fn of(path: PathBuf) -> std::mem::ManuallyDrop<Self> {
        std::mem::ManuallyDrop::new(Self(path))
    }

    pub(crate) fn root(&self) -> &Path {
        &self.0
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    pub(crate) fn tree(&self) -> PathBuf {
        self.path("tree")
    }

    /// Creates a file with the directories around it, and writes it to the disk.
    pub(crate) fn write(&self, path: &str, contents: &[u8]) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create_new(path).unwrap();
        file.write_all(contents).unwrap();
        file.sync_all().unwrap();
    }

    /// A project below `at` with packages that npm can install again.
    pub(crate) fn project(&self, at: &str) {
        for (path, text) in [
            ("package.json", r#"{"dependencies": {"b": "1.0.0"}}"#),
            ("package-lock.json", r#"{"lockfileVersion": 3}"#),
            (
                "node_modules/.package-lock.json",
                r#"{"packages": {"node_modules/b": {}}}"#,
            ),
            ("node_modules/b/package.json", r#"{"name": "b"}"#),
            ("node_modules/b/index.js", "0"),
        ] {
            self.write(&format!("{at}/{path}"), text.as_bytes());
        }
    }

    /// The home directory lies in the tree. Otherwise the repository around the tests would decide
    /// what is protected.
    fn places(&self) -> Places {
        Places {
            home: Some(self.path("tree/home")),
            ..Places::default()
        }
    }

    pub(crate) fn cleaner(&self) -> Cleaner {
        Cleaner::new(
            None,
            self.places(),
            self.path("data/reclaimfs/reclaimfs.db"),
            self.path("data"),
        )
    }

    /// A plan for the findings in `directories` and the duplicates in `copies`, all below `tree`.
    pub(crate) fn plan(&self, tree: &Path, directories: &[&str], copies: &[&str]) -> Plan {
        let cancel = CancelToken::default();
        let scan = scan(tree, &ScanOptions::default(), &cancel, |_| {}).unwrap();
        let options = AnalysisOptions {
            places: self.places(),
            now: i64::MAX,
            ..AnalysisOptions::default()
        };
        let analysis = analyse(&scan, &options, &cancel).unwrap();
        let search = SearchOptions {
            min_bytes: 1,
            threads: None,
            now: 0,
        };
        let found = (!copies.is_empty())
            .then(|| duplicates::find(&scan, &[], &search, None, &cancel, |_| {}).unwrap());
        let id = |path: &&str| {
            let full = tree.join(path);
            let node = scan.tree.find(&full);
            node.unwrap_or_else(|| panic!("{} is not there", full.display()))
                .id()
        };
        let findings = directories.iter().map(|path| Choice::Finding(id(path)));
        let choices: Vec<_> = findings
            .chain(copies.iter().map(|path| Choice::Copy(id(path))))
            .collect();
        plan::propose(&scan, &analysis, found.as_ref(), &choices, &options)
    }

    pub(crate) fn preview(&self, plan: Plan) -> Preview {
        let preview = self.cleaner().preview(plan, &CancelToken::default());
        preview.unwrap()
    }

    /// Approves a preview and carries it out.
    pub(crate) fn run(&self, preview: Preview) -> RunReport {
        let code = preview.describe().code;
        let approved = preview.approve(&code).unwrap();
        let cancel = CancelToken::default();
        self.cleaner().run(approved, &cancel, |_| {}).unwrap()
    }

    /// Moves everything in the plan to the trash. Nothing may be left out or skipped.
    pub(crate) fn trash(&self, plan: Plan) -> Vec<ItemId> {
        let preview = self.preview(plan);
        let left_out = preview.describe().left_out;
        assert!(left_out.is_empty(), "{left_out:?}");
        done(&self.run(preview))
    }

    pub(crate) fn purge(&self, items: &[ItemId]) {
        done(&self.run(self.cleaner().preview_purge(items).unwrap()));
    }
}

impl Drop for Folder {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        // What is left behind is in the target directory or on an image that is thrown away.
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The items of a run in which everything was done.
pub(crate) fn done(report: &RunReport) -> Vec<ItemId> {
    assert!(report.stopped.is_none(), "{report:?}");
    let all_done = report
        .items
        .iter()
        .all(|item| item.state == ItemState::Done);
    assert!(all_done && !report.items.is_empty(), "{report:?}");
    report.items.iter().map(|item| item.item).collect()
}

/// Mode, inode, length, seconds and nanoseconds of the last change, and content.
pub(crate) type Found = (u32, u64, u64, i64, i64, Vec<u8>);

/// Everything below a directory, by its path there.
pub(crate) fn snapshot(top: &Path) -> BTreeMap<PathBuf, Found> {
    let mut all = BTreeMap::new();
    let mut open = vec![top.to_path_buf()];
    while let Some(path) = open.pop() {
        let found = fs::symlink_metadata(&path).unwrap();
        let mut content = Vec::new();
        if found.is_dir() {
            let entries = fs::read_dir(&path).unwrap();
            open.extend(entries.map(|entry| entry.unwrap().path()));
        } else if found.is_file() {
            content = fs::read(&path).unwrap();
        }
        all.insert(
            path.strip_prefix(top).unwrap().to_path_buf(),
            (
                found.mode(),
                found.ino(),
                found.len(),
                found.mtime(),
                found.mtime_nsec(),
                content,
            ),
        );
    }
    all
}
