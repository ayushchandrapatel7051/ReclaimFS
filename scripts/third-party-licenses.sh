#!/usr/bin/env bash
# Writes the license texts of everything that ends up in the programs: crates, the Rust standard
# library, the npm packages in the UI bundle, the font and SQLite. Needs cargo, node and the npm
# packages of apps/desktop.
#
#   scripts/third-party-licenses.sh <file>
#
# Exit status: 0 written, 1 a license is missing or not allowed, or something could not be read.
set -euo pipefail
[[ $# -eq 1 ]] || {
  echo "Usage: $0 <file>" >&2
  exit 1
}
out=$(realpath -m -- "$1")
cd "$(dirname "${BASH_SOURCE[0]}")/.."
# A fresh rustup install is not on PATH until the next login.
# shellcheck source=/dev/null
[[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
exec python3 -I scripts/components.py licenses "$out"
