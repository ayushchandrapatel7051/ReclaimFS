# ReclaimFS plan

ReclaimFS shows where storage went, how much of it can be recovered, and what recovering it would cost. It runs on the desktop and in the terminal, works offline, and removes nothing without explicit approval.

This file says what is built in which order and how to tell that a step is finished. The details are elsewhere:

- [docs/SPEC.md](docs/SPEC.md): every feature, including the ones that come later
- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md): how it is built
- [docs/SAFETY.md](docs/SAFETY.md): the rules for removing data
- [docs/DECISIONS.md](docs/DECISIONS.md): what was decided, and why

**Status:** v0.2.1. ReclaimFS browses mounted volumes, scans a whole disk across its mounted partitions, measures a folder of your choice and shows what fills it: as a list, as a treemap and by its largest files. It recognises projects and says what in them can be built or downloaded again, it finds files with the same content, and it says what has grown since an earlier scan. What you pick goes to the trash after a preview, and from there back or away for good. There are packages for Ubuntu, Debian and Fedora, an AppImage and a [user guide](docs/GUIDE.md). The v0.1.0 review and independent testing are complete. See the [release checklist](docs/RELEASING.md) for the packaging and publication steps.

## What v0.1 does

| # | Capability | Phase |
|---:|---|---|
| 1 | Fast filesystem scanner, read-only | 1 |
| 2 | Treemap and directory explorer | 2 |
| 3 | Detection of developer dependencies and build output | 3 |
| 4 | Exact duplicate detection | 4 |
| 5 | Large file discovery | 2 |
| 6 | Snapshot comparison | 5 |
| 7 | Analysis that knows about partitions | 1, 2 |
| 8 | Cleanup preview with explicit confirmation and conservative recovery | 6 |

## What v0.1 leaves out

