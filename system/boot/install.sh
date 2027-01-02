#!/bin/sh
# Install BYO/OS, or put it into the file system of an image that is being made:
#
#   system/boot/install.sh [root of the file system]
#
# These variables change what it does and where things go, as distributions have different places for them:
#
#   PREFIX=/usr                     what is in bin, lib and share there finds each other, wherever this is
#   SYSCONFDIR=/etc                 only for PAM and fontconfig. Our programs always read /etc/byo-os
#   UNITDIR=$PREFIX/lib/systemd/system
#   QT_PLUGINS=                     a folder for plugins of Qt, such as lib/qt-6/plugins, if not that of Qt itself
#   PROFILE=debug                   installs a debug build
#   BUILD=no                        only installs what has been built
#   FETCH=no                        doesn't get fonts and icons, as they are there or there is no network
#
# See README.md for what else is needed.
set -eu

root=${1:-}
prefix=${PREFIX:-/usr}
etc=$root${SYSCONFDIR:-/etc}
units=$root${UNITDIR:-$prefix/lib/systemd/system}
cd "$(dirname "$0")/../.."
profile=${PROFILE:-release}
built=${CARGO_TARGET_DIR:-target}/$profile
case ${BUILD:-yes}-$profile in
  no-*) ;;
  *-release) cargo build --workspace --release ;;
  *) cargo build --workspace ;;
esac
if [ "${FETCH:-yes}" != no ]; then
  assets/fonts/fetch.sh
  assets/fonts/fetch-tuned.sh || echo "Without tuned letters, small ones without smooth edges are less good"
  assets/nudge/fetch.sh || echo "Without Nudge, emoji and icons are those of others"
fi

for name in orchestrator attach compositor controls text clipboard windows files archives devices devices-pipe remote remote-run remote-helper remote-shell transfer folders backup store buffer-feeds remote-host reach together remote-apps remote-desktop icons widgets widgets-standard background hardware search capture contacts permissions pickers places share shelf mail mailbox messages chat preview media characters localization dictionary input keyboard controllers accessibility speech dictation conversion-build inference wayland dbus install-package calendar weather network-firewall wallpapers versions components assistant passwords lock screensaver fonts apps popups menus settings toolkits panel desktop commands launcher explorer preferences terminal viewer player agenda reminders forecast stocks reader feedback address-book clipboard-history torrents containers disk-utility backup-browser device-center machines maps accessibility-inspector color-meter trackpad video-editor agents screenshot audio-recorder camera browser webview web-app keyring calculator photos solitaire minefield mixer editor notes paint font-book help icon-browser character-map lexicon task-manager disk-usage config-editor rules device-info licenses open about control-gallery podcasts translate translations installer install-system; do
  install -Dm755 "$built/byo-$name" "$root$prefix/bin/byo-$name"
done
for name in moon photo timer word; do
  install -Dm755 "$built/byo-widget-$name" "$root$prefix/bin/byo-widget-$name"
done
# The helper of Remote Apps for other systems, if ./build.sh --release --helpers has made them
for file in "$built"/byo-remote-helper-linux-* \
  "$built"/byo-remote-helper-macos-*; do
  [ ! -f "$file" ] || install -Dm755 "$file" "$root$prefix/bin/$(basename "$file")"
done
# Who has made what is in it, for the app that shows that
"$built/byo-licenses-collect" --root . "$root$prefix/share/byo-os/licenses.json"
for name in LICENSE-MIT LICENSE-APACHE; do
  install -Dm644 "$name" "$root$prefix/share/licenses/byo-os/$name"
done
install -Dm755 system/boot/byo-session "$root$prefix/bin/byo-session"
install -Dm755 system/boot/byo-greeter "$root$prefix/bin/byo-greeter"
install -Dm644 system/boot/greeter.toml "$root$prefix/share/byo-os/greeter.toml"
[ -e "$etc/pam.d/byo-lock" ] ||
  install -Dm644 system/boot/byo-lock.pam "$etc/pam.d/byo-lock"
# Only for those who want it, as all programs could type for others then
install -Dm644 system/boot/70-byo-controllers.rules "$root$prefix/share/byo-os/70-byo-controllers.rules"
mkdir -p "$units"
sed "s|/usr/bin/|$prefix/bin/|" system/boot/byo-os.service >"$units/byo-os.service"
chmod 644 "$units/byo-os.service"
# Lets the installer do its work, where there is one
mkdir -p "$root$prefix/share/polkit-1/actions"
sed "s|/usr/bin/|$prefix/bin/|" apps/installer/org.byo.Installer.policy \
  >"$root$prefix/share/polkit-1/actions/org.byo.Installer.policy"
install -Dm644 system/boot/system.toml "$root$prefix/share/byo-os/system.toml"
install -Dm644 system/boot/byo-os.desktop "$root$prefix/share/wayland-sessions/byo-os.desktop"
install -Dm644 system/boot/byo-portals.conf \
  "$root$prefix/share/xdg-desktop-portal/byo-portals.conf"
