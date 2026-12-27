#!/bin/sh
# Get the newest code, fonts and icons. After that, ./build.sh builds it, and ./run.sh starts it.
#
#   ./update.sh          all of it
#   ./update.sh --user   also link the icons and the emoji font into ~/.local/share
#                        (always on a Mac, where only our programs look there)
set -eu
cd "$(dirname "$0")"

# All in braces, so that it is read before `git pull` changes this file.
{
  user=""
  case ${1:-} in
    "") ;;
    --user) user=yes ;;
    # What the first version of this script calls after it got this one
    --here) shift && exec ./build.sh "$@" ;;
    *)
      sed -n '2,/^set/s/^# \{0,1\}//p' "$0"
      case $1 in -h | --help) exit ;; *) exit 2 ;; esac
      ;;
  esac

  echo "==> Getting the newest code"
  git pull --ff-only

  # Everything works without these, such as when there is no network.
  echo "==> Fonts and icons"
  sh assets/fonts/fetch.sh || echo "Couldn't get all fonts. Going on without the rest." >&2
  if sh assets/nudge/fetch.sh; then
    link=${XDG_DATA_HOME:-$HOME/.local/share}/icons/Nudge
    if [ -n "$user" ] || [ "$(uname)" = Darwin ] || [ "$(readlink "$link" || :)" = "$PWD/assets/nudge/icons/Nudge" ]; then
      sh assets/nudge/fetch.sh --user
    fi
  else
    echo "Couldn't get all icons. Going on with what is there." >&2
  fi

  echo "==> Done. Now ./build.sh"
  exit
}
