# Architecture

The volume list, the folder scanner, and the views that explore a scan exist today. Every other part is marked with the phase of the [plan](../PLAN.md) that builds it. For what the product does see [SPEC.md](SPEC.md), for the rules about removing data [SAFETY.md](SAFETY.md), and for the reasons behind choices [DECISIONS.md](DECISIONS.md).

- [Crates](#crates)
- [Scanner](#scanner)
- [Scan tree](#scan-tree)
- [Detectors](#detectors)
- [Duplicates](#duplicates)
- [Database](#database)
- [Snapshots and comparison](#snapshots-and-comparison)
- [IPC](#ipc)
- [Concurrency and cancellation](#concurrency-and-cancellation)
- [Performance targets](#performance-targets)
- [Testing](#testing)
- [Platforms](#platforms)

## Crates

```mermaid
flowchart TD
    UI["React UI"] -->|IPC| Desktop["reclaimfs-desktop"]
    CLI["reclaimfs-cli"] --> Core["reclaimfs-core"]
    Desktop --> Core
    CLI --> Cleanup["reclaimfs-cleanup"]
    Desktop --> Cleanup
    Cleanup --> Core
```

| Part | Does | Must not |
|---|---|---|
| `reclaimfs-core` | Reads volumes and files, analyses them, stores snapshots, proposes plans | Change user files, print, parse arguments, know about Tauri, open network connections |
| `reclaimfs-cleanup` | Repeats every check, then carries out an approved plan | Decide what is safe. Core classifies, cleanup can only refuse |
| `reclaimfs-cli` | Arguments, output, exit codes | Contain analysis |
| `reclaimfs-desktop` | IPC commands and application state | Contain analysis |
| React UI | Displays and asks | Calculate sizes or decide risk |

Core is one crate with modules because module boundaries are cheap to move while the design is young. Cleanup is its own crate because a crate boundary is something the compiler and the lint can enforce.

| Core module | Responsibility | Phase |
|---|---|---|
| `volumes` | Mount table and capacities | exists |
| `scan` | Walk, boundaries, progress, cancellation | exists |
| `tree` | Entries in memory and their totals | exists |
| `explore` | Questions about a finished scan: pages of a directory, tiles of a map, large files | exists |
| `detect` | Detectors, projects, Git state, categories | exists |
| `settings` | Reads and changes `config.toml` | exists |
| `duplicates` | Files with the same content | exists |
| `store` | SQLite, migrations, hash cache, the tables of snapshots and their retention | exists |
| `snapshots` | Saves and lists earlier scans, and explains the difference between two | exists |
| `plan` | Cleanup plans as data, protection rules, the second look before a run | exists |
| `forecast` | Trends and estimates | 9 |

Data moves one way. A scan produces a tree that never changes afterwards. Detectors and the duplicate search read the tree and produce findings. A summary goes to SQLite. Selected findings become a plan, and an approved plan goes to `reclaimfs-cleanup`.

## Scanner

### What is counted

- **Allocated size** includes every entry, directories too, because directories also occupy blocks. This matches `du`.
- **Apparent size** includes regular files and symlinks only, as GNU `du --apparent-size` has done since coreutils 9.2.
- **Hard links** count once per device and inode. Which name carries the size must not depend on thread timing, or two scans of an unchanged disk would show growth. So after the walk, the names of one inode are sorted by path and the first one carries it.
- **Files that vanish** between listing and `stat` are normal on a live system. They are counted, not reported as errors.
- **Unreadable directories** are recorded with the reason, and every total above them is shown as "at least".

### Boundaries

The root is canonicalised first, because the mount table contains no symlinks and a path that leads through one would never match. After that, the walk does not enter a directory when it

- is a mount point according to `/proc/self/mountinfo`. This also catches bind mounts, which have the same device number as their source. GNU `du -x` checks only that number and counts them twice, so here ReclaimFS deliberately differs,
- has another device number than the root, which is how Btrfs subvolumes appear (following them would count every snapshot again), or
- is excluded by the user.

The directory stays in the tree with a mark that says why it was not entered. The blocks of a mount point belong to the mounted filesystem and are not counted. A single file that something is mounted on is left out in the same way. Pseudo filesystems and container overlays are separate mounts, so this rule already leaves them out.

### Walking

`scan/walk.rs` is the only file that knows which traversal library is in use ([decision 10](DECISIONS.md#10-traversal-library)). The rest of the scanner needs one guarantee from it: a directory arrives before its contents.

The library runs behind one more thread, which passes on what it finds. The library cannot stop in the middle of a directory, and one with 400,000 files kept a cancelled scan waiting for up to 0.76 seconds. With the extra thread the scan returns at once, and the library finishes that directory in the background.

A slow, single-threaded walker written with `std::fs` stays in the test suite. It is short enough to check by reading, it is compared with `du`, and the parallel scanner is compared with it.

For a whole volume, progress can be shown as a fraction, because `statvfs` reports the number of used inodes. Btrfs reports zero there, so it gets a counter instead.

### Access times

The access times of files are the evidence for "last used", so ReclaimFS must not disturb them. `stat` leaves them alone. Reading file contents, for hashes or model headers, uses `O_NOATIME`, which Linux allows for files the user owns. Listing a directory does update the directory's own access time, so that one is never used as evidence.

### Incremental scans

Not planned for v0.1. A directory's mtime changes when a name is added or removed, but not when a file inside grows. An "unchanged" directory therefore still needs a `stat` for every file in it, and only the listing is saved. [Measured](BENCHMARKS.md#incremental-scans), that saves 8% with an empty cache and 20% with a warm one, which is not worth the complexity.

## Scan tree

Each filesystem owns one vector of entries and one buffer of name bytes. Links between entries use local indexes. A whole-disk result keeps those vectors under a separate heading. Each partition has a contiguous range of public node ids in mount order. To look up an id, find its partition and subtract the first id in that range. Walking a directory then follows local links. Only the partition roots need to navigate across partitions, through the heading.

The disk heading sums each root once. Hard-link numbers use the same disjoint ranges so identical local numbers on different filesystems remain distinct. The previous scan stays available until its replacement succeeds.

```rust
struct Node {
    allocated: u64,    // own blocks; for directories the whole subtree after the final pass
    apparent: u64,
    modified: i64,     // Unix seconds
    name_start: u32,   // position in one shared byte buffer
    parent: u32,
    first_child: u32,
    next_sibling: u32,
    file_count: u32,
    name_len: u16,     // some filesystems allow names longer than 255 bytes
    kind: Kind,        // directory, file, symlink or other, one byte
    flags: u8,         // boundary, hard link, counted elsewhere, unreadable, incomplete
}
```

That is 48 bytes per entry. With an average name of about 20 bytes, one million entries take about 70 MB.

- **Building.** The walker's threads send batches over a bounded channel to a single builder thread that owns the `Vec`. No locks are needed.
- **Totals.** Parents are stored before their contents, so one loop from the last entry to the first adds every total to its parent. There is no recursion, so deep trees cannot overflow the stack.
- **After the scan** the tree is wrapped in an `Arc` and never changes. The UI can read it while anything else runs.
- **Every entry stays in the tree**, however small ([decision 24](DECISIONS.md#24-every-entry-stays-in-memory)).

## Detectors

Detectors run on the finished tree, not during the walk. That keeps scanning fast and lets tests use small directories. A detector says what a directory is, and nothing else. What removing it would free, and what speaks against that, is worked out in one place for all of them.

```rust
trait Detector: Sync {
    fn id(&self) -> &'static str;
    fn clues(&self) -> &'static [Clue]; // names that make a directory worth a look
    fn inspect(&self, directory: DirView<'_>) -> Option<Recognised>;
}

pub enum Reclaimable {
    Exact { bytes: u64 },
    AtLeast { bytes: u64 }, // files may share blocks, or part of it was unreadable
    AtMost { bytes: u64 },  // the filesystem may compress files or share their blocks
    Unknown,
}
```

`analyse` takes a scan through these steps:

1. **Survey.** One pass over the tree finds the directories with a clue in their name or contents, the repositories, the manifests, the trash directories, and everything that was not measured. System directories such as `/usr` and the contents of `.git` are left out.
2. **Git** says for every repository what changed and which files it tracks.
3. **Detectors** look at the candidates, outer directories first. What lies in something that was recognised belongs to it. A directory in which Git tracks a file never gets to a detector, and neither does anything inside `node_modules` or `site-packages`. Packages and build output below a hidden folder usually belong to a program, such as the extension of an editor, so they count only inside a repository. A detector that goes by a mark which anyone can set comes last.
4. **Surroundings.** For every finding: who owns it, uncommitted changes around it, programs that use it, mounts and excluded folders in it, repositories in it with changes, commits or stashes that are nowhere else, files that its tool did not write, databases, keys, models and documents in it, and whether the user chose to keep it.
5. **Projects, categories and versions** are put together from the findings.

- **`DirView`** is the only way for a detector to read a file. It does not follow symlinks, does not change access times, does not block on a FIFO and reads at most 4 MiB.
- `Reclaimable` is an enum so that an unknown amount cannot be added up as zero by accident.
- **Totals over several findings** are calculated on the union of their files: nested selections are dropped, then the union is walked once and a hard-linked file counts only when all of its links are inside. This is what makes a pnpm project show a small number instead of its full `node_modules` size.
- **Shared blocks.** pnpm and others copy files as reflinks where the filesystem can. Nothing in a directory listing shows that, so the amount for such packages is `Unknown` on Btrfs, XFS and every other filesystem that may share blocks. For everything else there, the sizes are an upper limit, so the amount is `AtMost`, and so is every total ([why](SAFETY.md#what-the-amounts-mean)).
- **Risk** becomes `Low` only through the conditions in [SAFETY.md](SAFETY.md#risk-classes), and any protection rule wins over everything else. Each condition that does not hold adds a sentence, and the interfaces show all of them.
- **`CACHEDIR.TAG`** marks a cache, and many tools write one. People add it too, to keep a folder out of their backups. So the tag alone never leads to a low risk. It gives way to anything in the directory that is known better, and it does not count for a place where the user keeps things, such as Downloads.
- **Projects.** Every place where a Git working tree starts is a project. Outside of repositories it is the outermost directory with a manifest, but never the home directory. A project inside another one is counted on its own, so the sizes of all projects can be added up.
- **A repository that starts at the home directory** or around it usually holds settings. It is no project, and its uncommitted changes say nothing about what else is below it. Only the files that it tracks are left alone, unless Git cannot be asked: then everything below it stays protected.
- **Categories.** Every byte belongs to exactly one category, taken from the totals in the tree, so together they are the size of the scanned directory.

### Asking Git

Git state comes from the installed `git` ([decision 26](DECISIONS.md#26-the-installed-git-is-asked)), called so that it only reads:

| Option | Without it |
|---|---|
| `--no-optional-locks` | `git status` rewrites the index, which would break the read-only promise |
| `--no-lazy-fetch`, and no protocol in `GIT_ALLOW_PROTOCOL` | A partial clone downloads missing objects from its remote |
| Empty `core.fsmonitor` | Git starts the file system monitor that the repository names |
| Empty `filter.<name>.clean` and `.process` | Git starts the content filters that the repository names, for example those of Git LFS |
| `core.hooksPath=/dev/null` | Git could start a hook of the repository |
| `core.untrackedCache=false` | Git trusts a list of new files that can be out of date |

Content filters are switched off through `GIT_CONFIG_COUNT`, which Git knows since version 2.31. A filtered file may then look changed when it is not. That errs on the safe side: the repository counts as changed and everything in it is protected.

The state is unknown, which counts as changed, if Git is missing, fails or needs more than 20 seconds, if the repository belongs to another user, or if the installed Git is too old for one of these options and the repository needs it. It is also unknown if Git was told to ignore changes in a file that is there, with `assume-unchanged` or `skip-worktree`.

One thing cannot be switched off. In a repository with a split index, Git sets the modification time of `sharedindex.*` whenever it reads the index. The contents stay the same.

## Duplicates

The stages are in [SPEC.md](SPEC.md#6-duplicate-detection).

- Files below 1 MiB are ignored by default, and the limit cannot go below 64 KiB, because small files cost a lot of reading for little space.
- The comparison before the full hash reads the first and last 16 KiB. It removes most candidates for the price of two reads.
- Hashing streams through fixed buffers, so memory depends on the number of threads and not on file sizes.
- Files are opened with `O_NOATIME`, so a search does not change when a file was last read. Linux allows this only to the owner of a file. Files of other people are opened without it.
- Hashes are cached with size, mtime and ctime. Ctime matters because tools can set mtime back. A reused inode number has a newer ctime, so it never matches an old row.
- A file that changed less than 60 seconds before the search is not cached. A program that writes through a memory map can still change it without the times showing it at once.
- The cache holds the hash of both ends as well as the hash of everything. Otherwise the next search would have to read again every file that its ends alone told apart from the others.
- A file that is not in the state that the scan saw, or that changes while it is read, belongs to no group.

**Which folders are left out.** The analysis returns the outermost folders whose files belong to a program: everything that a detector recognised, installed packages, hidden folders, bare Git repositories, the storage of containers, the folders of the system and the trash. A file that has one of its names in such a folder is left out too. The report says how much space these folders use, so nobody takes the result for complete.

**What comes back.** The amount for a group is what comes back whichever copy stays: everything except the largest copy. Copies in a folder to keep, and copies of another user, are the ones that stay. A copy with names outside of the scanned folder frees nothing.

**Shared blocks.** On Btrfs and XFS, `cp` makes copies that use the same blocks, and removing one of them frees nothing. `FIEMAP` reports whether an extent is shared, but not with what. So only blocks that are not shared count as certain. If all copies of a group share exactly the same blocks, the rest frees nothing for certain, because the copy that stays still uses them. Otherwise the amount is `AtLeast`, or `Unknown` if nothing is certain. On a filesystem that is known never to share blocks, such as ext4, nothing has to be asked. On every other one, such as ZFS, an overlay or a network filesystem, the answer cannot be relied on, so the amount is `Unknown`. Where blocks can be shared, this is asked anew in every search, because another file can start to share blocks without this one changing.

## Database

`rusqlite` with the `bundled` feature, so every build uses the same SQLite version. The file is `$XDG_DATA_HOME/reclaimfs/reclaimfs.db`. The directory has mode `0700` and the file `0600`, because it contains the names of the user's folders and large files. The hash cache has no names. The command line and the desktop app share it, which is why it does not live in Tauri's per-application directory. Settings and exclusions are in `$XDG_CONFIG_HOME/reclaimfs/config.toml`, where they can be read and edited without the app. One function in core saves that file, and one opens the database ([decision 1](DECISIONS.md#1-one-crate-may-touch-the-users-files)).

**Portable mode.** If a folder `reclaimfs-data` lies next to the program, or next to the `AppImage` file, everything of our own lies in it: `config.toml`, `reclaimfs.db` with the lock of the cleanup, and `web` for the data of the web view. The trash stays where the desktop has it, and `HOME` and the XDG folders keep their meaning. The folder has to be a real folder of the user that nobody else can write to, and the same for the folder around it. Otherwise nothing that would go into it is read or written, and both the window and the command line say why. `APPIMAGE` is inherited by other programs, so it counts only if the running program lies in `APPDIR`. FAT and exFAT have no owners of their own, so the options of the mount decide who owns the folder and who can write to it. On a network filesystem the cleanup is refused, as for the usual database. If the folder cannot take the data of the web view, the web view keeps it in memory.

Analysis works without the database. If it cannot be opened, a search reads everything again and says why.

```sql
-- On creation. auto_vacuum must come first: once anything is written, including
-- application_id, SQLite ignores the setting without an error.
PRAGMA auto_vacuum = INCREMENTAL;
PRAGMA application_id = 1380340529;  -- "RFS1"

-- On every connection
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;
PRAGMA busy_timeout = 5000;
```

**Migration 1: hash cache**

```sql
CREATE TABLE file_hash (
    volume_key TEXT    NOT NULL,
    inode      INTEGER NOT NULL,   -- unsigned 64-bit value stored bit for bit
    size       INTEGER NOT NULL,
    mtime_ns   INTEGER NOT NULL,
    ctime_ns   INTEGER NOT NULL,
    ends       BLOB    NOT NULL CHECK (length(ends) = 32),    -- BLAKE3 of the first and last 16 KiB
    whole      BLOB             CHECK (length(whole) = 32),   -- of everything, if that was needed
    checked_at INTEGER NOT NULL,                              -- Unix seconds, to forget old rows
    PRIMARY KEY (volume_key, inode)
) STRICT, WITHOUT ROWID;
```

`volume_key` names a filesystem in a way that survives a restart, which device numbers do not. It is the UUID that udev lists for its block device, or else the id that `statvfs` returns, which on Btrfs differs for each subvolume. Files on a filesystem that has neither are not cached. Neither are files on one that is not known to keep its inode numbers on the disk: FAT and exFAT make them up while they are mounted, and in memory, on the network and behind most of FUSE nothing is known about them. Rows that no search has needed for 90 days are removed.

**Migration 2: snapshots**

```sql
-- What earlier scans found.
--
-- A series is made of the scans that can be compared with each other: those of one folder on one
-- filesystem that left out the same things. left_out is a hash of what that was.
CREATE TABLE series (
    id         INTEGER PRIMARY KEY,
    volume_key TEXT    NOT NULL,
    root_id    INTEGER NOT NULL REFERENCES path (id),
    left_out   BLOB    NOT NULL CHECK (length(left_out) = 32),
    UNIQUE (volume_key, root_id, left_out)
) STRICT;

-- People type the ids, so the id of a removed snapshot is never given to another one.
CREATE TABLE snapshot (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    series_id        INTEGER NOT NULL REFERENCES series (id),
    taken_at         INTEGER NOT NULL,       -- Unix seconds
    allocated_bytes  INTEGER NOT NULL,
    file_count       INTEGER NOT NULL,
    directory_count  INTEGER NOT NULL,
    unreadable_count INTEGER NOT NULL,
    volume_total     INTEGER,                -- NULL in all four if the filesystem did not say
    volume_used      INTEGER,
    volume_available INTEGER,
    volume_reserved  INTEGER,
    entry_count      INTEGER NOT NULL,       -- rows below, to know its size without counting them
    pinned           INTEGER NOT NULL DEFAULT 0 CHECK (pinned IN (0, 1))
) STRICT;
CREATE INDEX snapshot_series ON snapshot (series_id, taken_at);

-- Paths repeat in every snapshot, so each one is stored once. A directory always has a lower id than
-- what is in it.
CREATE TABLE path (
    id        INTEGER PRIMARY KEY,
    parent_id INTEGER REFERENCES path (id),  -- NULL for a scanned folder
    name      BLOB NOT NULL                  -- of a scanned folder the whole path
) STRICT;
-- Two indexes, because SQLite treats NULLs as different from each other.
CREATE UNIQUE INDEX path_child ON path (parent_id, name) WHERE parent_id IS NOT NULL;
CREATE UNIQUE INDEX path_root  ON path (name)            WHERE parent_id IS NULL;

CREATE TABLE snapshot_directory (
    snapshot_id     INTEGER NOT NULL REFERENCES snapshot (id) ON DELETE CASCADE,
    path_id         INTEGER NOT NULL REFERENCES path (id),
    allocated_bytes INTEGER NOT NULL,        -- including everything below
    file_count      INTEGER NOT NULL,
    complete        INTEGER NOT NULL CHECK (complete IN (0, 1)),
    PRIMARY KEY (snapshot_id, path_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_directory_path ON snapshot_directory (path_id);

-- inode is unsigned and stored bit for bit, as in file_hash.
CREATE TABLE snapshot_file (
    snapshot_id     INTEGER NOT NULL REFERENCES snapshot (id) ON DELETE CASCADE,
    path_id         INTEGER NOT NULL REFERENCES path (id),
    allocated_bytes INTEGER NOT NULL,
    modified        INTEGER NOT NULL,        -- Unix seconds
    inode           INTEGER NOT NULL,
    PRIMARY KEY (snapshot_id, path_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX snapshot_file_path ON snapshot_file (path_id);
```

**Migration 3: cleanup journal**

```sql
CREATE TABLE cleanup_run (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    action         TEXT    NOT NULL CHECK (action IN ('trash', 'purge', 'restore')),
    plan_digest    BLOB    NOT NULL CHECK (length(plan_digest) = 32),
    approved_at    INTEGER NOT NULL,         -- Unix seconds
    finished_at    INTEGER,                  -- NULL while it runs, and if it was interrupted
    expected_bytes INTEGER,                  -- NULL means unknown
    measured_bytes INTEGER                   -- change in free space, once finished
) STRICT;

CREATE TABLE cleanup_item (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id          INTEGER NOT NULL REFERENCES cleanup_run (id),
    origin_id       INTEGER REFERENCES cleanup_item (id),  -- purge and restore: the row that moved it
    state           TEXT    NOT NULL CHECK (state IN
                        ('approved', 'started', 'done', 'skipped', 'failed', 'lost')),
    what            TEXT    NOT NULL,        -- for people, such as "npm packages"
    path            BLOB    NOT NULL,        -- where it was, or where a restore puts it
    trash_path      BLOB,                    -- where it is in the trash, known once it has a name there
    stays           BLOB,                    -- for a duplicate: the copy that was compared with it
    volume_key      TEXT    NOT NULL,
    inode           INTEGER NOT NULL,        -- unsigned 64-bit value stored bit for bit
    fingerprint     BLOB    NOT NULL CHECK (length(fingerprint) = 32),
    allocated_bytes INTEGER NOT NULL,
    detail          TEXT,                    -- why it was skipped or failed, as a sentence
    changed_at      INTEGER NOT NULL         -- Unix seconds
) STRICT;
CREATE INDEX cleanup_item_run    ON cleanup_item (run_id);
CREATE INDEX cleanup_item_origin ON cleanup_item (origin_id) WHERE origin_id IS NOT NULL;
CREATE INDEX cleanup_item_open   ON cleanup_item (id)        WHERE state IN ('approved', 'started');
```

**Migration 4** adds the column `computer` to `cleanup_run`, see below. **Migration 5** adds the note that a purge makes of what is in an item, which is removed once the item is gone ([SAFETY.md](SAFETY.md#purging-and-restoring)):

```sql
CREATE TABLE cleanup_contents (
    item_id INTEGER PRIMARY KEY REFERENCES cleanup_item (id),  -- the row that moved it to the trash
    entries BLOB    NOT NULL                                   -- a hash of 8 bytes for each entry
) STRICT;
```

**Migrations** are SQL files embedded in the binary. Each runs in one transaction that also raises `PRAGMA user_version`. A database with a newer version than the program knows is not opened. From version 2 on, the file is copied with `VACUUM INTO` before migrating, because earlier scans cannot be repeated and restoring items depends on the journal. Version 1 holds only hashes, which can be read again.

**Which computer.** Each cleanup run notes a hash of `/etc/machine-id` and the user. A database in a portable folder goes from computer to computer, and computers that were set up from one image have the same paths and volumes. Items that another computer or user cleaned up are shown as such. Recovery leaves their rows as they are, and they cannot be restored or removed there.

**Durability.** A snapshot is written in one transaction after its scan has completed, so there are no half-written or cancelled snapshots. A test kills the process at 100 random moments while it writes. The connection that writes the journal uses `synchronous = FULL`. With WAL and `NORMAL`, a committed row can be lost in a power failure.

## Snapshots and comparison

Every scan that finishes is saved as a snapshot, whichever command or window started it. A cancelled scan is not. `snapshots = false` in the settings turns this off, and `--no-snapshot` does so for one command. If saving fails, the scan still counts, and the reason is shown.

**What is stored.** The totals, directories of at least 1 MiB and files of at least 16 MiB. Everything smaller is contained in its directory's total. A directory missing from one side of a comparison is shown as "new or small before", since the data cannot tell the two apart.

**Only like is compared with like.** Two snapshots can be compared if they are of one series: the same folder, on the same filesystem, with the same things left out. The filesystem is recognised by its `volume_key`. Where there is none that lasts, its type has to do. What was left out is compared as a hash, so the database does not repeat the settings.

**Retention.** Everything from the last 48 hours, then the newest snapshot per day for 14 days, per week for 12 weeks and per 30 days for 12 of those. The two newest of a series always stay, so a folder that is scanned again after two years can still be compared. Days, weeks and months are fixed blocks of Unix time. If they were counted back from now, their limits would move with every scan, and thinning out daily would keep other snapshots than doing it once. Pinned snapshots stay. If all snapshots together have more than 10 million entries, the oldest ones go as well, but never the two newest of a series. Afterwards, unused `path` rows are removed and `PRAGMA incremental_vacuum` returns the space. The journal is never pruned.

**Explaining a change.** From the scanned directory down, everything that makes up at least a twentieth of the whole change is looked into. A directory in which nothing is that large gets one row for all of it. A directory with such entries gets a row for the rest only if the rest is that large itself. So growth deep inside a tree is named where it happened, many small changes all over a directory are one row, and no byte is in two rows. Growth and loss are explained apart, with at most ten rows each.

**Sizes that were not recorded.** An entry that only one snapshot has was anything from nothing to just under the limit in the other one. The directories around it have exact sizes, so of all values that fit, the ones with the least change are taken. A folder that crosses the limit of 1 MiB therefore counts only with what it really grew. What grew minus what shrunk is always the difference of the two totals, and neither is ever more than what really grew or shrunk. A test checks this on 1,500 pairs of random trees.

**Logs.** A file counts as a log by its name, or by a folder called `log`, `logs` or `journal` around it. The growth per day is an average. Two scans less than an hour apart count as an hour, because a few minutes would turn one burst of messages into an absurd rate. If the earlier size is unknown, the rate is shown as "at least".

**Moved files.** The same inode, size and mtime under another path, if the old path does not have that file any more. A moved file is listed as moved and is neither growth nor loss, because it takes no more space than before. Moved directories are not recognised as such. Their files are.

**Change since an earlier scan.** The list and the map can show for every entry how it has changed since a snapshot. That snapshot is read once per result and matched to the tree by name, directory by directory.

## Cleanup

The rules are in [SAFETY.md](SAFETY.md). This is how the code is divided so that they can be checked:

1. **`plan::propose`** in core turns the ids that somebody picked into a `Plan`. Its fields cannot be set from outside, so a plan that core did not allow does not exist.
2. **`Cleaner::preview`** opens every item, takes a fingerprint and chooses its trash. It changes nothing.
3. **`Preview::approve`** needs the code that was shown. It uses the preview up and returns an `Approved`, which cannot be made in any other way.
4. **`Cleaner::run`** takes the lock, resolves what an earlier crash left open, scans and analyses again, and then handles one item after the other: check, journal, act, check, sync, journal.

- **`act.rs` holds every call that changes something**, about ten short functions. They work on a name in a directory that is already open, never on a path. The lint is switched off there and nowhere else in the crate. `scripts/check-exemptions.sh` compares all exemptions in the repository with a list, and CI runs it.
- **Two fingerprints.** Both cover everything inside an item. The exact one contains ctime and holds from the preview to the move. The lasting one leaves ctime out, is stored in the journal, and is used for what is in the trash.
- **States of a journal row.** `approved` becomes `skipped` or `started`, and `started` becomes `done`, `failed`, `lost`, or `skipped` if nothing was touched after all. The store refuses everything else.
- **Fault injection.** A test ends the process after every single step of a move, a purge and a restore, starts again, and compares the journal with the disk.

## IPC

Commands return plain data types. Errors have the form `{ "code": "scan_already_running", "message": "..." }`, and the UI reacts to `code` only.

| Command | Phase |
|---|---|
| `list_volumes`, `pick_root`, `start_scan`, `cancel_scan`, `get_children`, `find_child`, `get_treemap`, `list_large_files`, `get_analysis` | exists |
| `browse_volume`, `browse_page`, `close_listing` | exists |
| `get_settings`, `exclude_folder`, `exclude_name`, `stop_excluding`, `keep_folder`, `stop_keeping` | exists |
| `find_duplicates`, `cancel_duplicates`, `list_duplicate_groups` | exists |
| `get_history`, `compare_snapshots`, `pin_snapshot`, `remove_snapshot`, `list_scanned_folders`, `save_snapshots` | exists |
| `preview_cleanup`, `preview_restore`, `preview_purge`, `run_cleanup`, `cancel_cleanup`, `get_cleanup_history` | exists |

- **The tree stays in Rust.** `get_children` returns one page of one directory, at most 1,000 entries. The order of the last four directories is kept, so scrolling does not sort again. `find_child` tells the UI in which row an entry is, so the list can jump to what was picked on the map. `get_treemap` returns at most 2,000 tiles: the largest entries at any depth, the directories around them, and one tile per directory for everything smaller.
- **Scrolling.** The result list keeps six pages of 200 entries in the window. It keeps extra pages only if the visible rows, keyboard selection and focus need them. When a page leaves the cache, its row index goes too. The location requested from the map can be remembered separately.
- **One result is kept.** The last scan that finished stays in memory until a newer one finishes, so a cancelled scan does not take the old result away. A question about any other scan gets `unknown_scan`, and the UI offers to scan again.
- **Progress** uses a Tauri `Channel`, which delivers in order and is meant for streaming, instead of the event system. The first message is sent as soon as the scan starts, then at most ten per second.
- **Paths.** The UI receives a display string and an id made of scan and node. `pick_root` opens the folder dialog on the Rust side and also returns an id, so no path ever has to survive a round trip through JavaScript.
- **Mounted volumes.** The desktop registers the mount point and kernel mount id together. The browser opens each path component through its parent directory handle and checks the mount. It keeps one listing, its ancestor paths and shortcuts while open. Leaving releases them by listing id, so a late close cannot discard the next listing. Filtering happens before paging. Browsing never replaces a scan. A disk scan uses the existing scanner with an extra check of the mount before and after the scan.
- **Physical disks.** The kernel mount table supplies the filesystem device numbers. The desktop groups full mounts of direct partitions by their parent in sysfs. A registered disk id selects the group. A scan rechecks the group before and after scanning, and checks each mount individually. Independent traversals share a cancellation token. A successful run joins their trees under a display heading and publishes one scan id for all result tabs. Each partition occupies a contiguous range of node ids and retains its absolute mount path. Path lookups start at the deepest matching partition. The heading cannot be picked as a folder or used in a cleanup plan.
- **Disk analysis.** File identity and shared block addresses include the filesystem device. Disk searches compare content across partitions and bypass the single-volume digest cache. A disk snapshot series includes the partition identities, mount paths and exclusions. Snapshot file identities reserve a different remainder for each partition, with overflow treated as unknown. The desktop omits disk headings from the list of previously scanned folders.
- **Numbers.** Sizes are JSON numbers, exact up to 2^53 bytes, about 9 PB. Inode numbers can be larger and are not sent.
- **Types.** `apps/desktop/src/bindings.ts` is generated from the Rust types ([decision 23](DECISIONS.md#23-typescript-types-from-ts-rs)). A test fails when it is out of date and says how to update it. Each command has one function that calls it, written by hand.

## Concurrency and cancellation

- Core uses threads, not async. File I/O on Linux blocks a thread either way, and plain threads are easier to debug. Tauri commands start the work on its own thread and return.
- Up to 8 walker threads on SSDs and 2 on rotating disks, read from `queue/rotational` in sysfs, and never more than the processor can run. With a warm cache, 16 threads needed [about a quarter less time](BENCHMARKS.md#scanner) than 8, but took the whole processor. The value for rotating disks is an estimate that no measurement has confirmed. `--threads` overrides both.
- A disk that stopped responding can block a system call forever, and nothing can end the thread that waits for it. So each volume is measured on its own thread, and after two seconds the list is returned without the sizes that are still missing. While such a thread hangs, asking again does not start another one for that disk. A scan has no time limit.
- One scan per volume at a time. A second request gets `scan_already_running`.
- Cancellation is a shared `AtomicBool`. A scan checks it for every entry, and at least every 20 ms while it waits for the disk. A search for duplicates checks it after every 1 MiB that a thread reads, and remembers what it had read until then.
- Channels are bounded, so a slow consumer slows the producer instead of filling memory.
- A search for duplicates runs beside everything else on a result. There is one at a time: a new search stops the running one, and so does the result of a newer scan.
- One thread owns the database connection that writes. The command line and the app can write at the same time, because each waits up to five seconds for the other.

## Performance targets

These are goals, not measurements. The results are in [BENCHMARKS.md](BENCHMARKS.md), together with the hardware.

| Target | Goal | How it is measured |
|---|---|---|
| Application start | under 2 s | Process start to the first volume list on screen, median of 10, cold and warm reported separately |
| Idle memory | at most 50 MB more than an empty window | Sum of `Pss_Anon` in `/proc/<pid>/smaps_rollup` over the app and its WebKit processes, 60 s after start, no scan loaded, minus the same for an empty WebKitGTK window on the same screen. [Why not a fixed amount](BENCHMARKS.md#idle-memory) |
| Scan tree | under 100 bytes per entry | Heap growth over a generated tree of one million entries |
| First scan feedback | under 500 ms | `start_scan` call to first progress shown |
| Scan of 1 million files on NVMe | under 30 s | Generated tree, median of 5. Page cache, dentries and inodes are dropped before each run with `echo 3 > /proc/sys/vm/drop_caches` as root. The warm figure is reported next to it |
| Opening a directory | under 100 ms | 95th percentile over 1,000 random directories of the same tree |
| Treemap | under 500 ms, at most 2,000 tiles | Map of the whole tree, median of 5 |
| Looking for projects | under 1 s, without the time that Git needs | Analysis of the same tree, median of 5 |
| UI updates while scanning | 5 to 10 per second | Progress messages counted in the web view |
| Reaction to cancel | under 200 ms | Cancel call to scan thread ended, on the same tree |
| Looking for duplicates | at most 200 MB of memory for a million candidates | Growth of the peak memory during a search with an empty and with a full cache, besides the scan |
| Idle CPU | under 1% | CPU time of all processes over 5 minutes |
| Network | none | Full UI test run inside a network namespace without interfaces |

## Testing

| Layer | Tool | Covers | From |
|---|---|---|---|
| Unit | `cargo test` | Parsers, size rules, risk rules | now |
| Fixture trees | `cargo test`, GNU `du` as reference | Scan accuracy | now |
| Mount fixtures | The same, inside `bwrap` without root | Bind mounts, nested filesystems | now |
| Disk images | The same, on images that `scripts/with-disk-images.sh` mounts as root and tests as a normal user | Sizes, detectors, promised space and the trash on ext4, XFS and Btrfs, shared extents | now |
| Late mounts | `scripts/with-mount-rights.sh`, which uses `sudo` | Mounts that appear between a preview and the run | now |
| Fault injection | The test starts itself again and ends the process at a chosen step | What the journal says after a crash | now |
| Components | Vitest with mocked IPC | UI logic | now |
| UI flows | Playwright in a browser with mocked IPC | Navigation, keyboard, accessibility | now |
| Packaged app | The runner of Playwright, talking to WebKitWebDriver | The real app end to end, on trees that the test makes | now |
| Clean systems | `scripts/test-packages.sh`, in containers of Ubuntu, Debian and Fedora | The finished packages: installing, the packaged-app tests without a network, removing | now |

Playwright cannot drive the WebKitGTK view that Tauri uses on Linux, so it tests the UI in a browser. The packaged app is driven through WebKitWebDriver, with `npm run test:app` in `apps/desktop`. `apps/desktop/e2e-app/run.ts` says how to start it and what it needs.

Each of these tests starts the program on a screen and a D-Bus of its own, with its own home, settings, database and trash. Their work folders must be on a disk, because the program moves nothing on tmpfs or overlayfs. `--no-network` runs them without a network. Two limits: the folder dialog of GTK cannot be driven, so a scan starts from the folders scanned before, and errors of the page are seen only after its first page is there.

Some distributions, Ubuntu 26.04 among them, install the Rust reimplementation of `du` under that name and GNU's as `gnudu`. The tests look for `gnudu` first and print the version they used.

## Platforms

Linux only until v0.1 has shipped. The parts that would need a second implementation are the mount table, allocated size, the trash and file identity. They stay in small modules of their own, without traits for platforms that do not exist yet.
