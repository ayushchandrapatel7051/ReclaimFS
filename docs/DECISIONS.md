# Decisions

Each entry says what was decided, why, and what would change it. To change a decision, edit its entry in the same commit as the code and say what was learned. Numbers are never reused.

## Product

### 1. One crate may touch the user's files

Only `reclaimfs-cleanup` may delete, move, truncate or change permissions of a user's file. A lint enforces it (`disallowed-methods` in `clippy.toml`), and in that crate all such calls are in one module, `act.rs`. Until Phase 6 nothing was exempt.

ReclaimFS's own files are not a user's files. One function in core may replace the settings, and it can write nothing but `reclaimfs/config.toml` in the configuration directory. Another one opens the database `reclaimfs/reclaimfs.db` in the data directory. It leaves a file alone that is not a database of ReclaimFS.

**Why:** the analysis had to be proven right before anything acted on it, and a small place is one that a person can check line by line.
**Changes if:** it does not. The exemption for user files may move to another crate, but never to core or an interface.

### 2. Offline

No HTTP client, telemetry, updater, remote font or CDN. Docker support in Phase 8 talks to the local socket only.

**Why:** the program sees every file name on the machine. Not being able to send them is easier to trust than a promise not to.
**Changes if:** users ask for update checks. Those would be off by default and send nothing but a version request.

### 3. Hard links count once

A file counts once per device and inode in a scan. It is reclaimable only when all of its links are in the removed set.

**Why:** pnpm and Conda hard-link thousands of files. Counting each name would promise space that never comes back.
**Changes if:** nothing foreseeable.

### 4. Paths are bytes

`PathBuf` and `OsString` in Rust, BLOB in SQLite, and a lossy display string plus an opaque id in the UI.

**Why:** Linux file names need not be valid UTF-8. A display string turned back into a path could point at a different file.
**Changes if:** nothing foreseeable.

### 5. Scan boundaries come from the mount table

A scan stays on its filesystem and reads `/proc/self/mountinfo` to find mounts below its root. Network and FUSE mounts are opt-in.

**Why:** a bind mount has the same device number as its source, so comparing device numbers alone counts it twice, as GNU `du -x` does. Network mounts can hang.
**Changes if:** nothing foreseeable on Linux.

### 6. Snapshots store summaries

Directory totals and files above a size threshold, not one row per file.

**Why:** a million rows per scan would make a storage tool a storage problem. The cost is that small new files show up only as growth of their directory.
**Changes if:** the thresholds turn out to hide what users look for.

### 7. Evidence over age

Age alone never makes something low risk. Uncommitted changes, databases, checkpoints of unknown origin and personal documents are `Protected`.

**Why:** an old project can be the only place its environment still works.
**Changes if:** nothing foreseeable.

### 8. Trash frees nothing until it is emptied

Previews show "freed now" and "freed after emptying trash" as separate numbers.

**Why:** moving to the trash is a rename on the same filesystem. Showing one number would make the program look wrong, or push users towards permanent deletion.
**Changes if:** nothing foreseeable.

## Engineering

### 9. IPC carries plain data

Commands return data types, progress streams over a Tauri `Channel` at no more than ten updates per second, and every long operation can be cancelled.

**Why:** sending a tree of a million entries would freeze the web view. Tauri's event system is not designed for high throughput, channels are.
**Changes if:** a measurement shows the limit is too low or too high.

### 10. Traversal library

