#!/bin/sh
# What the tests in run.py look at: colors, something to click, and a log of what it hears on stderr.
send() {
  printf '\033_B %s \033\\' "$1"
}

send '
  +view root class="flex flex-col w-full h-full bg-zinc-100 p-6 gap-4" focusable autofocus events="keydown" {
    +text title content="BYO/OS on a console" class="text-3xl text-zinc-900"
    +view colors class="flex flex-row w-full h-16 gap-2" {
      +view red class="flex-1 bg-red-500 rounded-lg"
      +view green class="flex-1 bg-green-500 rounded-lg"
      +view blue class="flex-1 bg-blue-500 rounded-lg"
      +view gray class="flex-1 bg-gradient-to-r from-black to-white"
    }
    +view area class="flex-1 w-full bg-white border border-zinc-300 rounded-lg p-4 cursor-pointer" events="click,pointermove,scroll" {
      +text typed content="Type something" class="text-xl text-zinc-700"
    }
  }
'

send '#observe screen'
typed=
tab=$(printf '\t')
IFS=
while read -r line; do
  case $line in
    *'!keydown '*)
      seq=${line#*'!keydown '}
      send "!ack keydown ${seq%% *} handled=true"
      key=${line#* key=}
      key=${key%% *}
      echo "key $key" >&2
      case $key in
        ?) typed=$typed$key && send "@text typed content=\"$typed\"" ;;
        # What settings would say about the main screen
        F5) send "+screen-settings s name=$screen mode=640x480" ;;
        F6) send "+screen-settings s name=$screen depth=16" ;;
        F7) send "+screen-settings s name=$screen mode=800x600 depth=8" ;;
        F8) send "+screen-settings s name=$screen mode=1x1 depth=3" ;;
        F9) send "+screen-settings s name=$screen" ;;
        F11) send "+screen-settings s name=$screen depth=32" ;;
        F10) send "+screen-settings s name=$screen orientation=portrait" ;;
        Enter) send '@view area class="flex-1 w-full bg-amber-200 rounded-lg p-4"' ;;
      esac
      ;;
    *'!click '* | *'!pointermove '* | *'!scroll '*)
      kind=${line#*'!'}
      kind=${kind%% *}
      seq=${line#*"!$kind "}
      send "!ack $kind ${seq%% *} handled=true"
      echo "$kind ${line#* }" >&2
      ;;
  esac
  case $line in
    *'+screen '*)
      case $line in
        *' main '*)
          screen=${line#*'+screen compositor:'}
          screen=${screen%% *}
          ;;
      esac
      echo "screen ${line#*'+screen '}" >&2
      ;;
  esac
done
echo "end$tab" >&2
