//! Small directories on the disk that tests describe, scan and let the detectors look at.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use super::finding::Recognised;
use super::repositories::Repositories;
use super::survey::Survey;
use super::{Analysis, AnalysisOptions, Detector, Places, analyse, recognise};
use crate::scan::{CancelToken, Scan, ScanOptions, scan};

/// A directory of its own for one test, removed when the test ends.
pub(crate) struct Sample(PathBuf);

impl Sample {
    /// Creates files with their contents. A path that ends in a slash stands for an empty directory.
    pub(crate) fn new(files: &[(&str, &str)]) -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let number = COUNT.fetch_add(1, Ordering::Relaxed);
        let name = format!("reclaimfs-detect-{}-{number}", std::process::id());
        let root = std::env::temp_dir().join(name);
        fs::create_dir(&root).unwrap();
        // Scans report canonical paths.
        let sample = Self(fs::canonicalize(root).unwrap());
        for (path, contents) in files {
            sample.add(path, contents);
        }
        sample
    }

    /// Adds one file, or an empty directory if the path ends in a slash.
    pub(crate) fn add(&self, path: &str, contents: &str) {
        let full = self.0.join(path);
        if path.ends_with('/') {
            fs::create_dir_all(full).unwrap();
            return;
        }
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        let mut file = File::create_new(full).unwrap();
        file.write_all(contents.as_bytes()).unwrap();
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn scan(&self) -> Scan {
        self.scan_below("")
    }

    /// Scans only one directory of the sample.
    pub(crate) fn scan_below(&self, directory: impl AsRef<OsStr>) -> Scan {
        let root = self.0.join(directory.as_ref());
        scan(
            &root,
            &ScanOptions::default(),
            &CancelToken::default(),
            |_| {},
        )
        .unwrap()
    }

    /// What these detectors recognise, by path in the sample. Git is not asked.
    pub(super) fn recognise(&self, detectors: &[&dyn Detector]) -> BTreeMap<String, Recognised> {
        let scan = self.scan();
        let survey = Survey::new(&scan, detectors);
        let repositories = Repositories::default();
        let cancel = CancelToken::default();
        let places = Places::default();
        recognise(&scan, &survey, detectors, &repositories, &places, &cancel)
            .unwrap()
            .into_iter()
            .map(|draft| {
                let path = scan.tree.node(draft.id).path();
                let inside = path.strip_prefix(&self.0).unwrap();
                (inside.to_str().unwrap().to_owned(), draft.recognised)
            })
            .collect()
    }

    /// Scans the sample and lets all detectors look at it.
    pub(crate) fn analyse(&self, options: &AnalysisOptions) -> Analysis {
        analyse(&self.scan(), options, &CancelToken::default()).unwrap()
    }
}

impl Drop for Sample {
    #[expect(
        clippy::disallowed_methods,
        reason = "removes the directory that this test created"
    )]
    fn drop(&mut self) {
        // Leftovers in the temporary directory are no reason to fail.
        let _ = fs::remove_dir_all(&self.0);
    }
}
