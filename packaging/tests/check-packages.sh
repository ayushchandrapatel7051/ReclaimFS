#!/usr/bin/env bash
# Looks into the four files that build-packages.sh made: names, metadata, contents and the order of
# versions. It installs nothing and starts none of the programs.
#
#   packaging/tests/check-packages.sh [folder]    target/packages by default
#
# Needs dpkg-deb, rpm and unsquashfs. desktop-file-validate and appstreamcli are used if they are
# there, and their absence is said.
#
# Exit status: 0 everything is as it should be, 1 something is not.
set -euo pipefail
folder=$(realpath -- "${1:-$(dirname "${BASH_SOURCE[0]}")/../../target/packages}")
id=io.github.ayushchandrapatel7051.reclaimfs
temporary=$(mktemp -d)
trap 'rm -rf "$temporary"' EXIT

problems=0
problem() {
  echo "check-packages: $*" >&2
  problems=$((problems + 1))
}

shopt -s nullglob
debs=("$folder"/reclaimfs_*_amd64.deb)
[[ ${#debs[@]} -eq 1 ]] || {
  echo "check-packages: expected one .deb in $folder" >&2
  exit 1
}
version=${debs[0]##*/reclaimfs_}
version=${version%_amd64.deb}
package_version=${version/-/\~}
rpm_file=$folder/reclaimfs-$version-1.x86_64.rpm
appimage=$folder/ReclaimFS-$version-x86_64.AppImage
archive=$folder/reclaimfs-$version-x86_64-linux.tar.gz
for file in "$rpm_file" "$appimage" "$archive"; do
  [[ -f $file ]] || {
    echo "check-packages: ${file##*/} is missing" >&2
    exit 1
  }
done

# A candidate has to sort before its release.
if [[ $version == *-* ]]; then
  dpkg --compare-versions "$package_version" lt "${version%%-*}" ||
    problem "$package_version does not sort before ${version%%-*}"
fi

# has <list of paths> <package> <path...>
has() {
  local list=$1 package=$2 path
  shift 2
  for path in "$@"; do
    grep -Fx -- "$path" "$list" >/dev/null || problem "$package lacks $path"
  done
}
common=(
  "usr/bin/reclaimfs-desktop"
  "usr/share/applications/$id.desktop"
  "usr/share/metainfo/$id.metainfo.xml"
  "usr/share/icons/hicolor/128x128/apps/$id.png"
  "usr/share/icons/hicolor/scalable/apps/$id.svg"
  "usr/share/man/man1/reclaimfs.1.gz"
  "usr/share/man/man1/reclaimfs-desktop.1.gz"
  "usr/share/doc/reclaimfs/LICENSE-MIT"
  "usr/share/doc/reclaimfs/LICENSE-APACHE"
)
installed=(
  "${common[@]}" usr/bin/reclaimfs
  usr/share/bash-completion/completions/reclaimfs
  usr/share/fish/vendor_completions.d/reclaimfs.fish
)
[[ ! -f $(dirname "${BASH_SOURCE[0]}")/../../scripts/third-party-licenses.sh ]] ||
  installed+=(usr/share/doc/reclaimfs/third-party-licenses.txt)

# --- Debian ---
field() { dpkg-deb --field "${debs[0]}" "$1"; }
[[ $(field Package) == reclaimfs ]] || problem "the .deb is called $(field Package)"
[[ $(field Version) == "$package_version" ]] || problem "the .deb has version $(field Version)"
[[ $(field Section) == utils ]] || problem 'the .deb is not in the section utils'
[[ $(field Recommends) == git ]] || problem 'the .deb does not recommend git'
dpkg-deb --fsys-tarfile "${debs[0]}" | tar -t | sed 's|^\./||' >"$temporary/deb"
has "$temporary/deb" 'the .deb' "${installed[@]}" usr/share/zsh/vendor-completions/_reclaimfs \
  usr/share/doc/reclaimfs/copyright usr/share/doc/reclaimfs/changelog.gz
! grep -i gstreamer "$temporary/deb" >/dev/null || problem 'the .deb carries a GStreamer plugin'
dpkg-deb --extract "${debs[0]}" "$temporary/root"
if command -v desktop-file-validate >/dev/null; then
  desktop-file-validate --no-hints "$temporary/root/usr/share/applications/$id.desktop" ||
    problem 'the desktop file is not valid'
else
  echo 'desktop-file-validate is not there: the desktop file was not checked'
fi
if command -v appstreamcli >/dev/null; then
  appstreamcli validate --no-net "$temporary/root/usr/share/metainfo/$id.metainfo.xml" ||
    problem 'the metainfo is not valid'
else
  echo 'appstreamcli is not there: the metainfo was not checked'
fi

# --- RPM ---
[[ $(rpm --query --package --queryformat '%{NAME} %{VERSION}' "$rpm_file") == "reclaimfs $package_version" ]] ||
  problem 'the .rpm has another name or version'
rpm --query --package --list "$rpm_file" | sed 's|^/||' >"$temporary/rpm"
has "$temporary/rpm" 'the .rpm' "${installed[@]}" usr/share/zsh/site-functions/_reclaimfs
rpm --query --package --recommends "$rpm_file" | grep -x git >/dev/null || problem 'the .rpm does not recommend git'
rpm --query --package --requires "$rpm_file" | grep -F 'libwebkit2gtk-4.1.so.0()(64bit)' >/dev/null ||
  problem 'the .rpm does not require WebKitGTK'

# --- Archive ---
tar -tzf "$archive" >"$temporary/tar"
top=reclaimfs-$version-x86_64-linux
has "$temporary/tar" 'the archive' "$top/reclaimfs" "$top/reclaimfs.1" "$top/README.txt" \
  "$top/LICENSE-MIT" "$top/LICENSE-APACHE" "$top/completions/reclaimfs.bash" \
  "$top/completions/_reclaimfs" "$top/completions/reclaimfs.fish"

# --- AppImage ---
# The file system starts where the runtime, an ELF file, ends: after its table of sections.
number() { od -A n -t "u$2" -j "$1" -N "$2" "$appimage" | tr -d ' '; }
offset=$(($(number 40 8) + $(number 58 2) * $(number 60 2)))
unsquashfs -q -n -o "$offset" -d "$temporary/appdir" "$appimage" >/dev/null
(cd "$temporary/appdir" && find . | sed 's|^\./||') >"$temporary/appimage"
has "$temporary/appimage" 'the AppImage' "${common[@]}" AppRun .DirIcon "$id.desktop" \
  usr/share/doc/reclaimfs/bundled-libraries.txt usr/share/doc/libwebkit2gtk-4.1-0/copyright
! grep -E '^AppRun\.wrapped$|gsttauriasset' "$temporary/appimage" >/dev/null ||
  problem 'the AppImage has files that should be gone'
# The name, not the path: what the hook of GTK sets does not break programs of the system.
! grep -E '(^|[^A-Z_])(LD_LIBRARY_PATH|PYTHONHOME)=' "$temporary/appdir/AppRun" \
  "$temporary"/appdir/apprun-hooks/* >/dev/null || problem 'the AppImage changes where libraries are'

if [[ $problems -gt 0 ]]; then
  echo "check-packages: $problems problems" >&2
  exit 1
fi
echo "check-packages: the four files of $version are as expected"
