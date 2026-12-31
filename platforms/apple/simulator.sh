#!/bin/sh
# Use a dedicated simulator. Each case starts a fresh BYO process.
set -eu
sim=${SIMCTL:-$(xcrun -f simctl)}
device=${1:?pass the UDID of a booted test simulator}
shift
dir="$PWD/target/apple"
prefix=${PREFIX:-ios}
"$sim" install "$device" "$dir/iphonesimulator/BYO.app"
root=$("$sim" get_app_container "$device" org.byo.Native data)
# Keep document recovery and controller preferences separate between
# test launches and interactive use. The simulator owns this temp area.
profile=$(mktemp -d "$root/tmp/byo-simulator.XXXXXX")
export SIMCTL_CHILD_XDG_DATA_HOME="$profile/data"
export SIMCTL_CHILD_XDG_STATE_HOME="$profile/state"
export SIMCTL_CHILD_XDG_CONFIG_HOME="$profile/config"
export SIMCTL_CHILD_XDG_CACHE_HOME="$profile/cache"
if [ "$#" = 0 ]; then set -- apps/*; fi
for path do
    app=${path##*/}
    echo "$app"
    if SIMCTL_CHILD_BYO_APP="$app" "$sim" launch --terminate-running-process "$device" org.byo.Native; then
        sleep "${WAIT:-5}"
        "$sim" io "$device" screenshot "$dir/$prefix-$app.png"
        sips -Z 650 "$dir/$prefix-$app.png" --out "$dir/small-$prefix-$app.png" >/dev/null
    fi
done
