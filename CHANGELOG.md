# Changelog

This file lists what changes for people who use ReclaimFS. It follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases will follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `reclaimfs volumes` lists mounted volumes with their used, available and reserved space. A volume whose size cannot be read is listed with the reason, and a disk that stopped responding holds the list up for two seconds at most. `--json` prints exact byte counts for scripts.
- `reclaimfs scan <path>` measures everything below a directory and lists its largest entries. It stays on one volume, counts hard-linked files once, and says so when it could not read everything. For a whole volume it also says how much of the used space it did not find. `--json` prints exact byte counts for scripts.
- `reclaimfs large <path>` lists the largest files below a directory, wherever they are. `--min-size 500M` sets what counts as large, and `--json` works here too.
- A desktop window that shows the volumes and the last scan, and scans a folder of your choice.
- A list and a treemap of the scanned folder, side by side. Both open folders, show the same place, and work with the mouse and the keyboard.
- A list of the largest files in the scanned folder, and a page that explains what a scan could not read or find.
- A light and a dark appearance. The window follows the system until you choose one.
- `reclaimfs projects <path>` lists projects with what can be built or downloaded again: packages such as `node_modules`, Python environments and build output, and also the caches and tools outside of projects. Each entry says what removing it frees, how risky that is and why. Nothing is removed. `--json` prints everything, with the commands that bring things back.
- A list of the projects in the scanned folder in the window, with the same answers. A project with uncommitted changes is protected, and so is every folder that you choose to keep.
- The overview shows what the space is used for, and what frees the most.
- Settings for folders and names that scans leave out. They are saved in `~/.config/reclaimfs/config.toml`, which you can also edit by hand, and count for the window and the command line.

[Unreleased]: https://github.com/ayushchandrapatel7051/ReclaimFS/commits/main
