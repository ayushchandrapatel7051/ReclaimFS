## What and why



## How it was checked

<!-- Commands you ran and what they returned. List anything scripts/check.sh skipped. -->



## Safety

- [ ] Outside of `crates/reclaimfs-cleanup`, nothing here deletes, moves, truncates or changes permissions on a user's file.
- [ ] Nothing here opens a network connection.
- [ ] Sizes are never overstated: hard links count once, and an unknown size is shown as unknown.
- [ ] No text shown in the interface is turned back into a path to act on.
- [ ] No private paths, names or scan output are included.

<!-- If a box cannot be ticked, explain why instead of removing it. -->
