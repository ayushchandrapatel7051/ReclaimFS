// Generated from the Rust types by `cargo test -p reclaimfs-desktop`. Do not edit.

/**
 * An error as the UI receives it.
 */
export type CommandError = { code: ErrorCode,
/**
 * For display only.
 */
message: string, };

/**
 * What went wrong. The UI reacts to these and never to the message.
 */
export type ErrorCode = "volumes_unreadable" | "unknown_root" | "root_unavailable" | "scan_already_running" | "scan_failed" | "unknown_scan" | "unknown_directory" | "unknown_snapshot" | "history_unavailable" | "settings_unreadable" | "settings_not_saved" | "invalid_entry" | "preview_outdated" | "cleanup_running" | "cleanup_failed";

/**
 * A mounted, device-backed filesystem.
 */
export type Volume = {
/**
 * Where the filesystem is mounted, for display only.
 */
mountPoint: string,
/**
 * The mount source, for display only: usually a path under `/dev`, a dataset name for ZFS.
 */
device: string,
/**
 * Filesystem type as the kernel names it, for example `ext4`.
 */
fileSystem: string,
/**
 * Whether the filesystem is mounted read-only.
 */
readOnly: boolean,
/**
 * How full it is. `None` if that could not be read, for the reason in `problem`.
 */
capacity: Capacity | null,
/**
 * Why the capacity is unknown, for display. `None` if it is known.
 */
problem: string | null, };

export type Drive = { mountId: number, root: ScanRoot, disk: ScanRoot | null,
/**
 * The full mount shown in the disk scan when this volume is listed by an alias.
 */
diskMountPoint: string | null,
/**
 * Where the filesystem is mounted, for display only.
 */
mountPoint: string,
/**
 * The mount source, for display only: usually a path under `/dev`, a dataset name for ZFS.
 */
device: string,
/**
 * Filesystem type as the kernel names it, for example `ext4`.
 */
fileSystem: string,
/**
 * Whether the filesystem is mounted read-only.
 */
readOnly: boolean,
/**
 * How full it is. `None` if that could not be read, for the reason in `problem`.
 */
capacity: Capacity | null,
/**
 * Why the capacity is unknown, for display. `None` if it is known.
 */
problem: string | null, };

export type Listing = { id: number, shortcuts: Array<Shortcut>, };

export type Shortcut = { id: number, name: string, };

export type BrowseEntry = { id: number, name: string, kind: Kind | null, modified: number | null, mountId: number | null, accessible: boolean, };

export type BrowsePage = { entries: Array<BrowseEntry>, total: number, };

/**
 * How the space of a filesystem is divided.
 *
 * `total_bytes` always equals `used_bytes + reserved_bytes + available_bytes`.
 */
export type Capacity = {
/**
 * Size of the filesystem.
 */
totalBytes: number,
/**
 * Space in use.
 */
usedBytes: number,
/**
 * Space that an unprivileged user can still fill.
 */
availableBytes: number,
/**
 * Free space that the filesystem holds back, such as the 5% that ext4 keeps for root by default.
 */
reservedBytes: number, };

/**
 * A picked folder, as the UI knows it.
 */
export type ScanRoot = { id: number,
/**
 * For display only. The path itself stays in [`Scans`].
 */
path: string, };

/**
 * What a scan tells the UI: any number of `Progress`, then exactly one of the others.
 */
export type ScanEvent = { "type": "progress" } & Progress | { "type": "finished",
/**
 * Further questions about the result refer to it by this id.
 */
scanId: number, report: ScanReport, } | { "type": "diskFinished", report: DiskReport, } | { "type": "cancelled" } | { "type": "failed", error: CommandError, };

export type DiskReport = { scanId: number, summary: ScanReport, partitions: Array<PartitionReport>, };

export type PartitionReport = { "status": "measured", mountId: number, nodeId: NodeId, report: ScanReport, } | { "status": "skipped", mountId: number, path: string, reason: string, };

/**
 * How far a running scan is.
 */
export type Progress = {
/**
 * Entries found so far.
 */
entries: number,
/**
 * Disk space they use, with every hard-linked file counted once.
 */
allocatedBytes: number,
/**
 * The directory that was read last, for display.
 */
currentDirectory: string,
/**
 * Share of the volume that has been scanned, from 0 to 1. Known only when the scanned directory is
 * a whole volume whose filesystem reports how many files it holds.
 */
fraction: number | null, };

/**
 * What a scan found. The command line prints it as JSON, and the desktop app receives the same
 * fields. Paths are for display only: bytes that are not valid UTF-8 are replaced.
 */
