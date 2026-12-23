# ReclaimFS

> Understand where your storage goes. Know what you can reclaim.

[![CI](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml/badge.svg)](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml)

ReclaimFS shows what fills your disk and helps you to get some of that space back. It is for developers, AI engineers and anyone whose disk keeps filling up. It is open source, works offline and sends nothing anywhere.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/overview-dark.png">
  <img alt="The first page of ReclaimFS: three volumes and how full they are, and for the last scan what has changed, what the space is used for and how much of it can be freed." src="docs/images/overview-light.png">
</picture>

## What it does

- Lists your volumes and measures a folder, to the same number as GNU `du`.
- Shows the folder as a list and a map, and its largest files.
- Finds projects with what can be built or downloaded again, such as `node_modules` and build output, and says what each would cost to remove.
- Finds files with the same content.
- Remembers scans and shows what has grown.
- Moves what you pick to the trash, and from there back or away for good.

It comes as a desktop app and as a command, `reclaimfs`. Nothing is touched without a preview that you approve, and what changed since the preview is left alone. ReclaimFS never cleans up by itself. [The safety rules](docs/SAFETY.md) say how.

## Install

**There is no release yet.** Until v0.1, [build it from source](#build-from-source).

v0.1 is for Linux on x86_64: Ubuntu 24.04 and newer, Debian 13 and Fedora 44 and newer. It installs like this, from the [releases page](https://github.com/ayushchandrapatel7051/ReclaimFS/releases):

| System | File | Install |
|---|---|---|
| Ubuntu, Debian | `.deb` | `sudo apt install ./reclaimfs_<version>_amd64.deb` |
| Fedora | `.rpm` | `sudo dnf install ./reclaimfs-<version>-1.x86_64.rpm` |
| Any of them, without installing | `.AppImage` | `chmod +x` the file, then run it |
| Only the command | `.tar.gz` | Unpack it and run `reclaimfs` |

## First steps

Start **ReclaimFS**, press **Scan a folder** and choose your home folder. A scan only reads. The [user guide](docs/GUIDE.md) explains the rest, and lists the [known limits](docs/GUIDE.md#known-limits).

In a terminal:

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
