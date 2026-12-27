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
3. Git tracks nothing inside it. Its names show nothing that [its tool did not write](#what-a-tool-wrote), and nothing from the [protected list](#always-protected) is [found inside it](#what-is-found-inside-an-item).
4. It belongs to the current user.
5. No process is using it, as far as can be seen.

Age never lowers a risk. It only affects the order in which items are listed.

### What a tool wrote

People keep results, notes and settings in build folders and next to packages, and programs that they run write there. So what the tool does not write is named in the reason, and the item is `Review`. This goes by names, for some outputs by where a file lies, and for the packages of npm and Python also by when it was written. How much that can tell depends on the tool:

| Where | What counts as written by the tool | What stays unseen |
|---|---|---|
| `target` of Cargo | The directories and files of Cargo and of common tools, by their kind in each profile and in `deps`, `examples`, `doc`, `package`, `bundle` and `debian`. A program has no ending, and where Cargo wrote `.d` files it has one next to it | Anything in `tmp`, `criterion`, `nextest`, coverage reports, and in what build scripts and packaging tools write. A file without an ending in `deps` or `examples` |
| `target` of Maven | Its own directories. Archives that have the name of the artifact, with a version or a usual classifier, and a program with that name alone or with `-runner` at the end. XML and other files by the names that plugins give them. In `lib` and `dependency` libraries, in reports pages and data | Anything in `classes`, `test-classes`, `generated-*`, `native` and `quarkus`, and in an unpacked archive. A page, picture, `.json`, `.xml` or `.txt` file in a report. An archive named like the artifact and a number, such as `api-2.zip` |
| `build` of Gradle | Its own directories, and elsewhere by kind: libraries in `libs`, programs in `bin`, start scripts that come as a pair, archives with the name of the project in `distributions`, pages and data in `reports` | Anything in `classes`, `resources`, `generated`, `intermediates`, `tmp` and the other directories of compilers. Anything in `outputs/logs`. A file without an ending in `bin`, `lib` or `libs`. A script, page or picture in `dist`, also a `.ts` or `.jpg` one. A page, picture, `.json`, `.xml` or `.txt` file in a report |
| `.gradle` and the caches of Gradle | The top level | Everything further down |
| `build` and `.dart_tool` of Flutter and Dart | The top level | Everything further down, except for reports. That includes what you put into `build/web` or next to a desktop program |
| `dist`, `build`, `out` and `lib` of a web build, Storybook | By kind, everywhere: scripts, styles, pages, fonts, type declarations. Pictures and media with a hash in their name, and the usual icons. Lists with a name that bundlers use, such as `asset-manifest.json`, and at the top `index.json` and `project.json`. Everything else, including `.ts` and `.vue` sources, documents, data and archives, only as a copy of a file in `public`, `static`, `src`, `app` or `assets` | A script, style or page that you wrote there. A picture named like a hash. Data of yours in a `manifest.json` or `package.json` |
| `.next`, `.nuxt`, `.output`, `.svelte-kit`, `.astro`, `.turbo` | The top level. Further down, everything but documents, tables, text files and archives. `logs` and `analyze` hold only their own kinds | At the top, a file with a name that the framework uses, such as `x-manifest.json` or a script in `.nuxt`. Deeper down, `.json` files, pictures and sources. Anything in `cache`, `node_modules` and `standalone` |
| Build directory of CMake | Object files, libraries, also with a version such as `.so.1.2`, programs, the files that CMake names itself, and firmware images next to the program of the same name. Sources, scripts, settings, logs and raw data only as a copy of a file of the project, or if the project has the template they are made from. Generated sources without such a template are named | A file without an ending, or with the ending of compiled code. A file named like one of CMake, such as `xConfig.cmake`. Anything in `CMakeFiles`, `_deps`, `Testing`, `*_autogen`, `*-prefix`, `vcpkg_installed` and `_CPack_Packages` |
| Caches and downloaded packages of Cargo, Go, pub and Bazel, vendored Go modules, caches of mypy, pytest and Ruff | The fixed form of their top levels, and for Go what `modules.txt` lists | The packages and entries themselves. A key or a database there can be a part of a package |
| `node_modules` | What the package manager or a lockfile lists, links, and the folders of common tools. With npm also: no file of a package was written after the install or long after the rest of that package, except what `patch-package` writes again, what node-gyp compiled and what Next.js and Electron download | What is in `.cache`, `.vite` and other folders of tools. Changes inside packages of Yarn, pnpm, Bun and Deno: their times do not say when a file was installed |
| Python environments, tox and Nox folders | The top level of an environment. What the packages list in `site-packages`, `bin` and `lib/python*`, and no file newer than the list of its package. The top level of the folder of tox or Nox | `include`, `share` and `etc`, further down |
| Conda environments and `pkgs` | In an environment that has `environment.yml` and `conda-lock.yml`: `bin` and `site-packages`, by what Conda and pip list. Otherwise loose files at the top. In `pkgs`, the top level | The rest of an environment, and changes inside packages |
| Node.js of a version manager, Python of uv and pyenv | They are always `Review`. Packages that were installed into them for all projects are named | Everything else in them |
| Caches of npm, npx, pnpm, Yarn, Bun, Deno and node-gyp, and of uv, Poetry, PDM and Pipenv | The top level, for npx and node-gyp also that of each program or version | The downloads themselves |

A copy is a file with the same path, or for a name with a hash the same name without it, with the same size and the same content. Pictures and media are not read, and in a web build path and size have to do for them. A file above 4 MiB that is not a picture does not count as a copy.

What the [protected list](#what-is-found-inside-an-item) holds is looked for as well, so a document or a database is often found where this table says that a file stays unseen.

Links and empty folders are not named: there is no content in them to lose.

**What cannot be seen** is a file of yours with a name that the tool could have used, at the top as well as deep inside, and a change that you made to a downloaded package.

## Always protected

| What | How it is recognised |
|---|---|
| Repositories with uncommitted changes, including the dependencies and build output inside them | `git status`. If Git is missing or fails, or the repository [cannot be inspected safely](ARCHITECTURE.md#detectors), the state is unknown, which counts as uncommitted. A repository that starts at the home directory or around it, as some people use for their settings, protects only the files that it tracks |
| `.git` directories | Name and structure, in every repository |
| Databases, and Docker volumes that contain one | Names: `PG_VERSION`, `ibdata1`, `WiredTiger`, Redis dump files, endings such as `.sqlite` and `.db`. The SQLite file header |
| Model checkpoints of unknown origin | Endings such as `.safetensors`, `.gguf`, `.pt` and `.onnx` |
| Personal files | The XDG user directories for documents, pictures, music, videos and the desktop, and personal file types outside a recognised cache or package |
| Keys and credentials | `~/.ssh`, `~/.gnupg`, keyrings, password stores, browser profiles, cloud credentials, `.env` files |
| Backups, disk images, virtual machines | Known repository formats and image types |
| Files of other users and of the system | Owner is not the current user, or the path is under a system directory such as `/usr`, `/etc`, `/boot` or `/var/lib` |
| Mount points, the home directory itself, trash directories, ReclaimFS's own data including the active portable folder | Path |
| What the user chose to keep, and everything that is left out of scans | Settings |

Protection also looks inside an item. A repository with uncommitted changes makes everything around it `Protected`: pip, for example, puts editable checkouts into `src` inside a virtual environment. So does a repository whose history would go with the item and holds something that is nowhere else: commits, stashes, or other working trees that need it. This holds for bare repositories and for the histories of submodules too. Which commits count as somewhere else is [explained below](#commits-that-are-somewhere-else). A Mercurial, Subversion, Jujutsu, Darcs or Fossil repository inside an item cannot be asked and rules out `Low`. What else is looked for inside an item is listed below.

### Commits that are somewhere else

ReclaimFS does not contact a server. It goes by what Git has written down, and when that is not clear, the commit counts as one that only this repository has.

- **A server has it** if a remote-tracking branch, the last fetch or the boundary of a shallow clone shows that. The URL of a remote alone is not enough, because it can be changed at any time. The log of `HEAD` has to begin with a clone from a server. If it does not, as after `git init` or when Git has dropped entries older than 90 days, a fetch from a server or a push has to be on record.
- **A clone of a folder on this disk** stays one, whatever its remotes are called later. It is asked what that folder has now.
- **A repository on this disk has it** if it stays, belongs to you and has the commit now. One that goes with the item does not count, and neither does one that is gone, borrows its objects from the item, or is a shallow or partial clone and so may lack a part.
- **A remote that `insteadOf` or `pushurl` leads to this disk** is judged by where it leads.
- **Tags** count only as they came with a clone: while nobody has committed in it, and until Git writes its list of packed refs again, for example during `git gc`.
- **A mirror** counts as a copy of its server only while no log shows work in it, and if its last fetch was not from a folder on this disk.

So a repository can be protected although a server has everything. That is the case after `git gc` if a tag is on a commit that no branch has, for a repository made by a program that writes no logs, and for one that keeps its refs in the `reftable` format, whose logs are not read: there only the last fetch counts, and a mirror does not count as a copy.

Git history files read directly must be regular files of at most 8 MiB each. ReclaimFS stops checking logs if it encounters a symlink, goes more than 64 levels below a log root, exhausts the budget of 65,536 path checks or reaches the deadline for that repository. An incomplete check cannot establish that the commits are safe elsewhere.

**What cannot be seen:**

- A branch that was deleted on the server since the last fetch.
- A server that runs on this computer. It counts like any other, although it keeps its files on the same disk.
- A remote-tracking branch that somebody wrote by hand in a way that leaves no log.
- A repository made with `git init` whose remote led to a folder when it fetched or pushed, if the last fetch does not name that folder any more.
- In a mirror, for which Git keeps no log by itself: that it was cloned from a folder and got another URL before its first fetch, what was pushed into it from this disk, and a tag that was set in a working tree of it that is gone.
- A commit that only a log still points to, such as a dropped stash.
- Another clone that borrows objects from this one (`git clone --shared` or `--reference`), which breaks when this one goes.
- That the repository it relies on is in another item of the same plan.

### What is found inside an item

In dependencies, caches and tools nothing is searched for: a key or a database there is usually a part of a package. In everything else, such as build output, these rule out `Low`:

- By name, with any capitals: databases and what SQLite puts next to them, `.env` files, keys, files such as `id_ed25519`, `.netrc` and `.git-credentials`, disks of virtual machines, models, and documents, tables and notebooks such as `.pdf`, `.xlsx`, `.csv` and `.ipynb`.
- SQLite databases under another name. A file is opened only if it belongs to you, has no ending or one that builds do not usually write, and is at least 512 bytes long and a multiple of 512, as such a database is. A database that a build would name `.o` or `.json` is not seen.
- Backups made with restic, Borg or Kopia, by what their folders hold.

Models and documents do not count where a build copies them: in folders such as `resources`, `classes`, `_deps` and `flutter_assets`, in the reports of JaCoCo and Criterion, and in web builds if the project has the same file. Pictures and other media are not searched for. Browser profiles, keyrings and cloud credentials are not recognised inside an item.

There is one exception. An extra copy that is byte-for-byte identical to a copy that stays can be picked as `Review`, also if it is a personal file or a model, because its content is not lost. Databases, keys and credentials, the disks of virtual machines and the files of a backup made with restic, Borg or Kopia stay protected even then: programs expect them at their exact place, and two that are equal today may be different things tomorrow.

## Checks immediately before acting

A preview shows sizes, risks and reasons of the last scan. If an item no longer has as many entries as the scan saw, or its files have another total length, it is left out, and the user is asked to scan again.

The preview may be minutes old too. So a run starts with a new scan and a new analysis of the folder that the plan came from, and whatever is no longer found there, or is protected by now, is skipped. Then, for each item, in this order:

1. **Reach it through handles.** Open the mount point, then the item's parent directory with `openat2` and `RESOLVE_BENEATH | RESOLVE_NO_SYMLINKS | RESOLVE_NO_XDEV`. Recorded paths contain no symlinks, because the scan root is canonicalised and scans do not follow links. If a directory on the way was swapped for one, this fails instead of leading somewhere else.
2. **Same object.** `statx` on the name, relative to that handle, without following symlinks. Device, inode, type, size, owner, permissions, mtime and ctime must equal the preview. Ctime is included because tools can set mtime back, but not ctime. It is left out for files with several hard links, because removing one name changes the ctime of the file behind all of them.
3. **Same contents.** For a directory, recompute its fingerprint: a BLAKE3 hash over the sorted list of relative path, type, inode, size, owner, permissions, mtime and ctime of everything inside, with the same exception for hard links. Any difference means something changed after the preview. For a duplicate, the copy that stays is compared with it byte for byte.
4. **No mount inside.** No mount point from `/proc/self/mountinfo` lies below the item.
5. **Still not protected.** The protection rules run again, including `git status`.
6. **Not in use.** No process has its working directory, program, open files or mapped files inside. Programs in a container or sandbox see other paths, which are translated through their mount table, also to the folders that an overlay is made of. A path there with `..` is followed by its names alone, so a symlink before the `..` can hide the folder that is meant. An overlay whose folders are named relative to another one, as rootless Podman does, cannot be followed, and an overlay counts only while a program uses a path on it. Without root only the user's own processes can be inspected, so this check is best effort and the preview says so.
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
- **Only drives that keep their file numbers.** An item is recognised later by its inode number. FAT and exFAT, the usual formats of USB sticks and memory cards, make these numbers up anew each time the drive is mounted. In memory (`tmpfs`, which many systems use for `/tmp`), on the network and behind FUSE they do not last either, or nothing says that they do. Items there are refused. The filesystems that are accepted are a fixed list: ext2 to ext4, XFS, Btrfs, ZFS, bcachefs, F2FS, JFS, NILFS2 and NTFS.
- **No space is freed yet.** The preview shows "freed now" and "freed after emptying trash" as two numbers ([decision 8](DECISIONS.md#8-trash-frees-nothing-until-it-is-emptied)).

## Purging and restoring

History checks the persistent filesystem key of the open trash directory against the journal before trusting an inode. Restore and purge repeat this check during preview and execution, including for partly removed items. If the key cannot be verified, the item stays where it is.

**Purge** removes items for good. It covers only items the journal lists as moved by ReclaimFS, and only if they are still the same object and no program uses them. Contents are removed through directory handles, deepest first. Read-only directories, such as those of the Go module cache, are made writable inside the trash for this.

A purge can take a while, and nothing that arrives in the meantime may go with it. So before the first removal, everything in the item is noted: inode, type, length, mtime and ctime. This note is made before the comparison with the preview, so whatever is in the note was also in the preview. Of a folder it holds only the inode and type, because a purge changes the times of the folders it works in, but each entry in them is looked up. Of a file with several names it leaves out the ctime. A file or folder that is not in the note, or is not as it was, ends the purge right there.

The user can also take something out of the trash meanwhile. An open folder stays open wherever it is moved to, so before every single removal ReclaimFS asks whether the folder is still inside the item, the item still in the trash, and the trash still at its place. Then it looks up the name again through the open parent and checks the mount, device, inode, type and applicable metadata. A directory stays open through its removal. A missing or changed entry stops the purge. A small gap remains between this last check and `unlinkat`.

The note also goes into the journal, as numbers without names, and stays there until ReclaimFS has removed the item or put it back. A removal that stopped halfway can be finished later with a new approval, but only if everything that is left is in that note. Otherwise the user is told what is new and takes it out, or empties the trash on the desktop.

Afterwards the change in free space is measured and shown next to the estimate. When less came back than expected, the likely reason is named: an open file, a filesystem snapshot or shared extents.

**Restore** moves the item back with `RENAME_NOREPLACE`. If the old name is taken, the user can have it put next to that under a free name. If the parent directory is gone, the user can have it created again. Both are asked for before the preview, which then shows where the item will go.

## Duplicates

- The user chooses which copy stays. ReclaimFS does not guess which one is the original.
- At least one copy always stays. If every copy of a group is picked, none of them gets into the plan. Immediately before the move, the copy that stays is opened and compared byte for byte with the one being moved, and once more before a purge, because then the one in the trash may be the last.
- Hard links to the same file are not duplicates, and files inside managed stores are never offered.
- A file with several names goes with all of them or stays. One name fewer would free nothing.
- A copy in the trash never counts as the one that stays. Neither does one in memory or in a folder that the system empties, such as `/tmp`, unless the picked one is in such a place too.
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
    started --> skipped: nothing was touched
    started --> lost: found at neither place
```

After a crash, rows still in `started` are resolved by looking for the recorded inode. If it is at both places, the file has two names and was not moved. A folder that is made later can get the number of one that was removed. So after a purge, a folder that holds files, but none from the [note about the contents](#purging-and-restoring), counts as not found.

| Action | Found in the trash | Found at its path | Found at neither |
|---|---|---|---|
| `trash` | `done` | `failed` | `lost` |
| `restore` | `failed` | `done` | `lost` |
| `purge` | `skipped` if it is whole, otherwise `failed`, partly removed | `failed`, somebody has put back the rest | `done` |

`lost` is shown to the user. ReclaimFS never repeats an unfinished step by itself. A row stays `started` as long as one of the two places cannot be looked at, for example because the volume is not mounted: that proves nothing.

In [portable mode](ARCHITECTURE.md#database) the journal can come from another computer. What it says about such items proves nothing about the disks here, so they are never called gone or lost, their rows are not closed, and they are not restored or removed.

Only one cleanup runs at a time, in the window and on the command line together. A lock next to the journal makes sure of that, and the system releases it if the program ends in any way. If the journal lies on a network filesystem, where another computer could be using it, cleanup is refused. A portable copy has a journal and a lock of its own, so it can run a cleanup at the same time as an installed one. The checks of each item and the exclusive move keep the two from doing harm to each other: what one has taken is no longer there for the other, and that item fails.

## Approval

The confirmation shows, for every item, the full path, size, reclaimable size, risk, the evidence behind it, and what getting it back would take. It also shows both "freed" numbers, and which items were left out and why. Cancel is the default.

An approval belongs to a digest of the plan. It becomes void when the plan changes, after 15 minutes, and in the window also when a newer scan finishes or the dialog is closed. On the command line, one command scans, shows and asks, so there is no older scan that a plan could come from.

On the command line, the user types a short code that is printed with the plan. The command refuses to run without a terminal and has no `--yes` option, so a script cannot approve a plan by accident. `--dry-run` shows the plan without carrying it out. `clean --dry-run` saves neither a snapshot nor duplicate hashes. Restore and purge previews still consult the journal and can reconcile an interrupted run.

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