export type ScanReport = {
/**
 * The scanned directory, with symlinks resolved.
 */
root: string,
/**
 * Disk space in use, including the directories themselves. Every hard-linked file counts once.
 */
allocatedBytes: number,
/**
 * Sum of the lengths of all files and symlinks.
 */
apparentBytes: number,
/**
 * Everything that is not a directory. Every name of a hard-linked file counts, and entries at a
 * boundary do not.
 */
fileCount: number,
/**
 * Directories, including the scanned one and leaving out those at a boundary.
 */
directoryCount: number,
/**
 * Whether every directory could be read. If not, the sizes are lower limits.
 */
complete: boolean,
/**
 * How many directories could not be read completely.
 */
unreadableCount: number,
/**
 * Those directories and the reasons, sorted by path.
 */
unreadable: Array<UnreadableDirectory>,
/**
 * How many files and directories were left out because the user excluded them. Their sizes are not
 * known.
 */
excludedCount: number,
/**
 * What the volume says is in use. Known only if the scanned directory is a whole volume.
 */
volume: VolumeUsage | null,
/**
 * Entries that disappeared while the scan ran. That is normal on a system in use.
 */
vanishedCount: number,
/**
 * The largest entries directly inside the scanned directory, largest first.
 */
largest: Array<EntryInfo>,
/**
 * How long the scan took, in milliseconds.
 */
elapsedMs: number, };

/**
 * The space that a scanned volume has in use, next to what the scan found.
 */
export type VolumeUsage = {
/**
 * Space in use on the volume when the scan ended.
 */
usedBytes: number,
/**
 * The part of it that the scan did not find. `None` if the scan found more than is in use, which
 * happens when copies of a file share their space.
 */
missingBytes: number | null, };

/**
 * A directory whose contents could not be read completely.
 */
export type UnreadableDirectory = {
/**
 * The directory.
 */
path: string,
/**
 * What the system reported.
 */
reason: string, };

/**
 * What is known about one entry of a scan.
 */
export type EntryInfo = {
/**
 * Its name, for display only. For the scanned directory this is the whole path.
 */
name: string,
/**
 * What the entry is.
 */
kind: Kind,
/**
 * Disk space in use, for a directory including everything below it.
 */
allocatedBytes: number,
/**
 * Sum of the lengths of all files and symlinks.
 */
apparentBytes: number,
/**
 * Files below, if this is a directory.
 */
fileCount: number,
/**
 * When the content last changed, in Unix seconds.
 */
modified: number,
/**
 * Whether everything below could be read. If not, the sizes are lower limits.
 */
complete: boolean,
/**
 * Whether the file has more than one hard link.
 */
hardLinked: boolean,
/**
 * Whether another name of the same file carries its size. The sizes are zero then.
 */
countedElsewhere: boolean,
/**
 * Why the scan did not measure this entry, if it did not. The sizes are unknown then, not zero.
 */
boundary: Boundary | null,
/**
 * What is mounted here, if the boundary is a mount point.
 */
mounted: Mounted | null, };

/**
 * What an entry is. Symlinks are never followed.
 */
export type Kind = "directory" | "file" | "symlink" | "other";

/**
 * Why the scan stopped at an entry. Such an entry is in the tree, but it has no size and no contents.
 */
export type Boundary = "mountPoint" | "otherFileSystem" | "excluded";

/**
 * What is mounted at an entry where the scan stopped.
 */
export type Mounted = {
/**
 * The mount source, for display only: usually a path under `/dev`, or a name such as `proc`.
 */
device: string,
/**
 * Filesystem type as the kernel names it, for example `ext4`.
 */
fileSystem: string, };

/**
 * Identifies one entry of one [`ScanTree`].
 */
export type NodeId = number;

/**
 * An entry of a scan, with the id that further questions about it need.
 */
export type Item = {
/**
 * Identifies the entry in its scan.
 */
id: NodeId,
/**
 * If this is a mount boundary, its id at scan time.
 */
mountId: number | null,
/**
 * How its size has changed since the snapshot that the listing is compared with. `None` without
 * one, and for an entry that has no size of its own.
 */
change: Change | null,
/**
 * Its name, for display only. For the scanned directory this is the whole path.
 */
name: string,
/**
 * What the entry is.
 */
kind: Kind,
/**
 * Disk space in use, for a directory including everything below it.
 */
allocatedBytes: number,
/**
 * Sum of the lengths of all files and symlinks.
 */
apparentBytes: number,
/**
 * Files below, if this is a directory.
 */
fileCount: number,
/**
 * When the content last changed, in Unix seconds.
 */
modified: number,
/**
 * Whether everything below could be read. If not, the sizes are lower limits.
 */
complete: boolean,
/**
 * Whether the file has more than one hard link.
 */
hardLinked: boolean,
/**
 * Whether another name of the same file carries its size. The sizes are zero then.
 */
countedElsewhere: boolean,
/**
 * Why the scan did not measure this entry, if it did not. The sizes are unknown then, not zero.
 */
boundary: Boundary | null,
/**
 * What is mounted here, if the boundary is a mount point.
 */
mounted: Mounted | null, };

