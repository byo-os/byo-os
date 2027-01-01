#!/bin/sh
# Make packages and a disc of BYO/OS that one can try and install from. It needs only Docker or Podman, so it also works on a Mac,
# where OrbStack, Colima or Docker Desktop have that.
#
#   distro/build.sh [flavor] [options]
#
#   ubuntu, arch or nix    what it is based on, ubuntu if nothing is said
#   --packages             only the packages, without a disc
#   --arch amd64|arm64     for another processor than that of this computer. That is emulated, and takes very long
#   --fast                 compress less: it is done sooner, but larger
#   --shell                only open a shell where it is built
#   --clean                throw away what earlier builds have left, and do nothing else
#
# What comes out is in distro/out. See README.md.
set -eu

here=$(cd "$(dirname "$0")" && pwd)
flavor=ubuntu
only=
arch=
shell=
clean=
compression=
while [ $# -gt 0 ]; do
  case $1 in
    ubuntu | arch | nix) flavor=$1 ;;
    --packages) only=packages ;;
    --arch) arch=${2:?"Which one, amd64 or arm64?"}; shift ;;
    --fast) compression=3 ;;
    --shell) shell=yes ;;
    --clean) clean=yes ;;
    *)
      sed -n '2,/^set -eu/p' "$0" | sed -e '/^set/d' -e 's/^# \{0,1\}//'
      [ "$1" = --help ] || [ "$1" = -h ] && exit 0
      exit 2
      ;;
  esac
  shift
done

engine=${BYO_CONTAINERS:-}
for name in docker podman; do
  if [ -z "$engine" ] && command -v "$name" >/dev/null && "$name" info >/dev/null 2>&1; then engine=$name; fi
done
if [ -z "$engine" ]; then
  echo "This needs Docker or Podman, and it has to run. On a Mac: brew install colima docker && colima start --cpu 6 --memory 12 --disk 100" >&2
  exit 1
fi

case ${arch:-$(uname -m)} in
  x86_64 | amd64) arch=amd64 ;;
  aarch64 | arm64) arch=arm64 ;;
  *) echo "There is no image for this processor: ${arch:-$(uname -m)}" >&2; exit 1 ;;
esac
if [ "$flavor-$arch" = arch-arm64 ]; then
  echo "Arch Linux is only for amd64. Say --arch amd64 to build it here anyway." >&2
  exit 1
fi

image=byo-distro-$flavor-$arch
volume=$image
if [ -n "$clean" ]; then
  "$engine" volume rm -f "$volume" "byo-distro-cache-$arch" "byo-distro-store-$arch"
  "$engine" image rm -f "$image"
  exit 0
fi

# What the image is made from. Certificates are for networks with a proxy that looks into connections: BYO_EXTRA_CA is a file.
context=$(mktemp -d)
trap 'rm -rf "$context"' EXIT
mkdir "$context/ca"
cp "$here/$flavor/Dockerfile" "$here/../rust-toolchain.toml" "$context/"
[ -z "${BYO_EXTRA_CA:-}" ] || cp "$BYO_EXTRA_CA" "$context/ca/extra.crt"

set --
for name in http_proxy https_proxy no_proxy HTTP_PROXY HTTPS_PROXY NO_PROXY; do
  eval "value=\${$name:-}"
  [ -z "$value" ] || set -- "$@" "$name=$value"
done
proxies=$#
build() {
  for pair; do set -- "$@" --build-arg "$pair"; shift; done
  "$engine" build --platform "linux/$arch" --network host -t "$image" "$@" "$context"
}
echo "Preparing $image"
build "$@"

for pair; do set -- "$@" --env "$pair"; shift; done
[ "$proxies" = 0 ] || set -- "$@" --network host
for name in NAME ID VERSION LABEL HOME_URL BUG_REPORT_URL LOGO LOGO_TRIM COLOR COMPUTER APT_REPOSITORY COMPONENTS; do
  # brand.conf has all of them. Those of the environment only count with BYO_ in front, as NAME and so on can be there by accident.
  eval "value=\${BYO_$name:-}"
  [ -z "$value" ] || set -- "$@" --env "BYO_$name=$value"
done
# The store of Nix has all that it has made.
[ "$flavor" != nix ] || set -- "$@" --volume "byo-distro-store-$arch:/nix"
revision=$(git -C "$here" rev-parse HEAD 2>/dev/null || echo)
mkdir -p "$here/out"
program=/src/distro/$flavor/make.sh
if [ -n "$shell" ]; then
  program=bash
  set -- "$@" --interactive --tty
fi
# It mounts file systems of the image that it makes, which needs more rights than containers usually have.
"$engine" run --rm --privileged --platform "linux/$arch" \
  --volume "$here/..:/src:ro" --volume "$here/out:/out" \
  --volume "$volume:/work" --volume "byo-distro-cache-$arch:/cache" \
  --env "REVISION=$revision" --env "ONLY=$only" --env "COMPRESSION=$compression" \
  --env "OWNER=$(id -u):$(id -g)" \
  "$@" "$image" "$program"
