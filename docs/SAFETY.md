# Safety rules for removing data

ReclaimFS moves, restores and removes only what the user has seen in a preview and approved. These are the rules for that. The crate `reclaimfs-cleanup` carries them out, and everywhere else a lint blocks every call that could delete or move a file.

A wrong number costs the user a minute. A wrong deletion can cost them their work. So whenever a check fails or cannot be completed, the answer is no.

## Rules

| ID | Rule |
|---|---|
| S1 | Only the crate `reclaimfs-cleanup` may change, move or remove a user's file. |
| S2 | Nothing runs without an approved plan. An approval covers exactly the plan that was shown, once, for 15 minutes. |
| S3 | `Protected` items cannot enter a plan, through any interface. |
| S4 | If a check fails or cannot be completed, the item is skipped and the reason is shown. |
| S5 | Every item is checked again immediately before it is touched. |
| S6 | Operations use directory handles, never follow symlinks and never cross a mount point. |
| S7 | Items go to the trash. Purging needs its own approval and is limited to items ReclaimFS moved there. |
| S8 | Nothing is ever overwritten, including during a restore. |
| S9 | Every step is written to the journal, durably, before it happens. |
| S10 | Cleanup refuses to run as root. |
| S11 | Interfaces send ids. A displayed path is never turned back into a path to act on. |
| S12 | Cancelling stops before the next item. The current item is finished or rolled back, never left half done. |

Each rule has at least one test in `reclaimfs-cleanup` whose name starts with its ID, for example `s8_`.

## What can enter a plan

In v0.1, only findings: recognised dependencies, build output, caches and exact duplicates. A file that merely shows up in the large file list cannot be removed from ReclaimFS, because nothing is known about it.

One function in core makes plans, `plan::propose`, and it leaves out what is protected. There is no other way to make one, so no interface can put something into a plan that core did not allow. What was left out is shown with the reason.

Docker resources follow in Phase 8. They have no trash, so removing one is permanent. It is labelled that way and never shares an approval with items that can be restored.

## Risk classes

| Risk | Meaning | How it is selected |
|---|---|---|
| `Low` | Losing it costs time or bandwidth, nothing else. Every condition below holds | As a group, if the user wants |
| `Review` | Recognised, but a condition does not hold or cannot be checked | One by one |
| `Protected` | On the protected list, or not understood | Not at all. The reason is shown |

`Low` requires all of these:

1. A detector confirmed what the item is from its structure, not only from its name.
2. Everything needed to rebuild it is present: a manifest and lockfile, or it is a cache that its tool fills again on demand.
3. Git tracks nothing inside it, and it contains nothing from the [protected list](#always-protected) that its own tool did not put there.
4. It belongs to the current user.
5. No process is using it, as far as can be seen.

Age never lowers a risk. It only affects the order in which items are listed.

## Always protected

| What | How it is recognised |
|---|---|
| Repositories with uncommitted changes, including the dependencies and build output inside them | `git status`. If Git is missing or fails, or the repository [cannot be inspected safely](ARCHITECTURE.md#detectors), the state is unknown, which counts as uncommitted. A repository that starts at the home directory or around it, as some people use for their settings, protects only the files that it tracks |
| `.git` directories | Name and structure, in every repository |
| Databases, and Docker volumes that contain one | Structure: `PG_VERSION`, `ibdata1`, `WiredTiger`, Redis dump files, the SQLite file header |
| Model checkpoints of unknown origin | No link to a known download source |
| Personal files | The XDG user directories for documents, pictures, music, videos and the desktop, and personal file types outside a recognised cache or package |
| Keys and credentials | `~/.ssh`, `~/.gnupg`, keyrings, password stores, browser profiles, cloud credentials, `.env` files |
| Backups, disk images, virtual machines | Known repository formats and image types |
| Files of other users and of the system | Owner is not the current user, or the path is under a system directory such as `/usr`, `/etc`, `/boot` or `/var/lib` |
| Mount points, the home directory itself, trash directories, ReclaimFS's own data | Path |
| What the user chose to keep, and everything that is left out of scans | Settings |

Protection also looks inside an item. A repository with uncommitted changes makes everything around it `Protected`: pip, for example, puts editable checkouts into `src` inside a virtual environment. Any other entry from this list found inside an item, such as a database or an `.env` file, rules out `Low` unless the detector knows that the tool itself put it there.

There is one exception. An extra copy that is byte-for-byte identical to a copy that stays can be picked as `Review`, also if it is a personal file or a model, because its content is not lost. Databases, keys and credentials, the disks of virtual machines and the files of a backup made with restic, Borg or Kopia stay protected even then: programs expect them at their exact place, and two that are equal today may be different things tomorrow.

## Checks immediately before acting

The preview may be minutes old. So a run starts with a new scan and a new analysis of the folder that the plan came from, and whatever is no longer found there, or is protected by now, is skipped. Then, for each item, in this order:

1. **Reach it through handles.** Open the mount point, then the item's parent directory with `openat2` and `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_XDEV`. Recorded paths contain no symlinks, because the scan root is canonicalised and scans do not follow links. If a directory on the way was swapped for one, this fails instead of leading somewhere else.
2. **Same object.** `statx` on the name, relative to that handle, without following symlinks. Device, inode, type, size, owner, permissions, mtime and ctime must equal the preview. Ctime is included because tools can set mtime back, but not ctime. It is left out for files with several hard links, because removing one name changes the ctime of the file behind all of them.
3. **Same contents.** For a directory, recompute its fingerprint: a BLAKE3 hash over the sorted list of relative path, type, inode, size, owner, permissions, mtime and ctime of everything inside, with the same exception for hard links. Any difference means something changed after the preview. For a duplicate, the copy that stays is compared with it byte for byte.
4. **No mount inside.** No mount point from `/proc/self/mountinfo` lies below the item.
5. **Still not protected.** The protection rules run again, including `git status`.
6. **Not in use.** No process has its working directory, program, open files or mapped files inside. Without root only the user's own processes can be inspected, so this check is best effort and the preview says so.
7. **Nobody else can interfere.** The parent directory belongs to the current user, and nobody else can write to it and swap names during the operation. It is not world-writable. It may be group-writable only if the group is the user's own private group, which is how Ubuntu creates directories. A POSIX ACL that lets anyone else write counts as shared. The same goes for the item itself.

One gap remains. `rename` works on names, not on handles, so the name could be swapped between the last check and the move. The item is therefore checked once more after the move, inside the trash, by device, inode and fingerprint. Its own ctime no longer counts, because the move changes it. If it is not the expected object, it is moved back and the run stops.

The journal keeps a second fingerprint without any ctime, and later a restore or a purge compares with that one. An item can lie in the trash for weeks. If it shares files with something else through hard links, as packages from pnpm or uv do, removing the other names meanwhile changes the ctime of files that nobody touched.

## Moving to the trash

ReclaimFS follows the [FreeDesktop.org trash specification](https://specifications.freedesktop.org/trash/latest/), so items also appear in the desktop's own trash.

| Where the item is | Trash that is used |
|---|---|
| On the same mount as `$XDG_DATA_HOME` | `$XDG_DATA_HOME/Trash` |
| On another mount whose `$topdir/.Trash` is a real directory with the sticky bit | `$topdir/.Trash/$uid` |
| On another mount otherwise | `$topdir/.Trash-$uid`, created with mode `0700` |
| None of these can be used | None. The item is refused, with the reason |

- **Only the user's own trash.** An existing trash directory is used only if it is a real directory, not a symlink, belongs to the current user, and nobody else can write to it. Otherwise another user could create it first on a shared volume and control what lands in it.
- **Never copied to another filesystem.** The specification allows refusing. Copying would need as much free space on the target as the user is trying to regain, often on the partition that is already full, and it replaces one atomic step with a long one. This is why ReclaimFS does not use the `trash` crate ([decision 19](DECISIONS.md#19-own-implementation-of-the-trash)).
- **Chosen by mount, not by device number.** `rename` fails between two mount points even when both show the same filesystem. It also fails between Btrfs subvolumes. Those items are refused.
- **Order of steps.** Create `info/<name>.trashinfo` with `O_EXCL` and sync it, then `renameat2` with `RENAME_NOREPLACE`. If the move fails, the new info file is removed. After the move both directories are synced, and only then does the journal say `done`, because until that point a power failure can undo the rename. If the disk does not confirm it, the run stops and the row stays `started`, so that the next start looks where the item is. On filesystems without `RENAME_NOREPLACE` the item is refused.
- **Read-only directories are refused.** Moving a directory to another parent needs write permission on the directory itself. ReclaimFS does not change permissions in place to get around that.
- **Files in memory are refused.** On `tmpfs`, which many systems use for `/tmp`, an inode number does not last, so nobody could say later whether something is still the same item.
- **No space is freed yet.** The preview shows "freed now" and "freed after emptying trash" as two numbers ([decision 8](DECISIONS.md#8-trash-frees-nothing-until-it-is-emptied)).

## Purging and restoring

**Purge** removes items for good. It covers only items the journal lists as moved by ReclaimFS, and only if they are still the same object. Contents are removed through directory handles, deepest first. Read-only directories, such as those of the Go module cache, are made writable inside the trash for this. A removal that stopped halfway can be finished later with a new approval, but not if something in it is newer than that first attempt. Afterwards the change in free space is measured and shown next to the estimate. When less came back than expected, the likely reason is named: an open file, a filesystem snapshot or shared extents.

**Restore** moves the item back with `RENAME_NOREPLACE`. If the old name is taken, the user can have it put next to that under a free name. If the parent directory is gone, the user can have it created again. Both are asked for before the preview, which then shows where the item will go.

## Duplicates

- The user chooses which copy stays. ReclaimFS does not guess which one is the original.
- At least one copy always stays. If every copy of a group is picked, none of them gets into the plan. Immediately before the move, the copy that stays is opened and compared byte for byte with the one being moved, and once more before a purge, because then the one in the trash may be the last.
- Hard links to the same file are not duplicates, and files inside managed stores are never offered.
- A file with several names goes with all of them or stays. One name fewer would free nothing.
- A copy in the trash never counts as the one that stays.
- A copy that shares its disk space with another file promises only what certainly comes back.

## What the amounts mean

| Amount | Meaning |
|---|---|
| `5.5 GiB` | Exactly what the filesystem gets back, without what other names of the same files keep in use |
| `at least 5.5 GiB` | A part could not be measured, or may be used by other files as well |
| `up to 5.5 GiB` | The sizes add up to this, but the filesystem may give back less |
| `unknown` | Nothing certain can be said. It is never shown as 0 |

"Up to" is used on every filesystem that can share the blocks of a file, such as Btrfs, XFS and ZFS. Most of them can also compress files, and Btrfs keeps small files together with its own records. The sizes that Linux reports show none of that, and `du` adds up the same ones. Only for duplicates, where the filesystem is asked about every file, is a lower limit known there.

## The journal

Every action on every item is one journal row. A purge or restore points back to the row that moved the item. The table is defined in [ARCHITECTURE.md](ARCHITECTURE.md#database).

```mermaid
stateDiagram-v2
    [*] --> approved
    approved --> skipped: a check failed
    approved --> started: row is on disk
    started --> done: verified and synced
    started --> failed: not carried out, or only partly
    started --> lost: found at neither place
```

After a crash, rows still in `started` are resolved by looking for the recorded inode:

| Action | Found in the trash | Found at its path | Found at neither |
|---|---|---|---|
| `trash` | `done` | `failed` | `lost` |
| `restore` | `failed` | `done` | `lost` |
| `purge` | `failed`, possibly partly removed | | `done` |

`lost` is shown to the user. ReclaimFS never repeats an unfinished step by itself. A row stays `started` as long as one of the two places cannot be looked at, for example because the volume is not mounted: that proves nothing.

Only one cleanup runs at a time, in the window and on the command line together. A lock next to the journal makes sure of that, and the system releases it if the program ends in any way. If the journal lies on a network filesystem, where another computer could be using it, cleanup is refused.

## Approval

The confirmation shows, for every item, the full path, size, reclaimable size, risk, the evidence behind it, and what getting it back would take. It also shows both "freed" numbers, and which items were left out and why. Cancel is the default.

An approval belongs to a digest of the plan. It becomes void when the plan changes, after 15 minutes, and in the window also when a newer scan finishes or the dialog is closed. On the command line, one command scans, shows and asks, so there is no older scan that a plan could come from.

On the command line, the user types a short code that is printed with the plan. The command refuses to run without a terminal and has no `--yes` option, so a script cannot approve a plan by accident. `--dry-run` shows the plan and works anywhere, because it changes nothing.

## What these rules protect against

They cover mistakes in detection, changes made by builds, package managers and editors between preview and action, crashes and power loss, and other local users who can write to a shared directory. They do not cover a hostile program running as the same user, which could delete the files directly.

Two things cannot be seen from here. The access lists of NFS version 4 are not read, so on such a volume only the owner and the ordinary permissions are checked. And a program of another user that has a file open is invisible without root, which the preview says.

## What ReclaimFS never offers

- Automatic, scheduled or background removal.
- Cleanup as root, or removing system packages, kernels or files a package manager owns.
- Partitioning, formatting, resizing, mounting or changes to boot configuration.
- Emptying the whole trash, or purging items it did not put there.
- Secure erasure. Overwriting is unreliable on SSDs and copy-on-write filesystems, so it is not claimed.
- Running another tool's cleanup command. It shows the command, such as `pnpm store prune`, for the user to run.
- Decisions based on age or name alone.
- Sending file names, sizes or plans anywhere.
