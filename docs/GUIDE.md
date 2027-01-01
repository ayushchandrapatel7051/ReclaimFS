# ReclaimFS user guide

ReclaimFS shows what fills your disk and helps you to get some of that space back. It works offline. Nothing about your files leaves your computer.

It comes as a desktop app and as a command for the terminal, `reclaimfs`. You need no terminal for the app. This guide explains the app first. [The command line](#the-command-line) has its own section.

**Contents:** [Install](#install) · [Disks and drives](#disks-and-drives) · [The first scan](#the-first-scan) · [The list and the map](#the-list-and-the-map) · [Projects](#projects) · [Duplicates](#duplicates) · [Cleaning up](#cleaning-up) · [What has grown](#what-has-grown) · [Settings](#settings-and-folders-to-keep) · [Portable mode](#portable-mode) · [The command line](#the-command-line) · [Known limits](#known-limits) · [Problems](#questions-and-problems)

## Install

ReclaimFS runs on Linux, on 64-bit Intel and AMD computers (x86_64). It is made for Ubuntu 22.04, 24.04 and 26.04, Debian 13, Fedora 44 and 45, and newer versions of these.

### Pick a file

Download one of these from the [releases page](https://github.com/ayushchandrapatel7051/ReclaimFS/releases). `<version>` stands for the number of the release.

| You have | File |
|---|---|
| Ubuntu or Debian | `reclaimfs_<version>_amd64.deb` |
| Fedora | `reclaimfs-<version>-1.x86_64.rpm` |
| Another system, or you do not want to install | `ReclaimFS-<version>-x86_64.AppImage` |
| No desktop, you only want the command | `reclaimfs-<version>-x86_64-linux.tar.gz` |

### Check the download (recommended)

Download `SHA256SUMS` from the same page into the same folder. Then open a terminal in that folder and run:

```bash
sha256sum -c SHA256SUMS --ignore-missing
```

Each file that you downloaded has to end with `OK`. This shows that the download is complete and unchanged.

To check also that the file was built by the release workflow of this project, use the [GitHub command line tool](https://cli.github.com):

```bash
gh attestation verify reclaimfs_<version>_amd64.deb -R ayushchandrapatel7051/ReclaimFS
```

### Ubuntu and Debian

In a terminal, in the folder with the download:

```bash
sudo apt install ./reclaimfs_<version>_amd64.deb
```

The `./` matters. Then start **ReclaimFS** from the menu of your desktop.

### Fedora

```bash
sudo dnf install ./reclaimfs-<version>-1.x86_64.rpm
```

Then start **ReclaimFS** from the menu of your desktop.

### AppImage

An AppImage is one file that runs without being installed. Allow it to run, in your file manager under the properties of the file, or in a terminal:

```bash
chmod +x ReclaimFS-<version>-x86_64.AppImage
./ReclaimFS-<version>-x86_64.AppImage
```

The AppImage opens the app. For the `reclaimfs` command, use a package or the `.tar.gz`. If it does not start, see [the AppImage does not start](#the-appimage-does-not-start).

### Only the command

```bash
tar -xzf reclaimfs-<version>-x86_64-linux.tar.gz
```

Copy the file `reclaimfs` from the unpacked folder to a folder where your shell looks for programs, such as `~/.local/bin`.

### Git

Install Git if it is not there (`sudo apt install git` or `sudo dnf install git`). ReclaimFS asks Git whether a project has changes that are not committed. Without Git it cannot know, so it [protects every repository](#everything-counts-as-changed).

### Uninstall

```bash
sudo apt remove reclaimfs     # Ubuntu, Debian
sudo dnf remove reclaimfs     # Fedora
```

For the AppImage or the command, delete the file.

Your own data stays. Delete these folders if you want it gone:

| Folder | What is in it |
|---|---|
| `~/.config/reclaimfs` | Your settings |
| `~/.local/share/reclaimfs` | Saved scans, and the record of what you cleaned up |
| `~/.local/share/io.github.ayushchandrapatel7051.reclaimfs` | What the window itself keeps, such as your choice of light or dark |

Before you delete `~/.local/share/reclaimfs`, look at the **Cleanups** page. What is still in the trash stays there, but ReclaimFS forgets that it put it there. You can then restore it only with your file manager.

If you [set up a daily scan](DAILY-SCANS.md), turn it off too.

## Disks and drives

Open **Disks & drives** in the sidebar. Each volume represents a mounted local filesystem. A disk with several mounted partitions can also have a combined scan. Use **Refresh** after connecting or disconnecting a drive.

**Browse** reads one folder at a time. It leaves the last scan and its history alone.

- Select a folder to open it. Use the path above the list, the up arrow or Backspace to go back up.
- **Filter this folder** searches the names in the open folder, including later pages. **Show hidden files** includes names starting with a dot. Use **Refresh folder** to see changes on disk.
- **Restricted** means you lack access. Symbolic links and special files are listed without opening them. Select a **Volume** entry to switch drives. Other mounts stay outside the browser.

**Scan entire disk** appears above the individual volumes when Linux identifies at least two mounted partitions directly on the same disk. Check the listed paths before starting. If a volume also appears as a mounted subfolder, the disk scan uses its full mount and shows that path. ReclaimFS scans those filesystems one at a time, counts each once and combines them in one map. It never mounts a partition or reads raw sectors. Virtual filesystems, network mounts, other disks and unmounted partitions stay out. Volumes on layered or pooled storage such as LVM, RAID and Btrfs may only be available individually.

- Choose a partition from the list or double-click a folder on the map to explore it. You can also use the arrow keys and Enter on the map. **Open partition** jumps to a mounted partition already measured in this scan.
- The top-left back arrow and **Alt+Left** retrace the folders, partitions and tabs you visited. From a partition opened directly from the map, Back returns to the map. From there it returns to **Disks & drives**. For a longer route, **All partitions** jumps straight to the map. In the folder list and map, **Backspace** moves up one level.
- A skipped partition shows the reason. An incomplete total is a lower limit. A change in the mounted partitions can stop the scan. Refresh the drives before trying again.
- **Folders** reopens the map. **Projects**, **Large files**, **Duplicates**, **Changes** and **About this scan** cover all measured partitions, even while you are exploring one of them. Opening an item from an analysis tab takes you to its location on the correct partition.
- **Duplicates** can find copies on different partitions. A disk search reads the candidates again each time. The saved file hashes used by single-volume searches belong to one filesystem.
- If saving scans is enabled, **Changes** compares whole-disk snapshots taken with the same disk name, measured partitions, mount paths and exclusions. Scan the disk twice to get a comparison. A folder or volume scan has its own history.
- To move files to the trash, scan the volume or folder separately. This lets ReclaimFS recheck your selection on that filesystem before cleanup.

**Scan volume** starts at the top of the selected volume, even if you have browsed into a subfolder. It respects scan exclusions and your permissions. You can cancel it. **Disk usage** opens the list and treemap. When a whole filesystem can be measured, the summary compares the space in use with the space found by the scan. **Unaccounted for** can include inaccessible files, excluded folders and snapshots. It is never an estimate of what you can free. Select **About this scan** for details.

Use **Browse** to go back to live files. **Open result** on **Disks & drives** returns to the last disk scan until another scan finishes or you close the app.

## The first scan

Home lists your volumes and shows how much space each has available. **Reserved** space is free, but the filesystem holds it back. Press **Refresh** to read the figures again.

1. Press **Scan a folder**.
2. Choose a folder. Your home folder is a good start.
3. Wait, or press **Cancel**.

A scan only reads. It changes and deletes nothing.

The result opens in **Folders**. The summary under the heading says how much space the folder uses. If it says **At least**, something could not be read. The link **… could not be read** leads to the tab **About this scan**, which lists those folders and compares the result with the volume.

**Home** and **Back to overview** return to the storage overview. The large dial shows usage for the named volume. The category chart covers the scanned folder. There you also see **What the space is used for**, **What can be freed** and, after a second scan, **What has changed**. **Open result** takes you back. In a wide window you can also jump to any tab under **Last scan**.

A size is the space that something takes on the disk, not the length of its files. 1 GiB is 1,024 MiB.

## The list and the map

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/folders-dark.png">
  <img alt="A scan result. On the left a list of folders with their sizes, largest first. On the right a map in which each file and folder is a rectangle, larger when it takes more space." src="images/folders-light.png">
</picture>

**Folders** opens in **Split** view with the list on the left and the map on the right. Choose **List** or **Map** to give either one the full width. A narrow window has only those two choices. In the normal map each top-level folder and its contents share a colour. While comparing scans, colours show change instead.

- **Open a folder:** double-click it, press the arrow at the end of its row, or press Enter.
- **Go up:** press Backspace, or choose a folder in the path above the list.
- **Sort:** press a column heading.
- **Map:** the larger a rectangle, the more space. Point at one to see its name and size. Click to select it, double-click to open it. The arrow keys move between rectangles.

An entry can show a reason instead of a size. **Another volume** and **Another filesystem** mean that this traversal stopped there. **Browse volume** opens the live browser for a listed local mount. **Excluded** is what your settings leave out. **Counted at another name** is a file with several names (hard links) whose size is counted once, somewhere else.

The tab **Large files** lists the largest files, wherever they are. Choose the **Smallest size**. The button at the end of a row shows the file in its folder.

You cannot delete a file from the list, the map or the large files. ReclaimFS removes only what it recognises: see the next two sections. For other files, use your file manager.

## Projects

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/projects-dark.png">
  <img alt="The Projects tab. One project is open and shows its parts, what Git says, and its npm packages marked as low risk." src="images/projects-light.png">
</picture>

The tab **Projects** shows what developer tools have put into the folder: the packages and build output of each project, and under **Caches and tools** what belongs to no single project.

ReclaimFS recognises, among others: npm, Yarn, pnpm, Bun and Deno packages and caches; Python environments, Conda, uv, pip, Poetry and others; Rust and Go build output, packages and toolchains; Gradle, Maven, CMake, Meson and Bazel output; web build output such as Next.js, Nuxt and Vite; Flutter and Android. What it does not recognise it does not suggest.

Each entry has one of three labels:

| Label | Meaning | What you can do |
|---|---|---|
| **Low risk** | Removing it costs time or a download, nothing else | Select it, or all at once |
| **Needs a look** | It is recognised, but something could not be confirmed. The entry says what | Read the reasons, then select it on its own |
| **Protected** | It must not be removed, or ReclaimFS does not understand it well enough | Nothing. It has no checkbox |

**Low risk** means that all of this holds: the tool's own files show what it is, what is needed to make it again is there, Git tracks nothing in it, it holds nothing that is protected, it is yours, and no program of yours is using it.

Protected are, among other things: everything in a repository with uncommitted changes, folders that hold a repository with commits or stashes that are nowhere else, `.git` folders, databases, keys and `.env` files, browser profiles, your documents, pictures, music and videos, backups and disk images, AI models of unknown origin, and files of other users. [The full list](SAFETY.md#always-protected) is in the safety rules.

Age never makes something safe to remove.

Under each entry, **Get it back with** shows the command that makes it again. Some commands download from the network, and the entry says so. A download can give you other versions, or fail, if the source is gone. Where the entry says **Its tool can remove it with**, you can also run that command yourself. ReclaimFS never runs it for you.

For example, `npm ci` uses the versions in the lockfile. Without a lockfile, `npm install` can choose different versions. Neither command can restore files you added to `node_modules` or edits you made by hand. Save those separately before cleanup. If you already moved the folder to the trash, use **Put back** before trying a new install.

To keep a project for good, open it and press **Never suggest anything in it**.

## Duplicates

The tab **Duplicates** finds files with the same content.

1. Choose the **Smallest size**.
2. Press **Look for duplicates**. The files have to be read, which can take minutes. The next search is much faster.
3. In a group, select the files that can go, or press **Keep only this one** on the file that stays.

At least one file of each group always stays. ReclaimFS does not know which one is "the original", so you choose. Folders that belong to programs, such as installed packages and hidden folders, are left out, because a program relies on every one of its files.

## Cleaning up

Nothing is changed until you have seen a preview and agreed to it. ReclaimFS never cleans up by itself.

### 1. Preview

Open **Recovery plan** on a selectable project item to check the original location and download requirements. If ReclaimFS knows a rebuild command, **Copy command** copies just the command. Check it before running it in a trusted project. A rebuild cannot restore files added or edited by hand. Keep a separate copy or put the original back from the trash before emptying it.

Select entries in **Projects** or files in **Duplicates**. In **Projects**, **Select everything of low risk** picks all of those at once. Then press **Preview cleanup** at the bottom.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="images/preview-dark.png">
  <img alt="The preview. It lists six folders with their sizes, says that nothing is freed now and how much is freed after emptying the trash, and offers Cancel or moving them to the trash." src="images/preview-light.png">
</picture>

The preview shows every item with its path and size, why it needs a look, how to get it back, and what is **Left out** and why. What has changed since the scan is left out too: press **Scan again** and pick it once more. A preview is valid for 15 minutes.

### 2. Move to the trash

Press the button **Move … to the trash**. ReclaimFS checks each item again just before it moves it. Whatever changed since the preview is skipped, with the reason.

### 3. Put back, or remove for good

On the first page, press **Cleanups**. Under **In the trash**, select items, then:

- **Put back** moves them to where they were. Nothing is overwritten. Two options decide what happens if the old name is taken or the old folder is gone.
- **Remove for good** frees the space. This cannot be undone. It has a preview of its own. What a program is using stays until you close that program.

The history total counts a file with several hard links once, even when its names are in different items. Each row shows the size at the time of the move. If ReclaimFS cannot verify the original volume or measure an item, the total is unknown (`inTrashBytes` is `null` in `history --json`). Reconnect the volume or check the permissions and try again.

The items are also in the trash of your desktop. Emptying it there removes them for good, together with everything else in it.

### Why the space is not free at once

Moving to the trash only moves. The files still take their space until you press **Remove for good** or empty the trash. That is why the preview shows two numbers: **Freed now** and **After emptying the trash**.

Even then, less can come back than expected. See [known limits](#known-limits). After removing for good, ReclaimFS shows what it expected and what it measured.

## What has grown

ReclaimFS remembers every finished scan: the names of folders from 1 MiB and files from 16 MiB, their sizes and dates, and totals. Never what is in a file.

Scan the same folder again later. Then:

- **What has changed** on the first page names what grew most since the scan before.
- The tab **Changes** shows the folder over time and explains the difference between two scans: what has grown and shrunk, new and deleted large files, moved files and fast-growing logs.
- In **Folders**, use **Compare with** to choose an earlier scan as a baseline. Each change in the list and map shows how much the entry grew or shrank between that scan and the current one.

Older scans are thinned out: all of the last 48 hours stay, then one a day for two weeks, one a week for 12 weeks, one per 30 days for a year. The two newest of a folder always stay. **Keep this scan** keeps one until you remove it.

Two scans can be compared only if they are of the same folder, on the same filesystem, with the same things left out.

ReclaimFS does not scan on a schedule. You can [set up a daily scan](DAILY-SCANS.md).

## Settings and folders to keep

Open **Settings** in the navigation bar.

- **Left out of scans:** **Add a folder…**, or **Leave out by name** with a name such as `*.iso`. Their size is then not known.
- **Kept folders:** still measured, but nothing in them is ever suggested. To add a project, open it in the **Projects** tab and press **Never suggest anything in it**.
- **Earlier scans:** turn **Remember scans to see later what has grown** off if you do not want a record. What is already saved stays.

The window starts in **Light**. Choose **Dark** or **System** on Home or under **Appearance** in Settings. **System** follows the desktop, including changes while the window is open. The window remembers this choice separately from the scan settings.

The settings are a text file that you can also edit, `~/.config/reclaimfs/config.toml`:

```toml
exclude = ["~/Videos", "*.iso"]     # not scanned
keep = ["~/projects/web-app"]       # scanned, never suggested
snapshots = true                    # remember scans
```

The command line uses the same file. If the file has a mistake, nothing is scanned until you fix it, so that nothing you left out is scanned by accident.

## Portable mode

Portable mode keeps ReclaimFS's own data next to the program, for example on a USB stick. It is for the AppImage and for the command from the `.tar.gz` file.

Make a folder with the name `reclaimfs-data` in the folder that holds the AppImage or the command:

```bash
mkdir reclaimfs-data
```

Settings, saved scans, the record of cleanups and the data of the window then live in it. The **Settings** page says that ReclaimFS is portable, and where the data is.

- The folder has to be a real folder, not a link. It has to be yours, and other users may not be able to write to it or to the folder around it. Otherwise ReclaimFS says what is wrong and does not use the usual place in silence.
- The trash stays where your desktop has it.
- Cleanup leaves the active `reclaimfs-data` folder, its contents and any folder containing it alone.
- What was cleaned up on another computer, or by another user, is listed as such: *It is in the history of another computer or user.* It can be put back or removed only there, or with that computer's file manager.
- On a stick with FAT32, Linux desktops let neither the AppImage nor the command run. Format the stick with exFAT or ext4, or copy the program and the folder `reclaimfs-data` to the computer.
- The folder holds the names of your folders and large files. Keep the stick as private as those names.

## The command line

The packages install `reclaimfs`, with a manual page (`man reclaimfs`). `reclaimfs help <command>` explains one command.

| Command | What it does | Example |
|---|---|---|
| `volumes` | Lists volumes and how full they are | `reclaimfs volumes` |
| `scan` | Measures a folder and lists its largest entries | `reclaimfs scan ~/Downloads` |
| `large` | Lists the largest files below a folder | `reclaimfs large ~ --min-size 500M` |
| `duplicates` | Finds files with the same content | `reclaimfs duplicates ~/Pictures` |
| `projects` | Finds projects, packages, build output and caches | `reclaimfs projects ~` |
| `clean --dry-run` | Shows what would be moved to the trash | `reclaimfs clean ~/projects --dry-run` |
| `clean` | Moves what is of low risk to the trash, after asking | `reclaimfs clean ~/projects` |
| `clean --item` | Moves one folder that `projects` lists | `reclaimfs clean ~/projects --item ~/projects/web-app/node_modules` |
| `clean --copy` | Moves one extra copy of a file | `reclaimfs clean ~ --copy ~/Videos/clip-copy.mp4` |
| `history` | Lists what was cleaned up, with a number for each | `reclaimfs history` |
| `restore` | Puts things back | `reclaimfs restore 3` |
| `purge` | Removes things from the trash for good | `reclaimfs purge 3`, or `reclaimfs purge --all` |
| `snapshots` | Lists saved scans | `reclaimfs snapshots` |
| `snapshots pin` | Keeps a scan until you remove it | `reclaimfs snapshots pin 4` |
| `compare` | Shows what changed between two scans | `reclaimfs compare 4` |

`clean`, `restore` and `purge` show a preview and ask you to type a short code. They need a terminal and have no option to skip the question, so a script cannot approve by accident. `--dry-run` works anywhere and leaves the selected files alone. `clean --dry-run` also skips saving the scan and caching duplicate hashes, with or without `--json`. Previews of restore and permanent removal consult the journal and can update it after an interrupted run.

`--json` prints exact numbers for scripts. `--no-snapshot` does not remember a scan. The exit code is 0 for success, 1 for failure, 2 for wrong arguments, 3 if some folders could not be read, 4 if a cleanup left something out, 5 if it refused to run, and 130 if it was cancelled.

## Known limits

| Limit | What you see | What you can do |
|---|---|---|
| **Compression and shared blocks.** Btrfs, XFS, ZFS and others can compress files or let several files share the same space. The sizes that Linux reports do not show it. | **up to** before an amount | Expect less. After removing for good, compare with what was measured. |
| **Filesystem snapshots** (Btrfs, ZFS, LVM) keep deleted files. ReclaimFS does not look for them. | Space does not come back, or the scan finds less than the volume has in use | Look at your snapshot tool. |
| **Open files.** A deleted file that a program still has open keeps its space. | The same | Close the program, or restart. |
| **Files and folders that you cannot read**, often those of other users or the system. | **At least**, and a list in **About this scan** | An administrator can measure them with `sudo du`. ReclaimFS refuses to clean up as root. |
| **Files of other users.** | **Protected** | Ask their owner. |
| **Programs of other users** cannot be seen without root. They may be using something. | The preview says that only your own programs can be checked | On a shared computer, ask before you remove shared tools. |
| **Network folders** (NFS, SMB, SSHFS) are not in the list of volumes, and a scan of another folder does not go into them. A scan of one can be slow. The access lists of NFS version 4 are not read. A cleanup is refused if ReclaimFS's own data is on a network filesystem. | **Another volume**, or amounts that are **unknown** | Choose the network folder itself, or scan on the machine that has the disk. |
| **Other volumes and Btrfs subvolumes** inside a folder are not entered. | **Another volume** or **Another filesystem** | Use **Scan entire disk** for eligible partitions, or scan the volume separately. |
| **The trash never copies.** An item goes to a trash on its own volume, or it stays. Files in memory (often `/tmp`), on USB sticks and cards with FAT or exFAT, and in read-only folders are refused. | The item is under **Left out**, with the reason | See [the trash cannot be created](#the-trash-cannot-be-created). |
| **Names that are not UTF-8** (usually very old files). | Some characters are replaced on screen. The file itself is handled correctly | Rename it if you want to leave it out or keep it: such a name cannot be saved in the settings. |
| **Not everything is recognised.** Docker images and AI model stores are not analysed in v0.1. | It shows up in the sizes, with no suggestion | Use the tool's own commands. [Tell us about the tool](https://github.com/ayushchandrapatel7051/ReclaimFS/issues/new?template=detector.yml). |
| **Links from outside the scanned folder** are unknown. A symbolic link elsewhere can point into what you remove. A file with a second name (hard link) elsewhere frees nothing. | For copies, the number of **more names outside of the scanned folder**. Nothing for symbolic links | Scan a wider folder, such as your home folder. |
| **Very long paths** (over 4,096 bytes) cannot be read. | A folder that could not be read | Shorten the folder names. |
| **Your own files in build folders and caches** are found by their names. A file with a name that the tool could have used is not seen. | The item can be **Low** although it holds your file | Keep results outside of `target`, `build` and `dist`, or [keep the folder](#settings-and-folders-to-keep). [What is checked](SAFETY.md#what-a-tool-wrote). |
| **Platforms.** ReclaimFS 0.2.1 requires Linux on x86_64 with glibc 2.35 or newer. No Windows and no macOS. | The package does not install or the program does not start | `ldd --version` shows your glibc. |

## Questions and problems

**Does it send anything?** No. It has no network code for that: no updates, no statistics. To get a new version, download it yourself.

**Should I run it with `sudo`?** No. Run it as yourself. Cleanup refuses to run as root.

**Why is the number not what `df` shows?** Each traversal covers one folder on one filesystem. An entire disk scan combines several such traversals. **About this scan** compares it with the volume and names possible reasons.

### The window uses a lot of memory, flickers or draws slowly

The app menu, the AppImage and `reclaimfs-desktop` now start WebKit with the lower-memory renderer automatically. To scroll, point at the folder list and use the mouse wheel.

If you still have version 0.2.0, you can try the same renderer from a terminal.

```bash
WEBKIT_DISABLE_DMABUF_RENDERER=1 reclaimfs-desktop
```

For the 0.2.0 AppImage, put `WEBKIT_DISABLE_DMABUF_RENDERER=1` before its file name. On any version, if the window flickers or scrolling feels slow, try `0` in place of `1` to let WebKit choose its renderer.

Leaving **Browse** releases the live folder listing. **Open result** keeps the last completed scan available until another scan finishes or you close the app. During a rescan both results can take up memory until the new scan succeeds. Whole-disk scans reuse the data from each partition to build the combined result. The desktop applies its memory settings automatically.

Some system monitors group the WebKit processes with ReclaimFS when you use the app menu and list them separately when you start from a terminal. Compare the same processes in both cases. [Memory measurements](BENCHMARKS.md#whole-disk-rescans) explain how shared libraries affect the totals.

### The AppImage does not start

Start it in a terminal and read the message. If it mentions FUSE, run it like this:

```bash
./ReclaimFS-<version>-x86_64.AppImage --appimage-extract-and-run
```

Or install FUSE: `sudo apt install fuse3` on Ubuntu and Debian, `sudo dnf install fuse3` on Fedora. FUSE 2, which older AppImages need, does not have to be there. Also check that the file is allowed to run (`chmod +x`).

### The trash cannot be created

On another volume than your home folder, the trash is a folder at the top of that volume. If you may not write there, the preview says: *The trash cannot be created, because you cannot write to …. An administrator can create the folder … and give it to you.* Run what it describes, with the two paths from the message:

```bash
sudo install -d -m 700 -o "$USER" /path/from/the/message/.Trash-1000
```

Messages that start with **The trash cannot be used** name the folder and the reason, for example that it belongs to another user. If the reason is **another volume or Btrfs subvolume**, the item cannot be moved without copying it, which ReclaimFS never does. Remove it with the tool that made it.

### Everything counts as changed

Projects show **Uncommitted changes unknown**, and the reason says **Git could not be asked**. Then everything in them is protected. Install Git if it says **Git is not installed**. Other reasons are a repository that belongs to another user, or one that takes Git longer than 20 seconds. Run `git status` in the folder to see what Git says.

### It has commits that may be nowhere else

A folder is protected if it holds a Git repository with commits that would be lost with it. ReclaimFS does not ask the server, it goes by what Git has noted, so this can also be said of a repository that is pushed completely. Run `git status` and `git log --branches --not --remotes` in the repository. If there is nothing of yours, `git fetch --tags` notes again what the server has. Then scan again.

### A running program uses it

An item is skipped while one of your programs has something in it open, runs from it, has it as its working folder, or was started with its path. Close that program, often an editor, a terminal or a development server, and try again.

### A cleanup was interrupted

Open **Cleanups**, or run `reclaimfs history`. ReclaimFS then looks where each item is now. It never repeats a step by itself. You may read:

- *ReclaimFS was stopped before it got to this, so it was not touched.*
- *Removing it did not finish. What is left of it is still in the trash.* Select it and press **Remove for good** again. If something came into it in the meantime, ReclaimFS names it and removes nothing more. Take that out with your file manager, or empty the trash there.
- *Lost track of it. After an interruption it was not in the trash and not at its old place.* Look in the trash of your desktop.

**Another cleanup is running** means that the app or the command is at work right now. Wait until it is done.

### A warning about who can read the database

New databases are private to your account. ReclaimFS preserves the permissions of existing files. If the command line warns about other accounts, check the permissions of `reclaimfs.db` and its parent folders. Anyone who can reach and read the database can see the saved names and paths.

### The database cannot be opened

Scans still work, but they are not remembered and cleanup is refused. The message names the file, for example *… is not a database, so it was left as it is* or *… was written by a newer version of ReclaimFS*. For the second one, use the newer version.

For a damaged file, close ReclaimFS and move `reclaimfs.db` and any `reclaimfs.db-wal` and `reclaimfs.db-shm` out of `~/.local/share/reclaimfs`. A new database is made. Saved scans and the record of cleanups are then gone from ReclaimFS. What is in the trash stays there, and your file manager can restore it.

### The settings cannot be read

The message names `config.toml`, often with the line that is wrong. Fix it, or move the file away to start with no settings.

### Something else

Report it with [the bug form](https://github.com/ayushchandrapatel7051/ReclaimFS/issues/new?template=bug.yml). Issues are public, so replace private names first. For security problems, see [SECURITY.md](../SECURITY.md).