- Docker and AI model analysis, forecasting, goal-based planning and project archival. They have milestones below.
- Similar images, videos and documents, the dependency graph, scheduling, notifications, budgets, reports and plugins. They are in the [backlog](#backlog-after-v03).
- Windows and macOS.
- Any change to partitions, now or later.

## Milestones

| Milestone | Contents | Estimate |
|---|---|---:|
| v0.1 | Phases 1 to 7 | 14 weeks |
| v0.2 | Phase 8: Docker and AI models | 3 weeks |
| v0.3 | Phase 9: forecasting and goal-based planning | 2 weeks |
| v0.4 | Project archival | not estimated |

The estimates assume one person and add up to 19 weeks.

## Working with this plan

- Phases run in order. A phase is finished when its exit criteria hold, not when its boxes are ticked.
- Tick a box in the commit that completes it. `scripts/check.sh` passes before every commit.
- When something turns out differently, change this file or [DECISIONS.md](docs/DECISIONS.md) in the same commit.
- A bug found in real use becomes a fixture before it is fixed.

---

## Phase 1: Workspace, desktop shell, scanner foundation

2 weeks, v0.1. At the end, `reclaimfs scan <path>` reports exactly what GNU `du` reports, only faster, and the desktop app shows the same scan.

### Skeleton

- [x] Cargo workspace with core, command line and desktop crates
- [x] Lint that blocks calls which delete, move or truncate files
- [x] Tauri shell with React and TypeScript
- [x] `reclaimfs volumes`, the `list_volumes` command and the volume list in the UI
- [x] Checks for formatting, lints, tests and dependencies, locally and in CI

### Step 1: know the right answer

Tests come first here, because `du` already knows the correct numbers.

- [x] Fixture builder in `crates/reclaimfs-core/tests/common/` that creates each tree below in a directory of its own under `CARGO_TARGET_TMPDIR`. Not under `/tmp`, which is often a `tmpfs`, where directories occupy no blocks. The builder needs the lint exemption for test fixtures described in `clippy.toml`. Files are flushed with `sync_all`, since block counts can change until the filesystem has written them.
- [x] Helper that runs `gnudu` if it exists, otherwise `du`, with `LC_ALL=C` and `-x -s -B1`, then again with `--apparent-size`. Failures print the version used. For `unreadable`, `du` exits with 1 but still prints a partial total, and that total is the reference.
- [x] `tests/fixtures.rs`, which builds every fixture except the last two and compares what `du` says with sizes written by hand. Cargo does not compile `tests/common/` by itself, so this is what shows that Step 1 works.

| Fixture | Contents | Catches |
|---|---|---|
| `plain` | Nested directories, files of 0 B, 1 B, 4 KiB and 1 MiB | Forgetting the blocks of directories |
| `hard_links` | One file under three names in two directories | Double counting |
| `sparse` | A 1 GiB file with 4 KiB allocated | Mixing up apparent and allocated size |
| `symlinks` | A loop to a parent, a dangling link, a link to a large file outside | Following links |
| `unreadable` | A directory with mode `000` | Stopping at errors, or hiding them |
| `odd_names` | Names that are not UTF-8, contain a newline, or are 255 bytes long | Treating paths as text |
| `special` | A FIFO and a Unix socket | Opening them, which can block forever |
| `deep` | A path longer than 4,096 bytes | Aborting instead of reporting an incomplete total |
| `wide` | 100,000 files in one directory | Slow or memory-hungry batches |
| `bind_mount` | One directory mounted a second time inside the tree | Counting it twice |
| `other_filesystem` | A `tmpfs` mounted inside the tree | Leaving the filesystem |

The last two are the mount fixtures. They need the finished command and follow in Step 6, inside `bwrap` (bubblewrap), which can mount without root. GNU `du -x` itself counts a bind mount twice, so for `bind_mount` the reference is `du` with `--exclude` for the mount point.

### Step 2: the simplest correct scanner

- [x] `scan::Entry` from `std::fs::symlink_metadata`: kind, allocated and apparent size, device, inode, link count, mtime.
- [x] Reference walker: one thread, `std::fs::read_dir`, an explicit stack instead of recursion. It counts each hard-linked inode once, records errors and carries on.
- [x] `tests/accuracy.rs`: the reference walker equals `du` on every fixture except the mount fixtures. For `deep` it reports an incomplete total instead.

This walker stays in the test suite as the yardstick for the fast one.

### Step 3: the scan tree

- [x] `tree::ScanTree` as described in [ARCHITECTURE.md](docs/ARCHITECTURE.md#scan-tree): entries in a `Vec`, a shared name buffer, totals in one backward loop.
- [x] Rule for which name of a hard-linked file carries its size.
- [x] Unit tests on hand-built trees, including one 10,000 levels deep.

### Step 4: choose the traversal library

- [x] `crates/reclaimfs-core/examples/make_tree.rs` generates large trees from a seed (`--entries 1000000`). Half of the files are empty and the rest hold up to 4 KiB, so a million entries need about 2 GB and a million free inodes.
- [x] Compare `dua-core`, `ignore` and a small walker built on `rayon` at 1, 2, 4, 8 and 16 threads, with a warm cache.
- [x] The scanner with a [cold cache](docs/BENCHMARKS.md#cold-cache), at the same numbers of threads.
- [x] Write the numbers and the hardware to `docs/BENCHMARKS.md` and update [decision 10](docs/DECISIONS.md#10-traversal-library).

### Step 5: the real scanner

- [x] `scan::walk` around the chosen library, sending batches over a bounded channel to the thread that builds the tree.
- [x] Boundaries: canonicalise the root, then stop at mount points from the mount table, at other devices and at excluded paths.
- [x] Progress with entries, bytes and current directory, and a fraction where the number of used inodes is known.
- [x] Cancellation.
- [x] Thread count by device type, with `--threads` to override it.
- [x] Tests: equal to the reference walker on every fixture from Step 2, and an identical tree at every thread count.

### Step 6: command line

- [x] `reclaimfs scan <path> [--top N] [--threads N] [--json]`
- [x] Exit codes: 0 complete, 1 failed, 2 wrong usage, 3 finished but some directories were unreadable, 130 cancelled with Ctrl-C.
- [x] The mount fixtures, as ignored tests in `crates/reclaimfs-cli/tests/mounts.rs` that start the `reclaimfs` binary inside `bwrap`. CI installs `bubblewrap` and runs them too.

### Step 7: desktop

- [x] `pick_root`, `start_scan` and `cancel_scan`, with progress over a channel.
- [x] Scan view with progress, cancel, the result, and the number of unreadable directories.
- [x] First measurement of start time and idle memory, the target [most at risk](docs/ARCHITECTURE.md#performance-targets).

### Exit criteria

| Criterion | Settled by |
|---|---|
| Totals equal the reference to the byte on every fixture without mounts. The exception is `deep`, which must be reported as incomplete | `cargo test -p reclaimfs-core --test accuracy` |
| Bind mounts count once, other filesystems are not entered | `cargo test -p reclaimfs-cli --test mounts -- --ignored` |
| Same tree at 1, 2, 8 and 16 threads and over ten repeated runs | `cargo test -p reclaimfs-core --test determinism` |
| Scan view covers start, progress, cancel and error | `npm test` in `apps/desktop` |
| Time for a million files, bytes per entry, reaction to cancel, start time and idle memory are measured and meet their [targets](docs/ARCHITECTURE.md#performance-targets), or the reason is written down | `docs/BENCHMARKS.md` |

---

## Phase 2: Dashboard, directory explorer, treemap, large files

2 weeks, v0.1.

- [x] `get_children` with sorting and pages, and an explorer that only draws visible rows.
- [x] `get_treemap` and a canvas treemap with zoom, breadcrumbs, details on hover and full keyboard control.
- [x] Every view also available as a table.
- [x] Overview: all volumes with reserved space, largest directories and files, the last scan and whether it was complete.
- [x] Disks & drives on the desktop. Browse a mounted volume one folder at a time or scan it from its mount point and compare measured space with disk usage.
- [x] Group directly mounted partitions by physical disk, scan each once and navigate a shared map and mount points.
- [x] Keep every analysis tab available across the scanned partitions, compare disk snapshots and return through folders, partitions and analysis results with Back.
- [x] [Reduce desktop memory use](docs/BENCHMARKS.md#browsing-memory) at startup, while browsing drives and when scrolling through scan results.
- [x] Keep mouse wheel scrolling working on direct launches and test it in the desktop window.
- [x] [Reduce peak memory on whole-disk rescans](docs/BENCHMARKS.md#whole-disk-rescans) by keeping the partition buffers and measuring what the desktop retains after replacement.
- [x] The gap between used space and what the scan found, with unreadable directories listed.
- [x] Mount points inside a tree name the volume they lead to.
- [x] Volumes whose size could not be read are listed as unknown, with the reason.
- [x] A time limit for measuring each volume, so that one disk that stopped responding does not block the whole list.
- [x] `list_large_files`, and `reclaimfs large <path> --min-size 500M`.
- [x] Light and dark appearance.
- [x] Harbor desktop layout with a storage overview, sidebar, and saved Light, Dark and System choices. Light is the default.
- [x] Empty, loading, incomplete and error states for every view.
- [x] TypeScript types generated from Rust.
- [x] Decide whether very large scans need small files folded together. They [do not for now](docs/DECISIONS.md#24-every-entry-stays-in-memory).
- [x] A new goal for idle memory that [counts only what is ours](docs/BENCHMARKS.md#idle-memory).

| Exit criterion | Settled by |
|---|---|
| Opening a directory in a tree of a million entries takes under 100 ms (95th percentile) | [`bench_explore`](docs/BENCHMARKS.md#explorer-and-treemap) over 1,000 random directories |
| The treemap of that tree appears within 500 ms and has at most 2,000 tiles | `bench_explore` and a unit test of `explore::treemap` |
| 5 to 10 progress updates per second are sent during a scan | Unit test of the throttle in Rust |
| Everything can be reached by keyboard, with no serious accessibility findings | `npm run test:e2e` in `apps/desktop`, Playwright with axe |
| Start under 2 s, idle memory under its new goal | `docs/BENCHMARKS.md` |

---

## Phase 3: Developer environment detection

2 weeks, v0.1.

- [x] `Detector`, `Finding`, `Reclaimable`, and totals over the union of findings ([design](docs/ARCHITECTURE.md#detectors)).
- [x] Projects: manifests, Git roots, monorepos.
- [x] Git state, without writing to the index.
- [x] Detectors in this order, most common first: Node.js and pnpm, Python, Rust, React and Next.js output, Java, Go, Conda, CMake, Flutter, Android, Git.
- [x] Health checks: broken environments, incomplete installs, missing manifests, local-only packages, several versions of one toolchain, possibly abandoned projects.
- [x] Categories, and bars that compare volumes and categories.
- [x] Exclusions in `config.toml`, editable in the UI. One function saves the file and is exempt from the lint ([decision 1](docs/DECISIONS.md#1-one-crate-may-touch-the-users-files)).
- [x] `reclaimfs projects <path>` and the projects view.

| Exit criterion | Settled by |
|---|---|
| Every detector finds its sample project and nothing in the decoys: a `build` directory tracked by Git, a `target` without `Cargo.toml`, a `venv` without `pyvenv.cfg`, a hand-written `dist` | `cargo test -p reclaimfs-core --test detectors` |
| Everything inside a repository with uncommitted changes is `Protected` | Same |
| Predicted reclaimable space equals the drop in `du` after the test deletes the sample, including for pnpm hard links | Same |
| Reading the Git state leaves `.git/index` unchanged | Same, by hash |
| Categories always add up to the scanned total | Same, and a property test over 2,000 random trees |

---

## Phase 4: Exact duplicate detection

2 weeks, v0.1.

- [x] Database with migrations, and the hash cache as migration 1.
- [x] Pipeline: collapse hard links, group by size, compare first and last blocks, full BLAKE3 hash.
- [x] `scripts/with-disk-images.sh`, which mounts ext4, XFS and Btrfs images as root and then runs a command as the normal user. As root the tests could read directories that are meant to be unreadable.
- [x] Shared extents on Btrfs and XFS, tested on those images.
- [x] Leave out managed stores: package stores, model caches, Git, Docker.
- [x] Read with `O_NOATIME` where allowed.
- [x] Groups sorted by real savings, in the UI and as `reclaimfs duplicates <path>`.

| Exit criterion | Settled by |
|---|---|
| Same groups as a naive full comparison on 1,000 random trees | Property test |
| No content is read when all sizes differ, and a second run reads no unchanged file | Test that counts reads |
| Access times stay the same | Fixture test |
| Reflinked copies show as sharing space on Btrfs and XFS images | `scripts/with-disk-images.sh cargo test -p reclaimfs-core --test filesystems -- --ignored` |
| At most 200 MB of memory for a million candidates | `docs/BENCHMARKS.md` |

---

## Phase 5: Snapshots and comparison

2 weeks, v0.1.

- [x] Snapshot tables as migration 2, written after every completed scan.
- [x] Comparison that names the directories which explain a change ([method](docs/ARCHITECTURE.md#snapshots-and-comparison)).
- [x] New, deleted and moved large files, and fast-growing logs.
- [x] Retention, pinning and a size limit.
- [x] Timeline, growth on the overview, and change since an earlier snapshot in the explorer and treemap.
- [x] `reclaimfs snapshots` and `reclaimfs compare <a> <b>`, with a documented systemd user timer for daily scans.
- [x] Measure what an incremental scan would save ([result](docs/BENCHMARKS.md#incremental-scans): too little).

| Exit criterion | Settled by |
|---|---|
| Growth deep inside a tree is reported once, at the directory that caused it | Fixture test |
| Two scans of an unchanged tree show no change | Fixture test |
| Killing the process while it writes leaves all earlier snapshots readable | Test with 100 random kill times |
| Two simulated years of daily scans leave at most 45 snapshots per root | Unit test |
| Each migration works on a database from every earlier version | Test |
| At most 50 MB per root with default retention | [Benchmarks](docs/BENCHMARKS.md#earlier-scans) |

---

## Phase 6: Cleanup preview, confirmation, recovery

2 weeks, v0.1. This is the first code that can change a user's files. [SAFETY.md](docs/SAFETY.md) is the specification for it.

### Entry gate

Nothing that moves or removes a file is merged before all of this holds:

- [x] In CI, on ext4, XFS and Btrfs, allocated totals equal the `du` reference from [Phase 1](#step-1-know-the-right-answer) to the byte, for hard links, sparse files, symlink loops, unreadable directories, bind mounts and names that are not UTF-8.
- [x] Predicted reclaimable space equals the measured amount on every fixture from Phases 3 and 4. Where the filesystem compresses or shares blocks, the prediction is a limit, and the measured amount lies within it.
- [x] The findings of a full scan of a real development machine have been checked by hand, and every wrong one is now a fixture. The one that was wrong: uv marks its cache with an empty `.git` file, which was taken for a damaged repository.
- [x] Each rule S1 to S12 has a named test, written before the code it tests.

### Tasks

- [x] Protection rules and cleanup plans as data in `reclaimfs-core`.
- [x] `reclaimfs-cleanup`, the only crate exempt from the lint, starting with the checks before acting.
- [x] Find links that lead into an item before it can be chosen. With uv's `link-mode = "symlink"` and Conda's `always_softlink`, environments link into the package cache and break without it. Links from outside the scanned folder are covered by the settings of the tools.
- [x] Trash for each mount, without ever copying to another filesystem.
- [x] Journal as migration 3, and recovery after a crash.
- [x] Preview with evidence, restoration cost and both "freed" numbers.
- [x] Approval in the UI and in the terminal.
- [x] Restore, purge and history.

| Exit criterion | Settled by |
|---|---|
| Every rule S1 to S12 has at least one passing test | `cargo test -p reclaimfs-cleanup` |
| Killed at any step, the journal resolves to the true state | Fault injection test for every step |
| Moving to the trash and restoring gives back an identical tree | Fingerprint test |
| A swapped symlink or changed content between preview and action is refused | Fixture test |
| Items on a second volume stay on that volume | Test inside `bwrap` with a second mount |
| Items show up in the desktop's trash | `gio trash --list` |
| Apart from the function that saves the settings and the one that opens the database, nothing else is exempt from the lint | `scripts/check-exemptions.sh`, also in CI |

---

## Phase 7: Testing, packaging, documentation, release

2 weeks, v0.1.

The maintainer confirmed that the current build with the cleanup fixes and Harbor interface was reviewed and tested on three other computers.

- [x] End-to-end tests of the packaged app.
- [x] AppImage, which is also the portable mode, a `.deb` and an `.rpm`.
- [x] Release workflow with checksums, signatures and a list of dependencies.
- [x] User guide, including the known limits: compression, reflinks, files of other users.
- [x] Check the reported cleanup, storage and scan history issues and add regression tests.
- [x] Decide how to offer [matching sources for the AppImage](docs/RELEASING.md#appimage-sources).
- [x] Build packages on Ubuntu 22.04, check the AppImage against glibc 2.35 and include Ubuntu 22.04 in offline package tests.
- [x] Update the pinned Rust toolchain to 1.101.0 and handle the new Clippy checks in the scanner and CLI.
- [x] Verify and attach the [v0.1.0 AppImage source archives, index and checksums](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.1.0) before publication.
- [x] A review of `reclaimfs-cleanup` by someone who did not write it.
- [x] A release candidate used on at least three machines that are not the author's.

| Exit criterion | Settled by |
|---|---|
| Installs, starts and completes a scan on clean Ubuntu LTS and Fedora systems | CI |
| End-to-end tests pass without any network interface | CI |
| Every performance target is met on the release build, or changed with a reason | `docs/BENCHMARKS.md` |
| No open bug that can lose data | Issue label `data-loss` is empty |

---

## Phase 8: Docker and AI model analysis

3 weeks, v0.2.

- [ ] Docker over the local socket, off by default, with the only exemption from the ban on network libraries.
- [ ] Both image stores, and the changed `/system/df` response since API version 1.52.
- [ ] Volumes with their containers and Compose projects, and detection of databases.
- [ ] Removal through the API, permanent and with its own approval.
- [ ] Hugging Face, Ollama and LM Studio with shared blobs counted once.
- [ ] Metadata from GGUF and safetensors headers. Pickle files are never loaded.
- [ ] Quantizations, duplicate weights across applications, incomplete downloads, old checkpoints, redundant datasets.
- [ ] llama.cpp, ComfyUI, Stable Diffusion interfaces and framework caches. CUDA is observed only.

| Exit criterion | Settled by |
|---|---|
| Totals match `docker system df -v` on both image stores | CI with Docker |
| Totals match `hf cache ls`, including blobs shared between repositories | Fixture test |
| A blob used by two models is not reclaimable when only one is selected | Fixture test |
| PostgreSQL, MySQL, MongoDB and Redis volumes are `Protected` | CI with the real images |
| Without Docker the app works and says "not available" | Test |

---

## Phase 9: Forecasting and goal-based cleanup planning

2 weeks, v0.3.

- [ ] Trend since the last change in behaviour, always as a range.
- [ ] Unusual growth marked instead of being treated as a trend.
- [ ] Backtest against stored snapshots.
- [ ] Planner that reaches a space goal at the lowest cost in effort, downloads and risk, within the user's limits. Items that share storage are treated as one candidate, so the sum stays correct.
- [ ] Explanation of each choice, and of what is missing when a goal cannot be reached.

| Exit criterion | Settled by |
|---|---|
| The real value falls inside the stated range at least 80% of the time | Backtest |
| No date is given with less than 14 days of history | Test |
| With up to 20 candidates the plan is as good as the best of all combinations | Property test |
| No plan contains a `Protected` item or breaks a limit | Property test |

---

## Risks

| Risk | What is done about it |
|---|---|
| Something valuable is removed | [SAFETY.md](docs/SAFETY.md), the entry gate of Phase 6, trash before deletion, an outside review before release |
| Numbers that do not match reality because of reflinks, compression or filesystem snapshots | "At least", "up to" and "unknown" instead of false precision. The space actually freed is measured and shown |
| The scope outgrows one person | Eight capabilities in v0.1. Everything else has a later milestone or no date |
| Filesystem code that is subtly wrong instead of failing | Every hard part starts with a simple version that is obviously correct. Core uses threads instead of async |
| WebKitGTK uses more memory than the target allows | Measured at the end of Phase 1. If needed the target changes openly |
| Tools change their directory layout | Detection by structure, one fixture per layout, and no finding when something is not understood |
| The traversal library is abandoned, as `jwalk` was | One internal function hides it, and the reference walker can replace it |
| The database reveals file names | Readable by the owner only, never sent anywhere, exported only on request |

## Backlog after v0.3

In this order, without dates:

1. **Project archival (v0.4).** Check that a project can be rebuilt, write the archive, read it back to verify it, then remove generated files under the same rules as every cleanup. It is one of the three headline features and builds on Phases 3 and 6.
2. **Hidden storage investigation.** Deleted files still held open, filesystem snapshots, data hidden under mount points.
3. **Storage dependency graph.**
4. **Drives.** Unmounted partitions, suggestions for moving directories, differences between configured and actual mounts.
5. **Automation.** Scheduling, background monitoring, notifications, storage budgets, weekly reports.
6. **Reports** as HTML, CSV and PDF.
7. **Similarity.** Directories and archives first, then images, documents, datasets and video.
8. **Search and old file finder.**
9. **Application footprint** and growth per application.
10. **More views.** Sunburst and heatmap.
11. **Detector plugins.**
12. **Windows and macOS.**

## Coverage

Where each feature area of the [specification](docs/SPEC.md) ends up. The specification has the phase of every single feature.

| Area | v0.1 | v0.2 and v0.3 | Backlog |
|---|---|---|---|
| [1. Storage overview](docs/SPEC.md#1-storage-overview) | Phases 1, 2, 3, 5 | Days until full: Phase 9 | |
| [2. Exploring storage](docs/SPEC.md#2-exploring-storage) | Tree, treemap: 2. Bars: 3. Timeline: 5 | | Sunburst, heatmap, graph |
| [3. Developer storage](docs/SPEC.md#3-developer-storage) | Phases 3, 6 | Docker: Phase 8 | |
| [4. AI and machine learning](docs/SPEC.md#4-ai-and-machine-learning-storage) | | Phase 8 | |
| [5. Docker](docs/SPEC.md#5-docker-storage) | | Phase 8 | |
| [6. Duplicates](docs/SPEC.md#6-duplicate-detection) | Exact: Phase 4 | | Similarity |
| [7. Storage time machine](docs/SPEC.md#7-storage-time-machine) | Phase 5 | | Scheduling in the app, weekly report, growth per application |
| [8. Cleanup planner](docs/SPEC.md#8-cleanup-planner) | Preview and approval: Phase 6 | Goals and preferences: Phase 9 | |
| [9. Dependency graph](docs/SPEC.md#9-storage-dependency-graph) | | | All |
| [10. Hidden storage](docs/SPEC.md#10-hidden-storage) | Reserved space: 1. Unexplained gap: 2 | | Full investigation |
| [11. Volumes and drives](docs/SPEC.md#11-volumes-and-drives) | Phases 1, 2 | | Drives, moving advice, mount configuration |
| [12. Forecasting](docs/SPEC.md#12-forecasting) | | Phase 9 | |
| [13. Project archival](docs/SPEC.md#13-project-archival) | | | First, as v0.4 |
| [14. Supporting features](docs/SPEC.md#14-supporting-features) | Command line, large files, appearance, ignore rules, history, recovery, portable mode | | Search, old files, reports, budgets, monitoring, notifications, scheduling, footprint, plugins |
