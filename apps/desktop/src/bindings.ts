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
export type ErrorCode = "volumes_unreadable" | "unknown_root" | "root_unavailable" | "scan_already_running" | "scan_failed" | "unknown_scan" | "unknown_directory";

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
scanId: number, report: ScanReport, } | { "type": "cancelled" } | { "type": "failed", error: CommandError, };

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
 * The order of a listing. Entries that were not measured come last when sorting by size or files, in
 * both directions, because their value is unknown. Entries that are otherwise equal are sorted by
 * name.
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
export type SortKey = "name" | "size" | "files" | "modified";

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
complete: boolean, } | { "type": "smaller",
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
complete: boolean, } | { "type": "smaller",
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