/**
 * A directory on the way from the scanned directory to another one.
 */
export type Crumb = {
/**
 * Identifies the directory in its scan.
 */
id: NodeId,
/**
 * Its name, for display only. For the scanned directory this is the whole path.
 */
name: string, };

/**
 * One page of the contents of a directory.
 */
export type DirectoryPage = {
/**
 * The directory itself.
 */
directory: Item,
/**
 * The directories above it, starting with the scanned one. Empty for the scanned directory.
 */
ancestors: Array<Crumb>,
/**
 * How many entries the directory has.
 */
total: number,
/**
 * Position of the first entry of this page.
 */
offset: number,
/**
 * The entries of this page.
 */
items: Array<Item>, };

/**
 * The order of a listing. What has no known value comes last in both directions: entries that were not
 * measured when sorting by size or files, and those with an unknown change when sorting by change.
 * Entries that are otherwise equal are sorted by name.
 */
export type Sort = {
/**
 * What to sort by.
 */
key: SortKey,
/**
 * Largest, newest or last in the alphabet first.
 */
descending: boolean, };

/**
 * What a listing is sorted by.
 */
export type SortKey = "name" | "size" | "files" | "modified" | "change";

/**
 * One area of the map. Its size stands for the disk space in use.
 */
export type Tile = {
/**
 * Position of the directory around this tile in the list of tiles. `None` for the first tile,
 * which is the directory that the map is of. A directory always comes before what is in it.
 */
parent: number | null,
/**
 * Disk space in use, for a directory including everything below it.
 */
allocatedBytes: number, } & ({ "type": "item",
/**
 * Identifies the entry in its scan.
 */
id: NodeId,
/**
 * Its name, for display only. For the scanned directory this is the whole path.
 */
name: string,
/**
 * What the entry is.
 */
kind: Kind,
/**
 * Files below, if this is a directory.
 */
fileCount: number,
/**
 * Whether everything below could be read. If not, the size is a lower limit.
 */
complete: boolean,
/**
 * How its size has changed since the snapshot that the map is compared with. `None` without
 * one.
 */
change: Change | null, } | { "type": "smaller",
/**
 * How many entries of that directory it stands for.
 */
count: number, });

/**
 * What a [`Tile`] stands for.
 */
export type TileContent = { "type": "item",
/**
 * Identifies the entry in its scan.
 */
id: NodeId,
/**
 * Its name, for display only. For the scanned directory this is the whole path.
 */
name: string,
/**
 * What the entry is.
 */
kind: Kind,
/**
 * Files below, if this is a directory.
 */
fileCount: number,
/**
 * Whether everything below could be read. If not, the size is a lower limit.
 */
complete: boolean,
/**
 * How its size has changed since the snapshot that the map is compared with. `None` without
 * one.
 */
change: Change | null, } | { "type": "smaller",
/**
 * How many entries of that directory it stands for.
 */
count: number, };

/**
 * The files of a scan from a chosen size on.
 */
export type LargeFiles = {
/**
 * How many files are that large. `files` can hold fewer of them.
 */
count: number,
/**
 * Disk space that all of them use together.
 */
allocatedBytes: number,
/**
 * The files, largest first.
 */
files: Array<LargeFile>, };

/**
 * One of the [`LargeFiles`].
 */
export type LargeFile = {
/**
 * Identifies the file in its scan.
 */
id: NodeId,
/**
 * Identifies the directory that holds it.
 */
directory: NodeId,
/**
 * The whole path, for display only.
 */
path: string,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * Length of the file.
 */
apparentBytes: number,
/**
 * When the content last changed, in Unix seconds.
 */
modified: number,
/**
 * Whether the file has more than one hard link. Its space is free only when all are removed.
 */
hardLinked: boolean, };

/**
 * What was recognised in a scan.
 */
export type AnalysisReport = {
/**
 * Its lists have at most 1,000 projects and 2,000 findings, those that free the most.
 */
analysis: Analysis,
/**
 * How many projects there are.
 */
projectCount: number,
/**
 * How many findings there are.
 */
findingCount: number, };

/**
 * What developer tools have put into the scanned directory, and what all of it is for.
 */
