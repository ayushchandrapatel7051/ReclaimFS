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

6. When the workflow has finished, read the draft on the releases page. It has four packages, `reclaimfs-<version>.spdx.json` and `SHA256SUMS`, and it is marked as a pre-release. Complete the [source check](#appimage-sources) before publishing the draft.

For the next candidate, raise the number (`rc.2`) and do the same again.

## AppImage sources

This is a manual step for **every candidate and final release**. The workflow creates the draft. It does not gather the source archives. Keep the draft private until all of these checks pass.

1. Verify the AppImage against the draft checksums and attestation. In an empty folder, extract that file with `./ReclaimFS-*.AppImage --appimage-extract`. Read `squashfs-root/usr/share/doc/reclaimfs/bundled-libraries.txt`. The last two columns of each package row give the Ubuntu source name and exact version, including any epoch. Cross-check the packages and any unmapped files in the SPDX inventory. Resolve missing entries on the build system.
2. For each distinct source and version, collect the Ubuntu source package, including its `.dsc` and every file listed there. Use the matching Ubuntu archive or snapshot. Verify the archive metadata and file hashes. Keep the distribution patches, build files, license texts and notices. A useful starting list is

   ```bash
   awk -F '\t' 'NF == 3 { print $2 "=" $3 }' squashfs-root/usr/share/doc/reclaimfs/bundled-libraries.txt | LC_ALL=C sort -u
   ```

3. Check the [runtime pinned for this build](../packaging/appimage-tools.txt) separately. Its [statically linked components](https://github.com/AppImage/type2-runtime/tree/20251108) include libfuse. Collect the matching runtime and component sources, patches, notices and build scripts. Include the ReclaimFS source for the tag and the instructions and materials needed to rebuild the runtime with a modified library, replace shared libraries and start the unpacked app with `squashfs-root/AppRun`. Try those instructions on a clean build system.
4. Attach the archives, an index mapping each component to its source and version, and a separate `SOURCE-SHA256SUMS` to the same draft. Link them in the release notes. Check the downloads against the index and hashes. The workflow attestation and `SHA256SUMS` cover only the original workflow files. Keep those files intact.

If any component, license terms or relinking steps remain uncertain, resolve them before publishing. Keep each set of sources with its AppImage.

## What to try

Use the published candidate and follow the release notes to verify the files. Keep a private record for each independent machine. Include a tester alias, machine alias, OS and architecture, candidate tag, package name and SHA-256, checks tried, results and anything skipped. Repeat the trial on the new candidate after a code change.

- Install a package, or start the AppImage. The app appears in the menu, with its icon.
- Scan a large folder. The total is close to what `du` says.
- Look at the projects and the duplicates.
- Use a disposable project and isolated home and XDG folders on the same disk. Check the preview, move the project output to the trash, put it back and compare file checksums. Move it again and try permanent removal only on that fixture. Check that an unrelated file survives.
- Run `reclaimfs` in a terminal. `man reclaimfs` and completion work.
- Remove the package again.

## Before the release

All of these have to be true. The first five are the exit criteria of Phase 7 in [PLAN.md](../PLAN.md) and the trial of the candidate.

- The packages install, start and complete a scan on clean Ubuntu LTS and Fedora systems (the workflow tests this).
- The end-to-end tests pass without any network interface (the workflow tests this).
- [BENCHMARKS.md](BENCHMARKS.md) shows that every performance target is met on the release build, or says why a target changed.
- No open issue has the label `data-loss`.
- The candidate has been used on at least three machines that are not the author's. Note who tried what.
- Someone who did not write `reclaimfs-cleanup` has followed [the cleanup review guide](REVIEWING-THE-CLEANUP.md). Record the revision, coverage and resolution of findings privately. Have changes to the cleanup checked again before release.

## Make the release

1. Set the version to `0.1.0` and give the section in the changelog its date.
2. Update the version, download links and install commands in the [README](../README.md#install). Compare each filename with the packages and checksums in the draft. If the desktop changed, regenerate the light and dark screenshots with `PICTURES=1 npm run test:e2e -- pictures` in `apps/desktop`. Check the [guide](GUIDE.md#install) against the platforms tested by the workflow.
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
