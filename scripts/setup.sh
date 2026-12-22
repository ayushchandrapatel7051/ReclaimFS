#!/usr/bin/env bash
# Prepares this clone: enables the git hooks, installs the npm packages and lists what this machine is
# still missing, with the command to install it. It never installs system packages and never calls sudo.
# Running it again is safe.
#
# Exit status: 0 ready, 1 something is missing or failed.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1
# A fresh rustup install is not on PATH until the next login.
# shellcheck source=/dev/null
[[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"

have() { command -v "$1" >/dev/null 2>&1; }

ready=true
missing() { # <what> <how to get it>
  ready=false
  printf '\nMissing: %s\n    %s\n' "$1" "$2"
}

# --- Git hooks, for this clone only ---
# Looks for .git right here. Inside another repository, git would find that one and change its hooks.
if [[ -e .git ]] && have git; then
  previous=$(git config --get core.hooksPath)
  git config --local core.hooksPath .githooks || exit 1
  echo 'Git hooks: enabled for this clone (.githooks).'
  if [[ -n $previous && $previous != .githooks ]]; then
    echo "    This clone used the hooks in $previous before. Those no longer run here."
  fi
else
  echo 'Git hooks: skipped, this is not a git clone.'
fi

# --- Rust ---
if ! have rustup; then
  missing 'rustup, which installs the Rust version from rust-toolchain.toml' 'https://rustup.rs'
fi

# --- npm packages ---
if ! have npm; then
  missing 'Node.js with npm (the supported versions are in apps/desktop/package.json)' 'https://nodejs.org'
elif (cd apps/desktop && npm ci); then
  echo 'npm packages: installed.'
else
  missing 'the npm packages, because npm ci failed' 'Read the npm error above, then run scripts/setup.sh again.'
fi

# --- System packages ---
if have dpkg-query; then
  packages=()
  while read -r package; do
    status=$(dpkg-query --show --showformat='${db:Status-Status}' "$package" 2>/dev/null)
    [[ $status == installed ]] || packages+=("$package")
  done <scripts/apt-packages.txt
  if [[ ${#packages[@]} -gt 0 ]]; then
    missing 'system packages (the core and the CLI need only build-essential)' \
      "sudo apt install ${packages[*]}"
  fi
elif ! have pkg-config || ! pkg-config --exists webkit2gtk-4.1; then
  missing 'the WebKitGTK 4.1 headers, which only the desktop app needs' \
    'https://v2.tauri.app/start/prerequisites/#linux'
fi

# --- Optional ---
if [[ ! -x /opt/google/chrome/chrome ]]; then
  printf '\nOptional: Google Chrome runs the UI flow tests. CI runs them either way.\n    %s\n' \
    'https://www.google.com/chrome/'
fi
if ! have bwrap; then
  printf '\nOptional: bubblewrap runs the tests that mount filesystems. CI runs them either way.\n    %s\n' \
    'sudo apt install bubblewrap'
fi
if have cargo && ! cargo deny --version >/dev/null 2>&1; then
  printf '\nOptional: cargo-deny checks dependencies locally. CI runs it either way.\n    %s\n' \
    'cargo install --locked cargo-deny'
fi

echo
if $ready; then
  echo 'Ready. Check your changes with scripts/check.sh.'
else
  echo 'Install what is listed above, then run scripts/setup.sh again.'
  exit 1
fi
