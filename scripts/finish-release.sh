#!/usr/bin/env bash
# Adds the list of dependencies and the checksums to a folder of packages.
#
#   scripts/finish-release.sh <folder> [inventory.json]
#
# The folder holds the four files of scripts/build-packages.sh. It may hold the two files that this
# script writes from an earlier run, and nothing else. Without an inventory, the script makes one,
# which needs cargo, node and the npm packages. With one it runs no code of a dependency: the release
# workflow uses that in the job that may sign.
#
# Exit status: 0 both files written, 1 anything else.
set -euo pipefail
[[ $# -eq 1 || $# -eq 2 ]] || {
  echo "Usage: $0 <folder> [inventory.json]" >&2
  exit 1
}
folder=$(realpath -e -- "$1")
inventory=${2:+$(realpath -e -- "$2")}
cd "$(dirname "${BASH_SOURCE[0]}")/.."

version=$(scripts/check-version.sh)
list=reclaimfs-$version.spdx.json
files=(
  "reclaimfs_${version}_amd64.deb"
  "reclaimfs-$version-1.x86_64.rpm"
  "ReclaimFS-$version-x86_64.AppImage"
  "reclaimfs-$version-x86_64-linux.tar.gz"
)
for file in "${files[@]}"; do
  [[ -f $folder/$file && -s $folder/$file ]] || {
    echo "$folder has no $file" >&2
    exit 1
  }
done
# Everything in the folder ends up in the release, so nothing may be in it by accident.
while IFS= read -r file; do
  case " ${files[*]} $list SHA256SUMS " in
    *" $file "*) ;;
    *)
      echo "$folder has a file that does not belong there: $file" >&2
      exit 1
      ;;
  esac
done < <(find "$folder" -mindepth 1 -printf '%P\n')

if [[ -z $inventory ]]; then
  # shellcheck source=/dev/null
  [[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
  made=$(mktemp)
  trap 'rm -f "$made"' EXIT
  python3 -I scripts/components.py inventory "$folder" "$made"
  inventory=$made
fi
python3 -I scripts/components.py spdx "$inventory" "$folder" "$folder/$list"

cd "$folder"
printf '%s\n' "${files[@]}" "$list" | LC_ALL=C sort | xargs -d '\n' sha256sum -- >SHA256SUMS
sha256sum --check --strict --quiet SHA256SUMS
echo "$folder: $list and SHA256SUMS written"
