#!/bin/sh
# Install BYO/OS, or put it into the file system of an image that is being made:
#
#   system/boot/install.sh [root of the file system]
#
# PROFILE=debug installs a debug build. See README.md for what else is needed.
set -eu

root=${1:-}
cd "$(dirname "$0")/../.."
profile=${PROFILE:-release}
case $profile in
  release) cargo build --workspace --release ;;
  *) cargo build --workspace ;;
esac
assets/fonts/fetch.sh
assets/fonts/fetch-tuned.sh || echo "Without tuned letters, small ones without smooth edges are less good"
assets/nudge/fetch.sh || echo "Without Nudge, emoji and icons are those of others"

for name in orchestrator attach compositor controls text clipboard windows files archives devices devices-pipe remote remote-run remote-helper remote-shell transfer folders backup store buffer-feeds remote-host reach together remote-apps remote-desktop icons widgets widgets-standard hardware search capture contacts permissions pickers share shelf mail mailbox messages chat preview media characters dictionary input keyboard speech dictation conversion-build wayland dbus install-package calendar weather network-firewall wallpapers versions components assistant passwords lock screensaver fonts apps popups menus settings toolkits panel desktop commands launcher explorer preferences terminal viewer player agenda reminders forecast stocks reader feedback address-book clipboard-history torrents containers disk-utility backup-browser device-center machines maps color-meter trackpad video-editor agents screenshot audio-recorder camera browser webview web-app keyring calculator photos solitaire minefield mixer editor notes paint font-book help icon-browser character-map lexicon task-manager disk-usage config-editor rules device-info licenses open; do
  install -Dm755 "${CARGO_TARGET_DIR:-target}/$profile/byo-$name" "$root/usr/bin/byo-$name"
done
for name in moon photo timer word; do
  install -Dm755 "${CARGO_TARGET_DIR:-target}/$profile/byo-widget-$name" "$root/usr/bin/byo-widget-$name"
done
# The helper of Remote Apps for other systems, if ./build.sh --release --helpers has made them
for file in "${CARGO_TARGET_DIR:-target}/$profile"/byo-remote-helper-linux-* \
  "${CARGO_TARGET_DIR:-target}/$profile"/byo-remote-helper-macos-*; do
  [ ! -f "$file" ] || install -Dm755 "$file" "$root/usr/bin/$(basename "$file")"
done
# Who has made what is in it, for the app that shows that
"${CARGO_TARGET_DIR:-target}/$profile/byo-licenses-collect" --root . "$root/usr/share/byo-os/licenses.json"
for name in LICENSE-MIT LICENSE-APACHE; do
  install -Dm644 "$name" "$root/usr/share/licenses/byo-os/$name"
done
install -Dm755 system/boot/byo-session "$root/usr/bin/byo-session"
install -Dm755 system/boot/byo-greeter "$root/usr/bin/byo-greeter"
install -Dm644 system/boot/greeter.toml "$root/usr/share/byo-os/greeter.toml"
[ -e "$root/etc/pam.d/byo-lock" ] ||
  install -Dm644 system/boot/byo-lock.pam "$root/etc/pam.d/byo-lock"
install -Dm644 system/boot/byo-os.service "$root/usr/lib/systemd/system/byo-os.service"
install -Dm644 system/boot/system.toml "$root/usr/share/byo-os/system.toml"
install -Dm644 system/boot/byo-os.desktop "$root/usr/share/wayland-sessions/byo-os.desktop"
install -Dm644 system/boot/byo-portals.conf \
  "$root/usr/share/xdg-desktop-portal/byo-portals.conf"
install -Dm644 services/dbus/byo.portal \
  "$root/usr/share/xdg-desktop-portal/portals/byo.portal"
