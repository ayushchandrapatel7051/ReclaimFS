# Benchmarks

Results for the [performance targets](ARCHITECTURE.md#performance-targets). They come from release builds on one machine, so compare them with each other and not with another computer.

**Machine:** AMD Ryzen 7 250 (8 cores, 16 threads), 14 GiB of memory, WD PC SN7100S NVMe SSD, ext4, Linux 7.0. Measured in December 2026, after Phase 1.

## Summary

| Target | Goal | Result | Met |
|---|---|---|---|
| Scan of 1 million files on NVMe | under 30 s | 0.35 s with a warm cache. A cold cache is [not measured yet](#cold-cache) | open |
| Scan tree | under 100 bytes per entry | 80 bytes | yes |
| First scan feedback | under 500 ms | 0.4 ms until the core reports, without the way to the window | yes |
| UI updates while scanning | 5 to 10 per second | 10 per second, counted in the core | yes |
| Reaction to cancel | under 200 ms | 0.3 ms, at most 4 ms | yes |
| Application start | under 2 s | 0.36 s with a warm cache, at most 1.6 s | yes |
| Idle memory | under 150 MB | 198 MB | [no](#idle-memory) |
| Idle CPU | under 1% | 0.06% of one core over 50 seconds | yes |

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

## Cold cache

Not measured yet, because emptying the cache needs root. It is the case that matters most to users: the first scan after a start reads everything from the disk. To measure it, run this once per thread count:

```bash
sync && echo 3 | sudo tee /proc/sys/vm/drop_caches
cargo run --release -p reclaimfs-cli -- scan target/tree-1m --top 0 --threads 8
```

## Desktop app

Measured on a virtual X server without a graphics card, with a WebKitGTK that no other program was using.

**Start** is the time until the first volume bar is on screen. The median of 22 starts was 0.36 s. The first start after other work took 1.6 s. Seven starts took half a second longer than the rest, always by the same amount. The reason is not known.

### Idle memory

| Process | ReclaimFS | Empty window |
|---|---:|---:|
| Application | 66 MiB | not comparable |
| WebKit, page | 106 MiB | 70 MiB |
| WebKit, network | 18 MiB | 17 MiB |
| Together | 189 MiB (198 MB) | |

These are the proportional set sizes 60 seconds after the start, with no scan loaded. The empty window shows a blank page in WebKitGTK and was measured after 25 seconds.

**The goal of 150 MB cannot be reached with WebKitGTK.** The two WebKit processes of an empty window and the application together already need 153 MiB, which is 160 MB. The page itself adds about 36 MiB, and only that part is ours to reduce. Phase 2 sets a new goal.