export type Analysis = {
/**
 * The projects, those that free the most first.
 */
projects: Array<Project>,
/**
 * Everything that was recognised, in projects and outside of them. What frees the most comes
 * first.
 */
findings: Array<Finding>,
/**
 * The scanned directory by what it is used for. Every byte is in one category, so together they
 * have the size of the scanned directory. The largest comes first, and what is left comes last.
 */
categories: Array<CategoryTotal>,
/**
 * Tools and frameworks that are installed in more than one version.
 */
versions: Array<ToolVersions>,
/**
 * What the filesystem gets back if all findings of low risk are removed together.
 */
lowRisk: Reclaimable,
/**
 * What it gets back if those that need a look first are removed as well.
 */
reclaimable: Reclaimable, };

/**
 * A directory with source code. A repository with several packages is one project.
 */
export type Project = {
/**
 * Identifies its directory in the scan.
 */
id: NodeId,
/**
 * The name of its directory, for display only.
 */
name: string,
/**
 * The whole path of its directory, for display only.
 */
path: string,
/**
 * The languages and tools whose files describe it, sorted.
 */
ecosystems: Array<Ecosystem>,
/**
 * What Git says about it. `None` if it is not in a repository.
 */
git: GitState | null,
/**
 * Disk space that the project uses by itself. A file with several names counts once, and a
 * project inside this one does not count. It is the sum of the next four.
 */
allocatedBytes: number,
/**
 * What is none of the following.
 */
sourceBytes: number,
/**
 * The `.git` directory.
 */
historyBytes: number,
/**
 * Installed packages.
 */
dependencyBytes: number,
/**
 * What builds left behind, with their caches.
 */
buildBytes: number,
/**
 * Whether everything in it could be read. If not, the sizes are lower limits.
 */
complete: boolean,
/**
 * What the filesystem gets back if every finding in it that is not protected is removed.
 */
reclaimable: Reclaimable,
/**
 * When a file of the source last changed, in Unix seconds. `None` if there is no such file.
 */
lastChange: number | null,
/**
 * When the last commit was made, in Unix seconds, if it is a repository with commits.
 */
lastCommit: number | null,
/**
 * What does not look right with the project as a whole. The findings in it have their own.
 */
issues: Array<Issue>,
/**
 * The folder in the settings because of which nothing in it is suggested for removal: its own, or
 * one around it. For display only.
 */
keptBy: string | null, };

/**
 * What Git says about uncommitted changes.
 */
export type GitState = { "type": "clean" } | { "type": "changed",
/**
 * How many files differ from the last commit or are new. A new directory counts as one.
 */
count: number, } | { "type": "unknown",
/**
 * Why not, as a sentence without a full stop.
 */
reason: string, };

/**
 * A directory that a developer tool created and that can probably be removed.
 */
export type Finding = {
/**
 * Identifies the directory in its scan.
 */
id: NodeId,
/**
 * The whole path, for display only.
 */
path: string,
/**
 * The detector that recognised it, for example `node-modules`. Stays the same between versions.
 */
detector: string,
/**
 * What it is, for example `npm packages`.
 */
title: string,
/**
 * What it is for.
 */
group: Group,
/**
 * The language or tool that it belongs to.
 */
ecosystem: Ecosystem,
/**
 * The project that holds it. `None` for what all projects share, such as a package cache.
 */
project: NodeId | null,
/**
 * Disk space that this directory uses by itself. A file with several names counts once.
 */
allocatedBytes: number,
/**
 * Whether everything in it could be read. If not, the size is a lower limit.
 */
complete: boolean,
/**
 * When something in it last changed, in Unix seconds. This never makes it safe to remove.
 */
modified: number,
/**
 * What the filesystem gets back if only this is removed.
 */
reclaimable: Reclaimable,
/**
 * How sure it is that the directory is what the title says.
 */
confidence: Confidence,
/**
 * What removing it could cost.
 */
risk: Risk,
/**
 * Why the risk is not low, as sentences. Empty if it is low.
 */
reasons: Array<string>,
/**
 * The facts that it was recognised by, as sentences.
 */
evidence: Array<string>,
/**
 * What does not look right.
 */
issues: Array<Issue>,
/**
 * What brings it back.
 */
restoration: Restoration,
/**
 * The command with which its own tool removes it, if there is one. `ReclaimFS` only shows it.
 */
cleanup: string | null, };

/**
 * What a finding is for.
 */
export type Group = "dependencies" | "buildOutput" | "cache" | "toolchain" | "deviceData" | "history";

/**
 * The language or tool that something belongs to.
 */
export type Ecosystem = "node" | "python" | "rust" | "java" | "go" | "cpp" | "flutter" | "android" | "git" | "other";

/**
 * How sure it is that a directory is what it looks like.
 */
export type Confidence = "confirmed" | "inferred";

/**
 * What removing something could cost.
 */
export type Risk = "low" | "review" | "protected";

/**
 * What the filesystem gets back if something is removed.
 *
 * An unknown amount is a value of its own, so that it cannot be added up as zero by accident.
 */
