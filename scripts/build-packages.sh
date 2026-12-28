#!/usr/bin/env bash
# Builds everything that people download: a .deb, an .rpm, an AppImage and an archive with only the
# command.
#
#   scripts/build-packages.sh [--dirty] [--any-glibc] [folder]
#
#   folder        where the four files go, target/packages by default
#   --dirty       build although the working tree has changes
#   --any-glibc   accept programs that need a newer glibc than the oldest supported system has
#
# Needs Ubuntu or Debian with Rust, Node, the packages in scripts/apt-packages.txt and: rpm, file.
# Releases are built on Ubuntu 22.04 with Python 3.11 or newer.
#
# Exit status: 0 all four files were built and checked, 1 something is missing or wrong.
set -euo pipefail
root=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
# A fresh rustup install is not on PATH until the next login.
# shellcheck source=/dev/null
[[ -f $HOME/.cargo/env ]] && . "$HOME/.cargo/env"
umask 022

newest_glibc=2.35
id=io.github.ayushchandrapatel7051.reclaimfs
packaging=$root/packaging
work=$root/target/package-work
tools=$root/target/package-tools

die() {
  echo "build-packages: $*" >&2
  exit 1
}
step() { printf '\n==> %s\n' "$*"; }

dirty=
any_glibc=
folder=$root/target/packages
while [[ $# -gt 0 ]]; do
  case $1 in
    --dirty) dirty=1 ;;
    --any-glibc) any_glibc=1 ;;
    -h | --help)
      sed -n '2,/^set /{/^set /!s/^# \{0,1\}//p}' "${BASH_SOURCE[0]}"
      exit 0
      ;;
    -*) die "unknown option $1" ;;
    *) folder=$(realpath -m -- "$1") ;;
  esac
  shift
done

step 'What the build needs'
missing=()
for tool in cargo npm git curl sha256sum dpkg dpkg-deb dpkg-architecture rpmbuild objdump strip \
  file pkg-config gzip tar; do
  command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
done
if command -v pkg-config >/dev/null 2>&1; then
  for library in webkit2gtk-4.1 gtk+-3.0; do
    pkg-config --exists "$library" || missing+=("the headers of $library")
  done
