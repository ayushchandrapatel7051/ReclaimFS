#!/usr/bin/env bash
# Runs the checks CI runs. CI calls this same script, so the two cannot drift apart.
#
#   scripts/check.sh                 every group
#   scripts/check.sh rust desktop    only these groups: rust, desktop, deny, commits
#
# Exit status: 0 everything ran and passed, 1 something failed, 2 nothing failed but something was
# skipped. A skipped check is not a pass, so CI fails on it too.
set -uo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.." || exit 1
# A fresh rustup install is not on PATH until the next login.
# shellcheck source=/dev/null
[[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"

passed=0
failed=()
skipped=()

have() { command -v "$1" >/dev/null 2>&1; }

run() { # <label> <command...>
  local label=$1
  shift
  printf '\n==> %s\n    %s\n' "$label" "$*"
  if "$@"; then
    passed=$((passed + 1))
  else
    failed+=("$label")
    echo "FAILED: $label"
  fi
}

skip() { # <label> <reason>
  skipped+=("$1 ($2)")
  printf '\n==> %s\n    SKIPPED: %s\n' "$1" "$2"
}

check_rust() {
  run 'Lint exemptions' scripts/check-exemptions.sh
  run 'Lint exemption checker tests' scripts/test-check-exemptions.sh
  if ! have cargo; then
    skip 'Rust checks' 'cargo is not installed, run scripts/setup.sh'
    return
  fi
  run 'Cargo.lock is up to date' cargo update --workspace --locked
  run 'Rust formatting' cargo fmt --all --check
  run 'Clippy, core and CLI' cargo clippy --all-targets -- -D warnings
  run 'Rust tests' cargo test
  if have bwrap; then
    run 'Mount tests' cargo test -p reclaimfs-cli -p reclaimfs-cleanup --test mounts -- --ignored
    run 'Container tests' cargo test -p reclaimfs-core --lib detect::in_use -- --ignored
  else
    skip 'Mount tests' 'bwrap is not installed: sudo apt install bubblewrap'
  fi
}

check_desktop() {
  local app=apps/desktop
  if ! have npm; then
    skip 'Desktop UI checks' 'npm is not installed, run scripts/setup.sh'
  elif [[ ! -d $app/node_modules ]]; then
    skip 'Desktop UI checks' 'the npm packages are not installed, run scripts/setup.sh'
  else
    run 'ESLint' npm --prefix "$app" run lint
    run 'Prettier' npm --prefix "$app" run format:check
    run 'TypeScript' npm --prefix "$app" run typecheck
    run 'UI tests' npm --prefix "$app" test
    run 'UI build' npm --prefix "$app" run build
    # Where Playwright looks for Chrome. It does not search the PATH.
    if [[ -x /opt/google/chrome/chrome ]]; then
      run 'UI flow tests' npm --prefix "$app" run test:e2e
    else
      skip 'UI flow tests' 'Google Chrome is not installed: https://www.google.com/chrome/'
    fi
  fi

  # The desktop crate embeds the built UI, so it comes last.
  if ! have cargo; then
    skip 'Rust checks, desktop' 'cargo is not installed, run scripts/setup.sh'
  elif ! have pkg-config || ! pkg-config --exists webkit2gtk-4.1; then
    skip 'Rust checks, desktop' 'the WebKitGTK headers are not installed, run scripts/setup.sh'
  elif [[ ! -d $app/dist ]]; then
    skip 'Rust checks, desktop' 'the UI has not been built'
  else
    run 'Clippy, desktop' cargo clippy -p reclaimfs-desktop --all-targets -- -D warnings
    run 'Desktop tests' cargo test -p reclaimfs-desktop
  fi
}

check_deny() {
  if ! have cargo || ! cargo deny --version >/dev/null 2>&1; then
    skip 'Dependency policy' 'cargo-deny is not installed: cargo install --locked cargo-deny'
  else
    run 'Dependency policy' cargo deny check
  fi
}

check_commits() {
  run 'Attribution checker tests' scripts/test-check-attribution.sh

  # CI names the commits under review. Locally they are the ones origin does not have yet.
  local range=("${COMMIT_HEAD:-HEAD}")
  if [[ -z ${COMMIT_HEAD:-} ]]; then
    range+=(--not --remotes=origin)
  elif git cat-file -e "${COMMIT_BASE:-}^{commit}" 2>/dev/null; then
    range+=(--not "$COMMIT_BASE")
  fi # Without a usable base, after a first push or a force push, every commit is checked.
  if git rev-parse --verify --quiet "${range[0]}^{commit}" >/dev/null; then
    run 'Commit attribution' scripts/check-attribution.sh range "${range[@]}"
  else
    skip 'Commit attribution' 'there are no commits yet'
  fi
}

groups=("$@")
[[ $# -gt 0 ]] || groups=(rust desktop deny commits)
for group in "${groups[@]}"; do
  case $group in
    rust | desktop | deny | commits) ;;
    *)
      echo "Unknown group '$group'. Use rust, desktop, deny or commits." >&2
      exit 1
      ;;
  esac
done
for group in "${groups[@]}"; do "check_$group"; done

printf '\n%d passed, %d failed, %d skipped\n' "$passed" "${#failed[@]}" "${#skipped[@]}"
if [[ ${#failed[@]} -gt 0 ]]; then printf '  failed:  %s\n' "${failed[@]}"; fi
if [[ ${#skipped[@]} -gt 0 ]]; then printf '  skipped: %s\n' "${skipped[@]}"; fi
if [[ ${#failed[@]} -gt 0 ]]; then exit 1; fi
if [[ ${#skipped[@]} -gt 0 ]]; then
  echo 'Not everything ran, so this does not count as a pass.'
  exit 2
fi
