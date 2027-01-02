#!/bin/bash
# The window in the pictures of themes, with some of everything in it. `make.sh` has the orchestrator start it.
#
#   demo.sh <file> <width> <height>
#
# It writes where the frame of the window is into the file, again and again.

send() {
  printf '\e_B %s \e\\' "$1"
}

items=
for i in 0 1 2 3 4 5 6 7 8 9 10 11; do
  look=skin-list-label
  [ $i = 1 ] && look="$look skin-list-label-selected"
  items="$items +list-item i$i index=$i class=\"flex-row items-center px-1\" {
    +text i$i-label content=\"Item $((i + 1))\" class=\"text-sm $look\"
  }"
done

send "
  +app-window sample title=\"Sample\" width=$2 height=$3 x=200 y=160 menus=bar {
    +view body class=\"w-full h-full flex-row skin-window-content rounded-b-concentric overflow-clip\" {
      +view side class=\"w-[78px] h-full shrink-0 flex-col skin-sidebar border-r border-line\" {
        +source-list places count=4 selected=1 class=\"w-full flex-1 min-h-0\" {
          +source-item p0 second=none index=0 label=\"Inbox\"
          +source-item p1 second=none index=1 label=\"Notes\"
          +source-item p2 second=none index=2 label=\"Lists\"
          +source-item p3 second=none index=3 label=\"Files\"
        }
      }
      +view main class=\"flex-1 min-w-0 h-full flex-col gap-2 p-2\" {
        +view row class=\"w-full shrink-0 flex-row items-center gap-2\" {
          +button ok label=\"OK\" variant=primary
          +checkbox on label=\"On\" checked=true
        }
        +list-view items count=12 item-height=22 selected=1 class=\"w-full flex-1 min-h-0\" { $items }
      }
    }
  }
  +menu bar window=sample {
    +menu-item file label=\"File\" { +menu-item close label=\"Close\" }
    +menu-item edit label=\"Edit\" { +menu-item copy label=\"Copy\" }
    +menu-item view label=\"View\" { +menu-item larger label=\"Zoom In\" }
  }"

# Until it is drawn, nobody knows where it is.
n=0
while sleep 1; do
  send "?measure $n sample"
  n=$((n + 1))
done &
asks=$!
trap 'kill $asks' EXIT

number='"?(-?[0-9.]+)"?'
# Every message ends with ESC and a backslash.
while IFS= read -r -d '\' message; do
  if [[ $message =~ \.measure.*\ x=$number\ y=$number ]]; then
    echo "${BASH_REMATCH[1]} ${BASH_REMATCH[2]}" >"$1"
  fi
done
