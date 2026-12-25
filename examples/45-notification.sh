#!/bin/bash
# A notification, a tray icon with a menu, and what is playing, for the panel to show
#
#   cargo run -p byo-orchestrator, with this as another process next to byo-panel
#
# See services/DESKTOP.md.

send() {
  printf '\e_B %s \e\\' "$1"
}

menu='@tray-item cloud { +menu cloud-menu {
  +menu-item sync label="Sync now"
  +menu-item line type=separator
  +menu-item more label=More { +menu-item quit label=Quit shortcut="Ctrl+Q" }
} }'

send '
  +tray-item cloud title="Cloud" status=active tooltip="Up to date" has-menu
  +media-player music app="Music" title="Song" artist="Ana" status=playing can="play pause"
  +notification mail app="Mail" summary="Ana" body="Lunch?" {
    +action reply label="Reply"
    +action delete label="Delete"
  }
'

while IFS= read -r -d '\' message; do
  # !kind seq target …
  if [[ $message =~ !([a-z-]+)\ ([0-9]+)\ ([a-z_]+) ]]; then
    kind=${BASH_REMATCH[1]} target=${BASH_REMATCH[3]}
    send "!ack $kind ${BASH_REMATCH[2]} handled=true"
    case "$kind $target" in
      "open-menu cloud" | "activate cloud") send "$menu" ;;
      "close-menu cloud" | "activate sync") send '-menu cloud-menu' ;;
      "close mail" | "activate reply" | "activate delete") send '-notification mail' ;;
      "play-pause music")
        [ "$status" = paused ] && status=playing || status=paused
        send "@media-player music status=$status" ;;
      "activate quit") exit ;;
    esac
  fi
done
