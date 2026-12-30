//! Which symbols and icons of themes mean the same.
//!
//! Nobody has a list of that, so this is ours: names of the freedesktop.org specification, and of what most
//! themes have besides, each with the symbols that our programs use for it. The best is the first of its set.

use std::collections::HashMap;
use std::sync::LazyLock;

/// The names in a line mean the same. Those without a prefix are of themes.
const SAME: &str = "
sf:chevron.left sf:arrow.left go-previous
sf:chevron.right sf:arrow.right go-next
sf:chevron.up sf:arrow.up go-up
sf:chevron.down sf:arrow.down go-down
sf:arrow.up.to.line go-top
sf:arrow.down.to.line go-bottom
sf:arrow.left.to.line go-first
sf:arrow.right.to.line go-last
sf:arrow.turn.down.right go-jump
sf:house go-home user-home
sf:plus list-add
sf:minus list-remove
sf:xmark window-close
sf:xmark.octagon process-stop
sf:doc.on.doc edit-copy
sf:scissors edit-cut
sf:doc.on.clipboard edit-paste
sf:trash edit-delete user-trash
sf:trash.fill user-trash-full
sf:delete.left edit-clear
sf:arrow.uturn.backward edit-undo
sf:arrow.uturn.forward edit-redo
sf:magnifyingglass edit-find system-search
sf:checkmark.circle edit-select-all
sf:pencil document-edit
sf:square.and.pencil document-new
sf:doc.badge.plus document-new
sf:folder folder document-open
sf:clock document-open-recent
sf:square.and.arrow.down document-save document-import
sf:square.and.arrow.down.on.square document-save-as
sf:square.and.arrow.up document-send document-export emblem-shared
sf:printer document-print printer
sf:doc.text.magnifyingglass document-print-preview
sf:info.circle document-properties dialog-information help-about
sf:arrow.counterclockwise document-revert
sf:folder.badge.plus folder-new
sf:folder.fill folder
sf:arrow.up.folder go-up
sf:arrow.down.circle folder-download
sf:tray.full folder-documents
sf:music.note folder-music audio-x-generic
sf:photo folder-pictures image-x-generic
sf:film folder-videos video-x-generic
sf:externaldrive.connected.to.line.below folder-remote network-server
sf:bookmark bookmark-new
sf:star.fill starred emblem-favorite
sf:star non-starred
sf:plus.rectangle.on.rectangle tab-new
sf:macwindow.badge.plus window-new
sf:plus.magnifyingglass zoom-in
sf:minus.magnifyingglass zoom-out
sf:1.magnifyingglass zoom-original
sf:arrow.up.left.and.arrow.down.right view-fullscreen zoom-fit-best
sf:arrow.down.right.and.arrow.up.left view-restore
sf:arrow.clockwise view-refresh
sf:list.bullet view-list view-list-bullet format-list-unordered
sf:list.bullet.indent view-list-tree
sf:list.number format-list-ordered view-list-ordered
sf:square.grid.2x2 view-grid
sf:rectangle.split.3x1 view-column
sf:arrow.up.arrow.down view-sort-ascending
sf:line.3.horizontal.decrease view-filter
sf:pin.fill view-pin
sf:eye view-reveal
sf:eye.slash view-private view-hidden
sf:sidebar.left sidebar-show
sf:sidebar.right sidebar-show-right
sf:ellipsis view-more
sf:line.3.horizontal open-menu
sf:bold format-text-bold
sf:italic format-text-italic
sf:underline format-text-underline
sf:strikethrough format-text-strikethrough
sf:text.alignleft format-justify-left
sf:text.aligncenter format-justify-center
sf:text.alignright format-justify-right
sf:text.justify format-justify-fill
sf:increase.indent format-indent-more
sf:decrease.indent format-indent-less
sf:link insert-link
sf:photo insert-image
sf:textformat preferences-desktop-font
sf:rotate.left object-rotate-left
sf:rotate.right object-rotate-right
sf:arrow.left.and.right.righttriangle.left.righttriangle.right object-flip-horizontal
sf:arrow.up.and.down.righttriangle.up.righttriangle.down object-flip-vertical
sf:play.fill media-playback-start
sf:pause.fill media-playback-pause
sf:stop.fill media-playback-stop
sf:record.circle media-record
sf:backward.fill media-seek-backward media-skip-backward
sf:forward.fill media-seek-forward media-skip-forward
sf:backward.end.fill media-skip-backward
sf:forward.end.fill media-skip-forward
sf:shuffle media-playlist-shuffle
sf:repeat media-playlist-repeat
sf:eject media-eject
sf:speaker.slash.fill sf:speaker.slash audio-volume-muted
sf:speaker.fill sf:speaker.wave.1.fill audio-volume-low
sf:speaker.wave.2.fill sf:speaker.wave.2 audio-volume-medium
sf:speaker.wave.3.fill sf:speaker.wave.3 audio-volume-high
sf:mic.fill sf:mic audio-input-microphone microphone-sensitivity-high
sf:mic.slash.fill sf:mic.slash microphone-sensitivity-muted
sf:headphones audio-headphones
sf:hifispeaker audio-speakers
sf:sun.max.fill sf:sun.max display-brightness weather-clear
sf:moon.fill sf:moon.stars weather-clear-night
sf:cloud weather-overcast
sf:cloud.sun weather-few-clouds
sf:cloud.moon weather-few-clouds-night
sf:cloud.rain weather-showers
sf:cloud.drizzle weather-showers-scattered
sf:cloud.snow weather-snow
sf:cloud.bolt weather-storm
sf:cloud.fog weather-fog
sf:exclamationmark.triangle dialog-warning
sf:xmark.octagon.fill dialog-error
sf:questionmark.circle dialog-question help-contents help-browser
sf:key.fill dialog-password
sf:lock.fill sf:lock system-lock-screen changes-prevent
sf:lock.open changes-allow
sf:power system-shutdown
sf:arrow.triangle.2.circlepath emblem-synchronizing
sf:rectangle.portrait.and.arrow.right system-log-out
sf:gearshape preferences-system emblem-system
sf:gearshape.2 applications-system
sf:play.rectangle applications-multimedia
sf:gamecontroller applications-games input-gaming
sf:globe web-browser applications-internet
sf:hammer applications-development
sf:paintpalette applications-graphics
sf:paintbrush.fill preferences-desktop-theme
sf:display video-display preferences-desktop-display
sf:desktopcomputer computer
sf:laptopcomputer computer-laptop
sf:keyboard.fill sf:keyboard input-keyboard
sf:computermouse input-mouse
sf:rectangle.and.hand.point.up.left input-touchpad
sf:ipad input-tablet
sf:iphone phone
sf:camera camera-photo
sf:video camera-video
sf:web.camera camera-web
sf:scanner scanner
sf:internaldrive.fill sf:internaldrive drive-harddisk
sf:externaldrive drive-removable-media
sf:opticaldisc media-optical
sf:sdcard media-flash
sf:cpu.fill sf:cpu cpu
sf:wifi network-wireless
sf:wifi.slash network-wireless-offline network-offline
sf:cable.connector network-wired
sf:network network-workgroup
sf:wave.3.right bluetooth
sf:battery.100 battery battery-full
sf:battery.75 battery-good
sf:battery.25 battery-low
sf:battery.0 battery-caution battery-empty
sf:battery.100.bolt battery-full-charging
sf:envelope mail-unread mail-message-new
sf:envelope.open mail-read
sf:arrowshape.turn.up.left mail-reply-sender
sf:arrowshape.turn.up.left.2 mail-reply-all
sf:arrowshape.turn.up.right mail-forward
sf:paperplane mail-send
sf:paperclip mail-attachment
sf:tray.and.arrow.down mail-send-receive
sf:flag mail-mark-important emblem-important
sf:xmark.bin mail-mark-junk
sf:person avatar-default
sf:person.2 system-users
sf:person.badge.plus contact-new
sf:book x-office-address-book
sf:calendar x-office-calendar
sf:calendar.badge.plus appointment-new
sf:alarm appointment-soon alarm
sf:phone call-start
sf:phone.down call-stop
sf:bell preferences-system-notifications
sf:doc text-x-generic
sf:doc.text accessories-text-editor text-editor
sf:doc.richtext x-office-document
sf:tablecells x-office-spreadsheet
sf:play.rectangle.on.rectangle x-office-presentation
sf:shippingbox.fill sf:shippingbox package-x-generic
sf:function accessories-calculator
sf:terminal utilities-terminal
sf:chart.xyaxis.line utilities-system-monitor
sf:folder.fill system-file-manager
sf:puzzlepiece.extension.fill application-x-addon
sf:accessibility preferences-desktop-accessibility
sf:character.bubble preferences-desktop-locale
sf:mappin.and.ellipse mark-location
sf:location find-location
sf:textformat.abc.dottedunderline tools-check-spelling
sf:wifi network-wireless-signal-excellent
";