# With what isn't a program, but something that the window manager does
for file in apps/*/*.desktop apps/launcher/entries/*.desktop; do
  install -Dm644 "$file" "$root/usr/share/applications/$(basename "$file")"
done
# Only programs in our sessions find these, see byo-session.
mkdir -p "$root/usr/lib/byo-os/bin"
ln -sfn ../../../bin/byo-open "$root/usr/lib/byo-os/bin/xdg-open"
ln -sfn ../../../bin/byo-open "$root/usr/lib/byo-os/bin/open"
install -Dm644 system/boot/byo-mimeapps.list "$root/usr/share/applications/byo-mimeapps.list"
mkdir -p "$root/usr/share/byo-os"
# What it was built from, for reports about problems
git rev-parse HEAD >"$root/usr/share/byo-os/revision" 2>/dev/null || rm -f "$root/usr/share/byo-os/revision"
cp -R assets "$root/usr/share/byo-os/"
# The look of Qt apps, for each Qt that can be built for
for qt in 5 6; do
  build=${CARGO_TARGET_DIR:-target}/qt$qt
  if command -v cmake >/dev/null &&
    cmake -S services/toolkits/qt -B "$build" -DQT=$qt >/dev/null 2>&1; then
    cmake --build "$build" && DESTDIR=$root cmake --install "$build"
  else
    echo "There is no Qt $qt to build for, so its apps look as they always do"
  fi
done
# What tells us where GTK apps have their buttons
if command -v wayland-scanner >/dev/null && command -v cc >/dev/null; then
  services/toolkits/gtk/build.sh "$root/usr/lib/byo-os/gtk"
fi
# What tells programs in Wine about it
if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  mkdir -p "$root/usr/share/byo-os/wine"
  x86_64-w64-mingw32-gcc -municode -mwindows -Os -s services/toolkits/wine/apply.c \
    -o "$root/usr/share/byo-os/wine/apply.exe"
else
  echo "There is no MinGW, so programs in Wine look as they always do"
fi

# Other apps should have the same fonts, emoji and icons.
mkdir -p "$root/usr/share/fonts" "$root/usr/share/icons" "$root/etc/fonts/conf.d"
ln -sfn ../byo-os/assets/fonts "$root/usr/share/fonts/byo-os"
install -Dm644 assets/fonts/60-byo-emoji.conf "$root/etc/fonts/conf.d/60-byo-emoji.conf"
if [ -d assets/nudge/icons ]; then
  ln -sfn ../byo-os/assets/nudge "$root/usr/share/fonts/byo-os-nudge"
  ln -sfn ../byo-os/assets/nudge/icons/Nudge "$root/usr/share/icons/Nudge"
fi
if [ -d assets/nudge/symbols ]; then
  mkdir -p "$root/usr/share/symbols"
  ln -sfn ../byo-os/assets/nudge/symbols/Nudge "$root/usr/share/symbols/Nudge"
fi
for name in icons/NudgeFlat symbols/NudgeFlat symbols/NudgeMonochrome; do
  if [ -d "assets/nudge/flat/$name" ]; then
    mkdir -p "$root/usr/share/${name%/*}"
    ln -sfn "../byo-os/assets/nudge/flat/$name" "$root/usr/share/$name"
  fi
done
for name in games crayons wine-icons; do
  if [ -d "assets/nudge/$name" ]; then
    ln -sfn "assets/nudge/$name" "$root/usr/share/byo-os/$name"
  fi
done
if [ -d assets/nudge/themes ]; then
  ln -sfn assets/nudge/themes "$root/usr/share/byo-os/theme-images"
fi
ln -sfn assets/themes "$root/usr/share/byo-os/themes"
mkdir -p "$root/usr/share/byo-os/menus"
cp services/menus/menus/*.toml "$root/usr/share/byo-os/menus/"
mkdir -p "$root/usr/share/byo-os/widgets"
cp services/widgets/widgets/*.toml "$root/usr/share/byo-os/widgets/"
# The pages of Help: one next to each app, and those about everything else
mkdir -p "$root/usr/share/byo-os/help"
cp apps/help/pages/*.md "$root/usr/share/byo-os/help/"
for page in apps/*/HELP.md; do
  name=${page%/HELP.md}
  cp "$page" "$root/usr/share/byo-os/help/${name##*/}.md"
done
mkdir -p "$root/usr/share/byo-os/share"
cp services/share/targets/*.toml "$root/usr/share/byo-os/share/"
