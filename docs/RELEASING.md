# Making a release

A tag starts [the release workflow](../.github/workflows/release.yml). It builds the packages, tests them on clean systems, signs them and makes a **draft** release. Nothing is public as a release until a person publishes the draft.

Always make a candidate first. The example is `0.1.0`.

## Make a candidate

1. Set `version = "0.1.0-rc.1"` in the root `Cargo.toml`. No other file holds the version. Run `cargo update --workspace` so that `Cargo.lock` agrees.
2. In [CHANGELOG.md](../CHANGELOG.md), turn `[Unreleased]` into `## [0.1.0]`. Candidates use this section. Add an empty `[Unreleased]` above it and update the links at the end.
3. Merge this into `main` and wait until CI has passed.
4. To try the workflow without a tag: Actions, Release, Run workflow. It builds and tests, and signs and releases nothing.
5. Tag the commit on `main` and push the tag:

   ```bash
   git switch main && git pull
   git tag v0.1.0-rc.1
   git push origin v0.1.0-rc.1
   ```

6. When the workflow has finished, read the draft on the releases page. It has four packages, `reclaimfs-<version>.spdx.json` and `SHA256SUMS`, and it is marked as a pre-release. Publish it.

For the next candidate, raise the number (`rc.2`) and do the same again.

## What to try

Use the published files, not a build of your own. Follow the notes of the release to check them first.

- Install a package, or start the AppImage. The app appears in the menu, with its icon.
- Scan a large folder. The total is close to what `du` says.
- Look at the projects and the duplicates.
- Clean up something that you can lose, put it back, clean it up again and remove it for good.
- Run `reclaimfs` in a terminal. `man reclaimfs` and completion work.
- Remove the package again.

## Before the release

All of these have to be true. The first five are the exit criteria of Phase 7 in [PLAN.md](../PLAN.md) and the trial of the candidate.

- The packages install, start and complete a scan on clean Ubuntu LTS and Fedora systems (the workflow tests this).
- The end-to-end tests pass without any network interface (the workflow tests this).
- [BENCHMARKS.md](BENCHMARKS.md) shows that every performance target is met on the release build, or says why a target changed.
- No open issue has the label `data-loss`.
- The candidate has been used on at least three machines that are not the author's. Note who tried what.
- Someone who did not write `reclaimfs-cleanup` has reviewed it.

## Make the release

1. Set the version to `0.1.0` and give the section in the changelog its date.
2. For the first release only: in the [README](../README.md#install), delete the paragraph "There is no release yet" and write the sentence after it in the present tense. In the [guide](GUIDE.md#install), delete the paragraph that starts with "The packages come with v0.1".
3. Follow the steps above with the tag `v0.1.0`.

Change nothing else since the last candidate. If you have to, make another candidate.

## When a run fails

- Read the log, then use **Re-run failed jobs**. The files of a run are kept for 14 days.
- "CI has not passed": wait for CI, then run the job again.
- "There is a release already": if it is a draft, delete the draft, then run the job again. A published release is never changed.
- If the code is wrong, fix it on `main` and make a new candidate with a new number. A tag that nobody has seen as a release may also be deleted and set again.

## When something is wrong after publishing

Never move a published tag and never replace a published file. People have checksums and attestations of those files.

1. If the release can harm someone's data or computer, turn it back into a draft, so that nobody downloads it any more.
2. Otherwise, write the problem at the top of its notes.
3. Open an issue. Use the label `data-loss` if data can be lost. For a security problem, follow [SECURITY.md](../SECURITY.md) instead.
4. Fix it and release a new version, such as `0.1.1`, with its own candidate. Say in the changelog who is affected and what to do.
