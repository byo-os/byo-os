#!/bin/sh
# Start the desktop that ./build.sh has built.
#
#   ./run.sh             the way it was built last
#   ./run.sh --release   or --debug, if there are both
#   ./run.sh --web       fill the main screen with one app, keeping dialogs separate
#   ./run.sh --phone     in a window with the size of a phone, see services/PHONES.md
#   ./run.sh --phone-and-desktop   both at once, in two windows
#   ./run.sh --phone --turn-window   has the window turn instead of what is in it if the phone is turned
#
# What it is told otherwise goes to the orchestrator.
set -eu
cd "$(dirname "$0")"

profile=$(cat target/byo-profile 2>/dev/null || echo debug)
phone=
turns=
while :; do
  case ${1:-} in
    --release | --debug) profile=${1#--} && shift ;;
    --web) export BYO_WEB_SCREEN=1; shift ;;
    --phone) phone="--size 390x844" && shift ;;
    --phone-and-desktop) phone="--screens phone,desktop" && shift ;;
    --turn-window) turns=" --turn-window" && shift ;;
    *) break ;;
  esac
done
bin=$PWD/target/$profile
if [ ! -f "$bin/byo-built" ]; then
  echo "It isn't built completely. Please run ./build.sh first$([ "$profile" = debug ] || echo " with --$profile")." >&2
  exit 1
fi
if [ "$(cat "$bin/byo-built")" != "$(git rev-parse HEAD)" ]; then
  echo "The code is another one than what was built. ./build.sh builds it." >&2
fi

PATH=$bin:$PATH
XDG_DATA_DIRS=$PWD/target/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
BYO_ASSETS=${BYO_ASSETS:-$PWD/assets}
export PATH XDG_DATA_DIRS BYO_ASSETS
# With `cargo run`, each program could be built once more when it starts, as cargo builds some in
# another way if they are alone.
if [ -z "${BYO_CONFIG:-}" ]; then
  BYO_CONFIG=$bin/system.toml
  sed 's/"cargo run -p \(byo-[a-z-]*\)"/"\1"/' system/orchestrator/config/system.toml >"$BYO_CONFIG"
  export BYO_CONFIG
fi
phone=$phone$turns
if [ -n "$phone" ]; then
  sed 's/"byo-compositor"/"byo-compositor '"$phone"'"/' "$BYO_CONFIG" >"$bin/phone.toml"
  BYO_CONFIG=$bin/phone.toml
fi
exec "$bin/byo-orchestrator" "$@"
