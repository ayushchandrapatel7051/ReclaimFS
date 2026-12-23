#!/usr/bin/env bash
# Prints the notes of a release: the section of CHANGELOG.md and how to check the files. A candidate
# without a section of its own gets the one of the release that it is a candidate for.
#
#   scripts/release-notes.sh <version>    for example 0.1.0-rc.1
#
# Exit status: 0 printed, 1 the changelog has no section for this version.
set -euo pipefail
[[ $# -eq 1 ]] || {
  echo "Usage: $0 <version>" >&2
  exit 1
}
version=$1
cd "$(dirname "${BASH_SOURCE[0]}")/.."

section() { # <version>
  awk -v heading="## [$1]" '
    index($0, "## [") == 1 { here = index($0, heading) == 1; next }
    /^\[[^]]+\]: / { here = 0 }
    here
  ' CHANGELOG.md
}
notes=$(section "$version")
[[ -n ${notes//[[:space:]]/} ]] || notes=$(section "${version%-rc.*}")
[[ -n ${notes//[[:space:]]/} ]] || {
  echo "CHANGELOG.md has no section '## [$version]' with text in it" >&2
  exit 1
}
# The empty lines around the section go.
printf '%s\n' "$notes" | sed -e '/./,$!d'

repository=ayushchandrapatel7051/ReclaimFS
cat <<NOTES

## Check what you downloaded

The checksums show that a file arrived complete. In the folder with the files and \`SHA256SUMS\`:

\`\`\`bash
sha256sum --check --ignore-missing SHA256SUMS
\`\`\`

The attestation shows that GitHub built the file from this repository. It needs the [GitHub CLI](https://cli.github.com/):

\`\`\`bash
gh attestation verify ReclaimFS-$version-x86_64.AppImage -R $repository
\`\`\`

To check on a computer without a network, first fetch the proof on a computer that has one:

\`\`\`bash
gh attestation download ReclaimFS-$version-x86_64.AppImage -R $repository
gh attestation trusted-root > trusted_root.jsonl
\`\`\`

Then take the file, \`trusted_root.jsonl\` and the \`sha256….jsonl\` file that the first command wrote, and run:

\`\`\`bash
gh attestation verify ReclaimFS-$version-x86_64.AppImage -R $repository \\
  --bundle sha256:*.jsonl --custom-trusted-root trusted_root.jsonl
\`\`\`
NOTES
