//! Scan each filesystem independently, then publish one result for every analysis tab.

use std::collections::HashMap;
use std::path::Path;

use reclaimfs_core::scan::{self, CancelToken, Scan, ScanError, ScanOptions, ScanReport};
use reclaimfs_core::tree::NodeId;
use reclaimfs_core::volumes::{self, Partition, PhysicalDisk, Volume};
use serde::Serialize;

use super::{Drive, LISTED_UNREADABLE, Root, ScanEvent, Scans, Stopped};
use crate::error::{CommandError, ErrorCode};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub(crate) struct DiskReport {
    pub(super) scan_id: u64,
    pub(super) summary: Box<ScanReport>,
    partitions: Vec<PartitionReport>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum PartitionReport {
    Measured {
        mount_id: u64,
        node_id: NodeId,
        report: Box<ScanReport>,
    },
    Skipped {
        mount_id: u64,
        path: String,
        reason: String,
    },
}

impl Scans {
    pub(crate) fn drives(&self, volumes: Vec<Volume>) -> Result<Vec<Drive>, CommandError> {
        let mut groups = HashMap::new();
        for disk in volumes::physical_disks(&volumes)? {
            let root = self.remember(Root {
                path: disk.name.clone().into(),
                mount_id: None,
                disk: Some(disk.clone()),
            });
            for part in disk.partitions {
                groups.insert(part.volume_id, (root.clone(), part.path));
            }
        }
        Ok(volumes
            .into_iter()
            .map(|volume| {
                let disk = groups.remove(&volume.mount_id);
                let mut drive = self.drive(volume);
                if let Some((root, mount)) = disk {
                    drive.disk = Some(root);
                    drive.disk_mount_point = Some(mount.to_string_lossy().into_owned());
                }
                drive
            })
            .collect())
    }

    pub(super) fn scan_disk(
        &self,
        disk: &PhysicalDisk,
        id: u64,
        cancel: &CancelToken,
        emit: &mut impl FnMut(ScanEvent) -> bool,
    ) -> Result<(Scan, DiskReport), Stopped> {
        let options = self
            .settings
            .load()
            .map_err(|e| Stopped::Failed(e.into()))?
            .scan_options();
        let verify = || {
            let current = volumes::list()
                .and_then(|list| volumes::physical_disks(&list))
                .map_err(|e| Stopped::Failed(e.into()))?;
            if current.contains(disk) {
                Ok(())
            } else {
                Err(Stopped::Failed(CommandError::new(
                    ErrorCode::RootUnavailable,
                    "The mounted partitions changed. Refresh the drives and try again.",
                )))
            }
        };
        verify()?;
        let mut measured = Measurement::default();
        for part in &disk.partitions {
            if cancel.is_cancelled() {
                return Err(Stopped::Cancelled);
            }
            measured.visit(part, &options, cancel, emit)?;
        }
        verify()?;
        measured.finish(&disk.name, id, cancel)
    }
}

#[derive(Default)]
struct Measurement {
    scans: Vec<Scan>,
    partitions: Vec<PartitionReport>,
    entries: u64,
    allocated_bytes: u64,
}

impl Measurement {
    fn finish(
        self,
        name: &str,
        scan_id: u64,
        cancel: &CancelToken,
    ) -> Result<(Scan, DiskReport), Stopped> {
        if cancel.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        if self.scans.is_empty() {
            return Err(Stopped::Failed(CommandError::new(
                ErrorCode::RootUnavailable,
                "No partition could be scanned. Check permissions and exclusions.",
            )));
        }
        let mut partitions = self.partitions;
        let complete = self.scans.len() == partitions.len();
        let (scan, roots) = scan::combine_partitions(name, self.scans, complete, cancel)?;
        let measured = partitions.iter_mut().filter_map(|part| match part {
            PartitionReport::Measured { node_id, .. } => Some(node_id),
            PartitionReport::Skipped { .. } => None,
        });
        for (node, root) in measured.zip(roots) {
            *node = root;
        }
        let mut summary = scan.report(super::LARGEST_ENTRIES);
        summary.unreadable.truncate(LISTED_UNREADABLE);
        if cancel.is_cancelled() {
            return Err(Stopped::Cancelled);
        }
        Ok((
            scan,
            DiskReport {
                scan_id,
                summary: Box::new(summary),
                partitions,
            },
        ))
    }

    fn visit(
        &mut self,
        part: &Partition,
        options: &ScanOptions,
        cancel: &CancelToken,
        emit: &mut impl FnMut(ScanEvent) -> bool,
    ) -> Result<(), Stopped> {
        if excluded(&part.path, options) {
            self.skip(part, "Excluded by your settings".into());
            return Ok(());
        }
        if let Err(error) = volumes::check_mount(&part.path, part.mount_id) {
            self.skip(part, error.to_string());
            return Ok(());
        }
        let scan = scan::scan(&part.path, options, cancel, |mut progress| {
            progress.entries += self.entries;
            progress.allocated_bytes = progress
                .allocated_bytes
                .saturating_add(self.allocated_bytes);
            // A single volume's inode fraction does not describe this whole disk.
            progress.fraction = None;
            if !emit(ScanEvent::Progress(progress)) {
                cancel.cancel();
            }
        });
        let scan = match scan {
            Ok(scan) => scan,
            Err(ScanError::Root { source, .. }) => {
                self.skip(part, source.to_string());
                return Ok(());
            }
            Err(error) => return Err(error.into()),
        };
        volumes::check_mount(&part.path, part.mount_id).map_err(|source| ScanError::Root {
            path: part.path.clone(),
            source,
        })?;
        let mut report = scan.report(0);
        report.unreadable.truncate(LISTED_UNREADABLE);
        self.entries += u64::from(report.file_count) + u64::from(report.directory_count);
        self.allocated_bytes = self.allocated_bytes.saturating_add(report.allocated_bytes);
        self.scans.push(scan);
        self.partitions.push(PartitionReport::Measured {
            mount_id: part.mount_id,
            node_id: NodeId::ROOT, // Assigned when the trees are joined.
            report: Box::new(report),
        });
        Ok(())
    }

    fn skip(&mut self, part: &Partition, reason: String) {
        self.partitions.push(PartitionReport::Skipped {
            mount_id: part.mount_id,
            path: part.path.to_string_lossy().into_owned(),
            reason,
        });
    }
}

// A mount below an excluded folder must not become a way back into it.
fn excluded(path: &Path, options: &ScanOptions) -> bool {
    options
        .excluded
        .iter()
        .any(|p| path.starts_with(p) || p.canonicalize().is_ok_and(|p| path.starts_with(p)))
        || path.iter().any(|name| {
            options
                .excluded_names
                .iter()
                .any(|pattern| pattern.matches(name))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scans::DuplicateEvent;
    use crate::scans::tests::{Fixture, TIMEOUT, scan_all, with_settings};
    use reclaimfs_core::detect::Places;
    use std::fs::File;
    use std::io::Write;
    use std::sync::mpsc;

    fn part(fixture: &Fixture) -> Partition {
        let mount = volumes::mount_points()
            .unwrap()
            .into_iter()
            .filter(|m| fixture.0.starts_with(&m.target))
            .max_by_key(|m| m.target.as_os_str().len())
            .unwrap();
        Partition {
            mount_id: mount.id,
            volume_id: mount.id,
            path: fixture.0.clone(),
        }
    }

    #[test]
    fn aggregates_files_without_publishing_any_partition_to_cleanup() {
        let a = Fixture::new("disk-first");
        let b = Fixture::new("disk-second");
        std::fs::File::create_new(a.0.join("first"))
            .unwrap()
            .write_all(b"one")
            .unwrap();
        std::fs::hard_link(a.0.join("first"), a.0.join("link")).unwrap();
        std::fs::File::create_new(b.0.join("second"))
            .unwrap()
            .write_all(b"two")
            .unwrap();
        let scans = Scans::default();
        let options = ScanOptions::default();
        let cancel = CancelToken::default();
        let mut measured = Measurement::default();
        let mut expected = 0;
        for fixture in [&a, &b] {
            let single = scan::scan(&fixture.0, &options, &cancel, |_| {}).unwrap();
            expected += single.tree.root().allocated_bytes();
            assert!(
                measured
                    .visit(&part(fixture), &options, &cancel, &mut |_| true)
                    .is_ok()
            );
        }
        let Ok((scan, report)) = measured.finish("disk", 1, &cancel) else {
            panic!("expected a disk result");
        };
        assert_eq!(report.summary.file_count, 5);
        assert_eq!(report.summary.allocated_bytes, expected);
        assert!(report.summary.complete);
        assert_eq!(report.summary.directory_count, 4);
        scans.results.keep(1, scan).end(Ok(None));
        for partition in report.partitions {
            let PartitionReport::Measured {
                node_id, report, ..
            } = partition
            else {
                panic!("expected a measured partition");
            };
            assert_ne!(node_id, NodeId::ROOT);
            let tree = scans.results.scan(1).unwrap();
            assert_eq!(tree.tree.node(node_id).path(), report.root);
            assert_eq!(tree.tree.find(&report.root).unwrap().id(), node_id);
            assert!(scans.results.treemap(1, node_id, None).unwrap().len() > 1);
        }
        assert!(scans.plan(1, &[]).is_err());
        assert!(scans.results.path(1, NodeId::ROOT).is_err());
    }

    #[test]
    fn analysis_and_history_use_the_same_partition_ids_as_the_map() {
        const MIB: usize = 1024 * 1024;
        let a = Fixture::new("disk-analysed-a");
        let b = Fixture::new("disk-analysed-b");
        let (scans, settings) = with_settings("disk-history");
        let scans = scans.in_places(Places {
            home: Some(settings.0.clone()),
            ..Places::default()
        });
        let cancel = CancelToken::default();
        for fixture in [&a, &b] {
            File::create_new(fixture.0.join("web-app/package.json"))
                .unwrap()
                .write_all(b"{}")
                .unwrap();
            File::create_new(fixture.0.join("copy"))
                .unwrap()
                .write_all(&vec![1; 2 * MIB])
                .unwrap();
            std::fs::hard_link(fixture.0.join("copy"), fixture.0.join("other-name")).unwrap();
        }
        let save = |scan_id, time| {
            let mut measured = Measurement::default();
            for fixture in [&a, &b] {
                assert!(
                    measured
                        .visit(
                            &part(fixture),
                            &ScanOptions::default(),
                            &cancel,
                            &mut |_| true
                        )
                        .is_ok()
                );
            }
            let Ok((scan, _)) = measured.finish("disk", scan_id, &cancel) else {
                panic!("expected a disk result");
            };
            let kept = scans.results.keep(scan_id, scan);
            let saved = scans.save(&kept.scan, time).unwrap().unwrap();
            kept.end(Ok(Some(saved)));
            saved
        };
        let before = save(1, 1_000_000);
        let files = scans.results.large_files(1, MIB as u64, 10).unwrap();
        assert_eq!(files.count, 2);
        assert_ne!(files.files[0].directory, files.files[1].directory);
        let analysis = scans.analysis(1).unwrap();
        for fixture in [&a, &b] {
            let path = fixture.0.join("web-app");
            let project = analysis
                .analysis
                .projects
                .iter()
                .find(|p| p.path == path)
                .unwrap();
            assert_eq!(scans.results.path(1, project.id).unwrap(), path);
        }
        let (send, events) = mpsc::channel();
        scans
            .find_duplicates(1, MIB as u64, move |event| send.send(event).is_ok())
            .unwrap();
        loop {
            match events.recv_timeout(TIMEOUT).unwrap() {
                DuplicateEvent::Progress(_) => (),
                DuplicateEvent::Finished => break,
                other => panic!("unexpected search event {other:?}"),
            }
        }
        let found = scans.duplicate_groups(1, 0, 10).unwrap().unwrap();
        assert_eq!(found.group_count, 1);
        assert_eq!(found.file_count, 2);
        for copy in &found.groups[0].files {
            assert_eq!(copy.other_name_count, 1);
            let directory = scans.results.path(1, copy.directory).unwrap();
            assert_eq!(copy.path, directory.join("copy"));
            assert_eq!(copy.other_names, [directory.join("other-name")]);
        }
        let added = b.0.join("web-app/added");
        File::create_new(&added)
            .unwrap()
            .write_all(&vec![2; 17 * MIB])
            .unwrap();
        let after = save(2, 1_086_400);
        assert_eq!(scans.history(2).unwrap().snapshots.len(), 2);
        assert_eq!(scans.scanned_folders(), Vec::new());
        assert!(scans.since(2, Some(before)).unwrap().is_some());
        let comparison = scans.compare(2, before, after).unwrap();
        assert_eq!(comparison.comparison.new_files.files[0].path, added);
        let place = comparison.new_places[0].unwrap();
        assert_eq!(
            scans.results.path(2, place.directory).unwrap(),
            b.0.join("web-app")
        );
    }

    #[test]
    fn skipped_partitions_have_reasons_and_cancellation_keeps_the_previous_scan() {
        let a = Fixture::new("disk-skipped");
        let b = Fixture::new("disk-cancel");
        let scans = Scans::default();
        let events = scan_all(&scans, scans.add_root(a.0.clone()).id);
        let Some(ScanEvent::Finished { scan_id, .. }) = events.last() else {
            panic!("expected previous result");
        };
        let cancel = CancelToken::default();
        let mut measured = Measurement::default();
        let options = ScanOptions {
            excluded: vec![a.0.clone()],
            ..ScanOptions::default()
        };
        let mut stale = part(&b);
        stale.mount_id += 1;
        for partition in [part(&a), stale] {
            assert!(
                measured
                    .visit(&partition, &options, &cancel, &mut |_| true)
                    .is_ok()
            );
        }
        assert_eq!(measured.partitions.len(), 2);
        assert!(measured.partitions.iter().all(|p| matches!(p,
            PartitionReport::Skipped {reason, ..} if !reason.is_empty())));
        assert!(
            measured
                .visit(&part(&b), &options, &cancel, &mut |_| true)
                .is_ok()
        );
        cancel.cancel();
        assert!(matches!(
            measured.finish("disk", 3, &cancel),
            Err(Stopped::Cancelled)
        ));
        assert!(scans.results().is_kept(*scan_id));
        assert!(!scans.results().is_kept(3));
    }
}
