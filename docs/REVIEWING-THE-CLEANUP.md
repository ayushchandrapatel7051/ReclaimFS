# Reviewing the cleanup

For somebody who knows Linux, can read Rust and did not write `reclaimfs-cleanup`. There is one question: **how can a user lose something that they did not agree to lose, or be told something untrue about it?** Do not trust the comments or the names of the tests. They say what somebody wanted.

## What the code promises

[SAFETY.md](SAFETY.md) has the rules S1 to S12. In short:

- Only what a preview showed is touched, once, with a code that belongs to that preview.
- Just before that, everything is checked again. What has changed or cannot be checked stays.
- An item goes to the trash first. Removing it from there needs an approval of its own.
- Nothing is overwritten, no symlink is followed and no mount point is crossed.
- The journal says what is about to happen before it happens, so a crash can be cleared up.

A hostile program of the same user and a user who is root are not covered.

## What to read, in this order

| Step | Files | Look for |
|---|---|---|
| 1 | `docs/SAFETY.md` | Promises that you would not believe |
| 2 | `crates/reclaimfs-cleanup/src/act.rs` | Every call that changes something. They should work on names in open directories, never on paths |
| 3 | `handles.rs`, `checks.rs`, `fingerprint.rs` | How a path becomes a handle, and what counts as "the same" |
| 4 | `preview.rs`, `run.rs`, `trash.rs` | The way from an approval to a move, and the order of checks, journal, syncs and move |
| 5 | `purge.rs`, `restore.rs`, `compare.rs` | The only place where data is gone for good. What the note about the contents lets through, and what it says after a stop |
| 6 | `recover.rs`, `history.rs`, `lock.rs`, and in core `store/journal.rs` | What is said after a crash |
| 7 | In core: `plan.rs`, `plan/` | What is protected, and what is looked at again before the run |
| 8 | In core: `detect/strangers.rs` with the lists of two or three tools (`foreign.rs` in `rust/`, `java/`, `web/` and `cmake/`, `node/installed.rs`, `python/packages.rs`), `detect/sensitive.rs`, `detect/repositories.rs`, `detect/git/history.rs` with `history/logs.rs`, `detect/in_use.rs` | What is called `Low`, because nobody looks at those one by one |
| 9 | `crates/reclaimfs-cli/src/{clean,approve,history}.rs`, `apps/desktop/src-tauri/src/cleanup.rs` | Whether the words fit what happened, above all when only a part of it worked |

Files without a folder are in the one of the row above, and "in core" means `crates/reclaimfs-core/src/`.

## Where it is easiest to be wrong

- **Between a check and the act.** `rename` and `unlink` take names, not handles. For every check, ask what happens if the disk changes right after it.
- **While a purge runs.** It takes minutes for a large folder, and other programs do not stop for it.
- **What is left of a purge that failed.** It cannot look as the journal remembers it. A note of what was there when the purge began has to do, and the user may have taken something out or put something in.
- **The same number for another file.** Inode numbers are used again, and some filesystems give out new ones after each mount.
- **Files with several names, and shared blocks.** They change what a removal frees, and which times change.
- **Calling something replaceable that is not.** A `target` or `build` folder can hold the only copy of a result, and `node_modules` can hold patches. The lists go by names, so think of a name that a person would choose and that fits an entry.
- **"It is somewhere else too."** A commit counts as safe if a remote or another repository has it. Ask whether that one is still there, has it now, and does not go in the same run.
- **Time.** A window can stay open for hours between a scan and a click, and the clock can jump.
- **The guard itself.** `clippy.toml` lists the calls that are blocked. `scripts/check-exemptions.sh` looks for exemptions, and for places that start a program. Both catch accidents, not intent.

What is known not to be seen is written down in [SAFETY.md](SAFETY.md), under "What a tool wrote", "Always protected", "Checks immediately before acting" and "Purging and restoring". For anything else, a test that fails is the best report.

## Try it without risk

Never use your own files. This makes a project and a home folder in `target/`, and moves the build output of the project to the trash there. It has to be on a disk, and `/tmp` often is in memory.

```bash
cargo build -p reclaimfs-cli
export TRY=$PWD/target/try PROGRAM=$PWD/target/debug/reclaimfs
mkdir -p "$TRY"/{home,data/cli-tool/target/debug}
(
  cd "$TRY/data/cli-tool"
  echo '[package]' >Cargo.toml
  echo 'version = 4' >Cargo.lock
  echo '{}' >target/.rustc_info.json
  head -c 5M /dev/urandom >target/debug/tool
)
try() {
  env -u XDG_RUNTIME_DIR HOME="$TRY/home" XDG_DATA_HOME="$TRY/home/.local/share" \
    XDG_CONFIG_HOME="$TRY/home/.config" XDG_CACHE_HOME="$TRY/home/.cache" "$PROGRAM" "$@"
}
try clean "$TRY/data"
try history
```

Then disturb it: change a file while the command waits for the code, kill it halfway, swap a folder for a symlink, fill the disk, set the clock back in a virtual machine. `rm -r target/try` removes all of it.

To turn an idea into a test, start from `World` in `crates/reclaimfs-cleanup/src/testing.rs`. Its `run_with` calls you between the steps of a run, so that you can change something at exactly that moment. `recover/tests.rs` ends the process at each step.

The tests that mount something ask for `sudo` and clean up after themselves:

```bash
scripts/with-disk-images.sh cargo test -p reclaimfs-cleanup --test prediction --test filesystems -- --ignored
scripts/with-mount-rights.sh cargo test -p reclaimfs-cleanup --test late_mounts -- --ignored
```

## Report what you find

Anything that can lose data, or do something that was not approved, goes through the private form in [SECURITY.md](../SECURITY.md), not into a public issue. Everything else, such as a wrong word or a wrong size, can be a normal issue.

For each finding, write down the commit, the filesystem, the steps one by one, and what is lost. A test that fails is the best description. Replace private paths and names.

"I looked at this part and found nothing" is a useful answer too. Say which files you read and what you did not get to.
