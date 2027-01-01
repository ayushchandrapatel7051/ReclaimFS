# Changelog

This file lists what changes for people who use ReclaimFS. It follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases will follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Fixed

- Whole-disk scans now reuse partition data when building the unified map. This cuts the memory spike during a rescan and keeps the previous result available if you cancel. On Linux with glibc, the desktop also returns more memory after replacing a large result.

## [0.2.1] - 2026-12-31

### Fixed

- The desktop uses less memory when opening the window, browsing drives and viewing results. Scrolling through a large folder now keeps only a few pages of rows in the window. Leaving the live browser releases its directory listing and keeps your last scan available.
- Launching `reclaimfs-desktop` directly uses the same renderer as the app menu. You can scroll over folder rows and scan results with the mouse wheel without clicking the scroll bar first.

## [0.2.0] - 2026-12-30

### Added

- **Disks & drives** lets you browse a mounted local volume before scanning. Filter the open folder, show hidden entries or switch drives. **Scan volume** opens the size list and treemap and shows how much used space the scan could account for.
- **Scan entire disk** combines the mounted partitions of a single drive in one treemap. Open a partition from the list, the map or its mount point in another partition. A single-volume scan now links to the live browser at local mount points.
- Whole-disk scans support all six result tabs. Compare scans of the same partitions, find projects and large files, and check for duplicate content across partitions. The back arrow and **Alt+Left** retrace your steps through the results.

For a comparison, save two disk scans with the same mounted partitions and exclusions. To move items to the trash, scan the volume or folder separately.

## [0.1.1] - 2026-12-28

### Fixed

- The 0.1.0 AppImage could exit before opening a window on Ubuntu 22.04 with a missing GLIBC version error. The new packages and bundled libraries are built on Ubuntu 22.04 for glibc 2.35.

## [0.1.0] - 2026-12-27

### Added

- `reclaimfs volumes` lists mounted volumes with their used, available and reserved space. A volume whose size cannot be read is listed with the reason, and a disk that stopped responding holds the list up for two seconds at most. `--json` prints exact byte counts for scripts.
- `reclaimfs scan <path>` measures everything below a directory and lists its largest entries. It stays on one volume, counts hard-linked files once, and says so when it could not read everything. For a whole volume it also says how much of the used space it did not find. `--json` prints exact byte counts for scripts.
- `reclaimfs large <path>` lists the largest files below a directory, wherever they are. `--min-size 500M` sets what counts as large, and `--json` works here too.
- A desktop window that shows the volumes and the last scan, and scans a folder of your choice.
- A list and a treemap of the scanned folder, side by side. Both open folders, show the same place, and work with the mouse and the keyboard.
- A list of the largest files in the scanned folder, and a page that explains what a scan could not read or find.
- The Harbor desktop layout adds a storage dashboard, sidebar navigation and a choice of List, Split or Map in Folders. Home and Settings offer Light, Dark and System. Light is the default and existing choices are kept.
- `reclaimfs projects <path>` lists projects with what can be built or downloaded again: packages such as `node_modules`, Python environments and build output, and also the caches and tools outside of projects. Each entry says what removing it frees, how risky that is and why. `--json` prints everything, with the commands that bring things back.
- A recovery plan in Projects and the cleanup preview shows the original location, network requirements and a rebuild command when known. Copying a command never runs it.
- A list of the projects in the scanned folder in the window, with the same answers. A project with uncommitted changes is protected, and so is every folder that you choose to keep.
- The overview shows what the space is used for, and what frees the most.
- `reclaimfs duplicates <path>` finds files with exactly the same content, and says how much space comes back if one of each stays. Several names of one file do not count as copies, and copies that share their space on Btrfs or XFS promise nothing. Folders that belong to programs, such as package stores and Git repositories, are left out. What was read is remembered in `~/.local/share/reclaimfs`, so the next search reads only what is new.
- A page in the window that looks for duplicates in the scanned folder and shows each copy in its folder.
- Every finished scan is remembered, so that later ones can say what has grown. `reclaimfs snapshots` lists the earlier scans, and `reclaimfs compare 41 42` names the folders and files that explain the difference between two of them, with new, deleted and moved large files and fast-growing logs. Older scans are thinned out, and `reclaimfs snapshots pin` keeps one for good. The database holds sizes, dates and the names of folders from 1 MiB and of files from 16 MiB, never contents. `snapshots = false` in the settings or `--no-snapshot` turns it off.
- `reclaimfs scan` also says how the folder has changed since the last scan. [docs/DAILY-SCANS.md](docs/DAILY-SCANS.md) explains how to scan every day.
- A page in the window with the size of the folder over time and what has changed between two scans. The list and the map can show the change since an earlier scan, and the overview names what has grown the most.
- The overview lists the folders that were scanned before, to scan them again with one click.
- Moving what you no longer need to the trash, in the window and with `reclaimfs clean <path>`: packages, build output, caches and extra copies of files. A preview shows every item with its risk, why it was recognised and how to get it back, and nothing happens until you approve exactly that. On the command line you type a code, and `--dry-run` only shows the preview. What is protected cannot be picked, and what has changed since the preview is left alone. Things stay on their own volume and show up in the trash of your desktop. Moving them there frees no space yet, and the preview says so. [docs/SAFETY.md](docs/SAFETY.md) has all the rules.
- A page with everything that ReclaimFS has moved to the trash, to put it back or to remove it for good. `reclaimfs history`, `reclaimfs restore` and `reclaimfs purge` do the same on the command line. Removing something for good needs its own approval, and says afterwards how much space came back. After a crash, ReclaimFS finds out what became of each item.
- Amounts on Btrfs, XFS and ZFS say "up to", because these filesystems can compress files or share their space, and less may come back than the sizes say.
- Settings for folders and names that scans leave out. They are saved in `~/.config/reclaimfs/config.toml`, which you can also edit by hand, and count for the window and the command line.
- Packages for 64-bit Intel and AMD computers: a `.deb` for Ubuntu 24.04 and Debian 13 or newer, an `.rpm` for Fedora 44 or newer, an AppImage that runs without being installed, and an archive with only the command. They bring a manual page and completions for bash, zsh and fish.
- Portable mode: with a folder `reclaimfs-data` next to the AppImage or the command, ReclaimFS keeps its settings, scans and records there and nothing in your home folder.
- A [user guide](docs/GUIDE.md), with what ReclaimFS cannot see or do.

