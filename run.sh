#!/bin/sh
# Start the desktop that ./build.sh has built.
#
#   ./run.sh             the way it was built last
#   ./run.sh --release   or --debug, if there are both
#   ./run.sh --phone     in a window with the size of a phone, see services/PHONES.md
#   ./run.sh --phone-and-desktop   both at once, in two windows
#   ./run.sh --phone --turn-inside   has what is in the window turn if the phone is turned, as on a real one, and not the window
#   ./run.sh --software  without a GPU, and --software=plain, =direct or =simple for slow computers, or --eink, see
#                        system/compositor/SOFTWARE.md. This happens by itself if there is no GPU. --gpu prevents that.
#                        --colors=565, 256, 16 and so on: as on a screen that has no more
#
# What it is told otherwise goes to the orchestrator.
set -eu
cd "$(dirname "$0")"

profile=$(cat target/byo-profile 2>/dev/null || echo debug)
phone=
turns=' --turn-window'
draws=
while :; do
  case ${1:-} in
    --release | --debug) profile=${1#--} && shift ;;
    --phone) phone="--size 390x844" && shift ;;
    --phone-and-desktop) phone="--screens phone,desktop" && shift ;;
    --turn-inside) turns= && shift ;;
    --software | --software=* | --eink | --eink=* | --colors=* | --gpu) draws="$draws $1" && shift ;;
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
  # In one step, as another desktop can start at the same time.
  sed -E -e 's/"cargo run -p (byo-[a-z-]+)/"\1/' -e 's/"byo-[a-z-]+ --bin (byo-[a-z-]+)/"\1/' \
    -e 's/^(command = "byo-[a-z-]+) --( |")/\1\2/' system/orchestrator/config/system.toml >"$BYO_CONFIG.$$"
  mv "$BYO_CONFIG.$$" "$BYO_CONFIG"
  export BYO_CONFIG
fi
if [ -n "$phone" ]; then phone=$phone$turns; fi
phone=$phone$draws
if [ -n "$phone" ]; then
  sed 's/"byo-compositor"/"byo-compositor '"$phone"'"/' "$BYO_CONFIG" >"$bin/phone.toml.$$"
  mv "$bin/phone.toml.$$" "$bin/phone.toml"
  BYO_CONFIG=$bin/phone.toml
fi
exec "$bin/byo-orchestrator" "$@"
