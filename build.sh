#!/bin/sh
# Build all programs, and tell the launcher and Licenses about them. After that, ./run.sh starts the
# desktop. Always all of them, as programs of different versions don't work together.
#
#   ./build.sh             what is quick to build again after a change
#   ./build.sh --release   faster programs that take longer to build (also for ./run.sh)
#   ./build.sh --without-gpu   a compositor that only draws without a GPU, and needs much less memory (takes longer to
#                          build, see system/compositor/MEMORY.md)
#   ./build.sh --only-kms      the same, but it isn't even a window of another desktop, see system/compositor/KMS.md
#   ./build.sh --helpers   also the helper of Remote Apps for all other systems, which is built when it is needed otherwise
set -eu
cd "$(dirname "$0")"

profile=debug build="" helpers="" without_gpu=""
for option; do
  case $option in
    --release) profile=release build=--release ;;
    --helpers) helpers=yes ;;
    --without-gpu) without_gpu=windows,kms ;;
    --only-kms) without_gpu=kms ;;
    *)
      sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
      case $option in -h | --help) exit ;; *) exit 2 ;; esac
      ;;
  esac
done

# Programs are started again if they end, so new ones would run next to old ones.
if pgrep -f 'target/(debug|release)/byo-orchestrator' >/dev/null 2>&1; then
  echo "BYO/OS is running from here. Please end it first." >&2
  exit 1
fi

echo "==> Building everything"
rm -f "target/$profile/byo-built"
# shellcheck disable=SC2086 # Nothing, or one word
cargo build --workspace $build
if [ -n "$without_gpu" ]; then
  echo "==> The compositor without a GPU"
  # Where code has to be adjusted when it starts is written down in a list that is 30 times as short, if the system knows that.
  link=
  case $(getconf GNU_LIBC_VERSION 2>/dev/null) in
    "glibc 2."3[6-9]* | "glibc 2."[4-9]?*) link="-C link-arg=-Wl,-z,pack-relative-relocs" ;;
  esac
  # shellcheck disable=SC2086 # Nothing, or two words
  cargo rustc -p byo-compositor --bin byo-compositor --profile small --no-default-features --features "$without_gpu" -- $link
  # Not into the old file, which cargo has somewhere else, too
  rm -f "target/$profile/byo-compositor"
  cp target/small/byo-compositor "target/$profile/"
fi

# Those of an older version would count before the right ones.
rm -f "target/$profile"/byo-remote-helper-linux-* "target/$profile"/byo-remote-helper-macos-*
if [ -n "$helpers" ]; then
  echo "==> The helper for other systems"
  "target/$profile/byo-remote" --helpers "target/$profile" ||
    echo "Remote Apps builds those that are missing when someone needs them." >&2
fi

echo "==> Entries for the launcher"
entries=target/share/applications
mkdir -p "$entries"
# Those of apps that aren't there any more, too
find "$entries" -name '*.desktop' -type f -exec rm -f {} +
cp apps/*/*.desktop apps/launcher/entries/*.desktop "$entries/"

# What programs look for in the folders of the system, as system/boot/install.sh does
data=target/share/byo-os
mkdir -p "$data/menus" "$data/widgets" "$data/share" "$data/help"
cp services/menus/menus/*.toml "$data/menus/"
cp services/widgets/widgets/*.toml "$data/widgets/"
cp services/share/targets/*.toml "$data/share/"
# The pages of Help: one next to each app, and those about everything else
rm -f "$data/help/"*.md
cp apps/help/pages/*.md "$data/help/"
for page in apps/*/HELP.md; do
  name=${page%/HELP.md}
  cp "$page" "$data/help/${name##*/}.md"
done

# The icons, symbols, emoji and so on that ./update.sh has got
assets/nudge/fetch.sh --into target/share

echo "==> Licenses"
"target/$profile/byo-licenses-collect" || echo "The app Licenses shows an older list." >&2

git rev-parse HEAD >"target/$profile/byo-built"
echo "$profile" >target/byo-profile
echo "==> Done. Now ./run.sh"