### Fixed

These concern everyone who built ReclaimFS from its source before.

- Permanent removal checks each name again just before removing it. History, restore and removal also verify the volume recorded when the item went to the trash.
- Trash history counts a hard-linked file once across items. When a volume or size cannot be checked, the app and command show an unknown total and `history --json` returns `null` for `inTrashBytes`.
- Cleanup protects the active portable data folder and any selection containing it. Saving settings leaves an existing temporary file alone.
- A database marked for another application stays untouched even when it has no tables. The command line warns if the database permissions may let other accounts read saved history.
- `clean --dry-run` saves neither a snapshot nor duplicate hashes, in text and JSON alike.
- ReclaimFS limits how much Git history it reads directly and refuses to rely on linked logs. The recovery instructions for packages with possible local changes explain which files a reinstall cannot bring back.
- Files of your own in packages, environments, build output and caches are noticed and named, and the folder then needs a look before it can go. Before, a folder could count as low risk although it held a result or a note that nothing brings back.
- A Git repository inside an item protects it if it has commits or stashes that are nowhere else, or working trees that need it. Before, only uncommitted changes did. The URL of a remote alone does not count: Git has to have noted a clone, a fetch or a push.
- Removing for good looks at every file once more. What was added or changed in the trash since the preview stays, and so does what a program is using, and what you take out of the trash or move away with it while the removal runs.
- A preview leaves out what has changed since the scan.
- After a crash during a removal, what you have put back by hand is no longer called removed. If nothing had been removed yet, it says so.
- A crash at the moment when ReclaimFS creates its database no longer makes the database unusable. Before, scans were not remembered after that and nothing could be cleaned up.
- Programs in containers and sandboxes count as using a folder too, although they see it under another path.
- Nothing is moved on drives that do not keep the numbers of their files, such as USB sticks with FAT or exFAT, because an item could not be found again with certainty.
- A copy in a folder that is emptied at a restart, such as `/tmp`, no longer counts as the one that stays.
- The first cleanup of a user who has no `~/.local/share` yet no longer fails.
- The page behind a dialog no longer scrolls.

[Unreleased]: https://github.com/ayushchandrapatel7051/ReclaimFS/compare/v0.2.1...main
[0.2.1]: https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.2.1
[0.2.0]: https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.2.0
[0.1.1]: https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.1.1
[0.1.0]: https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.1.0