`dua-core`, used in one file only, `scan/walk.rs`. A [benchmark](BENCHMARKS.md#traversal-library) compared it with `ignore` and with a small walker built on `rayon` and `std::fs`.

**Why:** with a warm cache it is as fast as the small walker, to within about 4%, and `ignore` takes about a third longer. All three need about the same memory and stop at paths longer than 4,096 bytes. `dua-core` brings `crossbeam` and nothing else, while `ignore` also brings a regular expression engine, and a walker of our own would be ours to maintain. It delivers a directory before its contents, which the scan tree needs. The original choice, `jwalk`, was declared unmaintained in its 0.9.0 release of August 2026, which recommends `dua-core` instead.
With an empty cache the disk sets the pace: ReclaimFS takes 1.5 s for a million entries, and a bare C program that only lists and measures them 1.4 s.
**Changes if:** paths longer than 4,096 bytes turn out to matter to people. Those need a walker that opens directories relative to each other.

### 11. Volume sizes from `mountinfo` and `statvfs`

Not from `sysinfo`. `used = total - free` and `reserved = free - available`, so `total = used + reserved + available`.

**Why:** `sysinfo` reports total and available space only. On ext4 with its default 5% reserve, "total minus available" overstates usage by gigabytes and disagrees with `df`.
**Changes if:** `sysinfo` exposes free blocks and mount roots.

### 12. Rust toolchain pinned

Rust 1.100.1 in `rust-toolchain.toml`, edition 2024.

**Why:** new Clippy versions bring new warnings, and CI treats warnings as errors. Pinning makes an upgrade a deliberate commit.
**Changes if:** a newer stable release is worth having. Upgrade in a commit of its own.

### 13. npm

**Why:** it comes with Node, and the repository has a single JavaScript package, so workspace features would go unused.
**Changes if:** a second JavaScript package appears.

### 14. TypeScript 6.0

**Why:** `typescript-eslint` 8.77 supports versions below 6.1. TypeScript 7 would mean giving up type-aware linting.
**Changes if:** `typescript-eslint` supports 7.

### 15. License: MIT OR Apache-2.0

**Why:** the usual choice for Rust projects. Apache-2.0 adds a patent grant, and MIT keeps the code usable in GPLv2 projects.
**Changes if:** the owner prefers copyleft. That is easy before the first outside contribution and hard afterwards.

### 16. Linux only until v0.1

**Why:** allocated size, mounts, trash and file identity all work differently on Windows and macOS. One platform done correctly comes first.
**Changes if:** v0.1 has shipped.

### 17. Application identifier

`io.github.ayushchandrapatel7051.reclaimfs`

**Why:** it follows the convention for projects hosted on GitHub without a domain. It determines where the web view keeps its data, so it should not change after a release.
**Changes if:** the project gets its own domain before v0.1.

### 18. Dependencies arrive when they are used

**Why:** an unused dependency still has to be audited, updated and compiled.
**Changes if:** nothing foreseeable.

### 19. Own implementation of the trash

A small implementation of the FreeDesktop.org specification inside `reclaimfs-cleanup`, instead of the `trash` crate.

**Why:** when a volume's own trash cannot be used, `trash` 5.4 copies the item to the home partition and deletes the original. For a program used on full disks that is the worst moment to copy gigabytes. It also works on paths, while [SAFETY.md](SAFETY.md#checks-immediately-before-acting) requires directory handles.
**Changes if:** the crate can refuse to copy and accepts handles.

### 20. SQLite is compiled in

`rusqlite` with the `bundled` feature.

**Why:** the schema uses `STRICT` tables, and distributions ship different SQLite versions.
**Changes if:** a distribution's packaging rules require the system library.

### 21. Drawing the treemap

`d3-hierarchy` calculates the layout and a canvas draws it.

**Why:** the treemap needs its own zoom, hit testing and keyboard control. With 2,000 tiles the layout takes about 1 ms and the drawing 2 to 4 ms, so the map is simply drawn again whenever its size changes.
**Changes if:** a map has to show far more tiles at once.

### 22. Two tools for UI tests

Playwright tests the UI in a browser with mocked IPC, and uses the Google Chrome that is installed. WebdriverIO tests the packaged app.

**Why:** Playwright cannot attach to the WebKitGTK view that Tauri uses on Linux. The browsers that it would download are several hundred megabytes, and its WebKit is a build of its own, so it would not say more about the real app. The runners of GitHub come with Chrome.
**Changes if:** Playwright learns to attach to WebKitGTK, or the runners no longer come with Chrome.

### 23. TypeScript types from `ts-rs`

The types that cross the IPC boundary are generated from the Rust types. The functions that call the commands are written by hand.

**Why:** `tauri-specta` would generate those functions too, but its version for Tauri 2 is still a release candidate. `ts-rs` is stable, understands the `serde` attributes that the types need anyway, and is compiled only for the test that compares the generated file.
**Changes if:** `tauri-specta` 2 is released.

### 24. Every entry stays in memory

The scan tree keeps every file, also the smallest ones.

**Why:** an entry takes 80 bytes, so a disk with a million entries needs 80 MB while its result is open. Folding small files into their directory would save up to nine tenths of that, but opening such a directory would have to read the disk again and could show other numbers than the map next to it.
**Changes if:** people scan disks with more than about five million entries.

### 25. Settings are a TOML file that people can edit

`$XDG_CONFIG_HOME/reclaimfs/config.toml`, changed with `toml_edit`. A file that is not valid stops a scan instead of being ignored.

**Why:** exclusions are also useful for the command line, where a text file is easiest to change. `toml_edit` keeps the comments and the order that somebody gave the file, which writing it anew would lose. A scan that ignored a broken file would measure and show what somebody chose to leave out.
**Changes if:** there are so many settings that nobody edits them by hand.

### 26. The installed Git is asked

ReclaimFS runs the `git` command instead of linking a library such as `libgit2` or `gix`.

**Why:** the answer decides what counts as safe, so it has to be the one that people get themselves, with their ignore rules and with every extension of the repository format. A library that does not know an extension gives no answer or a wrong one. A process can also be stopped after a time limit.
**Changes if:** starting Git for hundreds of repositories turns out to be too slow.

### 27. Equal hashes count as equal content

Files with the same length and the same BLAKE3 hash are shown as duplicates without comparing them byte by byte. Immediately before a copy is moved to the trash, the bytes are compared.

**Why:** a comparison would read every copy a second time, and by the time somebody acts on the list the files can have changed anyway. An accidental collision of 256 bits is far less likely than a disk that returns wrong data. BLAKE3 is faster than reading from an SSD on one core, and unlike faster checksums nobody can build two different files with the same hash.
**Changes if:** the hash is broken.

### 28. Shared blocks come from `FIEMAP`

The crate `fiemap` asks the kernel which blocks of a file are shared.

**Why:** a copy made by `cp` on Btrfs or XFS frees nothing, and the sizes do not show it. The call needs `unsafe` code, which this project does not allow in its own crates. The crate has about 200 lines, does only this, and depends on nothing that is not there already.
**Changes if:** `rustix` offers the call, or a filesystem gives a better answer.

### 29. The timeline is drawn without a chart library

One SVG line with at most a few dozen points, written by hand. Apache ECharts was planned for this.

**Why:** a series has about 40 snapshots and one value for each. ECharts would add about 1 MB of JavaScript to the start of the app, draws on a canvas that screen readers cannot read, and has its own idea of keyboard control and of light and dark. The SVG is about as much code as adapting it would be.
**Changes if:** there are charts with several series, zooming or thousands of points. The forecast in Phase 9 is the next one to look at.

### 30. Local dates come from `jiff`

The crate `jiff`, in the CLI for what it prints and in `reclaimfs-cleanup` for the date that the trash specification asks for, without its bundled time zones.

**Why:** the standard library knows no time zones, and a scan "at 23:30 UTC" is on the wrong day for many people. `jiff` reads the time zone of the system and brings only its own two crates on Linux. The core and the JSON output keep Unix seconds, and the window formats dates itself.
**Changes if:** the standard library learns about time zones.

### 31. An amount can be an upper limit

On filesystems that can share or compress blocks, what a finding frees is "up to" its size. Before Phase 6 it was given as exact.

**Why:** tests that compare the promise with the free space of real filesystems failed on Btrfs. For 3,000 small files it gave back a quarter less than their sizes say, and `du` did not notice. Asking `FIEMAP` about every file, as the duplicate search does for a few, would take far too long for a cache with a million of them.
**Changes if:** a filesystem can say cheaply what a whole directory would give back.
