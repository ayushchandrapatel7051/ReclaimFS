#!/usr/bin/env bash
# Installs the packages on a clean system in a container, takes its network away, uses the programs
# there, and removes them again. Needs Docker, Node.js and the npm packages of apps/desktop.
#
#   scripts/test-packages.sh <system> [packages]
#
# <system> is an image: ubuntu:22.04, ubuntu:24.04, ubuntu:26.04, debian:13, fedora:44 or fedora:45. [packages] is a
# folder made by scripts/build-packages.sh, target/packages by default.
#
# Exit status: 0 everything worked, 1 something did not. What failed tests kept is in
# target/test-packages/.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

[[ $# -ge 1 && $# -le 2 ]] || {
  sed -n '2,/^set /p' "$0" | sed '$d; s/^# \{0,1\}//' >&2
  exit 1
}
system=$1
packages=$(readlink -e "${2:-target/packages}") || {
  echo "There is no folder ${2:-target/packages}. scripts/build-packages.sh makes it." >&2
  exit 1
}
[[ -d apps/desktop/node_modules ]] || {
  echo 'The npm packages are missing: run npm ci in apps/desktop.' >&2
  exit 1
}
node=$(dirname "$(dirname "$(readlink -f "$(command -v node)")")")
results=$PWD/target/test-packages
mkdir -p "$results"

# The user of the tests has the number of this one, so that the results belong to it.
user=tester
container=$(docker run --detach --rm --init --shm-size=1g \
  --volume "$PWD:/source:ro" --volume "$packages:/packages:ro" --volume "$node:/opt/node:ro" \
  --volume "$results:/results" --env RECLAIMFS_TEST_RESULTS=/results \
  "$system" sleep infinity)
trap 'docker rm --force "$container" >/dev/null' EXIT

docker exec "$container" useradd --create-home --shell /bin/bash --uid "$(id -u)" "$user"
docker exec "$container" /source/packaging/clean-system.sh install /packages "$user"

# From here on nothing can be downloaded, and the programs have to work all the same.
for network in $(docker inspect --format '{{range $name, $_ := .NetworkSettings.Networks}}{{$name}} {{end}}' "$container"); do
  docker network disconnect "$network" "$container"
done
docker exec --user "$user" --env HOME="/home/$user" --env PATH=/opt/node/bin:/usr/local/bin:/usr/bin:/bin \
  "$container" /source/packaging/clean-system.sh check /packages /source
docker exec "$container" /source/packaging/clean-system.sh remove /packages "$user"
printf '\nThe packages work on %s.\n' "$system"
