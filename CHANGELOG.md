# Changelog

This file lists what changes for people who use ReclaimFS. It follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and releases will follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added

- `reclaimfs volumes` lists mounted volumes with their used, available and reserved space. `--json` prints exact byte counts for scripts.
- `reclaimfs scan <path>` measures everything below a directory and lists its largest entries. It stays on one volume, counts hard-linked files once, and says so when it could not read everything. `--json` prints exact byte counts for scripts.
- A desktop window that shows the volumes and scans a folder of your choice.

[Unreleased]: https://github.com/ayushchandrapatel7051/ReclaimFS/commits/main