/// All names with their prefix, by each of them
static KNOWN: LazyLock<HashMap<&str, Vec<&str>>> = LazyLock::new(|| {
    let mut known: HashMap<&str, Vec<&str>> = HashMap::new();
    for line in SAME.lines() {
        for name in line.split_whitespace() {
            let is_symbol = name.starts_with("sf:");
            let others = line.split_whitespace();
            let others = others.filter(|o| o.starts_with("sf:") != is_symbol);
            let all = known.entry(name).or_default();
            for other in others {
                if !all.contains(&other) {
                    all.push(other);
                }
            }
        }
    }
    known
});

/// The names in another set that mean the same as one, the best first
pub fn of(full: &str) -> Vec<String> {
    let name = match full.strip_prefix("fd:") {
        Some(name) => name.trim_end_matches("-symbolic"),
        None if full.starts_with("sf:") => full,
        None => return Vec::new(),
    };
    let others = KNOWN.get(name).into_iter().flatten();
    let whole = |name: &&str| match name.starts_with("sf:") {
        true => (*name).to_owned(),
        false => format!("fd:{name}"),
    };
    others.map(whole).collect()
}

/// The names of our apps, which few themes have, and what is nearly the same in all others
const APPS: [(&str, &str); 40] = [
    ("org.byo.Agents", "applications-development"),
    ("org.byo.AudioRecorder", "audio-input-microphone"),
    ("org.byo.Camera", "camera-photo"),
    ("org.byo.CharacterMap", "accessories-character-map"),
    ("org.byo.Chat", "internet-chat"),
    ("org.byo.Clipboard", "edit-paste"),
    ("org.byo.ColorMeter", "applications-graphics"),
    // Of the panel with colors
    ("org.byo.ColorPicker", "applications-graphics"),
    ("org.byo.ConfigEditor", "preferences-other"),
    ("org.byo.Trackpad", "input-touchpad"),
    ("org.byo.Contacts", "x-office-address-book"),
    ("org.byo.Containers", "package-x-generic"),
    ("org.byo.DeviceInfo", "computer"),
    ("org.byo.Backups", "document-open-recent"),
    ("org.byo.Devices", "computer-laptop"),
    ("org.byo.Dictionary", "accessories-dictionary"),
    ("org.byo.DiskUtility", "drive-harddisk"),
    ("org.byo.Feedback", "tools-report-bug"),
    ("org.byo.Mail", "internet-mail"),
    ("org.byo.Maps", "applications-internet"),
    ("org.byo.Minefield", "applications-games"),
    ("org.byo.Mixer", "multimedia-volume-control"),
    ("org.byo.Notes", "accessories-text-editor"),
    ("org.byo.Paint", "applications-graphics"),
    ("org.byo.Passwords", "dialog-password"),
    ("org.byo.Photos", "multimedia-photo-manager"),
    ("org.byo.Podcasts", "audio-headphones"),
    ("org.byo.Reader", "application-epub+zip"),
    ("org.byo.Reminders", "appointment-soon"),
    ("org.byo.RemoteApps", "network-server"),
    (
        "org.byo.RemoteDesktop",
        "preferences-desktop-remote-desktop",
    ),
    ("org.byo.Rules", "security-high"),
    ("org.byo.Screenshot", "applets-screenshooter"),
    ("org.byo.Solitaire", "applications-games"),
    ("org.byo.Stocks", "x-office-spreadsheet"),
    ("org.byo.Torrents", "folder-download"),
    ("org.byo.Translate", "preferences-desktop-locale"),
    ("org.byo.VideoEditor", "video-x-generic"),
    ("org.byo.Viewer", "image-x-generic"),
    ("org.byo.Weather", "weather-few-clouds"),
];

