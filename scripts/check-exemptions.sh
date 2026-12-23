#!/usr/bin/env bash
# Fails if anything but the few known places may change a file of the user. The lint
# `disallowed_methods` blocks such calls, and each exemption from it is a hole in that guard. Test code
# may have them: it changes files that it made.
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

# The lint by its name, and the groups that contain it.
lint='disallowed_method|clippy::(all|style)([^_a-z]|$)|(allow|expect)\([[:space:]]*warnings'

problems=()

# Other checkouts inside this one, such as worktrees, are not part of it.
files() { # <find tests...>
  find . -mindepth 1 \( -name target -o -name node_modules -o -name .git -o \
    -type d -exec test -e '{}/.git' \; \) -prune -o \
    -type f \( "$@" \) -print | sed 's|^\./||' | sort
}

# Prints "line: text" for each line with an exemption. Leaves out comments and inline test modules,
# which rustfmt closes with a brace in the first column.
exemptions() { # <file>
  LINT=$lint awk '
    in_tests { if (/^}/) in_tests = 0; next }
    /^#\[cfg\(test\)\]/ { marked = 1; next }
    marked && /^(pub(\([a-z]+\))? )?mod [a-z_]+ \{/ { in_tests = 1; marked = 0; next }
    !/^#\[/ { marked = 0 }
    {
      code = $0
      sub(/\/\/.*/, "", code)
      if (code ~ ENVIRON["LINT"]) printf "%d: %s\n", NR, $0
    }
  ' "$1"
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
declare -A found=()
rust=$(files -name '*.rs') || exit 1
[[ -n $rust ]] || {
  echo "There are no Rust files in $PWD, so nothing was checked." >&2
  exit 1
}
while IFS= read -r file; do
  is_test_code "$file" && continue
  lines=$(exemptions "$file") || exit 1
  [[ -z $lines ]] || found[$file]=$lines
done <<<"$rust"

printf 'Exemptions from the guard against changing files, outside of tests:\n'
for entry in "${known[@]}"; do
  read -r file allowed <<<"$entry"
  count=0
  [[ -z ${found[$file]:-} ]] || count=$(wc -l <<<"${found[$file]}")
  printf '  %-48s %d of %d\n' "$file" "$count" "$allowed"
  [[ $count -eq $allowed ]] || problems+=("$file has $count, expected $allowed:"$'\n'"${found[$file]:-}")
  unset "found[$file]"
done
for file in "${!found[@]}"; do
  problems+=("$file may not have any:"$'\n'"${found[$file]}")
done

# --- Other ways to switch the lint off ---
for file in $(files -name Cargo.toml); do
  if [[ $file == Cargo.toml ]]; then
    grep -qx 'disallowed_methods = "deny"' "$file" ||
      problems+=("$file no longer says: disallowed_methods = \"deny\"")
    lines=$(grep -nE '^(all|style|warnings|disallowed_methods?)[[:space:]]*=.*(allow|warn)' "$file")
  else
    lines=$(grep -nE 'disallowed_method|^\[lints\.' "$file")
    grep -A1 -x '\[lints\]' "$file" | grep -qx 'workspace = true' ||
      problems+=("$file does not take the lints of the workspace: add [lints] with workspace = true")
  fi
  [[ -z $lines ]] || problems+=("$file changes the lint:"$'\n'"$lines")
done
for file in $(files -name clippy.toml -o -name .clippy.toml); do
  [[ $file == clippy.toml ]] || problems+=("$file replaces the list in clippy.toml for a part: remove it")
done
[[ -f clippy.toml ]] || problems+=('clippy.toml, the list of blocked calls, is missing')
switches="(-A|--allow)[[:space:]=]*(clippy|warnings|disallowed)|cap-lints|CLIPPY_CONF_DIR|disallowed_method"
for file in $(files -path './.github/*' -o -path './.githooks/*' -o -path './scripts/*' \
  -o -path '*/.cargo/*' -o -name package.json); do
  [[ $file != scripts/check-exemptions.sh ]] || continue
  lines=$(grep -nE -- "$switches" "$file")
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
