#!/bin/sh
# Try out accounts, linked devices, people and families on one computer: this starts a server that only this computer can reach, and
# two desktops in two windows. Each has its own home folder in target/try, so they are like two computers, and nothing of yours is
# in them. Close both windows or press ⌃C to end all of it. What you have set up is there again the next time.
#
#   ./try-devices.sh             two computers, “Ana’s Computer” and “Ben’s Computer”
#   ./try-devices.sh --phone     the second one is a phone
#   ./try-devices.sh --reset     begin again without accounts
#   ./try-devices.sh --release   or --debug, as with ./run.sh
#
# In each window, open Settings, and choose Set Up Account and Cloud Account. The provider is “Test Server”. In the second one, make
# an account of its own to try people and families, or choose Sign In… and Another Device to try two devices of one account. Codes that
# would come by email are in this terminal.
set -eu
cd "$(dirname "$0")"

phone="" profile="" reset=""
for option; do
  case $option in
    --phone) phone=--phone ;;
    --release | --debug) profile=$option ;;
    --reset) reset=yes ;;
    *)
      sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
      case $option in -h | --help) exit ;; *) exit 2 ;; esac
      ;;
  esac
done
built=${profile#--}
bin=$PWD/target/${built:-$(cat target/byo-profile 2>/dev/null || echo debug)}
if [ ! -x "$bin/byo-devices-server" ]; then
  echo "It isn't built yet. Please run ./build.sh first." >&2
  exit 1
fi

homes=$PWD/target/try
[ -z "$reset" ] || rm -rf "$homes"
mkdir -p "$homes"
# Sockets need a short path.
sockets=$(mktemp -d /tmp/byo-try.XXXXXX)
# A Wayland desktop around us is found with the folder that we are about to change.
case ${WAYLAND_DISPLAY:-} in
  "" | /*) ;;
  *) export WAYLAND_DISPLAY="${XDG_RUNTIME_DIR:-}/$WAYLAND_DISPLAY" ;;
esac

server="" ana="" ben=""
end() {
  trap - EXIT INT TERM
  for id in $ana $ben $server; do kill "$id" 2>/dev/null || true; done
  wait
  rm -rf "$sockets"
}
trap end EXIT
trap 'exit 130' INT TERM

"$bin/byo-devices-server" try "$homes/server" &
server=$!

# desktop <folder> <name> [option of run.sh]
desktop() {
  home=$homes/$1
  mkdir -p "$home/Documents" "$home/Downloads" "$home/Desktop" "$home/Pictures" "$sockets/$1"
  chmod 700 "$sockets/$1"
  letter="$home/Documents/Letter from $2.txt"
  [ -e "$letter" ] || echo "This file is on $2." >"$letter"
  shift
  name=$1
  shift
  (
    unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_STATE_HOME XDG_CACHE_HOME BYO_CONFIG
    export HOME="$home" XDG_RUNTIME_DIR="$sockets/${home##*/}" BYO_DEVICE_NAME="$name" BYO_WINDOW_TITLE="$name"
    # Icons and so on are found in the home folder, as on any other computer.
    [ ! -d assets/nudge/icons ] || sh assets/nudge/fetch.sh --user
    exec ./run.sh $profile "$@"
  ) &
}
desktop ana "Ana’s Computer"
ana=$!
if [ -n "$phone" ]; then
  desktop ben "Ben’s Phone" "$phone"
else
  desktop ben "Ben’s Computer"
fi
ben=$!
wait "$ana" "$ben" || true
