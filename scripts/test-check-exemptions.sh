#!/usr/bin/env bash
# Tests scripts/check-exemptions.sh on a copy of the repository, with one way around it at a time.
#
#   scripts/test-check-exemptions.sh
#
# Exit status: 0 every way is noticed, 1 one is not, 2 the copy could not be made.
set -uo pipefail

root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
check=$root/scripts/check-exemptions.sh
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Only what the checker looks at. Files that are new and not yet added count too.
mkdir "$work/clean"
(
  cd "$root" || exit 2
  git ls-files -co --exclude-standard -z -- '*.rs' '*Cargo.toml' clippy.toml .gitignore .github .githooks scripts |
    while IFS= read -r -d '' file; do
      [[ ! -f $file ]] || cp --parents -- "$file" "$work/clean" || exit 2
    done
) || exit 2

ran=0
failed=0
copy=$work/copy
member=crates/reclaimfs-core

result() { # <accept|reject> <label>, of the copy as it is now
  local status wanted=0
  [[ $1 == reject ]] && wanted=1
  "$check" "$copy" >"$work/log" 2>&1
  status=$?
  ran=$((ran + 1))
  [[ $status -eq $wanted ]] && return
  failed=$((failed + 1))
  echo "FAILED: should $1 (exit $wanted, got $status): $2"
  sed 's/^/    /' "$work/log"
}

fresh() {
  rm -rf "$copy"
  cp -R "$work/clean" "$copy"
}

add() { # <file> <line...>, adds lines to a file of the copy
  local file=$copy/$1
  shift
  mkdir -p "$(dirname "$file")"
  printf '%s\n' "$@" >>"$file"
}

exemption='#[allow(clippy::disallowed_methods)]'

fresh
result accept 'the repository as it is'

fresh
add $member/src/lib.rs "$exemption" 'fn gone() {}'
result reject 'an exemption'

fresh
add $member/src/lib.rs '#[cfg(test)]' 'mod x {}' "$exemption" 'fn gone() {' '}'
result reject 'after an empty test module on one line'

fresh
add $member/src/lib.rs '#[cfg(test)] mod x {}' "$exemption" 'fn gone() {' '}'
result reject 'after a test module with its mark on the same line'

fresh
add $member/src/lib.rs '#[cfg(test)]' 'mod x {' "    $exemption" '    fn gone() {}' '}'
result accept 'in a test module'

fresh
add $member/src/target/gone.rs "$exemption" 'fn gone() {}'
result reject 'in a source folder that is called target'

# Cargo marks what it builds, and so can anybody.
fresh
add $member/src/target/CACHEDIR.TAG 'Signature: 8a477f597d28d172789f06886806bc55'
add $member/src/target/gone.rs "$exemption" 'fn gone() {}'
result reject 'in a source folder called target that has the tag of Cargo'

fresh
add target/debug/out/gone.rs "$exemption" 'fn gone() {}'
result accept 'in what Cargo built at the top'

fresh
git init -q "$copy"
add apps/desktop/src-tauri/target/out/gone.rs "$exemption" 'fn gone() {}'
result accept 'in a target folder that Git ignores'

for path in x.txt x.r xrs 'a//b.txt'; do
  fresh
  add $member/src/lib.rs "#[path = \"$path\"]" 'mod x;'
  result reject "a module from $path"
done

fresh
add $member/src/lib.rs 'include!("x.txt");'
result reject 'code that is included'

for line in '"all" = { level = "allow" }' "'all' = \"allow\"" 'clippy.all = "allow"' \
  'style.level = "warn"' '"disallowed_methods" = "allow"'; do
  fresh
  sed -i "/^\[workspace.lints.clippy\]/a $line" "$copy/Cargo.toml"
  result reject "in Cargo.toml: $line"
done

fresh
add Cargo.toml '[workspace.lints.clippy."all"]' 'level = "allow"'
result reject 'a table for a group in Cargo.toml'

fresh
sed -i '0,/path = "std::fs::remove_file"/{/path = "std::fs::remove_file"/d}' "$copy/clippy.toml"
result reject 'a line deleted from clippy.toml'

fresh
sed -i 's/^\( *\){ path = "std::fs::remove_file"/\1# { path = "std::fs::remove_file"/' "$copy/clippy.toml"
result reject 'a line of clippy.toml made a comment'

fresh
sed -i 's|path = "std::fs::remove_file"|path = "std::fs::remove_fil"|' "$copy/clippy.toml"
result reject 'a path in clippy.toml that is changed'

for line in 'use std::process::{self, Command as Run};' 'use std::process::Command as Run;' \
  'type Run = std::process::Command;'; do
  fresh
  add $member/src/lib.rs "$line"
  result reject "another name for programs: $line"
done

fresh
add $member/src/lib.rs 'use std::process::{' '    self, Command as Run,' '};'
result reject 'another name for programs, over several lines'

for flags in '["-A", "clippy::all"]' '["-Aclippy::all"]' '"-A clippy::all"' '["--allow=warnings"]' \
  '["-W", "clippy::disallowed_methods"]'; do
  fresh
  add .cargo/config.toml '[build]' "rustflags = $flags"
  result reject "rustflags = $flags"
done

fresh
add .cargo/config.toml '[build]' 'rustflags = [' '  "-A",' '  "clippy::all",' ']'
result reject 'rustflags over several lines'

fresh
add .cargo/config.toml '[build]' 'rustflags = ["-D", "warnings"]'
result accept 'rustflags that are strict'

fresh
add $member/src/lib.rs 'fn run() { std::process::Command::new("rm"); }'
result reject 'a new place that starts a program'

fresh
add $member/src/detect/git.rs 'fn run() { Command::new("rm"); }'
result reject 'a second program in a listed file'

echo "$((ran - failed)) of $ran exemption checks passed."
[[ $failed -eq 0 ]]
