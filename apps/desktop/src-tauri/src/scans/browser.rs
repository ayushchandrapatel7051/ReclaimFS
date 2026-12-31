//! Only ids cross back from the window. Keep one directory, its ancestors and the few shortcuts
//! shown under the drive. Opening a directory never starts a scan or replaces its result.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard, PoisonError};

use reclaimfs_core::tree::Kind;
use reclaimfs_core::volumes::{self, Child, Volume};
use serde::Serialize;

use super::{ScanRoot, Scans};
use crate::error::{CommandError, ErrorCode};

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct Drive {
    #[serde(flatten)]
    volume: Volume,
    mount_id: u64,
    root: ScanRoot,
    pub(super) disk: Option<ScanRoot>,
    /// The full mount shown in the disk scan when this volume is listed by an alias.
    pub(super) disk_mount_point: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Shortcut {
    id: usize,
    name: String,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Listing {
    id: usize,
    shortcuts: Vec<Shortcut>,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct BrowseEntry {
    id: usize,
    name: String,
    kind: Option<Kind>,
    modified: Option<i64>,
    mount_id: Option<u64>,
    accessible: bool,
}

#[derive(Debug, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct BrowsePage {
    entries: Vec<BrowseEntry>,
    total: usize,
}

const PAGE_SIZE: usize = 100;
const SHORTCUTS: usize = 10;

#[derive(Debug, Default)]
pub(super) struct Browser {
    request: usize,
    root: Option<usize>,
    // Each listing reserves a fresh range for its entries. Zero always means the volume root.
    base: usize,
    children: Arc<Vec<Child>>,
    directory: PathBuf,
    parents: HashMap<usize, PathBuf>,
    shortcuts: Vec<Shortcut>,
}

fn expired() -> CommandError {
    CommandError::new(
        ErrorCode::UnknownDirectory,
        "Reopen this drive to refresh its folders.",
    )
}

impl Browser {
    fn resolve(&self, root: usize, id: usize) -> Result<PathBuf, CommandError> {
        if id == 0 {
            return Ok(PathBuf::new());
        }
        if self.root != Some(root) {
            return Err(expired());
        }
        if let Some(parent) = self.parents.get(&id) {
            return Ok(parent.clone());
        }
        let index = id.checked_sub(self.base).ok_or_else(expired)?;
        let child = self
            .children
            .get(index)
            .filter(|child| child.accessible)
            .ok_or_else(expired)?;
        Ok(self.directory.join(&child.name))
    }

    fn replace(&mut self, root: usize, id: usize, path: PathBuf, children: Vec<Child>) -> Listing {
        self.base += self.children.len() + 1;
        self.children = Arc::new(children);
        self.root = Some(root);
        if id == 0 {
            self.parents.clear();
            self.shortcuts.clear();
            for (index, child) in self
                .children
                .iter()
                .enumerate()
                .filter(|(_, c)| c.accessible && !c.name.as_encoded_bytes().starts_with(b"."))
                .take(SHORTCUTS)
            {
                let id = self.base + index;
                self.parents.insert(id, PathBuf::from(&child.name));
                self.shortcuts.push(Shortcut {
                    id,
                    name: child.name.to_string_lossy().into_owned(),
                });
            }
        } else {
            self.parents.retain(|key, parent| {
                path.starts_with(parent) || self.shortcuts.iter().any(|s| s.id == *key)
            });
            self.parents.insert(id, path.clone());
        }
        self.directory = path;
        Listing {
            id: self.base,
            shortcuts: self.shortcuts.clone(),
        }
    }
}

impl Scans {
    fn browser(&self) -> MutexGuard<'_, Browser> {
        self.browser.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn drive(&self, volume: Volume) -> Drive {
        let mount_id = volume.mount_id;
        let root = self.register(volume.mount_point.clone(), Some(mount_id));
        Drive {
            volume,
            disk: None,
            disk_mount_point: None,
            mount_id,
            root,
        }
    }

    pub(crate) fn browse(&self, root_id: usize, directory: usize) -> Result<Listing, CommandError> {
        let root = self
            .lock()
            .roots
            .get(root_id)
            .cloned()
            .ok_or_else(expired)?;
        let mount = root.mount_id.ok_or_else(expired)?;
        let (path, request) = {
            let mut state = self.browser();
            let path = state.resolve(root_id, directory)?;
            state.request += 1;
            (path, state.request)
        };
        // Never hold the lock across disk access. A different drive can still be opened.
        let children = volumes::browse(&root.path, mount, &path)
            .map_err(|error| CommandError::new(ErrorCode::RootUnavailable, error.to_string()))?;
        let mut state = self.browser();
        if state.request != request {
            return Err(expired());
        }
        Ok(state.replace(root_id, directory, path, children))
    }

    /// A late close must leave a newer listing (or an opening drive) alone.
    pub(crate) fn close_listing(&self, listing: usize) {
        let mut state = self.browser();
        if state.base != listing || state.root.is_none() {
            return;
        }
        // Never recycle an id. A stale child must not open a different path.
        let empty = Browser {
            base: state.base + state.children.len(),
            request: state.request,
            ..Browser::default()
        };
        let old = std::mem::replace(&mut *state, empty);
        drop(state);
        drop(old);
    }

    pub(crate) fn browse_page(
        &self,
        listing: usize,
        filter: &str,
        hidden: bool,
        offset: usize,
    ) -> Result<BrowsePage, CommandError> {
        let children = {
            let state = self.browser();
            if listing != state.base || state.root.is_none() {
                return Err(expired());
            }
            Arc::clone(&state.children)
        };
        let filter = filter.to_lowercase();
        let mut total = 0;
        let mut entries = Vec::new();
        for (index, child) in children.iter().enumerate() {
            if !hidden && child.name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let name = child.name.to_string_lossy();
            if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                continue;
            }
            total += 1;
            if total > offset && entries.len() < PAGE_SIZE {
                entries.push(BrowseEntry {
                    id: listing + index,
                    name: name.into_owned(),
                    kind: child.kind,
                    modified: child.modified,
                    mount_id: child.mount_id,
                    accessible: child.accessible,
                });
            }
        }
        Ok(BrowsePage { entries, total })
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::fs::{self, File};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::scans::{
        ScanEvent,
        tests::{Fixture, scan_all},
    };

    fn drive(scans: &Scans, fixture: &Fixture) -> Drive {
        let mount = volumes::mount_points()
            .unwrap()
            .into_iter()
            .filter(|mount| fixture.0.starts_with(&mount.target))
            .max_by_key(|mount| mount.target.as_os_str().len())
            .unwrap();
        scans.drive(Volume {
            mount_id: mount.id,
            mount_point: fixture.0.clone(),
            device: "disk".into(),
            file_system: mount.file_system,
            read_only: true,
            capacity: None,
            problem: None,
        })
    }

    #[test]
    fn opens_distinct_names_and_never_follows_links_or_accepts_a_picked_folder() {
        let fixture = Fixture::new("browse-bytes");
        let scans = Scans::default();
        let disk = drive(&scans, &fixture);
        let root = disk.root.id;
        assert_eq!(drive(&scans, &fixture).root.id, root);
        let picked = scans.add_root(fixture.0.clone());
        assert!(scans.browse(picked.id, 0).is_err());
        for (byte, file) in [(0xfe, "first"), (0xff, "second")] {
            let dir = fixture.0.join(OsStr::from_bytes(&[byte]));
            fs::create_dir(&dir).unwrap();
            File::create_new(dir.join(file)).unwrap();
        }
        symlink("web-app", fixture.0.join("link")).unwrap();
        let dir = scans.browse(root, 0).unwrap();
        let page = scans.browse_page(dir.id, "", false, 0).unwrap();
        let link = page.entries.iter().find(|e| e.name == "link").unwrap();
        assert_eq!(link.kind, Some(Kind::Symlink));
        assert!(scans.browse(root, link.id).is_err());
        assert!(volumes::browse(&fixture.0, disk.mount_id, "link".as_ref()).is_err());
        assert!(volumes::browse(&fixture.0, disk.mount_id, "..".as_ref()).is_err());
        let same: Vec<_> = dir.shortcuts.iter().filter(|e| e.name == "�").collect();
        assert_eq!(same.len(), 2);
        for (entry, file) in same.iter().zip(["first", "second"]) {
            let next = scans.browse(root, entry.id).unwrap();
            assert_eq!(
                scans.browse_page(next.id, "", false, 0).unwrap().entries[0].name,
                file
            );
        }
        assert!(scans.browse_page(dir.id, "", false, 0).is_err());
    }

    #[test]
    fn filters_before_paging_and_keeps_the_last_scan() {
        let fixture = Fixture::new("browse-page");
        for n in 0..=PAGE_SIZE {
            File::create_new(fixture.0.join(format!("file{n}"))).unwrap();
        }
        File::create_new(fixture.0.join(".hidden")).unwrap();
        let scans = Scans::default();
        let root = drive(&scans, &fixture).root.id;
        let events = scan_all(&scans, root);
        let Some(ScanEvent::Finished { scan_id, report }) = events.last() else {
            panic!("expected a finished scan");
        };
        assert_eq!(report.root, fixture.0);
        let listing = scans.browse(root, 0).unwrap().id;
        assert_eq!(
            scans
                .browse_page(listing, "", false, 0)
                .unwrap()
                .entries
                .len(),
            PAGE_SIZE
        );
        let page = scans
            .browse_page(listing, "FILE", false, PAGE_SIZE)
            .unwrap();
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.total, PAGE_SIZE + 1);
        assert_eq!(
            scans
                .browse_page(listing, "hidden", false, 0)
                .unwrap()
                .total,
            0
        );
        assert_eq!(
            scans.browse_page(listing, "hidden", true, 0).unwrap().total,
            1
        );
        assert!(scans.results().scan(*scan_id).is_ok());
    }

    #[test]
    fn leaving_releases_the_listing_without_reusing_ids_or_closing_another_drive() {
        let fixture = Fixture::new("close-listing");
        let scans = Scans::default();
        let root = drive(&scans, &fixture).root.id;
        let first = scans.browse(root, 0).unwrap();
        let child = first.shortcuts[0].id;
        let entries = Arc::downgrade(&scans.browser().children);
        scans.close_listing(first.id);
        assert!(entries.upgrade().is_none());
        assert!(scans.browse_page(first.id, "", false, 0).is_err());

        let next = scans.browse(root, 0).unwrap();
        assert!(scans.browse(root, child).is_err());
        scans.close_listing(first.id);
        assert_eq!(scans.browse_page(next.id, "", false, 0).unwrap().total, 2);
        assert!(scans.browse(root, next.shortcuts[0].id).is_ok());
    }

    #[test]
    fn a_different_mount_at_the_same_path_cannot_be_browsed_or_scanned() {
        let fixture = Fixture::new("browse-gone");
        let scans = Scans::default();
        let old = drive(&scans, &fixture);
        let mut other = old.volume;
        other.mount_id += 1;
        let id = scans.drive(other).root.id;
        assert_ne!(id, old.root.id);
        assert!(scans.browse(id, 0).is_err());
        let events = scan_all(&scans, id);
        assert!(
            matches!(events.last(), Some(ScanEvent::Failed { error }) if error.code == ErrorCode::RootUnavailable)
        );
    }
}
