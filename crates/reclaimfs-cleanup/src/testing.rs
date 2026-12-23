//! A small world for tests: projects, a home directory with a trash, and a journal.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use reclaimfs_core::detect::{AnalysisOptions, Places, analyse};
use reclaimfs_core::duplicates::{self, SearchOptions};
use reclaimfs_core::plan::{self, Choice, Plan, PlanItem};
use reclaimfs_core::scan::{CancelToken, ScanOptions, scan};
use reclaimfs_core::store::Store;

use crate::checks::hold;
use crate::handles::Mounts;
use crate::run::{self, Step, Tools};
use crate::{Cleaner, Preview, RunReport, lock};

/// A directory of its own for one test, removed when the test ends. It is next to the test program and
/// not in `/tmp`, which often is in memory and has no lasting inode numbers.
pub(crate) struct World {
    root: PathBuf,
    pub(crate) cleaner: Cleaner,
}

/// Mode, inode, length, seconds and nanoseconds of the last change of the content, and the content.
pub(crate) type Found = (u32, u64, u64, i64, i64, Vec<u8>);

/// Lets the first item of a preview stand for something else that the test created, so that any name can
/// be moved.
pub(crate) fn point_at(preview: &mut Preview, path: &Path) {
    let held = hold(&Mounts::read().unwrap(), path, &CancelToken::default()).unwrap();
    preview.items.truncate(1);
    let item = &mut preview.items[0];
    item.source = path.to_path_buf();
    item.shown.path = path.to_path_buf();
    item.entry.path = path.to_path_buf();
    item.entry.inode = held.identity.inode;
    item.entry.fingerprint = held.fingerprint.lasting;
    item.identity = held.identity;
    item.fingerprint = held.fingerprint;
}

/// The packages of the first project.
pub(crate) const MODULES: &str = "data/web-app/node_modules";
/// The packages of the second project.
pub(crate) const MORE_MODULES: &str = "data/cli-tool/node_modules";

