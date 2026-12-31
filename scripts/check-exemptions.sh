#!/usr/bin/env bash
# Fails if anything but the few known places may change a file of the user. The lint
# `disallowed_methods` blocks such calls, and each exemption from it is a hole in that guard. Test code
# may have them: it changes files that it made. A program that is started could change files too, so
# the places that start one are listed as well, and the blocked calls in clippy.toml have a checksum.
#
#   scripts/check-exemptions.sh [directory]    the repository, or a copy of it
#
# Exit status: 0 only the known exemptions, 1 anything else or if it could not look.
set -uo pipefail
cd "${1:-$(dirname "${BASH_SOURCE[0]}")/..}" || exit 1

# File and number of lines that name the lint there, outside of test code.
known=(
  'crates/reclaimfs-cleanup/src/act.rs 1'     # every call that changes something
  'crates/reclaimfs-cleanup/src/handles.rs 2' # two functions that open only to read
  'crates/reclaimfs-core/src/settings.rs 1'   # saves the settings of ReclaimFS
  'crates/reclaimfs-core/src/store/database.rs 1' # opens the database of ReclaimFS
)

# File and number of lines that start a program there, outside of test code.
programs=(
  'crates/reclaimfs-core/src/detect/git.rs 1' # asks the installed Git, and only reads
  'apps/desktop/src-tauri/src/renderer.rs 2' # CommandExt and Command::new, only to re-exec itself
)

# The checksum of the paths that clippy.toml blocks. A line that gets lost or changed there opens the
# guard without a word.
blocked=85f9675d1466c3d8

# The lint by its name, and the groups that contain it.
lint='disallowed_method|clippy::(all|style)([^_a-z]|$)|(allow|expect)\([[:space:]]*warnings'

problems=()

# Code that is not in a file called *.rs would not be looked at.
hidden='include!|#!?\[[^]]*path[[:space:]]*=[[:space:]]*"([^"]*([^s"]|[^r"]s|[^."]rs))?"'
# A call, another name for the type, and the trait that runs one in place of this program.
starts='Command::new|Command as |=[[:space:]]*(::)?(std::)?process::Command|CommandExt'

# Other checkouts inside this one, such as worktrees, are not part of it. Neither is what Cargo built:
# the target folder at the top, or one that Git ignores. A source folder can be called target too.
files() { # <find tests...>
  find . -mindepth 1 \( -path ./target -o -name node_modules -o -name .git -o \
    -type d -name target -exec env -u GIT_DIR -u GIT_WORK_TREE \
    git -c core.excludesFile=/dev/null check-ignore -q '{}' \; -o \
    -type d -exec test -e '{}/.git' \; \) -prune -o \
    -type f \( "$@" \) -print | sed 's|^\./||' | sort
}

