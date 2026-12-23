#!/usr/bin/env bash
# Prints the version of ReclaimFS, which stands only in the root Cargo.toml. With a tag, it also
# checks that the tag names this version and that the changelog has a section for it.
#
#   scripts/check-version.sh          the version
#   scripts/check-version.sh <tag>    before a release, for example v0.1.0-rc.1
#
# Exit status: 0 all good, 1 anything else.
set -euo pipefail
[[ $# -le 1 ]] || {
  echo "Usage: $0 [tag]" >&2
  exit 1
}
cd "$(dirname "${BASH_SOURCE[0]}")/.."

version=$(awk -F'"' '/^\[/ { here = $0 == "[workspace.package]" } here && /^version *=/ { print $2 }' Cargo.toml)
# Only releases and release candidates: the packages know how to sort these.
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[1-9][0-9]*)?$ ]] || {
  echo "Cargo.toml has the version '$version', which is not like 0.1.0 or 0.1.0-rc.1" >&2
  exit 1
}
if [[ $# -eq 1 ]]; then
  [[ $1 == "v$version" ]] || {
    echo "The tag is '$1', but Cargo.toml has the version $version, so it has to be v$version" >&2
    exit 1
  }
  scripts/release-notes.sh "$version" >/dev/null
fi
echo "$version"
