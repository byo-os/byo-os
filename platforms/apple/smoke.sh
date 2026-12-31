#!/bin/sh
set -eu
sim=${SIMCTL:-$(xcrun -f simctl)}
device=${1:?pass the UDID of a dedicated booted simulator}
"$sim" install "$device" target/apple/iphonesimulator/BYO.app
root=$("$sim" get_app_container "$device" org.byo.Native data)
# Keep document recovery and controller preferences separate between
# test launches and interactive use. The simulator owns this temp area.
profile=$(mktemp -d "$root/tmp/byo-smoke.XXXXXX")
export SIMCTL_CHILD_BYO_SITE_PORT="${BYO_SITE_PORT:-}"
export SIMCTL_CHILD_BYO_DOWNLOAD_PORT="${BYO_DOWNLOAD_PORT:-}"
export SIMCTL_CHILD_XDG_DATA_HOME="$profile/data"
export SIMCTL_CHILD_XDG_STATE_HOME="$profile/state"
export SIMCTL_CHILD_XDG_CONFIG_HOME="$profile/config"
export SIMCTL_CHILD_XDG_CACHE_HOME="$profile/cache"
file=$root/tmp/byo-smoke.txt
if [ -n "${BYO_PREVIEW_CAPTURE:-}" ]; then export SIMCTL_CHILD_BYO_CAPTURE_PREVIEW=1; fi
if [ -n "${BYO_PICKER_CAPTURE:-}" ]; then
    case "$BYO_PICKER_CAPTURE" in
        /*) ;;
        *) BYO_PICKER_CAPTURE="$PWD/$BYO_PICKER_CAPTURE" ;;
    esac
    export SIMCTL_CHILD_BYO_CAPTURE_PICKER=1
fi
if [ -n "${BYO_MENU_CAPTURE:-}" ]; then
    case "$BYO_MENU_CAPTURE" in
        /*) ;;
        *) BYO_MENU_CAPTURE="$PWD/$BYO_MENU_CAPTURE" ;;
    esac
    export SIMCTL_CHILD_BYO_CAPTURE_MENU=1
fi
rm -f "$file.captured"
if [ "${BYO_CONTACT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_CONTACT_TEST=1; fi
if [ "${BYO_FILE_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_FILE_TEST=1; fi
if [ "${BYO_POINTER_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_POINTER_TEST=1; fi
if [ "${BYO_MENU_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_MENU_TEST=1; fi
if [ "${BYO_TABLE_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_TABLE_TEST=1; fi
if [ "${BYO_TERMINAL_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_TERMINAL_TEST=1; fi
if [ "${BYO_VIEWER_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_VIEWER_TEST=1; fi
if [ "${BYO_PROSE_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PROSE_TEST=1; fi
if [ "${BYO_FONT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_FONT_TEST=1; fi
if [ "${BYO_PREVIEW_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PREVIEW_TEST=1; fi
if [ "${BYO_REACTION_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_REACTION_TEST=1; fi
if [ "${BYO_DRAFT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_DRAFT_TEST=1; fi
if [ "${BYO_MAIL_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_MAIL_TEST=1; fi
if [ "${BYO_CHARACTER_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_CHARACTER_TEST=1; fi
if [ "${BYO_GRID_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_GRID_TEST=1; fi
if [ "${BYO_SIGN_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_SIGN_TEST=1; BYO_PDF_TEST=1; fi
if [ "${BYO_TASK_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_TASK_TEST=1; fi
if [ "${BYO_NOTICE_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_NOTICE_TEST=1; fi
if [ "${BYO_DEVICE_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_DEVICE_TEST=1; fi
if [ "${BYO_AUDIO_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_AUDIO_TEST=1; fi
if [ "${BYO_SHOT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_SHOT_TEST=1; fi
if [ "${BYO_PIXEL_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PIXEL_TEST=1; fi
if [ "${BYO_NUMERIC_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_NUMERIC_TEST=1; fi
if [ "${BYO_ALERT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_ALERT_TEST=1; fi
if [ "${BYO_PDF_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PDF_TEST=1; fi
if [ "${BYO_CROP_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_CROP_TEST=1; fi
if [ "${BYO_PRINT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PRINT_TEST=1; fi
if [ "${BYO_WRAP_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_WRAP_TEST=1; fi
if [ "${BYO_FIELD_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_FIELD_TEST=1; fi
if [ "${BYO_BROWSER_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_BROWSER_TEST=1; fi
if [ "${BYO_CLIP_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_CLIP_TEST=1; fi
if [ "${BYO_PAINT_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_PAINT_TEST=1; fi
if [ "${BYO_INDEX_TEST:-}" = 1 ]; then export SIMCTL_CHILD_BYO_INDEX_TEST=1; fi
printf 'starting'  > "$file"
SIMCTL_CHILD_BYO_SIMULATOR_TEST=1 "$sim" launch --terminate-running-process "$device" org.byo.Native
for step in $(seq 1 120); do
    result=$(cat "$file" 2>/dev/null || true)
    case "$result" in
        preview)
            if [ -f "$file.captured" ]; then sleep 1; continue; fi
            "$sim" io "$device" screenshot "$BYO_PREVIEW_CAPTURE"
            touch "$file.captured"
            ;;
        menu)
            if [ -f "$file.captured" ]; then sleep 1; continue; fi
            "$sim" io "$device" screenshot "$BYO_MENU_CAPTURE"
            touch "$file.captured"
            ;;
        picker)
            "$sim" io "$device" screenshot "$BYO_PICKER_CAPTURE"
            printf 'painted' > "$file"
            ;;
        viewer-passed) echo "Passed image rotation and PDF navigation"; exit 0 ;;
        prose-passed) echo "Passed Help links"; exit 0 ;;
        font-passed) echo "Passed font specimen"; exit 0 ;;
        preview-passed) echo "Passed document preview"; exit 0 ;;
        reaction-passed) echo "Passed reaction panel"; exit 0 ;;
        draft-passed) echo "Passed Mail draft"; exit 0 ;;
        mail-passed) echo "Passed Mail sheet"; exit 0 ;;
        character-passed) echo "Passed Character Map"; exit 0 ;;
        grid-passed) echo "Passed grid selection and opening"; exit 0 ;;
        tasks-passed) echo "Passed background tasks"; exit 0 ;;
        notices-passed) echo "Passed notifications"; exit 0 ;;
        devices-passed) echo "Passed device data"; exit 0 ;;
        audio-passed) echo "Passed audio devices"; exit 0 ;;
        shot-passed) echo "Passed screenshot export"; exit 0 ;;
        pixel-passed) echo "Passed pixel sampling"; exit 0 ;;
        numeric-passed) echo "Passed numeric controls"; exit 0 ;;
        alerts-passed) echo "Passed native alerts"; exit 0 ;;
        pdf-passed) echo "Passed PDF annotations"; exit 0 ;;
        crop-passed) echo "Passed image cropping"; exit 0 ;;
        printing-passed) echo "Passed Print preview"; exit 0 ;;
        wrap-passed) echo "Passed Editor wrapping"; exit 0 ;;
        fields-passed) echo "Passed Multiline fields"; exit 0 ;;
        browser-passed) echo "Passed Browser sessions"; exit 0 ;;
        clip-passed) echo "Passed Clipboard History"; exit 0 ;;
        paint-passed) echo "Passed Paint pencil, undo, redo and PNG export"; exit 0 ;;
        index-passed) echo "Passed section jumps and selection preservation"; exit 0 ;;
        table-passed) echo "Passed table sizing and sorting"; exit 0 ;;
        terminal-passed) echo "Passed Terminal composition, keys, multiple file URLs and plain text drops"; exit 0 ;;
        contacts-passed) echo "Passed Contacts vCard import, edit and export"; exit 0 ;;
        files-passed) echo "Passed Explorer navigation, rename, search, refresh, transfers, clipboard formats and history"; exit 0 ;;
        pointer-passed) echo "Passed calendar create, edit, reload, search and reopen, pointer flag, reveal, cancellation and restart"; exit 0 ;;
        menus-passed) echo "Passed native menus and rich text"; exit 0 ;;
        passed) echo "Calendar edits and reopening, pointer cancellation and secondary actions, keyboard calculation and mode changes, Calculator history and bits, responsive layout, table sorting, window activation, navigation, Paint and scrolling palette, native color selection and dismissal, search, app switching, capture service, playback and full screen, recording and permission handling, opening documents, find and replace all with undo, font dialog and settings, dropping files, scrolling, tab switching, reordering, web app installation, isolated HTML, local browsing, download staging, tab retention and Terminal input and clipboard passed."; exit 0 ;;
        starting|running|calculated|navigated|painted|opening-window|checking-window|reactivating|closing-window|"") sleep 1 ;;
        *) echo "Failed at $result" >&2; exit 1 ;;
    esac
done
echo "Timed out after $result" >&2
exit 1