/// Theme lookup order shared by the filesystem and browser catalogues.
pub fn theme_names(name: &str) -> Vec<&str> {
    // The start of a name is the name of something more general.
    let mut names = vec![name];
    let base = name.trim_end_matches("-symbolic");
    names.extend(base.match_indices('-').rev().map(|(i, _)| &base[..i]));
    names.insert(1, base);
    // Only if there is nothing with its own name
    let usual = APPS.iter().filter(|(app, _)| *app == name);
    names.extend(usual.map(|(_, icon)| *icon));
    names
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_ways() {
        assert_eq!(of("sf:arrow.left"), ["fd:go-previous"]);
        assert_eq!(of("fd:go-previous"), ["sf:chevron.left", "sf:arrow.left"]);
        assert_eq!(of("fd:go-previous-symbolic")[0], "sf:chevron.left");
        assert_eq!(
            of("sf:photo"),
            [
                "fd:folder-pictures",
                "fd:image-x-generic",
                "fd:insert-image"
            ]
        );
        assert!(of("mime:image/png").is_empty() && of("sf:what").is_empty());
    }

    #[test]
    fn the_table_is_complete() {
        for line in SAME.lines().filter(|l| !l.is_empty()) {
            let symbols = line.split(' ').filter(|n| n.starts_with("sf:")).count();
            assert!(symbols > 0 && symbols < line.split(' ').count(), "{line}");
        }
    }
}
