# Benchmarks

Results for the [performance targets](ARCHITECTURE.md#performance-targets). They come from release builds on one machine, so compare them with each other and not with another computer.

**Machine:** AMD Ryzen 7 250 (8 cores, 16 threads), 14 GiB of memory, WD PC SN7100S NVMe SSD, ext4, Linux 7.0. Measured in December 2026.

## Summary

| Target | Goal | Result | Met |
|---|---|---|---|
| Scan of 1 million files on NVMe | under 30 s | 0.35 s with a warm cache, 1.6 s with an [empty one](#cold-cache) | yes |
| Scan tree | under 100 bytes per entry | 80 bytes | yes |
| First scan feedback | under 500 ms | 0.4 ms until the core reports, without the way to the window | yes |
| UI updates while scanning | 5 to 10 per second | 10 per second, counted in the core | yes |
| Reaction to cancel | under 200 ms | 0.3 ms, at most 4 ms | yes |
| Application start | under 2 s | 0.36 s with a warm cache, at most 1.6 s | yes |
| Opening a directory | under 100 ms | 0.014 ms in the core (95th percentile), at most 28 ms until the window changes | yes |
| Treemap of 1 million entries | under 500 ms, at most 2,000 tiles | 1.3 ms in the core, 2,000 tiles | yes |
| Looking for projects in 1 million entries | under 1 s, without the time that Git needs | [0.12 s](#projects) | yes |
| Looking for duplicates | at most 200 MB of memory for a million candidates | at most [132 MB](#duplicates) | yes |
| Saved scans | at most 50 MB per folder | [33 MB](#earlier-scans) after 420 daily scans | yes |
| Idle memory | under 100 MB of its own | [75 MB](#idle-memory) | yes |
| Idle CPU | under 1% | 0.02% of one core over 50 seconds | yes |

## Scanner

The tree has 1,000,001 entries, 71,429 of them directories, and uses 2.2 GB. The cache is warm. Times are the median of five runs and include building the scan tree.

| Threads | Time | Entries per second |
|---:|---:|---:|
| 1 | 2,359 ms | 424,000 |
| 2 | 1,187 ms | 843,000 |
| 4 | 619 ms | 1,616,000 |
| 8, the default on an SSD | 349 ms | 2,862,000 |
| 16 | 269 ms | 3,721,000 |

GNU `du` 9.7 needs 2,080 ms for the same tree and reports the same total.

A cancelled scan returns after 0.3 ms (median of five). In a single directory with 400,000 files it took at most 16 ms.

To repeat this:

```bash
cargo run --release -p reclaimfs-core --example make_tree -- target/tree-1m
cargo run --release -p reclaimfs-core --example bench_scan -- target/tree-1m
```

The tree needs about 2 GB and a million free inodes. The same seed always gives the same tree.

## Traversal library

This settled [decision 10](DECISIONS.md#10-traversal-library). Each candidate only walked the tree above and added up the sizes. Times are medians in milliseconds with a warm cache, of three runs with 1 and 2 threads and of five with more.

| Threads | `dua-core` 7.1 | `ignore` 0.4 | `rayon` with `std::fs` |
|---:|---:|---:|---:|
| 1 | 2,249 | 2,947 | 2,231 |
| 2 | 1,128 | 1,492 | 1,109 |
| 4 | 570 | 760 | 560 |
| 8 | 309 | 421 | 297 |
| 16 | 216 | 301 | 208 |
| Peak memory with 8 threads | 26 MiB | 23 MiB | 23 MiB |

All three reported the total of `du`. On a tree with a path longer than 4,096 bytes none of them did. Each reported the error and carried on.

The program that compared them is not in the repository, because it would add two dependencies for a question that has been answered.

## Explorer and treemap

Questions to the finished scan of the tree above. Its fullest directory has 8,019 entries. The benchmark ran three times, and each figure is the highest of the three.

| Question | Repeated | Median | Slowest |
|---|---:|---:|---:|
| Open a random directory | 1,000 times | 0.005 ms | 0.036 ms |
| Sort the fullest directory by any column | 5 times | 1.4 ms | 2.2 ms |
| Map of the whole tree, 2,000 tiles | 5 times | 1.3 ms | 1.7 ms |
| Map of a random directory | 1,000 times | 0.003 ms | 3.2 ms |
| Files of 100 MiB or more | 5 times | 2.3 ms | 3.5 ms |
| The 1,000 largest of all files | 5 times | 64 ms | 79 ms |

```bash
cargo run --release -p reclaimfs-core --example bench_explore -- target/tree-1m
```

In the window, with the same tree, the picture changed 11 to 28 ms after a key was pressed that highlights a row, opens a folder or goes back up. The zoom that follows was over after at most 286 ms. These are 18 key presses, recorded from a virtual screen at 60 pictures per second.

## Projects

How long the analysis takes after a scan, as the median of five runs. The slowest run took at most 7% longer.

| Tree | Entries | Time |
|---|---:|---:|
| The tree above, which has no projects | 1,000,001 | 123 ms |
| 40 repositories, each with 2,500 tracked files and 300 npm packages | 328,161 | 240 ms |
| The same with every `.git` renamed, so that Git is not asked | 328,161 | 82 ms |

Asking Git takes most of the time where there are repositories. Eight are asked at once, and a repository that needs more than 20 seconds counts as unknown.

`bench_explore` measures this too. The 40 repositories were made for this measurement and are not in the repository.

## Duplicates

A million files of the same length, 64 KiB each, so a search has to look at every one of them. In the first tree all of them differ in their last block. In the second one they are half a million pairs, so every file has to be read completely. The cache is warm, and the files are mostly holes, so these times are those of the program and not of the disk.

| Tree | Search | Time | Read | Memory |
|---|---|---:|---:|---:|
| All different | first | 15 s | 33 GB | 116 MB |
| | second | 1.7 s | 0 | 110 MB |
| | second, after a restart of the program | 1.4 s | 0 | 111 MB |
| Half a million pairs | first | 30 s | 98 GB | 132 MB |
| | second | 2.5 s | 0 | 109 MB |

The memory is what the search needs at most besides the scan. The first tree was measured twice with an empty database, and the slower run counts. The database had 128 MB afterwards for the first tree and 162 MB for the second.

Few disks have a million files of 64 KiB or more that share their length with another one.

```bash
cargo run --release -p reclaimfs-core --example make_tree -- target/same-1m --same-length 1000000
cargo run --release -p reclaimfs-core --example bench_duplicates -- target/same-1m --database target/bench.db
```

The tree needs about 5 GB. Wait a minute between the two commands: files that have just changed are not remembered. The pairs were made by copying the last block of every even file to the next one.

## Cold cache

The first scan after a start reads everything from the disk. Emptying the cache needs root, so this was measured in a virtual machine with 8 processors on the machine above. The tree is an ext4 image on its SSD, which is read past the cache of the host. Before each run, `echo 3 > /proc/sys/vm/drop_caches` empties the cache of the guest. The times are those of the whole command.

| Threads | Time | Runs |
|---:|---:|---:|
| 1 | 11.2 s | 1 |
| 2 | 5.5 s | 1 |
| 4 | 2.8 s | 1 |
| 8, the default on an SSD | 1.6 s | 5, from 1.56 to 1.70 s |
| 16 | 1.2 s | 1 |

GNU `du` needs 10.6 s. The disk is faster outside of a virtual machine, and a hard disk is much slower.

To repeat this on a real disk, run this once per thread count:

```bash
sync && echo 3 | sudo tee /proc/sys/vm/drop_caches
cargo run --release -p reclaimfs-cli -- scan target/tree-1m --top 0 --threads 8 --no-snapshot
```

### Incremental scans

What a scan would save if it knew the names from the last one. A small C program does only what a scan has to do for every directory, with 8 threads in the same virtual machine.

| Work | Empty cache | Warm cache |
|---|---:|---:|
| List every directory and measure every entry, as a scan does now | 1,434 ms | 256 ms |
| Measure every known entry, without listing | 1,310 ms | 203 ms |
| Look only at the directories | 638 ms | 36 ms |

An honest incremental scan can only skip the listing, because a file that grows does not change its directory. That saves 8% with an empty cache and 20% with a warm one. Looking only at the directories is faster, but misses every file that has grown, such as logs and databases. So ReclaimFS always measures everything.

## Earlier scans

One folder that is scanned every day for 420 days. Each scan holds 20,000 directories and 3,000 files, which are those of at least 1 MiB and 16 MiB.

| What | Result |
|---|---:|
| Database afterwards, with the 34 scans that the thinning out leaves | 33 MB |
| Saving a scan, thinning out included | 142 ms |
| Reading a scan | 5 ms |
| Comparing two scans | 18 ms |
| Matching an earlier scan to a result of a million entries | at most 28 ms |

```bash
cargo test --release -p reclaimfs-core --lib -- --ignored --nocapture measure_snapshots large_snapshots
```

## Desktop app

Measured on a virtual X server without a graphics card.

**Start** is the time until the first volume bar is on screen. The median of 22 starts after Phase 1 was 0.36 s, and it is the same after Phases 2 and 3. The first start after other work took 1.6 s. About one start in four took half a second longer than the rest, always by the same amount. The reason is not known.

### Idle memory

| Process | ReclaimFS | Empty window |
|---|---:|---:|
| Application | 28 MiB | not comparable |
| WebKit, page | 37 MiB | 22 MiB |
| WebKit, network | 7 MiB | 7 MiB |
| Together | 72 MiB (75 MB) | |

This is the memory that nothing but the app uses, 60 seconds after the start, with no scan loaded. The empty window shows a blank page in WebKitGTK.

**Why libraries do not count.** The first goal was 150 MB for everything, including the libraries of WebKitGTK and GTK. Linux shares those between all programs that use them, so our part depends on what else is running: the same app measured between 155 and 230 MiB on the same computer. It was also out of reach, because the application and the two WebKit processes of an empty window already needed 160 MB. The new goal counts only what a change in ReclaimFS can improve.

An open result of a million entries adds about 125 MiB: 89 MiB for the scan tree and what belongs to it, and the rest for the page.
