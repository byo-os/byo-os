#!/bin/bash
# A window in several languages, in a few lines of bash. Change the language while it is open:
#
#   byo-settings write region language ja
#
# The texts are in `po`. “Cancel” and “Delete” aren't, as everyone has those.

here=$(cd "$(dirname "$0")" && pwd)
count=3

send() {
  printf '\e_B %s \e\\' "$1"
}

send "
  +catalog main path=\"$here/po\"
  +t title message=Notes
  +t left message=\"{count} note\" plural=\"{count} notes\" arg-count=$count
  +t shared message=\"{name} shared a note with you\" arg-name=\"Ana (2)\" arg-gender=female
  +t ask message=\"Delete “{title}”?\" arg-title=\"Plan B.txt\"
  +t new message=\"New Note\"
  +t cancel message=Cancel
  +t delete message=Delete
  +app-window sample title=\$t(title) width=360 height=250 x=200 y=160 {
    +view body class=\"dir-auto w-full h-full flex-col gap-3 p-4 skin-window-content rounded-b-concentric\" {
      +text count content=\$t(left) class=\"w-full text-xl font-bold text-fg\"
      +text shared-text content=\$t(shared) class=\"w-full text-sm text-fg\"
      +text ask-text content=\$t(ask) class=\"w-full text-sm text-fg\"
      +t status message=\"{size, bytes} used\" arg-size=2500000000 class=\"text-xs text-fg-muted\"
      +view space class=\"flex-1\"
      +view row class=\"w-full flex-row gap-2\" {
        +button add label=\$t(new)
        +view between class=\"flex-1\"
        +button no label=\$t(cancel)
        +button remove label=\$t(delete) variant=primary
      }
    }
  }"

# Every message ends with ESC and a backslash.
while IFS= read -r -d '\' message; do
  if [[ $message =~ \!(press|close)\ ([0-9]+)\ ([a-z]+) ]]; then
    send "!ack ${BASH_REMATCH[1]} ${BASH_REMATCH[2]} handled=true"
    case ${BASH_REMATCH[3]} in
      add) count=$((count + 1)) ;;
      remove) count=$((count > 0 ? count - 1 : 0)) ;;
      *) exit ;;
    esac
    send "@t left arg-count=$count"
  fi
done