export type Reclaimable = { "type": "exact", "bytes": number } | { "type": "atLeast", "bytes": number } | { "type": "atMost", "bytes": number } | { "type": "unknown" };

/**
 * What brings a removed directory back.
 */
export type Restoration = {
/**
 * The command to run in the project, for example `npm ci`. `None` if its tool fills it again by
 * itself, or if nothing brings it back.
 */
command: string | null,
/**
 * Whether that downloads something.
 */
downloads: boolean, };

/**
 * Something about a finding or a project that does not look right.
 */
export type Issue = {
/**
 * What kind of problem it is.
 */
kind: IssueKind,
/**
 * What exactly was found, as a sentence.
 */
detail: string, };

/**
 * The kinds of problems that are looked for.
 */
export type IssueKind = "broken" | "incomplete" | "noManifest" | "noLockfile" | "localPackages" | "abandoned";

/**
 * The space of one [`Category`].
 */
export type CategoryTotal = {
/**
 * What it is for.
 */
category: Category,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * Whether everything in it could be read. If not, the size is a lower limit.
 */
complete: boolean,
/**
 * What the filesystem gets back if every finding in it that is not protected is removed. Unknown
 * for a category that no detector knows anything about.
 */
reclaimable: Reclaimable, };

/**
 * What something is for.
 */
export type Category = "applications" | "development" | "aiModels" | "containers" | "downloads" | "caches" | "documents" | "media" | "trash" | "other";

/**
 * A tool or framework that is installed in more than one version.
 */
export type ToolVersions = {
/**
 * For example `Node.js` or `PyTorch`.
 */
name: string,
/**
 * Every place where it is installed, by version, the newest first.
 */
installed: Array<InstalledVersion>, };

/**
 * One place where a tool or framework is installed.
 */
export type InstalledVersion = {
/**
 * The version as the tool writes it, for example `22.4.1`.
 */
version: string,
/**
 * The finding that it is a part of.
 */
finding: NodeId, };

/**
 * What a search for duplicates tells the UI: any number of `Progress`, then exactly one of the others.
 */
export type DuplicateEvent = { "type": "progress" } & SearchProgress | { "type": "finished" } | { "type": "cancelled" } | { "type": "failed", error: CommandError, };

/**
 * How far a running search is.
 */
export type SearchProgress = {
/**
 * What it is doing. The figures are about this step and start again with the next one.
 */
step: SearchStep,
/**
 * Files that are done.
 */
doneFiles: number,
/**
 * All files of this step.
 */
totalFiles: number,
/**
 * Length of the files that are done, and of what has been read of the others.
 */
doneBytes: number,
/**
 * Length of all files of this step.
 */
totalBytes: number, };

/**
 * The steps of a search, in this order.
 */
export type SearchStep = "comparing" | "reading";

/**
 * What a search found. Paths are for display only: bytes that are not valid UTF-8 are replaced.
 */
export type DuplicateReport = {
/**
 * Files that are shorter than this were left out.
 */
minBytes: number,
/**
 * How many groups there are. `groups` can hold fewer of them.
 */
groupCount: number,
/**
 * How many files all groups have together.
 */
fileCount: number,
/**
 * What the filesystem gets back if only one file of each group stays, whichever it is.
 */
reclaimable: Reclaimable,
/**
 * The groups that were asked for. Those that free the most come first.
 */
groups: Array<DuplicateGroup>,
/**
 * Disk space of folders that belong to programs. Their files were not compared.
 */
leftOutBytes: number,
/**
 * Files that could not be read. Copies of them can be missing here.
 */
unreadableCount: number,
/**
 * Files that are no longer as the scan saw them. They were not compared.
 */
changedCount: number,
/**
 * How much was read to find this out.
 */
readBytes: number,
/**
 * How long the search took, in milliseconds.
 */
elapsedMs: number,
/**
 * Why the next search cannot do without reading the same files again, for display. `None` if it
 * can.
 */
storeProblem: string | null, };

/**
 * Files with the same content.
 */
export type DuplicateGroup = {
/**
 * Length of each file.
 */
apparentBytes: number,
/**
 * What the filesystem gets back if only one of them stays, whichever it is. Files that have to
 * stay do not count.
 */
reclaimable: Reclaimable,
/**
 * How many files there are. `files` can hold fewer of them.
 */
fileCount: number,
/**
 * The files, sorted by path.
 */
files: Array<DuplicateFile>, };

/**
 * One file of a [`DuplicateGroup`].
 */
