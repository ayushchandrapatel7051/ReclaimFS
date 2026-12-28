#!/usr/bin/env bash
# Tries the packages on a system that has nothing else installed. scripts/test-packages.sh runs it in a
# container, first with a network and then without one. It changes the system: never run it on a
# computer that is in use.
#
#   clean-system.sh install <packages> <user>    as root: installs the package and what the tests need
#   clean-system.sh check <packages> <source>    as the user, without a network: uses the programs
#   clean-system.sh remove <packages> <user>     as root: removes the package and looks at what is left
#
# <packages> is a folder made by scripts/build-packages.sh, <source> a copy of the repository with the
# npm packages of apps/desktop in it. Node.js has to be on the PATH for `check`.
#
# Exit status: 0 everything worked, 1 something did not.
set -euo pipefail

id=io.github.ayushchandrapatel7051.reclaimfs

step() { printf '\n--> %s\n' "$*"; }
fail() {
  printf 'FAILED: %s\n' "$*" >&2
  exit 1
}

one() { # <pattern>: the only file that matches
  local found=()
  mapfile -t found < <(compgen -G "$1")
  [[ ${#found[@]} -eq 1 ]] || fail "expected one file $1, found ${#found[@]}"
  printf '%s\n' "${found[0]}"
}

install() { # <packages> <user>
  # shellcheck source=/dev/null
  . /etc/os-release
  step "Install on $PRETTY_NAME"
  case $ID in
    ubuntu | debian)
      local driver
      export DEBIAN_FRONTEND=noninteractive
      apt-get update -q
      # As a person would do it: the package brings everything it needs, or it is broken.
      apt-get install -y -q "$(one "$1/reclaimfs_*_amd64.deb")"
      # The driver has had two names.
      driver=webkitgtk-webdriver
      [[ -n $(apt-cache madison $driver) ]] || driver=webkit2gtk-driver
      apt-get install -y -q --no-install-recommends dbus-daemon desktop-file-utils git man-db xvfb "$driver"
      ;;
    fedora)
      dnf install -y -q "$(one "$1/reclaimfs-*.x86_64.rpm")"
      dnf install -y -q dbus-daemon desktop-file-utils diffutils findutils git-core man-db procps-ng \
        util-linux xorg-x11-server-Xvfb /usr/bin/WebKitWebDriver
      ;;
    *) fail "$ID is not one of the systems that this script knows" ;;
  esac
  id "$2" >/dev/null 2>&1 || useradd --create-home --shell /bin/bash "$2"
}

# A folder with something to find: 8 MiB of packages that a lockfile can bring back, and a hard link.
make_project() { # <folder>
  mkdir -p "$1/web-app/node_modules/lib" "$1/web-app/src"
  echo '{"name":"web-app","dependencies":{"lib":"1.0.0"}}' >"$1/web-app/package.json"
  echo '{"lockfileVersion":3,"packages":{}}' >"$1/web-app/package-lock.json"
  echo '{"packages":{"node_modules/lib":{"version":"1.0.0"}}}' >"$1/web-app/node_modules/.package-lock.json"
  echo '{"name":"lib","version":"1.0.0"}' >"$1/web-app/node_modules/lib/package.json"
  head -c 8M /dev/urandom >"$1/web-app/node_modules/lib/index.js"
  head -c 1M /dev/urandom >"$1/photo"
  ln "$1/photo" "$1/the same photo"
}

check_command() { # <program> <version>
  local folder total expected du=du
  # Ubuntu 26.04 has another program under this name.
  command -v gnudu >/dev/null && du=gnudu
  [[ $("$1" --version) == "reclaimfs $2" ]] || fail "$1 says: $("$1" --version)"
  "$1" volumes >/dev/null
  folder=$HOME/tried-$RANDOM
  make_project "$folder"
  total=$("$1" scan --json "$folder" | grep -oE '"allocatedBytes": *[0-9]+' | head -n 1 | grep -oE '[0-9]+$')
  expected=$("$du" -s --block-size=1 "$folder" | cut -f1)
  [[ $total == "$expected" ]] || fail "the scan says $total bytes and du $expected"
  [[ $("$1" projects "$folder") == *'npm packages'* ]] || fail 'the project was not recognised'
  [[ $("$1" clean "$folder" --dry-run) == *web-app/node_modules* ]] ||
    fail 'nothing to clean up was found'
  [[ -f $folder/web-app/node_modules/lib/index.js ]] || fail 'a dry run removed something'
  rm -r "$folder"
}

check() { # <packages> <source>
  local version interfaces files unpacked
  step 'No network'
  interfaces=$(ls /sys/class/net)
  [[ $interfaces == lo ]] || fail "there are other interfaces than lo: $interfaces"

  version=$(basename "$(one "$1/ReclaimFS-*-x86_64.AppImage")")
  version=${version#ReclaimFS-}
  version=${version%-x86_64.AppImage}

  step 'What the package installed'
  desktop-file-validate "/usr/share/applications/$id.desktop"
  [[ -f /usr/share/metainfo/$id.metainfo.xml ]] || fail 'the description for software centres is missing'
  # Containers and small images leave out documents, so only the package can say whether it has them.
  if command -v dpkg >/dev/null; then files=$(dpkg -L reclaimfs); else files=$(rpm -ql reclaimfs); fi
  [[ $files == */doc/reclaimfs/third-party-licenses.txt* ]] || fail 'the licenses are missing'
  [[ $files == */man1/reclaimfs.1* ]] || fail 'the manual page is missing'

  step 'The installed command'
  check_command /usr/bin/reclaimfs "$version"
  step 'The command on its own'
  unpacked=$(mktemp -d)
  tar -xzf "$(one "$1/reclaimfs-*-x86_64-linux.tar.gz")" -C "$unpacked"
  check_command "$(one "$unpacked/*/reclaimfs")" "$version"
  rm -r "$unpacked"

  step 'The installed app'
  (cd "$2/apps/desktop" && RECLAIMFS_APP=/usr/bin/reclaimfs-desktop npm run test:app)
  step 'The AppImage'
  (
    cd "$2/apps/desktop"
    # The installed app uses the system driver. CI supplies one from the AppImage
    # build for its bundled WebKit, which can speak a different protocol.
    if [[ -d $2/target/appimage-driver ]]; then
      export RECLAIMFS_WEBDRIVER="$2/packaging/appimage-webdriver.sh"
    fi
    # There is no FUSE in a container.
    APPIMAGE_EXTRACT_AND_RUN=1 RECLAIMFS_CLI=/usr/bin/reclaimfs \
      RECLAIMFS_APP=$(one "$1/ReclaimFS-*-x86_64.AppImage") npm run test:app
  )
}

remove() { # <packages> <user>
  local left
  step 'Remove the package'
  if command -v apt-get >/dev/null; then
    apt-get purge -y -q reclaimfs
  else
    dnf remove -y -q reclaimfs
  fi
  left=$(find /usr /etc -name '*reclaimfs*' 2>/dev/null || true)
  [[ -z $left ]] || fail "this is left: $left"
}

case ${1:-} in
  install | remove)
    [[ $# -eq 3 && $EUID -eq 0 ]] || fail "usage, as root: $0 $1 <packages> <user>"
    "$1" "$2" "$3"
    ;;
  check)
    [[ $# -eq 3 && $EUID -ne 0 ]] || fail "usage, not as root: $0 check <packages> <source>"
    check "$2" "$3"
    ;;
  *) fail "usage: $0 install|check|remove …" ;;
esac
