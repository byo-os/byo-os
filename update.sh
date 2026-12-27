#!/bin/sh
# Bring everything up to date: the code, fonts and icons, all programs, and what the launcher and
# Licenses need to know. After that, ./run.sh starts the desktop.
#
#   ./update.sh             all of it
#   ./update.sh --here      build what is here, without getting newer code
#   ./update.sh --release   faster programs that take longer to build (also for ./run.sh)
#   ./update.sh --user      also link the icons and the emoji font into ~/.local/share
#                           (always on a Mac, where only our programs look there)
set -eu
cd "$(dirname "$0")"

pull=yes profile=debug build="" user=""
for arg; do
  case $arg in
    --here) pull="" ;;
    --release) profile=release build=--release ;;
    --user) user=yes ;;
    *)
      sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
      case $arg in -h | --help) exit ;; *) exit 2 ;; esac
      ;;
  esac
done
say() { printf '\n==> %s\n' "$*"; }

# Programs are started again if they end, so new ones would run next to old ones.
if pgrep -f 'target/(debug|release)/byo-orchestrator' >/dev/null 2>&1; then
  echo "BYO/OS is running from here. Please end it first." >&2
  exit 1
fi

if [ -n "$pull" ]; then
  say "Getting the newest code"
  git pull --ff-only
  # This script may be another one now.
  exec "$0" --here ${build:+"$build"} ${user:+--user}
fi

# Everything works without these, such as when there is no network.
say "Fonts and icons"
sh assets/fonts/fetch.sh || echo "Couldn't get all fonts. Going on without the rest." >&2
if sh assets/nudge/fetch.sh; then
  link=${XDG_DATA_HOME:-$HOME/.local/share}/icons/Nudge
  if [ -n "$user" ] || [ "$(uname)" = Darwin ] || [ "$(readlink "$link" || :)" = "$PWD/assets/nudge/icons/Nudge" ]; then
    sh assets/nudge/fetch.sh --user
  fi
else
  echo "Couldn't get all icons. Going on with what is there." >&2
fi

# All of them, as old and new ones don't work together.
say "Building everything"
rm -f "target/$profile/byo-built"
# shellcheck disable=SC2086 # Nothing, or one word
cargo build --workspace $build

say "Entries for the launcher"
entries=target/share/applications
mkdir -p "$entries"
# Those of apps that aren't there any more, too
find "$entries" -name '*.desktop' -type f -exec rm -f {} +
cp apps/*/*.desktop apps/launcher/entries/*.desktop "$entries/"

say "Licenses"
"target/$profile/byo-licenses-collect" || echo "The app Licenses shows an older list." >&2

git rev-parse HEAD >"target/$profile/byo-built"
echo "$profile" >target/byo-profile
say "Done. ./run.sh starts it."