export type DuplicateFile = {
/**
 * Identifies the file in its scan.
 */
id: NodeId,
/**
 * Identifies the directory that holds it.
 */
directory: NodeId,
/**
 * The whole path, for display only.
 */
path: string,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * When the content last changed, in Unix seconds.
 */
modified: number,
/**
 * The whole paths of its other names in the scanned directory, for display only. The file is gone
 * only when all of its names are.
 */
otherNames: string[],
/**
 * How many of them there are. `other_names` can hold fewer.
 */
otherNameCount: number,
/**
 * How many names it has outside of the scanned directory. As long as there is one, removing the
 * file here frees nothing.
 */
outsideNameCount: number,
/**
 * Whether it shares disk space with another file, such as a copy that was made with `cp`.
 */
sharesSpace: boolean,
/**
 * Why it has to stay. `None` if it may be removed.
 */
protected: Protection | null, };

/**
 * Why a file has to stay.
 */
export type Protection = "kept" | "otherUser";

/**
 * The scans that a result can be compared with.
 */
export type History = {
/**
 * Whether the settings say that finished scans are saved.
 */
enabled: boolean,
/**
 * The snapshot of the result itself. `None` if it was not saved.
 */
current: SnapshotId | null,
/**
 * Every snapshot that the result can be compared with, newest first, with its own among them.
 */
snapshots: Array<Snapshot>,
/**
 * Why the result could not be saved or the earlier ones not be read, for display only.
 */
problem: string | null, };

/**
 * An earlier scan and its totals.
 */
export type Snapshot = {
/**
 * Identifies it in the database.
 */
id: SnapshotId,
/**
 * The scanned directory.
 */
root: string,
/**
 * When the scan ended, in Unix seconds.
 */
takenAt: number,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * Everything that is not a directory.
 */
fileCount: number,
/**
 * Directories, including the scanned one.
 */
directoryCount: number,
/**
 * How many directories could not be read completely. If there are any, the sizes are lower limits.
 */
unreadableCount: number,
/**
 * How full the filesystem was that holds the directory, if it said so.
 */
volume: Capacity | null,
/**
 * Whether it stays until somebody removes it. The others are thinned out as they get older.
 */
pinned: boolean, };

/**
 * Identifies a snapshot in the database. People type it, so it is short, and it is never given to
 * another snapshot.
 */
export type SnapshotId = number;

/**
 * How the size of an entry has changed since an earlier scan.
 */
export type Change = { "type": "known",
/**
 * How much it has grown. Negative if it has shrunk.
 */
bytes: number,
/**
 * Whether both sizes are exact. If not, something in it could not be read then or now.
 */
exact: boolean, } | { "type": "new" } | { "type": "small" };

/**
 * Two snapshots compared, and where to find what the comparison names.
 */
export type ComparisonReport = {
/**
 * The places of `grown` in the result, in the same order. `None` for what is not in it.
 */
grownPlaces: Array<Place | null>,
/**
 * The same for `shrunk`.
 */
shrunkPlaces: Array<Place | null>,
/**
 * The same for the files in `newFiles`.
 */
newPlaces: Array<Place | null>,
/**
 * The same for the present paths in `movedFiles`.
 */
movedPlaces: Array<Place | null>,
/**
 * The same for `growingLogs`.
 */
logPlaces: Array<Place | null>,
/**
 * The earlier snapshot.
 */
before: Snapshot,
/**
 * The later one.
 */
after: Snapshot,
/**
 * All growth together. Without what has shrunk, which is counted apart, so that a loss in one
 * place does not hide a growth in another.
 */
grownBytes: number,
/**
 * Everything that has shrunk, together.
 */
shrunkBytes: number,
/**
 * Where the growth was, most first. No byte is counted in two of these.
 */
grown: Array<Growth>,
/**
 * The same for what has shrunk. The bytes say by how much.
 */
shrunk: Array<Growth>,
/**
 * Files that are large now, and were not there or small before. Without those that were moved.
 */
newFiles: FileChanges,
/**
 * Files that were large before, and are not there now or small. Without those that were moved.
 */
deletedFiles: FileChanges,
/**
 * Large files that have another path now, largest first.
 */
movedFiles: Array<MovedFile>,
/**
 * How many were moved, also those that are not listed.
 */
movedCount: number,
/**
 * Log files that have grown, those that grow the fastest first.
 */
growingLogs: Array<LogGrowth>, };

/**
 * What has changed from one snapshot to a later one.
 *
 * A snapshot leaves out small things, so where something is missing on one side, its size there was
 * anything from zero up to just under [`DIRECTORY_BYTES`](super::DIRECTORY_BYTES) or
 * [`FILE_BYTES`](super::FILE_BYTES). The sizes of the directories around it are exact. Of all the
 * sizes that fit both, the ones with the least change are taken. So:
 *
 * - [`Self::grown_bytes`] minus [`Self::shrunk_bytes`] is exactly the difference of the two totals.
 * - Neither is more than what really grew or shrunk. A change that the records cannot show, such as
 *   one file growing while its small neighbour shrinks, is missing from both.
 * - The same holds for the change inside a directory that both snapshots have. Of an entry that only
 *   one has, the row can be off by less than the limit above.
 *
 * Sizes are only as good as the scans: see [`Growth::exact`].
 *
 * A moved file is neither growth nor loss, because it takes no more space than before.
 */