impl World {
    /// Two projects with packages that can be installed again.
    pub(crate) fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let program = std::env::current_exe().unwrap();
        let root = program
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join(format!("cleanup-{}-{number}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let root = fs::canonicalize(root).unwrap();
        fs::create_dir_all(root.join("home/.local/share/reclaimfs")).unwrap();
        let world = Self::at(root);
        for project in ["web-app", "cli-tool"] {
            let write = |path: &str, text: &str| {
                world.write(&format!("data/{project}/{path}"), text.as_bytes());
            };
            write(
                "package.json",
                r#"{"name": "a", "dependencies": {"b": "1.0.0"}}"#,
            );
            write(
                "package-lock.json",
                r#"{"lockfileVersion": 3, "packages": {}}"#,
            );
            write("src/index.js", "require('b')");
            write(
                "node_modules/.package-lock.json",
                r#"{"packages": {"node_modules/b": {}}}"#,
            );
            write(
                "node_modules/b/package.json",
                r#"{"name": "b", "version": "1.0.0"}"#,
            );
            write("node_modules/b/index.js", &"0".repeat(20_000));
        }
        world
    }

    /// A world that is already there, for a test that goes on in another process. Dropping it removes
    /// the directory.
    pub(crate) fn at(root: PathBuf) -> Self {
        Self {
            cleaner: Cleaner::new(
                None,
                Places {
                    home: Some(root.join("home")),
                    ..Places::default()
                },
                root.join("home/.local/share/reclaimfs/reclaimfs.db"),
                root.join("home/.local/share"),
            ),
            root,
        }
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    /// Creates a file with the directories around it.
    pub(crate) fn write(&self, path: &str, contents: &[u8]) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create_new(path).unwrap().write_all(contents).unwrap();
    }

    #[expect(clippy::disallowed_methods, reason = "changes what this test created")]
    pub(crate) fn set_mode(&self, path: &str, mode: u32) {
        fs::set_permissions(self.path(path), fs::Permissions::from_mode(mode)).unwrap();
    }

    #[expect(clippy::disallowed_methods, reason = "moves what this test created")]
    pub(crate) fn rename(&self, from: &str, to: &str) {
        fs::rename(self.path(from), self.path(to)).unwrap();
    }

    /// A plan for these directories, whatever the analysis says about their risk.
    pub(crate) fn plan(&self, paths: &[&str]) -> Plan {
        self.plan_with_copies(paths, &[])
    }

    /// The same with names of files that another file has the content of.
    pub(crate) fn plan_with_copies(&self, paths: &[&str], copies: &[&str]) -> Plan {
        let cancel = CancelToken::default();
        let scan = scan(&self.path("data"), &ScanOptions::default(), &cancel, |_| {}).unwrap();
        let options = self.options();
        let analysis = analyse(&scan, &options, &cancel).unwrap();
        let search = SearchOptions {
            min_bytes: 1,
            threads: None,
            now: 0,
        };
        let found = (!copies.is_empty())
            .then(|| duplicates::find(&scan, &[], &search, None, &cancel, |_| {}).unwrap());
        let id = |path: &&str| scan.tree.find(&self.path(path)).unwrap().id();
        let choices: Vec<_> = paths
            .iter()
            .map(|path| Choice::Finding(id(path)))
            .chain(copies.iter().map(|path| Choice::Copy(id(path))))
            .collect();
        plan::propose(&scan, &analysis, found.as_ref(), &choices, &options)
    }

    pub(crate) fn options(&self) -> AnalysisOptions {
        AnalysisOptions {
            places: Places {
                home: Some(self.path("home")),
                ..Places::default()
            },
            now: i64::MAX,
            ..AnalysisOptions::default()
        }
    }

    pub(crate) fn preview(&self, paths: &[&str]) -> Preview {
        let plan = self.plan(paths);
        self.cleaner.preview(plan, &CancelToken::default()).unwrap()
    }

    /// Approves a preview and carries it out with all checks.
    pub(crate) fn run(&self, preview: Preview) -> RunReport {
        self.run_until(preview, &CancelToken::default())
    }

    pub(crate) fn run_until(&self, preview: Preview, cancel: &CancelToken) -> RunReport {
        let code = preview.describe().code;
        let approved = preview.approve(&code).unwrap();
        self.cleaner.run(approved, cancel, |_| {}).unwrap()
    }

    /// The same without looking at what is around the items, and with `at` called between the steps.
    pub(crate) fn run_with(&self, preview: Preview, at: &dyn Fn(Step)) -> RunReport {
        let code = preview.describe().code;
        let approved = preview.approve(&code).unwrap();
        let _lock = lock::take(self.database()).unwrap();
        let nothing = |_: &PlanItem| Vec::new();
        let tools = Tools {
            mounts: Mounts::read().unwrap(),
            journal: self.journal(),
            cancel: &CancelToken::default(),
            objections: &nothing,
            items: Vec::new(),
            at,
        };
        run::carry_out(approved, tools, |_| {}).unwrap()
    }

    pub(crate) fn database(&self) -> &Path {
        &self.cleaner.database
    }

    pub(crate) fn journal(&self) -> Store {
        Store::open(self.database()).unwrap()
    }

    /// Everything below a directory, by its path there.
    pub(crate) fn tree(&self, path: &str) -> BTreeMap<PathBuf, Found> {
        let top = self.path(path);
        let mut all = BTreeMap::new();
        let mut open = vec![top.clone()];
        while let Some(path) = open.pop() {
            let found = fs::symlink_metadata(&path).unwrap();
            let mut content = Vec::new();
            if found.is_dir() {
                open.extend(
                    fs::read_dir(&path)
                        .unwrap()
                        .map(|entry| entry.unwrap().path()),
                );
            } else if found.is_file() {
                content = fs::read(&path).unwrap();
            }
            all.insert(
                path.strip_prefix(&top).unwrap().to_path_buf(),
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
}

impl Drop for World {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        // What is left behind is in the target directory.
        let _ = fs::remove_dir_all(&self.root);
    }
}
