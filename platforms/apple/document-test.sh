#!/bin/sh
# Exercise the same Launch Services event Finder uses for Open With.
set -eu
if [ "${BYO_SIGN_TEST:-}" = 1 ]; then BYO_PDF_TEST=1; fi
dir=$(mktemp -d)
export BYO_TEST_HOME="$dir"
trap 'python3 -c "import os, shutil; shutil.rmtree(os.environ[\"BYO_TEST_HOME\"])"' EXIT
file="$dir/Fruit #1 🍐.txt"
printf 'Orchard 🍐' > "$file"
open -n -W -a "$PWD/target/apple/macosx/BYO.app" --env BYO_DOCUMENT_TEST=1 --env "BYO_SITE_PORT=${BYO_SITE_PORT:-}" --env "BYO_DOWNLOAD_PORT=${BYO_DOWNLOAD_PORT:-}" --env "BYO_PROSE_TEST=${BYO_PROSE_TEST:-}" --env "BYO_FONT_TEST=${BYO_FONT_TEST:-}" --env "BYO_PREVIEW_TEST=${BYO_PREVIEW_TEST:-}" --env "BYO_GRID_TEST=${BYO_GRID_TEST:-}" --env "BYO_CHARACTER_TEST=${BYO_CHARACTER_TEST:-}" --env "BYO_MAIL_TEST=${BYO_MAIL_TEST:-}" --env "BYO_DRAFT_TEST=${BYO_DRAFT_TEST:-}" --env "BYO_REACTION_TEST=${BYO_REACTION_TEST:-}" --env "BYO_SIGN_TEST=${BYO_SIGN_TEST:-}" --env "BYO_AUDIO_TEST=${BYO_AUDIO_TEST:-}" --env "BYO_DEVICE_TEST=${BYO_DEVICE_TEST:-}" --env "BYO_TASK_TEST=${BYO_TASK_TEST:-}" --env "BYO_NOTICE_TEST=${BYO_NOTICE_TEST:-}" --env "BYO_PIXEL_TEST=${BYO_PIXEL_TEST:-}" --env "BYO_NUMERIC_TEST=${BYO_NUMERIC_TEST:-}" --env "BYO_ALERT_TEST=${BYO_ALERT_TEST:-}" --env "BYO_PDF_TEST=${BYO_PDF_TEST:-}" --env "BYO_CROP_TEST=${BYO_CROP_TEST:-}" --env "BYO_CROP_CAPTURE=${BYO_CROP_CAPTURE:-}" --env "BYO_PRINT_TEST=${BYO_PRINT_TEST:-}" --env "BYO_WRAP_TEST=${BYO_WRAP_TEST:-}" --env "BYO_FIELD_TEST=${BYO_FIELD_TEST:-}" --env "BYO_BROWSER_TEST=${BYO_BROWSER_TEST:-}" --env "BYO_CLIP_TEST=${BYO_CLIP_TEST:-}" --env "BYO_PAINT_TEST=${BYO_PAINT_TEST:-}" --env "BYO_INDEX_TEST=${BYO_INDEX_TEST:-}" --env "BYO_TABLE_TEST=${BYO_TABLE_TEST:-}" --env "BYO_TERMINAL_TEST=${BYO_TERMINAL_TEST:-}" --env "BYO_POINTER_TEST=${BYO_POINTER_TEST:-}" --env "BYO_CONTACT_TEST=${BYO_CONTACT_TEST:-}" --env "BYO_FILE_TEST=${BYO_FILE_TEST:-}" --env "BYO_POINTER_CAPTURE=$PWD/target/apple/mac-pointer.png" \
  --env "XDG_DATA_HOME=$dir/data" --env "XDG_CONFIG_HOME=$dir/config" \
  --env "XDG_STATE_HOME=$dir/state" --env "XDG_CACHE_HOME=$dir/cache" \
  --stdout "$dir/output" --stderr "$dir/errors" "$file" --args -ApplePersistenceIgnoreState YES
cat "$dir/output"
expected="Passed Launch Services document delivery"
if [ "${BYO_TABLE_TEST:-}" = 1 ]; then expected="Passed native table"; fi
if [ "${BYO_TERMINAL_TEST:-}" = 1 ]; then expected="Passed Terminal"; fi
if [ "${BYO_FILE_TEST:-}" = 1 ]; then expected="Passed Explorer navigation"; fi
if [ "${BYO_CONTACT_TEST:-}" = 1 ]; then expected="Passed Contacts"; fi
if [ "${BYO_POINTER_TEST:-}" = 1 ]; then expected="Passed pointer flag"; fi
if [ "${BYO_PROSE_TEST:-}" = 1 ]; then expected="Passed Help links"; fi
if [ "${BYO_FONT_TEST:-}" = 1 ]; then expected="Passed font specimen"; fi
if [ "${BYO_PREVIEW_TEST:-}" = 1 ]; then expected="Passed document preview"; fi
if [ "${BYO_REACTION_TEST:-}" = 1 ]; then expected="Passed reaction panel"; fi
if [ "${BYO_DRAFT_TEST:-}" = 1 ]; then expected="Passed Mail draft"; fi
if [ "${BYO_MAIL_TEST:-}" = 1 ]; then expected="Passed Mail sheet"; fi
if [ "${BYO_CHARACTER_TEST:-}" = 1 ]; then expected="Passed Character Map"; fi
if [ "${BYO_GRID_TEST:-}" = 1 ]; then expected="Passed grid selection"; fi
if [ "${BYO_TASK_TEST:-}" = 1 ]; then expected="Passed background tasks"; fi
if [ "${BYO_NOTICE_TEST:-}" = 1 ]; then expected="Passed notifications"; fi
if [ "${BYO_DEVICE_TEST:-}" = 1 ]; then expected="Passed device data"; fi
if [ "${BYO_AUDIO_TEST:-}" = 1 ]; then expected="Passed audio devices"; fi
if [ "${BYO_PIXEL_TEST:-}" = 1 ]; then expected="Passed pixel sampling"; fi
if [ "${BYO_NUMERIC_TEST:-}" = 1 ]; then expected="Passed numeric controls"; fi
if [ "${BYO_ALERT_TEST:-}" = 1 ]; then expected="Passed native alerts"; fi
if [ "${BYO_PDF_TEST:-}" = 1 ]; then expected="Passed PDF annotations"; fi
if [ "${BYO_CROP_TEST:-}" = 1 ]; then expected="Passed image cropping"; fi
if [ "${BYO_PRINT_TEST:-}" = 1 ]; then expected="Passed Print preview"; fi
if [ "${BYO_WRAP_TEST:-}" = 1 ]; then expected="Passed Editor wrapping"; fi
if [ "${BYO_FIELD_TEST:-}" = 1 ]; then expected="Passed Multiline fields"; fi
if [ "${BYO_BROWSER_TEST:-}" = 1 ]; then expected="Passed Browser sessions"; fi
if [ "${BYO_CLIP_TEST:-}" = 1 ]; then expected="Passed Clipboard History"; fi
if [ "${BYO_PAINT_TEST:-}" = 1 ]; then expected="Passed Paint pencil"; fi
if [ "${BYO_INDEX_TEST:-}" = 1 ]; then expected="Passed section index"; fi
if ! grep -q "$expected" "$dir/output"; then
  cat "$dir/errors" >&2
  exit 1
fi