export type Comparison = {
/**
 * The earlier snapshot.
 */
before: Snapshot,
/**
 * The later one.
 */
after: Snapshot,
/**
 * All growth together. Without what has shrunk, which is counted apart, so that a loss in one
 * place does not hide a growth in another.
 */
grownBytes: number,
/**
 * Everything that has shrunk, together.
 */
shrunkBytes: number,
/**
 * Where the growth was, most first. No byte is counted in two of these.
 */
grown: Array<Growth>,
/**
 * The same for what has shrunk. The bytes say by how much.
 */
shrunk: Array<Growth>,
/**
 * Files that are large now, and were not there or small before. Without those that were moved.
 */
newFiles: FileChanges,
/**
 * Files that were large before, and are not there now or small. Without those that were moved.
 */
deletedFiles: FileChanges,
/**
 * Large files that have another path now, largest first.
 */
movedFiles: Array<MovedFile>,
/**
 * How many were moved, also those that are not listed.
 */
movedCount: number,
/**
 * Log files that have grown, those that grow the fastest first.
 */
growingLogs: Array<LogGrowth>, };

/**
 * A directory or a file that explains a part of the change.
 */
export type Growth = {
/**
 * For display only.
 */
path: string,
/**
 * A directory or a file.
 */
kind: Kind,
/**
 * By how much it has grown or shrunk. Without what other rows explain, if [`Self::is_rest`].
 */
bytes: number,
/**
 * How large it was. `None` if it was not there or too small to be recorded.
 */
beforeBytes: number | null,
/**
 * How large it is now, in the same way.
 */
afterBytes: number | null,
/**
 * Whether something in this directory has a row of its own. Then this row is about the rest.
 */
isRest: boolean,
/**
 * Whether everything in it could be read both times. If not, the change may only seem to be one.
 */
exact: boolean, };

/**
 * Files that appeared or disappeared.
 */
export type FileChanges = {
/**
 * How many there are, also those that are not listed.
 */
count: number,
/**
 * Disk space of all of them.
 */
allocatedBytes: number,
/**
 * The largest ones, largest first.
 */
files: Array<FileChange>, };

/**
 * One of the [`FileChanges`].
 */
export type FileChange = {
/**
 * For display only.
 */
path: string,
/**
 * Disk space in use, in the snapshot that has the file.
 */
allocatedBytes: number,
/**
 * When the content last changed, in Unix seconds.
 */
modified: number, };

/**
 * A file with another path than before.
 */
export type MovedFile = {
/**
 * Where it was, for display only.
 */
from: string,
/**
 * Where it is now, for display only.
 */
to: string,
/**
 * Disk space in use.
 */
allocatedBytes: number, };

/**
 * A log file that has grown.
 */
export type LogGrowth = {
/**
 * For display only.
 */
path: string,
/**
 * How large it was. `None` if it was not there or too small to be recorded.
 */
beforeBytes: number | null,
/**
 * How large it is now.
 */
afterBytes: number,
/**
 * How much it has grown per day, on average. At least this much if the earlier size is `None`.
 */
bytesPerDay: number, };

/**
 * Where an entry is in the result.
 */
export type Place = { id: NodeId,
/**
 * The folder that holds it. For the scanned folder this is the folder itself.
 */
directory: NodeId, };

/**
 * A folder that was scanned before, with what the last scan of it found.
 */
export type ScannedFolder = {
/**
 * To scan it again.
 */
root: ScanRoot,
/**
 * Its newest snapshot.
 */
snapshot: Snapshot, };

/**
 * What the user chose.
 */
export type SettingsReport = {
/**
 * The file they are in, for display only. Empty if there is none, for lack of a home directory.
 */
file: string,
/**
 * The folder `reclaimfs-data` next to the program that holds everything, for display only.
 * `None` if the app is not portable.
 */
portableFolder: string | null,
/**
 * What scans leave out: an absolute path, or a name in which `*` and `?` stand for other characters.
 */
exclude: Array<string>,
/**
 * Folders in which nothing is suggested for removal. Scans still measure them.
 */
keep: Array<string>,
/**
 * Whether every finished scan is saved as a snapshot.
 */
snapshots: boolean, };

/**
 * Something that the user picked in a result.
 */
export type Choice = { "type": "finding", "id": NodeId } | { "type": "copy", "id": NodeId };

