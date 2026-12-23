#!/usr/bin/env bash
# Runs a command as a normal user with the right to mount, in a mount namespace of its own: what it
# mounts is seen by nobody else and is gone when it ends. For the tests that mount something while they
# run, which bwrap does not allow where AppArmor limits it.
#
#   scripts/with-mount-rights.sh <command...>
#
# Start it as a normal user: it asks sudo. Started as root, it runs the command as the user in
# SUDO_USER, or else in RECLAIMFS_TEST_USER.
#
# Exit status: that of the command, or 1 if it could not be run.
set -uo pipefail

fail() {
  printf '%s\n' "$@" >&2
  exit 1
}

[[ $# -gt 0 ]] || fail 'Usage: scripts/with-mount-rights.sh <command...>'

as_root=()
if [[ $(id -u) -eq 0 ]]; then
  user=${SUDO_USER:-}
  [[ -n $user && $user != root ]] || user=${RECLAIMFS_TEST_USER:-}
  [[ -n $user ]] || fail 'Set RECLAIMFS_TEST_USER to the normal user that should run the command.'
else
  user=$(id -un)
  as_root=(sudo)
fi
uid=$(id -u "$user") || fail "There is no user $user."
[[ $uid -ne 0 ]] || fail "$user is root. The command never runs as root."
gid=$(id -g "$user") || fail "There is no group for $user."
home=$(getent passwd "$user" | cut -d: -f6)
[[ -n $home ]] || fail "There is no home directory for $user."

exec "${as_root[@]}" unshare --mount --propagation private -- \
  setpriv --reuid="$uid" --regid="$gid" --init-groups \
  --inh-caps=+sys_admin --ambient-caps=+sys_admin -- \
  env HOME="$home" USER="$user" LOGNAME="$user" PATH="$PATH" "$@"