# Prints "line: text" for each line that matches. Leaves out comments and inline test modules, which
# rustfmt opens with a brace at the end of a line and closes with one in the first column.
matches() { # <pattern> <file>
  PATTERN=$1 awk '
    in_tests { if (/^}/) in_tests = 0; next }
    /^#\[cfg\(test\)\]$/ { marked = 1; next }
    marked && /^(pub(\([a-z]+\))? )?mod [a-z_]+ \{$/ { in_tests = 1; marked = 0; next }
    !/^#\[/ { marked = 0 }
    {
      code = $0
      sub(/\/\/.*/, "", code)
      # A path in an attribute can hold two slashes.
      if ($0 ~ /^[[:space:]]*#!?\[/) code = $0
      if (code ~ ENVIRON["PATTERN"]) printf "%d: %s\n", NR, $0
    }
  ' "$2"
}

# Whether a file is test code as a whole: in a folder of tests, or a module `tests` or `testing` that
# only a test build declares, or a part of such a module.
is_test_code() { # <file>
  local name directory parent
  if [[ $1 == */tests/*.rs ]]; then
    [[ $1 != */src/* ]] && return 0
    # `store/tests/journal.rs` belongs to `store/tests.rs`.
    parent=${1%/tests/*}/tests.rs
    [[ -f $parent ]] && is_test_code "$parent"
    return
  fi
  name=$(basename "$1" .rs)
  [[ $name == tests || $name == testing ]] || return 1
  directory=$(dirname "$1")
  for parent in "$directory.rs" "$directory/mod.rs" "$directory/lib.rs" "$directory/main.rs"; do
    [[ -f $parent ]] || continue
    awk -v name="$name" '
      /^[[:space:]]*#\[cfg\(test\)\]/ { marked = 1; next }
      $0 ~ "^[[:space:]]*(pub(\\([a-z]+\\))? )?mod " name ";" { declared = 1; if (!marked) open = 1 }
      !/^[[:space:]]*#\[/ { marked = 0 }
      END { exit !(declared && !open) }
    ' "$parent" && return 0
  done
  return 1
}

# --- Rust files ---
rust=$(files -name '*.rs') || exit 1
[[ -n $rust ]] || {
  echo "There are no Rust files in $PWD, so nothing was checked." >&2
  exit 1
}
sources=()
while IFS= read -r file; do
  is_test_code "$file" || sources+=("$file")
done <<<"$rust"

# Compares the lines that match a pattern with a list of "file number".
compare() { # <heading> <pattern> <list entries...>
  local heading=$1 pattern=$2 file lines entry allowed count
  shift 2
  local -A found=()
  for file in "${sources[@]}"; do
    lines=$(matches "$pattern" "$file") || exit 1
    [[ -z $lines ]] || found[$file]=$lines
  done
  printf '%s, outside of tests:\n' "$heading"
  for entry in "$@"; do
    read -r file allowed <<<"$entry"
    count=0
    [[ -z ${found[$file]:-} ]] || count=$(wc -l <<<"${found[$file]}")
    printf '  %-48s %d of %d\n' "$file" "$count" "$allowed"
    [[ $count -eq $allowed ]] ||
      problems+=("$heading: $file has $count, expected $allowed:"$'\n'"${found[$file]:-}")
    unset "found[$file]"
  done
  for file in "${!found[@]}"; do
    problems+=("$heading: $file may not have any:"$'\n'"${found[$file]}")
  done
}

compare 'Exemptions from the guard against changing files' "$lint" "${known[@]}"
compare 'Places that start a program' "$starts" "${programs[@]}"
for file in "${sources[@]}"; do
  lines=$(matches "$hidden" "$file") || exit 1
  [[ -z $lines ]] || problems+=("$file takes code from a file that is not checked:"$'\n'"$lines")
done

# --- Other ways to switch the lint off ---
for file in $(files -name Cargo.toml); do
  if [[ $file == Cargo.toml ]]; then
    grep -qx 'disallowed_methods = "deny"' "$file" ||
      problems+=("$file no longer says: disallowed_methods = \"deny\"")
    # A name can be quoted, written with its tool in front, or be a table of its own.
    name="[\"']?(all|style|warnings|disallowed_methods?)[\"']?"
    lines=$(grep -nE "^[[:space:]]*([\"']?(clippy|rust)[\"']?\.)?${name}[[:space:]]*(=|\.).*(allow|warn)|^\[.*lints.*\.${name}\]" "$file")
  else
    lines=$(grep -nE 'disallowed_method|^\[lints\.' "$file")
    grep -qx 'workspace = true' < <(grep -A1 -x '\[lints\]' "$file") ||
      problems+=("$file does not take the lints of the workspace: add [lints] with workspace = true")
  fi
  [[ -z $lines ]] || problems+=("$file changes the lint:"$'\n'"$lines")
done
for file in $(files -name clippy.toml -o -name .clippy.toml); do
  [[ $file == clippy.toml ]] || problems+=("$file replaces the list in clippy.toml for a part: remove it")
done
if [[ -f clippy.toml ]]; then
  sum=$(grep -oE '^[[:space:]]*\{ path = "[^"]*"' clippy.toml | awk '{ print $NF }' | LC_ALL=C sort |
    sha256sum | cut -c1-16)
  [[ $sum == "$blocked" ]] ||
    problems+=("The paths that clippy.toml blocks have changed: their checksum is $sum, not $blocked. If that is meant, change it here.")
else
  problems+=('clippy.toml, the list of blocked calls, is missing')
fi
switches="(-A|--allow)[[:space:]=\"',]*(clippy|warnings|disallowed)|cap-lints|CLIPPY_CONF_DIR|disallowed_method"
for file in $(files -path './.github/*' -o -path './.githooks/*' -o -path './scripts/*' \
  -o -path '*/.cargo/*' -o -name package.json); do
  [[ $file != scripts/check-exemptions.sh && $file != scripts/test-check-exemptions.sh ]] || continue
  lines=$(grep -nE -- "$switches" "$file")
  # A list in a configuration of Cargo can have the flag and the lint on two lines, so no flag that
  # lowers a lint belongs there at all.
  [[ $file != *.cargo/* ]] ||
    lines+=$(grep -nE -- "(^|[[:space:]\"'=,[])(-A|-W|--allow|--warn)([[:space:]\"'=,]|clippy|warnings|disallowed|\$)" "$file")
  [[ -z $lines ]] || problems+=("$file switches lints off:"$'\n'"$lines")
done

if [[ ${#problems[@]} -gt 0 ]]; then
  printf '\n%s\n' "${problems[@]}" >&2
  cat >&2 <<'MESSAGE'

Only reclaimfs-cleanup changes files of the user, and only in its module act (rule S1 in
docs/SAFETY.md). Remove the exemption. If a call that changes something is needed, add it to
crates/reclaimfs-cleanup/src/act.rs. A test may have an exemption in a module marked #[cfg(test)] or
in a folder of tests. If a new place is really needed, say why in the pull request and add it to the
list in scripts/check-exemptions.sh.
MESSAGE
  exit 1
fi
