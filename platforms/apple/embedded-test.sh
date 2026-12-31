#!/bin/sh
# Reuse a calculation and a favorite character in two fresh processes with one isolated profile.
set -eu
if [ "$#" = 0 ]; then
    dir=$(mktemp -d)
    printf 'Orchard' >"$dir/start.txt"
else
    sim=${SIMCTL:-$(xcrun -f simctl)}
    device=$1
    "$sim" install "$device" target/apple/iphonesimulator/BYO.app
    root=$("$sim" get_app_container "$device" org.byo.Native data)
    dir=$(mktemp -d "$root/tmp/byo-embedded.XXXXXX")
    file=$root/tmp/byo-smoke.txt
fi
export BYO_TEST_HOME="$dir"
trap 'python3 -c "import os, shutil; shutil.rmtree(os.environ[\"BYO_TEST_HOME\"])"' EXIT
for phase in write read; do
    if [ "$#" = 0 ]; then
        open -n -W -a "$PWD/target/apple/macosx/BYO.app" --env BYO_DOCUMENT_TEST=1 \
          --env BYO_CHARACTER_TEST=1 --env "BYO_CHARACTER_PHASE=$phase" --env "BYO_CROP_CAPTURE=${BYO_CHARACTER_CAPTURE:-}" --env "XDG_DATA_HOME=$dir/data" \
          --env "XDG_CONFIG_HOME=$dir/config" --env "XDG_STATE_HOME=$dir/state" \
          --env "XDG_CACHE_HOME=$dir/cache" --stdout "$dir/output-$phase" \
          --stderr "$dir/errors-$phase" "$dir/start.txt" --args -ApplePersistenceIgnoreState YES
        cat "$dir/output-$phase"
        grep -q "Passed Character Map" "$dir/output-$phase" || { tail "$dir/errors-$phase"; exit 1; }
    else
        printf starting > "$file"
        SIMCTL_CHILD_BYO_SIMULATOR_TEST=1 SIMCTL_CHILD_BYO_CHARACTER_TEST=1 SIMCTL_CHILD_BYO_CHARACTER_PHASE=$phase \
          SIMCTL_CHILD_XDG_DATA_HOME="$dir/data" \
          SIMCTL_CHILD_XDG_STATE_HOME="$dir/state" SIMCTL_CHILD_XDG_CONFIG_HOME="$dir/config" \
          SIMCTL_CHILD_XDG_CACHE_HOME="$dir/cache" \
          "$sim" launch --terminate-running-process "$device" org.byo.Native
        for step in $(seq 1 90); do
            result=$(cat "$file" 2>/dev/null || true)
            case "$result" in
                starting|running|"") sleep 1 ;;
                *) break ;;
            esac
        done
        echo "$result"
        [ "$result" = "character-passed" ] || exit 1
        if [ "$phase" = read ] && [ -n "${BYO_CHARACTER_CAPTURE:-}" ]; then
            "$sim" io "$device" screenshot "$BYO_CHARACTER_CAPTURE"
        fi
    fi
done