install -Dm644 services/dbus/byo.portal \
  "$root$prefix/share/xdg-desktop-portal/portals/byo.portal"
# With what isn't a program, but something that the window manager does
for file in apps/*/*.desktop apps/launcher/entries/*.desktop; do
  install -Dm644 "$file" "$root$prefix/share/applications/$(basename "$file")"
done
# Only programs in our sessions find these, see byo-session.
mkdir -p "$root$prefix/lib/byo-os/bin"
ln -sfn ../../../bin/byo-open "$root$prefix/lib/byo-os/bin/xdg-open"
ln -sfn ../../../bin/byo-open "$root$prefix/lib/byo-os/bin/open"
install -Dm644 system/boot/byo-mimeapps.list "$root$prefix/share/applications/byo-mimeapps.list"
mkdir -p "$root$prefix/share/byo-os"
# What it was built from, for reports about problems
{ [ -n "${REVISION:-}" ] && echo "$REVISION" || git rev-parse HEAD 2>/dev/null; } >"$root$prefix/share/byo-os/revision" ||
  rm -f "$root$prefix/share/byo-os/revision"
cp -R assets "$root$prefix/share/byo-os/"
# The look of Qt apps, for each Qt that can be built for
for qt in 5 6; do
  build=${CARGO_TARGET_DIR:-target}/qt$qt
  if command -v cmake >/dev/null &&
    cmake -S services/toolkits/qt -B "$build" -DQT=$qt ${QT_PLUGINS:+-DPLUGINS="$prefix/$QT_PLUGINS"} >/dev/null 2>&1 &&
    cmake --build "$build" && DESTDIR=$root cmake --install "$build"; then
    :
  else
    echo "There is no Qt $qt to build for, so its apps look as they always do"
  fi
done
# What tells us where GTK apps have their buttons
if command -v wayland-scanner >/dev/null && command -v cc >/dev/null; then
  services/toolkits/gtk/build.sh "$root$prefix/lib/byo-os/gtk"
fi
# What tells programs in Wine about it
if command -v x86_64-w64-mingw32-gcc >/dev/null; then
  mkdir -p "$root$prefix/share/byo-os/wine"
  x86_64-w64-mingw32-gcc -municode -mwindows -Os -s services/toolkits/wine/apply.c \
    -o "$root$prefix/share/byo-os/wine/apply.exe"
else
  echo "There is no MinGW, so programs in Wine look as they always do"
fi

# Other apps should have the same fonts, emoji and icons.
mkdir -p "$root$prefix/share/fonts" "$root$prefix/share/icons" "$etc/fonts/conf.d"
ln -sfn ../byo-os/assets/fonts "$root$prefix/share/fonts/byo-os"
install -Dm644 assets/fonts/60-byo-emoji.conf "$etc/fonts/conf.d/60-byo-emoji.conf"
if [ -d assets/nudge/icons ]; then
  ln -sfn ../byo-os/assets/nudge "$root$prefix/share/fonts/byo-os-nudge"
  ln -sfn ../byo-os/assets/nudge/icons/Nudge "$root$prefix/share/icons/Nudge"
fi
if [ -d assets/nudge/symbols ]; then
  mkdir -p "$root$prefix/share/symbols"
  ln -sfn ../byo-os/assets/nudge/symbols/Nudge "$root$prefix/share/symbols/Nudge"
fi
for name in icons/NudgeFlat symbols/NudgeFlat symbols/NudgeMonochrome; do
  if [ -d "assets/nudge/flat/$name" ]; then
    mkdir -p "$root$prefix/share/${name%/*}"
    ln -sfn "../byo-os/assets/nudge/flat/$name" "$root$prefix/share/$name"
  fi
done
for name in games crayons wine-icons; do
  if [ -d "assets/nudge/$name" ]; then
    ln -sfn "assets/nudge/$name" "$root$prefix/share/byo-os/$name"
  fi
done
if [ -d assets/nudge/themes ]; then
  ln -sfn assets/nudge/themes "$root$prefix/share/byo-os/theme-images"
fi
ln -sfn assets/themes "$root$prefix/share/byo-os/themes"
mkdir -p "$root$prefix/share/byo-os/menus"
cp services/menus/menus/*.toml "$root$prefix/share/byo-os/menus/"
mkdir -p "$root$prefix/share/byo-os/widgets"
cp services/widgets/widgets/*.toml "$root$prefix/share/byo-os/widgets/"
# The pages of Help: one next to each app, and those about everything else
mkdir -p "$root$prefix/share/byo-os/help"
cp apps/help/pages/*.md "$root$prefix/share/byo-os/help/"
for page in apps/*/HELP.md; do
  name=${page%/HELP.md}
  cp "$page" "$root$prefix/share/byo-os/help/${name##*/}.md"
done
mkdir -p "$root$prefix/share/byo-os/share"
cp services/share/targets/*.toml "$root$prefix/share/byo-os/share/"