fi
[[ ${#missing[@]} -eq 0 ]] || die "missing: $(printf '%s, ' "${missing[@]}" | sed 's/, $//')"

# The one place where the version stands.
version=$(sed -n '/^\[workspace\.package\]/,/^\[workspace\.dependencies\]/s/^version = "\(.*\)"$/\1/p' \
  "$root/Cargo.toml")
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "cannot read the version: '$version'"
# "~" sorts a candidate before its release, in Debian and RPM alike. File names keep the "-".
package_version=${version/-/\~}

changes=$(git -C "$root" status --porcelain) || die 'this is not a Git checkout'
[[ -z $changes || -n $dirty ]] || die 'the working tree has changes. Commit them or pass --dirty'
# Every date in the packages is the date of the commit, not of the build.
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(git -C "$root" log -1 --format=%ct)}
export SOURCE_DATE_EPOCH
echo "Version $version, SOURCE_DATE_EPOCH $SOURCE_DATE_EPOCH"

step 'The tools for the AppImage'
mkdir -p "$tools"
while read -r checksum name url; do
  [[ -n $checksum && $checksum != \#* ]] || continue
  if ! echo "$checksum  $tools/$name" | sha256sum --check --status 2>/dev/null; then
    echo "Downloading $name"
    curl --fail --silent --show-error --location --proto '=https' --output "$tools/$name" "$url"
    echo "$checksum  $tools/$name" | sha256sum --check --status ||
      die "$name from $url does not have the checksum in packaging/appimage-tools.txt"
  fi
  chmod 755 "$tools/$name"
done <"$packaging/appimage-tools.txt"

# The bundler downloads a tool only if it is not in its cache, so the cache gets the checked files.
rm -rf "$work"
mkdir -p "$work"
cache=$work/cache/tauri
deploy=linuxdeploy-07333c6-x86_64
mkdir -p "$cache/$deploy" "$cache/linuxdeploy-plugin-appimage-x86_64"
cp "$tools/AppRun-x86_64" "$cache/"
cp "$tools/linuxdeploy-x86_64.AppImage" "$cache/$deploy/$deploy.AppImage"
cp "$tools/linuxdeploy-plugin-appimage-x86_64.AppImage" \
  "$cache/linuxdeploy-plugin-appimage-x86_64/linuxdeploy-plugin-appimage.AppImage"

step 'The programs'
export CARGO_TARGET_DIR=$root/target
cargo_home=${CARGO_HOME:-$HOME/.cargo}
# No path of this computer in the programs. Of several that match, the last one counts.
maps=("$HOME=/home/user" "$cargo_home=/cargo" "$root=/reclaimfs")
rust_flags=()
c_flags=${CFLAGS:-}
for map in "${maps[@]}"; do
  rust_flags+=("--remap-path-prefix=$map")
  c_flags+=" -ffile-prefix-map=$map"
done
CARGO_ENCODED_RUSTFLAGS=$(
  IFS=$'\x1f'
  echo "${rust_flags[*]}"
)
export CARGO_ENCODED_RUSTFLAGS CFLAGS=$c_flags
[[ -d $root/apps/desktop/node_modules ]] || (cd "$root/apps/desktop" && npm ci)
tauri=$root/apps/desktop/node_modules/.bin/tauri
(cd "$root/apps/desktop" && "$tauri" build --no-bundle -- --locked)
(cd "$root" && cargo build --release --locked -p reclaimfs-cli)
cli=$root/target/release/reclaimfs
app=$root/target/release/reclaimfs-desktop

for program in "$cli" "$app"; do
  for path in "$HOME/" "$cargo_home/" "$root/"; do
    # No -q: grep would stop early, and the pipe would fail because of it.
    if grep -aF -- "$path" "$program" >/dev/null; then
      die "${program##*/} contains a path of this computer"
    fi
  done
done

# The newest glibc symbol that any of the files asks for.
glibc_of() {
  local file
  for file in "$@"; do readelf --version-info --wide "$file"; done |
    grep -oE 'GLIBC_[0-9]+(\.[0-9]+)+' | sed 's/GLIBC_//' | sort -Vu | tail -n 1
}
# accept_glibc <version> <what needs it>
accept_glibc() {
  echo "$2 need glibc $1"
  [[ $(printf '%s\n' "$1" "$newest_glibc" | sort -V | tail -n 1) != "$newest_glibc" ]] || return 0
  [[ -n $any_glibc ]] ||
    die "glibc $1 is newer than $newest_glibc. Build on Ubuntu 22.04, or pass --any-glibc to try"
  echo "Accepted because of --any-glibc. These packages are not for release."
}
glibc=$(glibc_of "$cli" "$app")
accept_glibc "$glibc" 'The programs'

step 'What the packages need'
needed=$(objdump -p "$cli" "$app" | awk '$1 == "NEEDED" { print $2 }' | sort -u)
deb_depends=()
rpm_depends=()
while read -r library; do
  package=$(awk -F '\t' -v library="$library" '$1 == library { print $2 }' "$packaging/libraries.tsv")
  [[ -n $package ]] || die "$library is not in packaging/libraries.tsv: add the package that has it"
  [[ $package != libc6 ]] || package="libc6 (>= $glibc)"
  deb_depends+=("$package")
  rpm_depends+=("$library()(64bit)")
done <<<"$needed"
rpm_depends+=("libc.so.6(GLIBC_$glibc)(64bit)")
depends=$(printf '%s\n' "${deb_depends[@]}" | sort -u | paste -sd, | sed 's/,/, /g')
echo "$depends"

step 'The files of a package'
# Everything but the programs, the same in all packages.
share=$work/share
doc=$share/doc/reclaimfs
mkdir -p "$share"/{applications,metainfo,man/man1,bash-completion/completions,fish/vendor_completions.d} \
  "$doc" "$work/zsh"
cp "$packaging/$id.desktop" "$share/applications/"
type=stable
[[ $version != *-* ]] || type=development
sed -e "s/@VERSION@/$package_version/" -e "s/@TIMESTAMP@/$SOURCE_DATE_EPOCH/" -e "s/@TYPE@/$type/" \
  "$packaging/$id.metainfo.xml" >"$share/metainfo/$id.metainfo.xml"
icons=$root/apps/desktop/src-tauri/icons
for icon in 32x32.png:32x32 128x128.png:128x128 128x128@2x.png:256x256 512x512.png:512x512 \
  icon.svg:scalable; do
  source=${icon%:*}
  mkdir -p "$share/icons/hicolor/${icon#*:}/apps"
  cp "$icons/$source" "$share/icons/hicolor/${icon#*:}/apps/$id.${source##*.}"
done
"$cli" man >"$work/reclaimfs.1"
gzip -9n <"$work/reclaimfs.1" >"$share/man/man1/reclaimfs.1.gz"
gzip -9n <"$packaging/reclaimfs-desktop.1" >"$share/man/man1/reclaimfs-desktop.1.gz"
"$cli" completions bash >"$share/bash-completion/completions/reclaimfs"
"$cli" completions fish >"$share/fish/vendor_completions.d/reclaimfs.fish"
"$cli" completions zsh >"$work/zsh/_reclaimfs"
cp "$root/LICENSE-MIT" "$root/LICENSE-APACHE" "$doc/"
licenses=$root/scripts/third-party-licenses.sh
if [[ -f $licenses ]]; then
  bash "$licenses" "$doc/third-party-licenses.txt"
else
  echo 'scripts/third-party-licenses.sh is not there: the packages lack the licenses of others'
fi

# stage <folder> <folder of zsh completions, below usr/share>
stage() {
  mkdir -p "$1/usr/bin" "$1/usr/share/$2"
  cp -R "$share/." "$1/usr/share/"
  cp "$work/zsh/_reclaimfs" "$1/usr/share/$2/"
  install -m 755 "$cli" "$app" "$1/usr/bin/"
  strip --strip-unneeded "$1/usr/bin/reclaimfs" "$1/usr/bin/reclaimfs-desktop"
}
# Gives every file the date of the commit, which the package formats then take over.
date_files() { find "$1" -exec touch --no-dereference --date="@$SOURCE_DATE_EPOCH" {} +; }

mkdir -p "$folder"
# Only what an earlier run has made, so that no other version stays next to this one.
rm -f "$folder"/reclaimfs[-_]* "$folder"/ReclaimFS-* "$folder/SHA256SUMS"

step 'Debian package'
deb=$work/deb
stage "$deb" zsh/vendor-completions
cp "$packaging/copyright" "$deb/usr/share/doc/reclaimfs/"
{
  printf 'reclaimfs (%s) unstable; urgency=medium\n\n' "$package_version"
  printf '  * https://github.com/ayushchandrapatel7051/ReclaimFS/blob/v%s/CHANGELOG.md\n\n' "$version"
  printf ' -- ayushchandrapatel7051 <ayushchandrapatel7051@users.noreply.github.com>  %s\n' \
    "$(LC_ALL=C date --utc --rfc-email --date="@$SOURCE_DATE_EPOCH")"
} | gzip -9n >"$deb/usr/share/doc/reclaimfs/changelog.gz"
(cd "$deb" && find usr -type f -print0 | LC_ALL=C sort -z | xargs -0 md5sum) >"$work/md5sums"
size=$(du -k --apparent-size -s "$deb/usr" | cut -f 1)
mkdir "$deb/DEBIAN"
sed -e "s/@VERSION@/$package_version/" -e "s/@SIZE@/$size/" -e "s/@DEPENDS@/$depends/" \
  "$packaging/deb.control" >"$deb/DEBIAN/control"
mv "$work/md5sums" "$deb/DEBIAN/"
date_files "$deb"
dpkg-deb --root-owner-group --build "$deb" "$folder/reclaimfs_${version}_amd64.deb"

step 'RPM package'
rpm=$work/rpm
stage "$rpm/staged" zsh/site-functions
date_files "$rpm/staged"
printf '%s\n' "${rpm_depends[@]}" >"$rpm/requires"
# Files, and the one folder that is our own. The other folders belong to the system.
{
  echo '%dir /usr/share/doc/reclaimfs'
  (cd "$rpm/staged" && find . -type f | sed 's|^\.||' | LC_ALL=C sort)
} >"$rpm/files"
rpmbuild -bb --quiet \
  --define "_topdir $rpm" --define "_rpmdir $rpm/out" \
  --define "package_version $package_version" --define "staged $rpm/staged" \
  --define "requires_file $rpm/requires" --define "files_file $rpm/files" \
  --target x86_64 "$packaging/reclaimfs.spec"
cp "$rpm"/out/x86_64/*.rpm "$folder/reclaimfs-${version}-1.x86_64.rpm"

step 'Archive with the command'
archive=reclaimfs-${version}-x86_64-linux
mkdir -p "$work/tar/$archive/completions"
install -m 755 "$rpm/staged/usr/bin/reclaimfs" "$work/tar/$archive/"
cp "$work/reclaimfs.1" "$doc"/* "$work/tar/$archive/"
cp "$packaging/tarball-readme.txt" "$work/tar/$archive/README.txt"
cp "$share/bash-completion/completions/reclaimfs" "$work/tar/$archive/completions/reclaimfs.bash"
cp "$share/fish/vendor_completions.d/reclaimfs.fish" "$work/zsh/_reclaimfs" \
  "$work/tar/$archive/completions/"
tar -C "$work/tar" --sort=name --mtime="@$SOURCE_DATE_EPOCH" --owner=0 --group=0 --numeric-owner \
  --format=gnu -cf - "$archive" | gzip -9n >"$folder/$archive.tar.gz"

step 'AppImage'
export XDG_CACHE_HOME=$work/cache
export LDAI_RUNTIME_FILE=$tools/runtime-x86_64
export APPIMAGE_EXTRACT_AND_RUN=1
# The tools unpack themselves there, and do not always clean up.
export TMPDIR=$work/tmp
mkdir -p "$TMPDIR"
rm -rf "$root/target/release/bundle/appimage" "$root/target/release/bundle/appimage_deb"
(cd "$root/apps/desktop" && "$tauri" bundle --bundles appimage)
appdir=$root/target/release/bundle/appimage/reclaimfs.AppDir
[[ -d $appdir ]] || die "the bundler left no folder $appdir"

# Our files instead of the ones that the bundler wrote.
rm -rf "$appdir"/usr/share/{applications,icons/hicolor} "$appdir/.DirIcon"
find "$appdir" -maxdepth 1 \( -name '*.desktop' -o -name '*.png' \) -delete
cp -R "$share/." "$appdir/usr/share/"
ln -s "usr/share/applications/$id.desktop" "$appdir/$id.desktop"
ln -s "usr/share/icons/hicolor/256x256/apps/$id.png" "$appdir/$id.png"
ln -s "$id.png" "$appdir/.DirIcon"
rm "$appdir/AppRun" "$appdir/AppRun.wrapped"
install -m 755 "$packaging/AppRun" "$appdir/AppRun"

# Without LD_LIBRARY_PATH, every file has to say itself where its libraries are.
(cd "$work" && "$cache/$deploy/$deploy.AppImage" --appimage-extract usr/bin/patchelf >/dev/null)
patchelf=$work/squashfs-root/usr/bin/patchelf
[[ -x $patchelf ]] || die 'linuxdeploy has no patchelf'
mapfile -t elf < <(find "$appdir/usr/lib" -type f -exec sh -c \
  'for f; do [ "$(head -c 4 "$f" | tail -c 3)" = ELF ] && printf "%s\n" "$f"; done' sh {} + | LC_ALL=C sort)
for file in "${elf[@]}"; do
  directory=${file%/*}
  [[ $directory != "$appdir/usr/lib" ]] || continue
  up=$(realpath --relative-to="$directory" "$appdir/usr/lib")
  "$patchelf" --set-rpath "\$ORIGIN:\$ORIGIN/$up" "$file"
done
for file in "$appdir/usr/bin/reclaimfs-desktop" "${elf[@]}"; do
  found=$(env -u LD_LIBRARY_PATH ldd "$file")
  if grep 'not found' <<<"$found" >/dev/null; then
    die "${file#"$appdir"/} misses a library: $(grep 'not found' <<<"$found")"
  fi
done

# The libraries come from this system, and may need a newer glibc than the programs do.
accept_glibc "$(glibc_of "$appdir/usr/bin/reclaimfs-desktop" "${elf[@]}")" 'The libraries in the AppImage'

# The licenses of the libraries of the system that are inside. linuxdeploy copies most of them.
# A file is the same as one of the system if the linker gave them the same build id, which survives
# stripping and patching.
build_id() { readelf -n "$1" 2>/dev/null | awk '/Build ID:/ { print $3 }'; }
originals=()
for file in "${elf[@]}"; do
  wanted=$(build_id "$file")
  while read -r candidate; do
    [[ $(build_id "$candidate") != "$wanted" ]] || originals+=("$(realpath "$candidate")")
  done < <(find /usr/lib/x86_64-linux-gnu /usr/lib64 -name "${file##*/}" 2>/dev/null || true)
done
[[ ${#originals[@]} -gt 0 ]] || die 'none of the bundled libraries was found on this system'
# Some packages still know their files by the path from before /lib moved into /usr.
owners=$(dpkg -S "${originals[@]}" "${originals[@]#/usr}" 2>/dev/null || true)
packages=$(sed -n 's/: \/.*//p' <<<"$owners" | sed 's/, /\n/g; s/:amd64$//' | sort -u)
[[ -n $packages ]] || die 'no package of the system owns the bundled libraries'
while read -r package; do
  [[ -f /usr/share/doc/$package/copyright ]] || die "there is no copyright file for $package"
  mkdir -p "$appdir/usr/share/doc/$package"
  cp -L "/usr/share/doc/$package/copyright" "$appdir/usr/share/doc/$package/"
done <<<"$packages"
# The copyright files refer to these texts instead of repeating them.
mkdir -p "$appdir/usr/share/common-licenses"
cp -L /usr/share/common-licenses/* "$appdir/usr/share/common-licenses/"
distribution=$(sed -n 's/^PRETTY_NAME="\(.*\)"$/\1/p' /etc/os-release)
{
  cat <<END
This AppImage carries libraries of $distribution, unchanged but for the place where they look
for each other. Their licenses are next to this folder, in ../<package>/copyright. The source code of
each, as the distribution built it, is at

  https://launchpad.net/ubuntu/+source/<source>/<version of the source>

You may replace any of them: ./ReclaimFS-*.AppImage --appimage-extract unpacks everything, and
squashfs-root/AppRun starts it.

The start program at the beginning of the file is the runtime of AppImage, under the MIT license, with
libfuse (LGPL-2.1) and squashfuse (BSD-2-Clause) in it: https://github.com/AppImage/type2-runtime

package, source, version of the source:
END
  while read -r package; do
    # shellcheck disable=SC2016 # dpkg-query fills these in.
    dpkg-query --show --showformat='${Package}\t${source:Package}\t${source:Version}\n' "$package"
  done <<<"$packages"
} >"$appdir/usr/share/doc/reclaimfs/bundled-libraries.txt"

date_files "$appdir"
appimage=$folder/ReclaimFS-${version}-x86_64.AppImage
(cd "$work" && ARCH=x86_64 LDAI_OUTPUT=$appimage LDAI_NO_APPSTREAM=1 \
  "$cache/linuxdeploy-plugin-appimage-x86_64/linuxdeploy-plugin-appimage.AppImage" --appdir "$appdir")
[[ -x $appimage ]] || die 'the AppImage was not written'

step 'Done'
(cd "$folder" && stat --format='%12s  %n' -- reclaimfs[-_]* ReclaimFS-*)
