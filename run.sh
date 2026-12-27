#!/bin/sh
# Start the desktop that ./update.sh has built.
#
#   ./run.sh             the way it was built last
#   ./run.sh --release   or --debug, if there are both
#
# What it is told otherwise goes to the orchestrator.
set -eu
cd "$(dirname "$0")"

profile=$(cat target/byo-profile 2>/dev/null || echo debug)
case ${1:-} in
  --release | --debug) profile=${1#--} && shift ;;
esac
bin=$PWD/target/$profile
if [ ! -f "$bin/byo-built" ]; then
  echo "It isn't built completely. Please run ./update.sh first$([ "$profile" = debug ] || echo " with --$profile")." >&2
  exit 1
fi
if [ "$(cat "$bin/byo-built")" != "$(git rev-parse HEAD)" ]; then
  echo "The code is another one than what was built. ./update.sh --here builds it." >&2
fi

PATH=$bin:$PATH
XDG_DATA_DIRS=$PWD/target/share:${XDG_DATA_DIRS:-/usr/local/share:/usr/share}
export PATH XDG_DATA_DIRS
exec "$bin/byo-orchestrator" "$@"
