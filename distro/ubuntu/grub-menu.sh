#!/bin/sh
# A part of the menu of the boot loader, after that for other systems, which shows the menu for a while if there are any.
# If there are none, and GRUB can't see whether the last start has failed, Esc opens the menu for a second.
set -e
[ "$(stat --file-system --format=%T /boot/grub)" = btrfs ] || exit 0
cat <<'END'
if [ "${timeout}" = 0 ]; then
  set timeout_style=hidden
  set timeout=1
fi
END
