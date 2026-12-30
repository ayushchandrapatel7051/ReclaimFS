//! Keeps the TypeScript types of the UI in step with the Rust types that the commands return.

use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use reclaimfs_cleanup::{
    CleanedItem, CleanupHistory, CleanupPreview, ItemResult, PreviewItem, RunProgress, RunReport,
    Whereabouts,
};
use reclaimfs_core::detect::{
    Analysis, Category, CategoryTotal, Confidence, Ecosystem, Finding, GitState, Group,
    InstalledVersion, Issue, IssueKind, Project, Reclaimable, Restoration, Risk, ToolVersions,
};
use reclaimfs_core::duplicates::{
    DuplicateFile, DuplicateGroup, DuplicateReport, Protection, SearchProgress, SearchStep,
};
use reclaimfs_core::explore::{
    Crumb, DirectoryPage, Item, LargeFile, LargeFiles, Sort, SortKey, Tile, TileContent,
};
use reclaimfs_core::plan::{Choice, LeftOut};
use reclaimfs_core::scan::{
    EntryInfo, Mounted, Progress, ScanReport, UnreadableDirectory, VolumeUsage,
};
use reclaimfs_core::snapshots::{
    Change, Comparison, FileChange, FileChanges, Growth, LogGrowth, MovedFile, Snapshot, SnapshotId,
};
use reclaimfs_core::store::journal::{Action, ItemId, ItemState};
use reclaimfs_core::tree::{Boundary, Kind, NodeId};
use reclaimfs_core::volumes::{Capacity, Volume};
use ts_rs::{Config, TS};

use crate::cleanup::CleanupEvent;
use crate::error::{CommandError, ErrorCode};
use crate::scans::{
    AnalysisReport, BrowseEntry, BrowsePage, ComparisonReport, DiskReport, Drive, DuplicateEvent,
    History, Listing, PartitionReport, Place, ScanEvent, ScanRoot, ScannedFolder, Shortcut,
};
use crate::settings::SettingsReport;

const HEADER: &str =
    "// Generated from the Rust types by `cargo test -p reclaimfs-desktop`. Do not edit.\n";

/// Declares every type that crosses the border between Rust and the UI.
fn declarations() -> String {
    // JavaScript has one type for numbers. It is exact up to 2^53, which is 9 PB.
    let config = Config::new().with_large_int("number");
    let mut text = HEADER.to_owned();
    macro_rules! declare {
        ($($type:ty),* $(,)?) => {$(
            text.push('\n');
            text.push_str(&<$type as TS>::docs().unwrap_or_default());
            text.push_str("export ");
            text.push_str(&<$type as TS>::decl(&config));
            text.push('\n');
        )*};
    }
    declare![
        CommandError,
        ErrorCode,
        Volume,
        Drive,
        Listing,
        Shortcut,
        BrowseEntry,
        BrowsePage,
        Capacity,
        ScanRoot,
        ScanEvent,
        DiskReport,
        PartitionReport,
        Progress,
        ScanReport,
        VolumeUsage,
        UnreadableDirectory,
        EntryInfo,
        Kind,
        Boundary,
        Mounted,
        NodeId,
        Item,
        Crumb,
        DirectoryPage,
        Sort,
        SortKey,
        Tile,
        TileContent,
        LargeFiles,
        LargeFile,
        AnalysisReport,
        Analysis,
        Project,
        GitState,
        Finding,
        Group,
        Ecosystem,
        Confidence,
        Risk,
        Reclaimable,
        Restoration,
        Issue,
        IssueKind,
        CategoryTotal,
        Category,
        ToolVersions,
        InstalledVersion,
        DuplicateEvent,
        SearchProgress,
        SearchStep,
        DuplicateReport,
        DuplicateGroup,
        DuplicateFile,
        Protection,
        History,
        Snapshot,
        SnapshotId,
        Change,
        ComparisonReport,
        Comparison,
        Growth,
        FileChanges,
        FileChange,
        MovedFile,
        LogGrowth,
        Place,
        ScannedFolder,
        SettingsReport,
        Choice,
        CleanupPreview,
        PreviewItem,
        LeftOut,
        Action,
        ItemId,
        ItemState,
        CleanupEvent,
        RunProgress,
        RunReport,
        ItemResult,
        CleanupHistory,
        CleanedItem,
        Whereabouts,
    ];
    // ts-rs ends some lines with a space.
    let lines: Vec<_> = text.lines().map(str::trim_end).collect();
    lines.join("\n") + "\n"
}

#[test]
fn the_typescript_types_match_the_rust_types() {
    let checked_in = Path::new(env!("CARGO_MANIFEST_DIR")).join("../src/bindings.ts");
    let expected = declarations();
    if fs::read_to_string(&checked_in).is_ok_and(|current| current == expected) {
        return;
    }
    let name = format!("reclaimfs-bindings-{}.ts", std::process::id());
    let updated = std::env::temp_dir().join(name);
    let mut file = File::create_new(&updated).unwrap();
    file.write_all(expected.as_bytes()).unwrap();
    panic!(
        "The Rust types have changed. To update the UI, run:\n  cp {} apps/desktop/src/bindings.ts",
        updated.display(),
    );
}