/**
 * A preview in a form that can be shown, printed or sent to the user interface.
 */
export type CleanupPreview = {
/**
 * What would be done.
 */
action: Action,
/**
 * Stands for exactly this preview. Approving needs it back.
 */
code: string,
/**
 * The items, those that free the most first.
 */
items: Array<PreviewItem>,
/**
 * What was picked but stays, and why.
 */
leftOut: Array<LeftOut>,
/**
 * What the filesystem gets back at once. Moving to the trash frees nothing.
 */
freedNow: Reclaimable,
/**
 * What it gets back once the items are removed from the trash as well.
 */
freedAfterEmptying: Reclaimable,
/**
 * When it can no longer be approved, in Unix seconds.
 */
expiresAt: number, };

/**
 * One item of a [`CleanupPreview`].
 */
export type PreviewItem = {
/**
 * For a purge or a restore: the row of the journal.
 */
item: ItemId | null,
/**
 * Where it is, or for a purge or a restore where it was. For display only.
 */
path: string,
/**
 * What it is, for example `npm packages`.
 */
what: string,
/**
 * Where it would be afterwards. `None` for a purge. For display only.
 */
goesTo: string | null,
/**
 * For a duplicate: the copy that stays. For display only.
 */
stays: string | null,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * What the filesystem gets back if only this is gone for good.
 */
reclaimable: Reclaimable,
/**
 * What removing it could cost.
 */
risk: Risk,
/**
 * Why the risk is not low, as sentences.
 */
reasons: Array<string>,
/**
 * How it is known what it is, as sentences.
 */
evidence: Array<string>,
/**
 * What brings it back once it is gone for good.
 */
restoration: Restoration, };

/**
 * Something that was picked but stays, and why.
 */
export type LeftOut = {
/**
 * The whole path, for display only.
 */
path: string,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * Why it stays, as sentences. There is at least one.
 */
reasons: Array<string>, };

/**
 * What a run does with its items.
 */
export type Action = "trash" | "purge" | "restore";

/**
 * Identifies one item of one run in the journal. People type these numbers.
 */
export type ItemId = number;

/**
 * How far an item is.
 */
export type ItemState = "approved" | "started" | "done" | "skipped" | "failed" | "lost";

/**
 * What a cleanup tells the UI: any number of `Progress`, then exactly one of the others.
 */
export type CleanupEvent = { "type": "progress" } & RunProgress | { "type": "finished", report: RunReport, } | { "type": "failed", error: CommandError, };

/**
 * How far a run is.
 */
export type RunProgress = {
/**
 * Items that are finished.
 */
done: number,
/**
 * All items.
 */
total: number,
/**
 * The item that is next, for display only. Empty at the end.
 */
current: string, };

/**
 * What a run has done.
 */
export type RunReport = {
/**
 * What was approved.
 */
action: Action,
/**
 * Every item, in the order in which they were handled.
 */
items: Array<ItemResult>,
/**
 * Why it stopped before the end, as a sentence. `None` if it did not.
 */
stopped: string | null,
/**
 * What the filesystem should have got back by now.
 */
expected: Reclaimable,
/**
 * By how much the free space has grown. Other programs change it too. `None` if nobody can tell.
 */
measuredBytes: number | null, };

/**
 * What became of one item.
 */
export type ItemResult = {
/**
 * Its row in the journal.
 */
item: ItemId,
/**
 * Where it was, for display only.
 */
path: string,
/**
 * What it is.
 */
what: string,
/**
 * Disk space in use.
 */
allocatedBytes: number,
/**
 * How far it got.
 */
state: ItemState,
/**
 * Why it was skipped or failed, as a sentence.
 */
detail: string | null, };

/**
 * Everything that was moved to the trash, the last first.
 */
export type CleanupHistory = {
/**
 * The items.
 */
items: Array<CleanedItem>,
/**
 * Disk space still in this computer's trash, counted once per file. Unknown if an item is
 * unreachable or cannot be measured.
 */
inTrashBytes: number | null, };

/**
 * Something that the user agreed to move to the trash.
 */
export type CleanedItem = {
/**
 * Its row in the journal.
 */
item: ItemId,
/**
 * Where it was, for display only.
 */
path: string,
/**
 * What it is.
 */
what: string,
/**
 * Disk space it used.
 */
allocatedBytes: number,
/**
 * When that was, in Unix seconds.
 */
at: number,
/**
 * Where it is now.
 */
whereabouts: Whereabouts,
/**
 * Why something did not work, as a sentence.
 */
detail: string | null, };

/**
 * Where something is that was to be moved to the trash.
 */
export type Whereabouts = "inTrash" | "gone" | "restored" | "purged" | "partlyPurged" | "unreachable" | "elsewhere" | "notMoved" | "lost";
