# ReclaimFS

[![CI](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml/badge.svg)](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml)

ReclaimFS shows where your disk space went and what you could free. Find large files, compare scans and review duplicate files or project dependencies before moving anything to the trash. The Linux desktop app and the `reclaimfs` command both work offline.

[Download](#install) · [See the desktop](#explore-a-scan) · [User guide](docs/GUIDE.md) · [Safety rules](docs/SAFETY.md)

![ReclaimFS storage overview showing volume capacity, low-risk cleanup, the latest scan and space by category.](docs/images/overview-light.png)

Home shows available space on the volume, the latest scan and how much space a low-risk cleanup could free.

ReclaimFS starts in **Light** by default. Choose **Light**, **Dark** or **System** on Home or in **Settings → Appearance**. System follows your desktop theme, even when it changes while the app is open. ReclaimFS remembers your choice.

**Dark mode screenshots** · [Home](docs/images/overview-dark.png) · [Folders](docs/images/folders-dark.png) · [Projects](docs/images/projects-dark.png) · [Cleanup preview](docs/images/preview-dark.png)

## Install

Download [ReclaimFS v0.1.1](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/tag/v0.1.1) for x86_64 Linux. It runs on Ubuntu 22.04 and newer, Debian 13, and Fedora 44 and newer.

| System | Download | Install or run |
|---|---|---|
| Ubuntu, Debian | [Debian package](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/download/v0.1.1/reclaimfs_0.1.1_amd64.deb) | `sudo apt install ./reclaimfs_0.1.1_amd64.deb` |
| Fedora | [RPM](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/download/v0.1.1/reclaimfs-0.1.1-1.x86_64.rpm) | `sudo dnf install ./reclaimfs-0.1.1-1.x86_64.rpm` |
| Portable desktop | [AppImage](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/download/v0.1.1/ReclaimFS-0.1.1-x86_64.AppImage) | Make the file executable and open it. See [portable mode](docs/GUIDE.md#portable-mode). |
| Command line only | [Linux archive](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/download/v0.1.1/reclaimfs-0.1.1-x86_64-linux.tar.gz) | Extract the archive and run `./reclaimfs --help` inside the extracted folder. |

Before installing, download [SHA256SUMS](https://github.com/ayushchandrapatel7051/ReclaimFS/releases/download/v0.1.1/SHA256SUMS) into the same folder and run `sha256sum --check --ignore-missing SHA256SUMS`. Look for `OK` beside the file you downloaded. The [verification guide](docs/GUIDE.md#check-the-download-recommended) also explains how to check the GitHub build attestation.

## Explore a scan

In the development build, open **Disks & drives** to browse a mounted local volume without a scan. Choose **Scan volume** for a single filesystem. **Scan entire disk** shows the mounted partitions of a physical drive together in one interactive treemap when Linux can identify them. Compare disk scans, review projects and large files, or find duplicates across partitions. For cleanup, scan a single volume or folder.

Choose **Scan a folder** and start with a folder you know. ReclaimFS measures disk space, counting hard-linked files once. If part of the folder was unreadable, the result shows a lower limit. Scan history stays on your computer and can be turned off in Settings.

### Find what grew

Open **Folders** and choose **List**, **Split** or **Map**. In Split view, folder colours match across the list and map. A larger rectangle means more space used. Choose an earlier scan under **Compare with** to see what grew or shrank, or open **Changes** for the timeline.

![Folders in Split view with a size-sorted list on the left and a colour-matched disk usage map on the right.](docs/images/folders-light.png)

### Review a cleanup

In **Projects**, expand a project to see its dependencies, build output and risk assessment. Open **Recovery plan** to inspect a rebuild command when one is known. **Save manual edits first.** Reinstalling dependencies cannot recover files you added or edited by hand.

<table>
  <tr>
    <th width="50%">Project details</th>
    <th width="50%">Cleanup preview</th>
  </tr>
  <tr>
    <td>
      <a href="docs/images/projects-light.png">
        <img alt="A Node.js project with npm packages, build output and expandable recovery plans." src="docs/images/projects-light.png">
      </a>
    </td>
    <td>
      <a href="docs/images/preview-light.png">
        <img alt="Preview of six selected folders showing no immediate space freed and 8.3 GiB after emptying the trash." src="docs/images/preview-light.png">
      </a>
    </td>
  </tr>
</table>

**Large files** lists the biggest files. **Duplicates** compares file content so you can choose which copy to keep. ReclaimFS moves only the items you select and approve. Anything that changed since the preview is left alone.

Moving files to the trash frees **no space yet**. Use **Cleanups** to put them back while they are still there. Permanent removal requires a separate preview and approval.

## Try the command line

These commands scan a folder, list projects and preview a cleanup. The dry run leaves your files in place.

```bash
reclaimfs scan ~
reclaimfs projects ~
reclaimfs clean ~/projects --dry-run
```

## Links

- [User guide](docs/GUIDE.md) and [known limits](docs/GUIDE.md#known-limits)
- [Plan](PLAN.md) and [full feature list](docs/SPEC.md): Docker and AI model analysis come in v0.2, forecasting in v0.3, Windows and macOS after Linux is solid
- [Changelog](CHANGELOG.md)

## Build from source

You need [Rust](https://rustup.rs) and a C compiler. The right Rust version installs itself from `rust-toolchain.toml`. That is enough for the command line tool:

```bash
cargo run --release -p reclaimfs-cli -- scan ~/Downloads
```

The desktop app also needs Node.js 22 (22.22.2 or later), 24 (24.15 or later), or 26 and newer, plus the WebKitGTK headers. On Debian or Ubuntu:

```bash
sudo apt install build-essential libwebkit2gtk-4.1-dev
```

Then:

```bash
scripts/setup.sh
cd apps/desktop
npm run tauri dev
```

## Repository layout

| Path | Contents |
|---|---|
| `crates/reclaimfs-core` | Analysis library, independent of any user interface |
| `crates/reclaimfs-cleanup` | The only part that moves or removes files |
| `crates/reclaimfs-cli` | The `reclaimfs` command |
| `apps/desktop` | Tauri 2 desktop app with a React interface |
| `docs` | Specification, architecture, safety rules and decisions |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. An easy way to help is to describe a tool whose files ReclaimFS should recognise, using the [detector form](https://github.com/ayushchandrapatel7051/ReclaimFS/issues/new?template=detector.yml). Report security problems as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your option. Unless you state otherwise, any contribution you submit is dual licensed the same way.
