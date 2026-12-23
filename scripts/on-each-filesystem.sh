#!/usr/bin/env bash
# Runs a command three times, for tests that build their files in RECLAIMFS_TEST_TREES: on ext4, XFS
# and Btrfs. Meant to run inside scripts/with-disk-images.sh.
#
#   scripts/with-disk-images.sh scripts/on-each-filesystem.sh <command...>
#
# Exit status: 0 if it passed on all three, else 1. It goes on after a failure, to show all of them.
set -uo pipefail

[[ $# -gt 0 ]] || {
  echo 'Usage: scripts/on-each-filesystem.sh <command...>' >&2
  exit 1
}
[[ -n ${RECLAIMFS_DISK_IMAGES:-} ]] || {
  echo 'RECLAIMFS_DISK_IMAGES is not set. Run this inside scripts/with-disk-images.sh.' >&2
  exit 1
}

failed=()
for type in ext4 xfs btrfs; do
  printf '\n==> on %s: %s\n' "$type" "$*"
  RECLAIMFS_TEST_TREES=$RECLAIMFS_DISK_IMAGES/$type "$@" || failed+=("$type")
done
[[ ${#failed[@]} -eq 0 ]] || {
  printf 'Failed on: %s\n' "${failed[*]}" >&2
  exit 1
}
