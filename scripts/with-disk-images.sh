#!/usr/bin/env bash
# Runs a command with an empty ext4, XFS and Btrfs filesystem to write to. Each one is made in an image
# file in a new temporary directory, and RECLAIMFS_DISK_IMAGES names the directory with the folders
# ext4, xfs and btrfs where they are mounted. Everything is removed again afterwards.
#
#   scripts/with-disk-images.sh <command...>
#
# Start it as a normal user: only mounting and unmounting use sudo, and the command runs as you. Started
# as root, it runs the command as the user in SUDO_USER, or else in RECLAIMFS_TEST_USER.
#
# Exit status: that of the command, or 1 if it could not be run.
set -uo pipefail

fail() {
  printf '%s\n' "$@" >&2
  exit 1
}

[[ $# -gt 0 ]] || fail 'Usage: scripts/with-disk-images.sh <command...>'

# Where mkfs is, which is not on the PATH of every user.
tools=$PATH:/usr/sbin:/sbin
packages=()
for entry in ext4:e2fsprogs xfs:xfsprogs btrfs:btrfs-progs; do
  PATH=$tools command -v "mkfs.${entry%:*}" >/dev/null || packages+=("${entry#*:}")
done
[[ ${#packages[@]} -eq 0 ]] ||
  fail 'Some programs that make filesystems are missing. Install them first:' \
    "    sudo apt install ${packages[*]}"

# --- Who runs the command ---
# Never root: tests rely on folders that cannot be read, and root reads them all.
if [[ $(id -u) -eq 0 ]]; then
  is_root=true
  user=${SUDO_USER:-}
  [[ -n $user && $user != root ]] || user=${RECLAIMFS_TEST_USER:-}
  [[ -n $user ]] ||
    fail 'Set RECLAIMFS_TEST_USER to the normal user that should run the command. It never runs as root.'
  uid=$(id -u "$user") || fail "There is no user $user."
  [[ $uid -ne 0 ]] || fail "$user is root. The command never runs as root."
else
  is_root=false
  user=$(id -un)
  uid=$(id -u)
  command -v sudo >/dev/null || fail 'This needs sudo to mount filesystems.'
fi
gid=$(id -g "$user") || fail "There is no group for $user."

as_root() {
  if $is_root; then "$@"; else sudo "$@"; fi
}

# --- Removing everything again ---
work=
cleanup() {
  [[ -n $work ]] || return 0
  # A second Ctrl+C must not leave filesystems mounted.
  trap '' HUP INT TERM
  local type directory left=false
  for type in ext4 xfs btrfs; do
    directory=$work/mounted/$type
    [[ -d $directory ]] || continue
    if mountpoint -q "$directory" && ! as_root umount "$directory"; then
      left=true
      printf 'Could not unmount %s. Unmount it with: sudo umount %q\n' "$type" "$directory" >&2
      continue
    fi
    rmdir "$directory"
    rm -f "$work/$type.img"
  done
  if $left; then
    printf 'Then remove %s\n' "$work" >&2
  else
    rmdir "$work/mounted" "$work"
  fi
}
trap cleanup EXIT
trap 'exit 129' HUP
trap 'exit 130' INT
trap 'exit 143' TERM

work=$(mktemp -d "${TMPDIR:-/tmp}/reclaimfs-disks.XXXXXXXX") || fail 'Could not create a temporary directory.'
work=$(cd "$work" && pwd) || exit 1
mkdir "$work/mounted" || exit 1
# The user has to get through the directory that root created.
if $is_root; then chmod 755 "$work" "$work/mounted" || exit 1; fi

echo "Making three filesystems in $work."
if ! $is_root; then
  echo 'As root, through sudo, this mounts them there, gives them to you and unmounts them afterwards.'
  echo 'Nothing else runs as root.'
fi

# The files are sparse: they take only the space that is written. XFS needs at least 300 MB.
for entry in ext4:1G xfs:1G btrfs:1G; do
  type=${entry%:*}
  image=$work/$type.img
  directory=$work/mounted/$type
  options=(-q)
  # One test makes 100,000 files, more than ext4 has room for by default in an image of this size.
  [[ $type != ext4 ]] || options+=(-F -N 200000)
  [[ $type != xfs ]] || options+=(-m reflink=1)
  mkdir "$directory" || exit 1
  truncate -s "${entry#*:}" "$image" || fail "Could not create the image for $type."
  PATH=$tools "mkfs.$type" "${options[@]}" "$image" >/dev/null || fail "Could not make the $type filesystem."
  as_root mount -t "$type" -o loop,nosuid,nodev "$image" "$directory" || fail "Could not mount $type."
  as_root chown "$uid:$gid" "$directory" || fail "Could not hand $type over to $user."
done

# --- The command ---
if $is_root; then
  home=$(getent passwd "$user" | cut -d: -f6)
  [[ -n $home ]] || fail "There is no home directory for $user."
  # Without the settings of root, and with the Rust of the user.
  runuser -u "$user" -- env -u CARGO_HOME -u RUSTUP_HOME HOME="$home" USER="$user" LOGNAME="$user" \
    PATH="$home/.cargo/bin:$PATH" RECLAIMFS_DISK_IMAGES="$work/mounted" "$@"
else
  RECLAIMFS_DISK_IMAGES=$work/mounted "$@"
fi
exit $?
