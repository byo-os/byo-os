#!/bin/sh
# Build all programs, and tell the launcher and Licenses about them. After that, ./run.sh starts the
# desktop. Always all of them, as programs of different versions don't work together.
#
#   ./build.sh             what is quick to build again after a change
#   ./build.sh --release   faster programs that take longer to build (also for ./run.sh)
set -eu
cd "$(dirname "$0")"

profile=debug build=""
case ${1:-} in
  "") ;;
  --release) profile=release build=--release ;;
  *)
    sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
    case $1 in -h | --help) exit ;; *) exit 2 ;; esac
    ;;
esac

# Programs are started again if they end, so new ones would run next to old ones.
if pgrep -f 'target/(debug|release)/byo-orchestrator' >/dev/null 2>&1; then
  echo "BYO/OS is running from here. Please end it first." >&2
  exit 1
fi

echo "==> Building everything"
rm -f "target/$profile/byo-built"
# shellcheck disable=SC2086 # Nothing, or one word
cargo build --workspace $build

echo "==> Entries for the launcher"
entries=target/share/applications
mkdir -p "$entries"
# Those of apps that aren't there any more, too
find "$entries" -name '*.desktop' -type f -exec rm -f {} +
cp apps/*/*.desktop apps/launcher/entries/*.desktop "$entries/"

# What programs look for in the folders of the system, as system/boot/install.sh does
data=target/share/byo-os
mkdir -p "$data/menus" "$data/share" "$data/help"
cp services/menus/menus/*.toml "$data/menus/"
cp services/share/targets/*.toml "$data/share/"
# The pages of Help: one next to each app, and those about everything else
rm -f "$data/help/"*.md
cp apps/help/pages/*.md "$data/help/"
for page in apps/*/HELP.md; do
  name=${page%/HELP.md}
  cp "$page" "$data/help/${name##*/}.md"
done

echo "==> Licenses"
"target/$profile/byo-licenses-collect" || echo "The app Licenses shows an older list." >&2

git rev-parse HEAD >"target/$profile/byo-built"
echo "$profile" >target/byo-profile
echo "==> Done. Now ./run.sh"
