# Contributing to ReclaimFS

ReclaimFS is young: its first release, v0.1, is being prepared. The contributions that help most fit the current phase in [PLAN.md](PLAN.md). For anything larger than a fix, open an issue first, so that nobody builds the same thing twice.

This project follows a [code of conduct](CODE_OF_CONDUCT.md).

## Set up

You need Linux, [Rust installed through rustup](https://rustup.rs) and Node.js 22 (22.22.2 or later), 24 (24.15 or later), or 26 and newer.

```bash
git clone https://github.com/ayushchandrapatel7051/ReclaimFS.git
cd ReclaimFS
scripts/setup.sh
```

The script enables the git hooks for this clone, installs the npm packages and prints the command for any system package you still need. It never runs `sudo` itself. The core and the CLI need only a C compiler. The desktop app also needs the WebKitGTK headers.

## Check your change

```bash
scripts/check.sh           # everything CI runs
scripts/check.sh rust      # only one group
```

| Group | Checks |
|---|---|
| `rust` | Lockfile, formatting, Clippy and tests for the core and the CLI |
| `desktop` | ESLint, Prettier, TypeScript, UI tests, UI build, UI flow tests, and Clippy for the desktop crate |
| `deny` | Licenses, advisories and banned dependencies |
| `commits` | Commit authorship, see [Commits](#commits) |

Tests that need another filesystem are left out of these groups. This one makes small ext4, XFS and Btrfs images and mounts them with `sudo`, runs the tests on them as your user, and removes them again:

```bash
scripts/with-disk-images.sh cargo test -p reclaimfs-core --test filesystems -- --ignored
```

A check that cannot run on your machine is listed as skipped, and the script exits with status 2. That is not a pass, so mention it in the pull request. CI runs everything.

## Work on the UI

The UI also runs in a normal browser, with an invented disk in place of the Rust side, so you need neither Rust nor the WebKitGTK headers. In `apps/desktop`, run `npm ci` and `npm run dev`, then open <http://localhost:1420/src/test/index.html>. The parameters in [`src/test/browser.ts`](apps/desktop/src/test/browser.ts) change the disk, for example to make a scan slow or a command fail.

`npm run test:e2e` runs the flow tests in [`e2e/`](apps/desktop/e2e) against that page, with Playwright and axe. They use the Google Chrome on your system and start their own server on port 1434. After a failure, `npx playwright show-report` shows what happened.

The pictures in the README and the guide come from the same invented disk. After a change that they show, run `PICTURES=1 npx playwright test pictures` and look at each file in [`docs/images/`](docs/images).

## Rules that protect people's files

- **Only `crates/reclaimfs-cleanup` deletes, moves or changes a user's file.** Everywhere else Clippy rejects the calls. Read [docs/SAFETY.md](docs/SAFETY.md) before you change anything in it.
- **Nothing connects to the network.**
- **Never promise more space than comes back.** Count a hard-linked file once, and show an unknown size as unknown instead of 0.
- **Paths on Linux are bytes, not text.** Keep them as `Path` or `OsStr`. Text shown in the interface is never turned back into a path to act on.
- **Tests touch only directories they created.**

## Add a detector

Detectors recognise what a directory is, such as a package cache or a virtual environment. They are in [`crates/reclaimfs-core/src/detect/`](crates/reclaimfs-core/src/detect), and [ARCHITECTURE.md](docs/ARCHITECTURE.md#detectors) explains how they work together. You can also help without writing code: a filled-in [detector form](https://github.com/ayushchandrapatel7051/ReclaimFS/issues/new?template=detector.yml) is just as useful. Either way, these are the questions:

1. The evidence that the directory belongs to the tool. A name alone is not enough, and neither is age.
2. How to get the data back after removal, and what that costs.
3. What is shared with other projects, because that decides how much space comes back.
4. What must never be suggested for removal.

A new detector needs:

- Unit tests next to it for a match, for a near miss such as a directory that only has the right name, and for anything in it that must not be lost.
- An entry in [`tests/detectors/samples.rs`](crates/reclaimfs-core/tests/detectors/samples.rs). One test puts all samples on one disk and expects every detector to find its own and nothing else. Another one fails if a detector has no sample.

Check how the tool behaves by running it or reading its source. If you could check something only in its documentation, say so in the pull request.

## Commits

Use [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/), for example `feat(core): read reserved blocks` or `fix(cli): align the size column`. Explain the reason in the body when it is not obvious.

Commits are credited to the people who answer for them, whatever tools they used. Do not add a tool as author, committer or co-author, a "generated with" line, or a link to a tool session. The git hooks and CI reject these.

Naming a tool is fine. ReclaimFS detects the caches of many of them, so commit messages here mention them often. If the check rejects a legitimate message, add that message to `scripts/test-check-attribution.sh` and fix the pattern in `scripts/check-attribution.sh`.

## Pull requests

- Keep each one to a single topic and fill in the template.
- Add a test that fails without your change.
- Add a line to [CHANGELOG.md](CHANGELOG.md) when users will notice the difference.
- Remove private paths, project names and scan output. This repository is public.

## License

Unless you explicitly state otherwise, any contribution you intentionally submit for inclusion in ReclaimFS, as defined in the Apache License 2.0, is dual licensed under [MIT](LICENSE-MIT) and [Apache 2.0](LICENSE-APACHE), without additional terms or conditions.
