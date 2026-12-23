# ReclaimFS

> Understand where your storage goes. Know what you can reclaim.

[![CI](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml/badge.svg)](https://github.com/ayushchandrapatel7051/ReclaimFS/actions/workflows/ci.yml)

ReclaimFS is an open source storage analyser for developers, AI engineers and anyone whose disk keeps filling up. It works offline and sends nothing anywhere. It is being built to answer three questions:

- **Where did my storage go?** Compare snapshots and see which directories grew.
- **What can I get back, and what would it cost me?** Separate what can be rebuilt from what is shared, active or irreplaceable.
- **How do I keep a finished project without its dependencies?** Archive the source and history, and drop what can be regenerated.

## Status

**Pre-alpha.** Today ReclaimFS lists your volumes, measures a folder of your choice, finds its largest files and files with the same content, and recognises projects with what can be rebuilt, such as `node_modules` and build output. It remembers every scan and shows what has grown since. It does so in the terminal and in a desktop window, which also shows what fills the folder as a list next to a treemap. The totals match GNU `du` to the byte. What you no longer need goes to the trash, and from there back to its place or away for good.

Nothing is touched without a preview that you approve. ReclaimFS never cleans up by itself, never copies between disks to do so, and leaves everything alone that changed since the preview. [docs/SAFETY.md](docs/SAFETY.md) has the rules.

## Planned for v0.1 on Linux

1. Fast filesystem scanner
2. Treemap and directory explorer
3. Developer dependency detection (`node_modules`, `.venv`, `target` and similar)
4. Exact duplicate detection
5. Large file search
6. Snapshot comparison
7. Partition-aware analysis
8. Cleanup preview with explicit confirmation and recovery

Docker and AI model analysis follow in v0.2, and forecasting with goal-based cleanup in v0.3. Windows and macOS come after Linux is solid. [PLAN.md](PLAN.md) has the phases, and [docs/SPEC.md](docs/SPEC.md) has the full feature list.

## Build from source

You need [Rust](https://rustup.rs) and a C compiler. The right Rust version installs itself from `rust-toolchain.toml`. That is enough for the command line tool:

```bash
cargo run --release -p reclaimfs-cli -- volumes
cargo run --release -p reclaimfs-cli -- scan ~/Downloads
cargo run --release -p reclaimfs-cli -- large ~ --min-size 500M
cargo run --release -p reclaimfs-cli -- projects ~
cargo run --release -p reclaimfs-cli -- duplicates ~
cargo run --release -p reclaimfs-cli -- snapshots
cargo run --release -p reclaimfs-cli -- clean ~/projects --dry-run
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

Read [CONTRIBUTING.md](CONTRIBUTING.md) first. The easiest way to help right now is to describe a tool whose files ReclaimFS should recognise, using the [detector form](https://github.com/ayushchandrapatel7051/ReclaimFS/issues/new?template=detector.yml). Report security problems as described in [SECURITY.md](SECURITY.md).

## License

Licensed under either the [Apache License 2.0](LICENSE-APACHE) or the [MIT license](LICENSE-MIT), at your option. Unless you state otherwise, any contribution you submit is dual licensed the same way.
