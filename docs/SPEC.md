# ReclaimFS product specification

This is the full feature set, including everything that comes after v0.1. [PLAN.md](../PLAN.md) says what gets built in which order, [ARCHITECTURE.md](ARCHITECTURE.md) how, and [SAFETY.md](SAFETY.md) what must be true before anything is removed.

ReclaimFS answers three questions about a computer's storage:

- **Where did my storage go?** Snapshots and comparison ([section 7](#7-storage-time-machine)).
- **How do I get 50 GB back with the least disruption?** The cleanup planner ([section 8](#8-cleanup-planner)).
- **How do I keep a finished project without its dependencies?** Project archival ([section 13](#13-project-archival)).

It is open source, works offline, sends nothing anywhere, and targets Linux first.

The **When** columns below use `P1` to `P9` for the phases in the plan, `v0.4` for the milestone after them, and `Later` for the unscheduled backlog. All sizes in example tables are illustrative.

## Terms

Code, UI and documents use these words with these meanings.

| Term | Meaning |
|---|---|
| Volume | A mounted, device-backed filesystem |
| Scan | One traversal of a root. It stays on one filesystem unless told otherwise and never follows symlinks |
| Allocated size | Disk space in use, `st_blocks * 512`. The default everywhere |
| Apparent size | File length, `st_size`. Shown as secondary information |
| Snapshot | The stored summary of a completed scan |
| Finding | Something a detector recognised, with evidence, confidence, risk and restoration notes |
| Reclaimable | Bytes the filesystem gets back if this item alone is removed, net of hard links and shared storage. It can be a lower or an upper limit, or unknown, and unknown is never shown as zero ([details](SAFETY.md#what-the-amounts-mean)) |
| Confidence | `Confirmed`, `Inferred` or `Unknown` |
| Risk | `Low`, `Review` or `Protected`, defined in [SAFETY.md](SAFETY.md#risk-classes) |
| Cleanup plan | Proposed actions with a preview. Nothing runs without explicit approval |

## 1. Storage overview

The first screen explains the state of the machine without any setup.

| Category | Size | Reclaimable |
|---|---:|---:|
| Applications | 86 GB | 12 GB |
| Development projects | 125 GB | 42 GB |
| AI models | 145 GB | 38 GB |
| Docker | 68 GB | 24 GB |
| Downloads | 74 GB | 15 GB |
| System caches | 32 GB | 18 GB |
| Documents | 45 GB | Unknown |
| Media | 110 GB | 12 GB |

Every byte belongs to exactly one category, and an "Other" row holds the rest, so the categories always add up to the scanned total. Reclaimable totals are calculated on the combined set of items, because adding up overlapping or hard-linked items would promise more space than removal gives back.

| Feature | When |
|---|---|
| Total, used, available and reserved space per volume | P1 |
| Scan progress and cancellation | P1 |
| Largest directories and files | P2 |
| Time, duration and completeness of the last successful scan | P2 |
| Space by category | P3 |
| Recovery opportunities, ranked | P3 |
| Recently growing directories | P5 |
| Usage over time | P5 |
| Estimated days until a volume is full | P9 |

## 2. Exploring storage

| View | Purpose | When |
|---|---|---|
| Directory tree | Familiar navigation, sorted by size, loaded as it is opened | P2 |
| Treemap | Spot large files and folders | P2 |
| Stacked bars | Compare volumes and categories | P3 |
| Timeline | See growth across snapshots | P5 |
| Sunburst | Explore nested directories | Later |
| Heatmap | Find dense or fast-changing areas | Later |
| Dependency graph | See shared resources ([section 9](#9-storage-dependency-graph)) | Later |

In every view a directory can be opened, zoomed into and inspected, and compared with an earlier snapshot once one exists (P5). Each view works with the keyboard and offers the same data as a table.

## 3. Developer storage

### Supported environments

All detectors ship in P3 except Docker, which is P8. The plan lists the order.

| Environment | What is analysed | Worth knowing |
|---|---|---|
| Node.js | `node_modules`, npm cache | |
| pnpm | Shared package store | Project files are hard links or reflinks into the store. Removing one `node_modules` can free very little until the store is pruned |
| React, Next.js | Build output, `.next` | |
| Python | `venv`, `.venv`, caches of pip, mypy, pytest and Ruff | `pyvenv.cfg` identifies an environment. It is broken when the interpreter it names is gone |
| Conda | Environments, package cache | Environments hard-link files from the package cache |
| Rust | `target`, Cargo registry and Git caches | |
| Java | Maven repository, Gradle caches | The Maven repository can hold artifacts installed locally that exist nowhere else, so it is `Review` |
| Android | SDKs, emulator images, Gradle | Emulator images contain device data, so they are `Review` |
| Flutter | Build output, pub cache | |
| Go | Module and build caches | The module cache is read-only on disk by design |
| C and C++ | CMake build directories | |
| Git | Object database, LFS objects | Reported only. `.git` is never offered for removal |
| Docker | Images, containers, volumes, build cache | [Section 5](#5-docker-storage) |

A directory name is never enough. `build`, `dist` and `target` are common names for hand-written content, so a finding also needs a matching manifest or tool marker, and nothing inside it may be tracked by Git.

### Projects view

| Project | Source | Dependencies and builds | Total |
|---|---:|---:|---:|
| `web-app` | 120 MB | 4.8 GB | 4.92 GB |
| `ml-lab` | 850 MB | 6.2 GB | 7.05 GB |
| `cli-tool` | 42 MB | 1.4 GB | 1.44 GB |

| Feature | When |
|---|---|
| Source, dependency and build size per project | P3 |
| Protect repositories with uncommitted changes | P3 |
| Permanently exclude chosen projects | P3 |
| Projects without a dependency manifest | P3 |
| Whether dependencies look reproducible: manifest, lockfile, local-only packages | P3 |
| Broken virtual environments | P3 |
| Incomplete dependency installs | P3 |
| Several installed versions of the same framework or toolchain | P3 |
| Possibly abandoned projects, with the evidence listed | P3 |
| Cost of restoring removed dependencies: download size and tools needed | P6 |

Age is one signal among several. A project untouched for six months may still be the only place its environment works.

## 4. AI and machine learning storage

Everything in this section is P8 unless marked.

| Platform | Where storage is found |
|---|---|
| Hugging Face, Transformers | `HF_HUB_CACHE`, then `$HF_HOME/hub`, then `~/.cache/huggingface/hub` |
| Ollama | `OLLAMA_MODELS`, then `~/.ollama/models`; `/usr/share/ollama/.ollama/models` for the Linux service |
| LM Studio | `~/.lmstudio/models`, or the directory chosen in the app |
| llama.cpp | GGUF files in directories the user picks |
| PyTorch, TensorFlow | Framework caches, saved checkpoints |
| ComfyUI, Stable Diffusion interfaces | The `models` tree of each installation |
| CUDA toolkits | Installed versions. Observed only, since the system package manager owns them |

| Model | Size | Last observed use | Status |
|---|---:|---|---|
| Language model, 7B, Q4 | 4.8 GB | Yesterday | Active |
| Language model, 14B, Q4 | 9.1 GB | 90 days ago | Review |
| Custom checkpoint | 12 GB | Unknown | Protected |

- Find downloaded models and show format, architecture, quantization and other metadata read from GGUF and safetensors headers. Pickle-based files are never loaded, because loading one can run code.
- Group different quantizations of the same model.
- Find duplicate weights, including the same file held by two applications.
- Find incomplete downloads.
- List old training checkpoints. They are `Protected` unless their origin is known.
- Find likely redundant copies of datasets.
- Show weights shared between models, and count them once.

**Shared files.** Hugging Face snapshots are symlinks to blobs, shared between revisions of a repository. Recent clients also share blobs between repositories, through a second level of symlinks. Ollama models share content-addressed blobs. A blob is reclaimable only when everything that refers to it is removed.

**Last observed use** comes from file access times. With the usual `relatime` setting these are only accurate to about a day, and volumes mounted with `noatime` do not record them at all. In that case the value is "Unknown", never "unused".

## 5. Docker storage

Everything in this section is P8.

| Resource | Size | Reclaimable |
|---|---:|---:|
| Images | 42 GB | 18 GB |
| Containers | 8 GB | 3 GB |
| Volumes | 24 GB | Needs review |
| Build cache | 16 GB | 12 GB |

- Unused images, dangling images and stopped containers.
- Build cache by age and by whether it is in use.
- Image layers shared between images, shown so that shared layers count once.
- Volumes with the containers and Compose projects that use them.
- What each removal would cost: images to pull again, builds that lose their cache.
- Volumes that look like databases are `Protected`.

Data comes from the Docker Engine API over the local socket. Access to that socket amounts to root access, so Docker support is off until the user enables it, and an unreachable daemon is reported as "not available", never as zero.

The numbers depend on the image store. New installations since Docker Engine 29 use the containerd store, which keeps compressed and unpacked copies of each layer and therefore uses more space than the older `overlay2` store. Images left behind in the store that is not active still take up space although Docker no longer lists them, so ReclaimFS reports them.

## 6. Duplicate detection

| Method | Example | When |
|---|---|---|
| Exact | Identical files under different names | P4 |
| Directory similarity | Repeated project backups | Later |
| Image similarity | One photo in several resolutions | Later |
| Document similarity | Versions of one PDF | Later |
| Dataset similarity | Overlapping CSV or JSONL records | Later |
| Archive similarity | ZIP files with the same content | Later |
| Video similarity | One video in several encodings | Later |

Exact detection reads as little as possible:

```mermaid
flowchart TD
    A["Files from the scan"] --> B["Collapse hard links to one entry"]
    B --> C["Group by size, drop unique sizes"]
    C --> D["Compare first and last blocks"]
    D --> E["Full BLAKE3 hash"]
    E --> F["Check for shared extents"]
    F --> G["Show groups with real savings"]
```

Hard links come first because two names for one file are not duplicates and free nothing. A byte-for-byte comparison follows immediately before any removal, when it still matters whether a file has changed since it was hashed.

What was read is remembered, so the next search reads only files that are new or changed. The search starts only when somebody asks for it, because it reads the contents of files.

Files inside managed stores (package stores, model caches, Git, Docker) are left out. Their owners rely on every copy. The result says how much space that is. Similarity matches are suggestions to look at and never enter a cleanup plan on their own.

## 7. Storage time machine

> Yesterday there were 50 GB more. What happened?

| Directory | Yesterday | Today | Change |
|---|---:|---:|---:|
| Hugging Face cache | 24 GB | 52 GB | +28 GB |
| Downloads | 12 GB | 23 GB | +11 GB |
| Docker | 42 GB | 46 GB | +4 GB |
| Projects | 85 GB | 87 GB | +2 GB |

| Feature | When |
|---|---|
| A snapshot after every completed scan | P5 |
| Compare any two snapshots of the same root | P5 |
| The directories that explain the change, without listing all their parents | P5 |
| New, deleted and moved large files | P5 |
| Fast-growing log files | P5 |
| Retention limits, and keeping a snapshot for good | P5 |
| Daily and weekly snapshots through a documented systemd user timer | P5 |
| Scheduling inside the app | Later |
| Growth per application | Later |
| Weekly report | Later |

Snapshots hold directory totals and individual files above a size threshold. Naming every new small file would need a full file list per snapshot, so smaller files appear as growth of their directory. File contents are never stored, and snapshots can be turned off.

## 8. Cleanup planner

There are two stages. In v0.1 the user picks from findings and gets a preview. From v0.3 the user states a goal:

> I need 50 GB without touching my documents, photos or active projects.

| Action | Recovery | Risk |
|---|---:|---|
| Clear eligible package caches | 8 GB | Low |
| Remove selected build output | 12 GB | Low |
| Clear unused Docker build cache | 10 GB | Review |
| Remove confirmed duplicates | 9 GB | Review |
| Remove selected inactive environments | 14 GB | Review |
| **Total** | **53 GB** | |

| Feature | When |
|---|---|
| Preview with size, risk, evidence and restoration notes per item | P6 |
| "Freed now" and "freed after emptying trash" shown separately | P6 |
| Explicit approval, then recovery through the trash | P6 |
| Exclude directories | P3 |
| Goal-based plan | P9 |
| Preference: recover the most space | P9 |
| Preference: least restoration effort | P9 |
| Preference: avoid large downloads | P9 |
| Preference: keep active environments | P9 |
| Preference: only data that can be regenerated | P9 |

Personal documents are not a preference. They are `Protected`, and no plan can include them. The one exception is an extra copy that is identical to a copy that stays ([details](SAFETY.md#always-protected)). When a goal cannot be reached within the limits, the planner says how far it got and what stands in the way. It never loosens a limit by itself.

## 9. Storage dependency graph

Unscheduled (Later). Projects, environments, caches, images and volumes are nodes. Edges say "uses" and carry a confidence.

```mermaid
flowchart TD
    A["web-app"] --> B["Compose project"]
    B --> C["PostgreSQL volume"]
    B --> D["Redis image"]
    E["api-server"] --> D
    F["ml-lab"] --> G["Python environment"]
    G -.-> H["Shared package cache"]
```

Solid edges are confirmed, for example by a Compose file. Dashed edges are inferred. Selecting a resource explains the effect of removing it:

> Two projects use this image. Getting it back means downloading 4.2 GB. One of those projects has uncommitted changes.

## 10. Hidden storage

A disk can report far more used space than its visible files add up to. From P2, ReclaimFS shows that gap for a full volume scan and lists what it could not read. The full investigation is unscheduled (Later) and covers:

| Cause | How it shows up |
|---|---|
| Deleted files still open | Space returns when the last process closes the file. Without root, only the user's own processes can be inspected |
| Reserved blocks | ext4 keeps a share for root, 5% by default. Shown per volume from the first release |
| Filesystem snapshots | Btrfs, ZFS and LVM keep old data after files are deleted |
| Shared extents | Reflinked copies are counted once per file but stored once |
| Hard links | Several names, one file |
| Sparse files | Long files with little allocated |
| Data under a mount point | Files hidden by a filesystem mounted over them |
| Unreadable directories | Listed with the reason. Totals are then marked "at least" |
| Trash directories | On every volume, not only in the home directory |
| System logs, application caches, hidden directories | Listed by size |

## 11. Volumes and drives

This area only observes. ReclaimFS never partitions, formats, resizes, mounts or edits boot configuration.

| Volume | Capacity | Purpose |
|---|---:|---|
| `/` | 100 GB | System |
| `/home` | 400 GB | Personal files |
| `/data` | 2 TB | Datasets and archives |

| Feature | When |
|---|---|
| Mounted volumes with filesystem type, used, available and reserved space | P1 |
| Usage across all volumes in one view | P2 |
| Which volume each directory is on | P2 |
| Physical drives and their partitions, including unmounted ones | Later |
| Suggest where a large directory could move, with free space before and after | Later |
| Differences between configured and actual mounts | Later |

## 12. Forecasting

Everything in this section is P9.

| Metric | Example |
|---|---:|
| Available now | 82 GB |
| Average growth | 2.4 GB per day |
| Estimated time left | about 34 days |
| Fastest-growing category | AI models |
| Suggested recovery target | 50 GB |

- Moving average and exponential smoothing for the trend.
- Linear regression on the period since the last change in behaviour, found by change point detection.
- Anomaly detection, so that a single large download does not become a trend.
- Every estimate is a range. With too little or too irregular history there is no date, only the reason why.

## 13. Project archival

Planned for v0.4. It turns a finished project into something small that can still be brought back.

| Kept | Removed after verification |
|---|---|
| Source code, Git history, documentation | `node_modules` |
| Configuration, environment specifications | `.venv` |
| Dependency manifests and lockfiles | `target` |
| Datasets the user selects | `.next`, `build`, `dist`, when they pass the rules in [section 3](#3-developer-storage) |

Before anything is removed, ReclaimFS verifies the archive by reading it back, lists what is missing to rebuild the project (no lockfile, local-only packages, unpushed commits, environment files that Git ignores), and asks for approval. Files that Git ignores but no tool generated, such as `.env`, are always kept.

| Metric | Before | After |
|---|---:|---:|
| Project size | 12.8 GB | 480 MB |

## 14. Supporting features

| Feature | Description | When |
|---|---|---|
| Command line | The same engine and the same rules as the desktop app | P1 |
| Large file finder | Files above a chosen size | P2 |
| Light and dark appearance | Light by default, with saved Dark and System choices | P2 |
| Ignore rules | Exclude directories and patterns | P3 |
| JSON output | For every read-only command | P1 |
| Cleanup history | A local record of every approved operation | P6 |
| Recovery centre | Restore items ReclaimFS moved to the trash | P6 |
| Portable mode | Runs without installation and can keep its data next to the program | P7 |
| Old file finder | Filter by modification time | Later |
| Advanced search | By size, type, owner, date and location | Later |
| Reports | HTML, CSV and PDF | Later |
| Storage budgets | A limit per category, with a warning | Later |
| Background monitoring | Optional and off by default | Later |
| Notifications | Unusual growth | Later |
| Scan scheduling | Inside the app | Later |
| Application footprint | Everything one application stores, across directories | Later |
| Detector plugins | Community detectors. Read-only and sandboxed, they can report findings but never remove anything | Later |
