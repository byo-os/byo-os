#!/bin/sh
# Two fresh native processes, one disposable profile.
set -eu
if [ "$#" = 0 ]; then
    dir=$(mktemp -d)
    export BYO_TEST_HOME="$dir"
    trap 'python3 -c "import os, shutil; shutil.rmtree(os.environ[\"BYO_TEST_HOME\"])"' EXIT
    file="$dir/fruit.txt"
    printf 'Orchard 🍐' > "$file"
else
    sim=${SIMCTL:-$(xcrun -f simctl)}
    device=$1
    "$sim" install "$device" target/apple/iphonesimulator/BYO.app
    root=$("$sim" get_app_container "$device" org.byo.Native data)
    dir=$(mktemp -d "$root/tmp/byo-settings.XXXXXX")
    file=$root/tmp/byo-smoke.txt
    export SIMCTL_CHILD_XDG_DATA_HOME="$dir/data"
    export SIMCTL_CHILD_XDG_STATE_HOME="$dir/state"
    export SIMCTL_CHILD_XDG_CONFIG_HOME="$dir/config"
    export SIMCTL_CHILD_XDG_CACHE_HOME="$dir/cache"
fi
mkdir -p "$dir/config/byo-os/settings"
printf 'warned = true\n' > "$dir/config/byo-os/settings/org.byo.ConfigEditor.toml"
for phase in write read; do
    if [ "$#" = 0 ]; then
        open -n -W -a "$PWD/target/apple/macosx/BYO.app" --env BYO_DOCUMENT_TEST=1 \
          --env "BYO_SETTINGS_CAPTURE=${BYO_SETTINGS_CAPTURE:-}" --env "BYO_SETTINGS_PHASE=$phase" --env "XDG_DATA_HOME=$dir/data" \
          --env "XDG_CONFIG_HOME=$dir/config" --env "XDG_STATE_HOME=$dir/state" \
          --env "XDG_CACHE_HOME=$dir/cache" --stdout "$dir/output-$phase" \
          --stderr "$dir/errors-$phase" "$file" --args -ApplePersistenceIgnoreState YES
        cat "$dir/output-$phase"
        grep -q "Passed settings $phase" "$dir/output-$phase" || { tail "$dir/errors-$phase"; exit 1; }
    else
        printf starting > "$file"
        SIMCTL_CHILD_BYO_SIMULATOR_TEST=1 SIMCTL_CHILD_BYO_SETTINGS_PHASE=$phase \
          "$sim" launch --terminate-running-process "$device" org.byo.Native
        for step in $(seq 1 100); do
            result=$(cat "$file" 2>/dev/null || true)
            case "$result" in
                starting|running|"") sleep 1 ;;
                *) break ;;
            esac
        done
        echo "$result"
        [ "$result" = "preferences-$phase" ] || exit 1
    fi
done
