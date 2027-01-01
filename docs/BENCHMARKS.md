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
| Application start | under 2 s | [1.0 s](#start) with a warm cache, 1.2 s with a cold one | yes |
| Opening a directory | under 100 ms | 0.014 ms in the core (95th percentile), at most 28 ms until the window changes | yes |
| Treemap of 1 million entries | under 500 ms, at most 2,000 tiles | 1.3 ms in the core, 2,000 tiles | yes |
| Looking for projects in 1 million entries | under 1 s, without the time that Git needs | [0.16 s](#projects) | yes |
| Looking for duplicates | at most 200 MB of memory for a million candidates | at most [132 MB](#duplicates) | yes |
| Saved scans | at most 50 MB per folder | [33 MB](#earlier-scans) after 420 daily scans | yes |
| Idle memory | at most 50 MB more than an empty window | [19 to 27 MB more](#idle-memory) | yes, after the goal was changed |
| Idle CPU | under 1% | 0.04% of one core over 5 minutes | yes |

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

When this was measured again for v0.1, the last question took 46 to 59 ms in eleven of 13 series, and 230 ms in the other two. The reason is not known.

```bash
cargo run --release -p reclaimfs-core --example bench_explore -- target/tree-1m
```

In the window, with the same tree, the picture changed 11 to 28 ms after a key was pressed that highlights a row, opens a folder or goes back up. The zoom that follows was over after at most 286 ms. These are 18 key presses, recorded from a virtual screen at 60 pictures per second.

## Projects

How long the analysis takes after a scan, as the median of five runs. The slowest run took at most 23% longer.

| Tree | Entries | Time |
|---|---:|---:|
| The tree above, which has no projects | 1,000,001 | 157 to 168 ms in three series |
| 40 repositories, each with 2,500 tracked files and 300 npm packages | 333,921 | 225 and 289 ms in two series |
| The same with every `.git` renamed, so that Git is not asked | 333,921 | 132 ms |

This includes the look for files in packages and build output that their tools did not write, which was not there when the analysis was first measured: it needed 123 ms for the first tree then. Asking Git takes a good part of the time where there are repositories. Eight are asked at once, and a repository that needs more than 20 seconds counts as unknown.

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

### Start

The time from the start of the process until the first page is complete, with the list of volumes. For a cold start, the program and every library, font and data file that it has open were removed from the cache before, except for what other running programs were using.

| Screen | Cache | Median | Range | Starts |
|---|---|---:|---:|---:|
| GNOME on Wayland, with the graphics card, without a monitor | warm | 0.99 s | 0.74 to 1.12 s | 10 |
| | cold | 1.15 s | 1.01 to 1.20 s | 10 |
| Virtual X server | warm | 1.31 s | 1.19 to 1.40 s | 11 |
| | cold | 1.48 s | 1.41 to 1.67 s | 8 |

On the virtual X server, WebKit first tries to draw with the graphics card. With `WEBKIT_DISABLE_DMABUF_RENDERER=1` it does not, and the median of four starts there was 0.67 s. After Phase 1 this section said 0.36 s. That was the time until the first volume bar appeared, on a virtual X server and with another setup, so the two numbers cannot be compared.

### Idle memory

What nothing but the app uses, 60 seconds after the start, with no scan loaded. The empty window shows a page with a single dot in WebKitGTK. Both ran at the same time in GNOME on Wayland, with the graphics card and without a monitor. The app was measured twice.

| Process | ReclaimFS | Empty window |
|---|---:|---:|
| Application | 44 and 44 MiB | 45 MiB |
| WebKit, page | 63 and 70 MiB | 44 MiB |
| WebKit, network | 7 and 7 MiB | 7 MiB |
| Together | 115 and 123 MiB (121 and 129 MB) | 97 MiB (102 MB) |
| Together, with `WEBKIT_DISABLE_DMABUF_RENDERER=1` | 77 MiB (81 MB) | 57 MiB (59 MB) |

**Why the goal is a difference.** It has changed twice:

- The first goal was 150 MB for everything, including the libraries of WebKitGTK and GTK. Linux shares those between all programs that use them, so our part depends on what else is running: the same app measured between 155 and 230 MiB on the same computer.
- The second goal was 100 MB of memory that nothing else uses. The app met it with 75 MB on a virtual X server on which WebKit did not use the graphics card. On a normal desktop WebKit does, and then an empty window alone needs 102 MB. On a virtual X server where WebKit draws in software although it tries the card, the app took between 101 and 208 MB.

WebKit and graphics driver costs vary with the renderer and screen. The idle goal measures what the app adds to an empty window on the same screen. Here that was 19 to 27 MB.

An open result of a million entries adds about 125 MiB: 89 MiB for the scan tree and what belongs to it, and the rest for the page.

### Browsing memory

Compared the published 0.2.0 Debian binary with a local release build. Both ran directly without a renderer override, using WebKitGTK 2.52.6 on Ubuntu 26.04, Xvfb and WebKitWebDriver. Each cell shows **RSS / PSS in MiB** summed over the main process and its WebKit children. RSS includes shared libraries in each process. PSS splits shared pages among their users.

| Window and action | 0.2.0 | Updated |
|---|---:|---:|
| Default window, overview | 654 / 372 | 484 / 214 |
| After 24 folder round trips | 741 / 459 | 520 / 247 |
| Scan result with list and map | 778 / 490 | 530 / 252 |
| Back in Browse | 763 / 475 | 532 / 253 |
| 4K window, overview | 812 / 457 | 542 / 257 |
| After 24 folder round trips | 888 / 533 | 634 / 333 |
| Scan result with list and map | 905 / 543 | 660 / 352 |
| Back in Browse | 893 / 532 | 660 / 352 |

For the default window in 0.2.0, the main process stayed at 231 MiB RSS from the overview through browsing. The WebKit page process went from 371 to 458 MiB. Setting `WEBKIT_DISABLE_DMABUF_RENDERER=1` before starting 0.2.0 alone brought the overview down to 482 MiB RSS. The updated build also reuses browser rows and treemap buffers and limits the result list's page cache.

The same test with the extracted AppImage libraries showed little change while browsing. With the default window the two runs used 513 / 266 and 507 / 259 MiB after 24 round trips. On the result screen they used 544 / 292 and 516 / 262 MiB. At 4K the result went from 653 / 372 to 623 / 335 MiB. The comparison used the original AppImage and a copy with the updated launcher and locally built executable.

To repeat, use an isolated home and a temporary volume with 1,500 small files at its root and 1,500 more in one folder. Start at 1,000 × 720, or resize to 1,920 × 1,080 at scale 2 for 4K. Open that volume in **Browse**, enter the folder and go up 24 times, scan the volume, then return to **Browse**. Read `Rss` and `Pss` from each process's `/proc/<pid>/smaps_rollup` about 2 seconds after the overview appears, 3 seconds after browsing, 1 second after the map appears and 5 seconds after returning. These are individual samples. Display drivers, screen size, shared libraries and the size of a loaded scan all affect the result.

### Scrolling through a large result

In a separate run at 1,000 × 720, scan a volume with 50,000 files in its root. Jump 200 rows at a time, waiting for a file name on each page. After page 250, wait three seconds and then return to the first page. All four runs showed the first page again.

| RSS / PSS in MiB | 0.2.0 | Updated |
|---|---:|---:|
| Debian, page 250 | 804 / 514 | 578 / 299 |
| Debian, three seconds later | 767 / 477 | 560 / 280 |
| AppImage libraries, page 250 | 627 / 375 | 562 / 303 |
| AppImage libraries, three seconds later | 565 / 313 | 546 / 286 |

The window now retains six pages for ordinary scrolling. WebKit decides when it returns unused memory.

### Whole-disk rescans

These runs compare the 0.2.1 implementation with a local release build that keeps each partition's buffers. The last column also uses the [desktop allocator setting](DECISIONS.md#40-keep-large-desktop-scan-buffers-eligible-for-separate-mappings). The core benchmark ran outside the UI in a fresh process for each trial. Memory is in decimal MB, as shown in Resources.

| Five-root core benchmark, median of three runs | 0.2.1 | Reuse buffers | Reuse buffers and set threshold |
|---|---:|---:|---:|
| First merge, excluding the walk and report | 91.57 ms | 0.86 ms | 0.86 ms |
| Peak RSS through first merge | 291 MB | 181 MB | 161 MB |
| Peak RSS through second merge | 521 MB | 331 MB | 311 MB |
| RSS after replacing the first result | 262 MB | 183 MB | 159 MB |

The fixture used five generated trees on one ext4 filesystem. Run `make_tree` with seeds 1 through 5 and `--entries` of 1346, 13461, 53846, 506153 and 1727250 respectively. Together they contained 2,137,625 files and 164,436 directories including the five roots. Scan each root in order, make its summary, time `combine_partitions` and read `VmHWM` and `VmRSS` from `/proc/self/status`. Save a snapshot and request the map. Keep that result during the second scan and release it after the second summary. All trials returned the same counts and byte totals. Combining trees no longer duplicates the large node and name buffers. The old and new results still coexist until the new one succeeds.

A separate WebKitWebDriver test opened the parent as **one folder**, so it measures the desktop without the partition merge. Each build ran three times with an isolated home and an earlier scan. Each launch scanned the folder three times on a warm cache, in a 1,000 × 720 window on Xvfb. Each sample sums the host and both WebKit processes. PSS apportions shared pages. The peak is sampled RSS at about 20 ms intervals and can miss short spikes.

| Desktop, median | Installed 0.2.1 | Updated |
|---|---:|---:|
| Home before scanning, PSS | 233 MB | 233 MB |
| First result, PSS | 418 MB | 412 MB |
| Third result, PSS | 439 MB | 412 MB |
| Peak RSS across three scans | 858 MB | 831 MB |
| Click to list and map, nine scans | 854 ms | 852 ms |

Result samples were taken about 1.55 seconds after the list and map appeared. Timing includes driver polling. These measurements do not predict the memory total of a particular disk or a cold scan.
