//! Which of the symbols of Windows stand for the names of our icons. They are letters of `Segoe Fluent Icons` and
//! `Segoe MDL2 Assets`, with the same numbers in both. The second has fewer, so whoever draws one asks the font first.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::LazyLock;

const SIGNS: &[(char, &str)] = &[
    ('\u{e701}', "fd:network-wireless sf:wifi"),
    ('\u{e702}', "fd:bluetooth"),
    (
        '\u{e706}',
        "fd:display-brightness sf:sun.max fd:weather-clear",
    ),
    (
        '\u{e707}',
        "fd:mark-location fd:find-location sf:mappin.and.ellipse",
    ),
    ('\u{e708}', "fd:weather-clear-night sf:moon"),
    ('\u{e70a}', "fd:tablet sf:ipad"),
    ('\u{e70d}', "fd:go-down fd:pan-down sf:chevron.down"),
    ('\u{e70e}', "fd:go-up fd:pan-up sf:chevron.up"),
    (
        '\u{e70f}',
        "fd:document-edit fd:accessories-text-editor fd:mail-drafts sf:pencil sf:square.and.pencil",
    ),
    ('\u{e710}', "fd:list-add fd:tab-new sf:plus"),
    ('\u{e711}', "fd:window-close fd:process-stop sf:xmark"),
    ('\u{e712}', "fd:view-more sf:ellipsis sf:ellipsis.circle"),
    ('\u{e714}', "fd:camera-video fd:video-x-generic sf:video"),
    (
        '\u{e715}',
        "fd:mail-message fd:mail-unread fd:mail-mark-unread sf:envelope",
    ),
    ('\u{e716}', "fd:system-users sf:person.2"),
    ('\u{e717}', "fd:call-start"),
    ('\u{e718}', "fd:view-pin fd:window-pin sf:pin"),
    ('\u{e71a}', "fd:media-playback-stop sf:stop"),
    ('\u{e71b}', "fd:insert-link sf:link"),
    ('\u{e71c}', "fd:view-filter sf:line.3.horizontal.decrease"),
    (
        '\u{e71d}',
        "fd:view-app-grid fd:preferences-desktop-apps sf:square.grid.3x3",
    ),
    ('\u{e71f}', "fd:zoom-out sf:minus.magnifyingglass"),
    ('\u{e720}', "fd:audio-input-microphone sf:mic"),
    (
        '\u{e721}',
        "fd:edit-find fd:system-search sf:magnifyingglass",
    ),
    (
        '\u{e722}',
        "fd:camera-photo fd:applets-screenshooter sf:camera",
    ),
    ('\u{e723}', "fd:mail-attachment sf:paperclip"),
    (
        '\u{e724}',
        "fd:document-send fd:mail-send fd:mail-sent sf:paperplane",
    ),
    ('\u{e72a}', "sf:arrow.right"),
    ('\u{e72b}', "sf:arrow.left"),
    ('\u{e72c}', "fd:view-refresh sf:arrow.clockwise"),
    ('\u{e72d}', "fd:document-share sf:square.and.arrow.up"),
    (
        '\u{e72e}',
        "fd:system-lock-screen fd:changes-prevent fd:folder-encrypted sf:lock",
    ),
    ('\u{e734}', "fd:non-starred fd:bookmark-new sf:star"),
    ('\u{e735}', "fd:starred sf:star.fill"),
    ('\u{e738}', "fd:list-remove sf:minus"),
    ('\u{e73e}', "fd:emblem-default fd:emblem-ok sf:checkmark"),
    (
        '\u{e73f}',
        "fd:view-restore sf:arrow.down.right.and.arrow.up.left",
    ),
    (
        '\u{e740}',
        "fd:view-fullscreen sf:arrow.up.left.and.arrow.down.right",
    ),
    ('\u{e749}', "fd:document-print fd:printer sf:printer"),
    ('\u{e74a}', "sf:arrow.up"),
    ('\u{e74b}', "sf:arrow.down"),
    ('\u{e74d}', "fd:edit-delete fd:user-trash sf:trash"),
    ('\u{e74e}', "fd:document-save"),
    ('\u{e74f}', "fd:audio-volume-muted sf:speaker.slash"),
    ('\u{e753}', "fd:weather-overcast sf:cloud"),
    ('\u{e756}', "fd:utilities-terminal sf:terminal"),
    ('\u{e75c}', "fd:draw-eraser"),
    (
        '\u{e765}',
        "fd:input-keyboard fd:input-keyboard-virtual sf:keyboard",
    ),
    ('\u{e767}', "fd:audio-volume-high sf:speaker.wave.3"),
    ('\u{e768}', "fd:media-playback-start sf:play"),
    ('\u{e769}', "fd:media-playback-pause sf:pause"),
    ('\u{e76b}', "fd:go-previous fd:pan-start sf:chevron.left"),
    ('\u{e76c}', "fd:go-next fd:pan-end sf:chevron.right"),
    ('\u{e76e}', "fd:face-smile sf:face.smiling"),
    ('\u{e771}', "fd:preferences-desktop-theme sf:paintbrush"),
    (
        '\u{e774}',
        "fd:web-browser fd:applications-internet fd:internet-web-browser sf:globe",
    ),
    (
        '\u{e77b}',
        "fd:avatar-default sf:person sf:person.crop.circle",
    ),
    ('\u{e77f}', "fd:edit-paste sf:doc.on.clipboard"),
    ('\u{e785}', "fd:changes-allow sf:lock.open"),
    ('\u{e787}', "fd:x-office-calendar sf:calendar"),
    ('\u{e78b}', "fd:window-new sf:macwindow.badge.plus"),
    ('\u{e790}', "fd:color-select fd:fill-color sf:paintpalette"),
    ('\u{e792}', "fd:document-save-as"),
    ('\u{e7a6}', "fd:edit-redo sf:arrow.uturn.forward"),
    (
        '\u{e7a7}',
        "fd:edit-undo fd:document-revert sf:arrow.uturn.backward",
    ),
    ('\u{e7a8}', "fd:transform-crop sf:crop"),
    ('\u{e7ad}', "fd:object-rotate-right sf:rotate.right"),
    ('\u{e7b8}', "fd:package-x-generic sf:shippingbox"),
    ('\u{e7ba}', "fd:dialog-warning sf:exclamationmark.triangle"),
    ('\u{e7bf}', "sf:cart"),
    ('\u{e7c1}', "fd:mail-flag fd:mail-flagged sf:flag"),
    ('\u{e7c8}', "fd:media-record sf:record.circle"),
    ('\u{e7e6}', "fd:draw-highlight sf:highlighter"),
    ('\u{e7e8}', "fd:system-shutdown sf:power"),
    ('\u{e7ed}', "fd:notifications-disabled sf:bell.slash"),
    ('\u{e7f1}', "fd:media-flash sf:sdcard"),
    (
        '\u{e7f4}',
        "fd:video-display fd:video-television fd:user-desktop sf:display",
    ),
    ('\u{e7f5}', "fd:audio-speakers sf:hifispeaker"),
    ('\u{e7f6}', "fd:audio-headphones sf:headphones"),
    ('\u{e7f8}', "fd:computer-laptop sf:laptopcomputer"),
    ('\u{e7fc}', "fd:applications-games sf:gamecontroller"),
    ('\u{e80f}', "fd:user-home sf:house"),
    (
        '\u{e823}',
        "fd:document-open-recent fd:preferences-system-time fd:appointment-soon sf:clock",
    ),
    (
        '\u{e82d}',
        "fd:accessories-dictionary sf:book sf:character.book.closed",
    ),
    ('\u{e838}', "fd:folder-open fd:document-open"),
    ('\u{e839}', "fd:network-wired sf:network"),
    ('\u{e83f}', "fd:battery fd:battery-full sf:battery.100"),
    ('\u{e88e}', "fd:drive-removable-media-usb"),
    (
        '\u{e890}',
        "fd:view-reveal fd:view-visible fd:view-preview sf:eye",
    ),
    ('\u{e892}', "fd:media-skip-backward sf:backward.end"),
    ('\u{e893}', "fd:media-skip-forward sf:forward.end"),
    ('\u{e894}', "fd:edit-clear fd:edit-clear-all"),
    (
        '\u{e895}',
        "fd:emblem-synchronizing fd:folder-sync sf:arrow.triangle.2.circlepath",
    ),
    (
        '\u{e896}',
        "fd:folder-download fd:document-import sf:arrow.down.circle sf:square.and.arrow.down",
    ),
    (
        '\u{e897}',
        "fd:help-contents fd:help-browser fd:dialog-question sf:questionmark.circle",
    ),
    ('\u{e898}', "fd:document-export"),
    ('\u{e89c}', "fd:mail-forward sf:arrowshape.turn.up.right"),
    ('\u{e89e}', "fd:camera-switch"),
    ('\u{e8a3}', "fd:zoom-in sf:plus.magnifyingglass"),
    ('\u{e8a4}', "fd:user-bookmarks sf:bookmark"),
    (
        '\u{e8a5}',
        "fd:text-x-generic fd:folder-documents sf:doc sf:doc.text",
    ),
    ('\u{e8ac}', "fd:edit-rename"),
    ('\u{e8af}', "fd:preferences-desktop-remote-desktop"),
    ('\u{e8b1}', "fd:media-playlist-shuffle sf:shuffle"),
    ('\u{e8b2}', "fd:folder-videos sf:film"),
    ('\u{e8b3}', "fd:edit-select-all"),
    (
        '\u{e8b7}',
        "fd:folder fd:folder-publicshare fd:folder-remote fd:system-file-manager sf:folder",
    ),
    (
        '\u{e8b9}',
        "fd:image-x-generic fd:folder-pictures fd:insert-image sf:photo",
    ),
    (
        '\u{e8bd}',
        "fd:internet-chat fd:chat-message-new sf:message sf:bubble.left",
    ),
    ('\u{e8bf}', "fd:view-calendar-day"),
    ('\u{e8c1}', "fd:preferences-desktop-locale sf:character"),
    ('\u{e8c2}', "fd:mail-reply-all sf:arrowshape.turn.up.left.2"),
    (
        '\u{e8c3}',
        "fd:mail-read fd:mail-mark-read sf:envelope.open",
    ),
    ('\u{e8c6}', "fd:edit-cut sf:scissors"),
    ('\u{e8c8}', "fd:edit-copy sf:doc.on.doc"),
    ('\u{e8c9}', "fd:emblem-important sf:exclamationmark"),
    (
        '\u{e8ca}',
        "fd:mail-reply-sender fd:mail-replied sf:arrowshape.turn.up.left",
    ),
    ('\u{e8cb}', "fd:view-sort-ascending sf:arrow.up.arrow.down"),
    (
        '\u{e8d2}',
        "fd:preferences-desktop-font fd:draw-text fd:insert-text sf:textformat",
    ),
    (
        '\u{e8d6}',
        "fd:audio-x-generic fd:folder-music sf:music.note",
    ),
    ('\u{e8d7}', "fd:dialog-password sf:key"),
    ('\u{e8db}', "fd:format-text-italic sf:italic"),
    ('\u{e8dc}', "fd:format-text-underline sf:underline"),
    ('\u{e8dd}', "fd:format-text-bold sf:bold"),
    ('\u{e8e1}', "sf:hand.thumbsup"),
    ('\u{e8e2}', "fd:format-justify-right sf:text.alignright"),
    ('\u{e8e3}', "fd:format-justify-center sf:text.aligncenter"),
    ('\u{e8e4}', "fd:format-justify-left sf:text.alignleft"),
    ('\u{e8ea}', "fd:phone sf:iphone"),
    ('\u{e8ec}', "fd:tag sf:tag"),
    ('\u{e8ed}', "fd:media-playlist-repeat-song sf:repeat.1"),
    ('\u{e8ee}', "fd:media-playlist-repeat sf:repeat"),
    ('\u{e8ef}', "fd:accessories-calculator"),
    ('\u{e8f1}', "sf:books.vertical"),
    ('\u{e8f4}', "fd:folder-new sf:folder.badge.plus"),
    (
        '\u{e8fa}',
        "fd:list-add-user fd:contact-new sf:person.badge.plus",
    ),
    (
        '\u{e8fd}',
        "fd:view-list fd:view-list-bullet fd:format-list-unordered sf:list.bullet",
    ),
    ('\u{e90c}', "fd:sidebar-show sf:sidebar.left"),
    ('\u{e90d}', "fd:sidebar-show-right sf:sidebar.right"),
    ('\u{e90f}', "fd:applications-system fd:configure sf:wrench"),
    ('\u{e916}', "fd:chronometer sf:stopwatch"),
    ('\u{e943}', "fd:text-x-script fd:applications-development"),
    (
        '\u{e946}',
        "fd:dialog-information fd:help-about sf:info.circle",
    ),
    ('\u{e958}', "fd:media-optical sf:opticaldisc"),
    ('\u{e962}', "fd:input-mouse sf:computermouse"),
    ('\u{e977}', "fd:computer sf:desktopcomputer"),
    ('\u{e993}', "fd:audio-volume-low sf:speaker.wave.1"),
    ('\u{e994}', "fd:audio-volume-medium sf:speaker.wave.2"),
    (
        '\u{e9d9}',
        "fd:utilities-system-monitor sf:chart.xyaxis.line",
    ),
    (
        '\u{ea18}',
        "fd:security-high fd:preferences-system-privacy sf:shield",
    ),
    ('\u{ea39}', "fd:dialog-error sf:xmark.octagon"),
    ('\u{ea80}', "fd:help-hint sf:lightbulb"),
    ('\u{ea8f}', "fd:preferences-system-notifications sf:bell"),
    ('\u{eb05}', "fd:office-chart-pie sf:chart.pie"),
    ('\u{eb51}', "sf:heart"),
    ('\u{eb52}', "fd:emblem-favorite sf:heart.fill"),
    ('\u{eb9d}', "fd:media-seek-forward sf:forward"),
    ('\u{eb9e}', "fd:media-seek-backward sf:backward"),
    ('\u{ec54}', "fd:microphone-sensitivity-muted sf:mic.slash"),
    ('\u{ed14}', "fd:view-barcode-qr sf:qrcode"),
    ('\u{ed1a}', "fd:view-hidden sf:eye.slash"),
    ('\u{ed63}', "fd:draw-freehand sf:pencil.tip"),
    ('\u{eda2}', "fd:drive-harddisk sf:internaldrive"),
    ('\u{ede0}', "fd:format-text-strikethrough sf:strikethrough"),
    ('\u{ef3c}', "fd:color-picker sf:eyedropper"),
    ('\u{f0e2}', "fd:view-grid sf:square.grid.2x2"),
    (
        '\u{f3b1}',
        "fd:system-log-out sf:rectangle.portrait.and.arrow.right",
    ),
    ('\u{f847}', "fd:media-eject sf:eject"),
    (
        '\u{e713}',
        "fd:preferences-system fd:preferences-other fd:open-settings sf:gearshape sf:gear",
    ),
    ('\u{e700}', "fd:open-menu sf:line.3.horizontal"),
];

/// An icon says with these only which of several drawings is meant.
const KINDS: [&str; 2] = [".fill", "-symbolic"];

/// The symbols for an icon with several names, the best one first
pub fn of(icon: &str) -> impl Iterator<Item = char> + '_ {
    icon.split_whitespace().filter_map(|name| {
        let plain = KINDS.iter().find_map(|kind| name.strip_suffix(kind));
        known(name).or_else(|| known(plain?))
    })
}

/// The names of the files with these letters, in Windows 11 and 10
const FONTS: [&str; 2] = ["SegoeIcons.ttf", "segmdl2.ttf"];

/// What one of them has for an icon, as an SVG. Only its shape counts.
pub fn draw(icon: &str) -> Option<String> {
    static FONT: LazyLock<Option<Vec<u8>>> = LazyLock::new(|| {
        let folder = PathBuf::from(std::env::var_os("SystemRoot")?).join("Fonts");
        FONTS
            .iter()
            .find_map(|f| std::fs::read(folder.join(f)).ok())
    });
    let face = ttf_parser::Face::parse(FONT.as_ref()?, 0).ok()?;
    of(icon).find_map(|sign| shape(&face, sign))
}

/// A letter in the square that all of them have
fn shape(face: &ttf_parser::Face, letter: char) -> Option<String> {
    let glyph = face.glyph_index(letter)?;
    let mut path = Path::default();
    face.outline_glyph(glyph, &mut path)?;
    let (side, top) = (face.units_per_em(), face.ascender());
    let path = path.0;
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\">\
         <path transform=\"matrix(1 0 0 -1 0 {top})\" d=\"{path}\"/></svg>"
    ))
}

/// In the words of SVG
#[derive(Default)]
struct Path(String);

impl Path {
    fn add(&mut self, what: char, numbers: &[f32]) {
        self.0.push(what);
        for number in numbers {
            let _ = write!(self.0, "{number} ");
        }
    }
}

impl ttf_parser::OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add('M', &[x, y]);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        self.add('L', &[x, y]);
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.add('Q', &[x1, y1, x, y]);
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.add('C', &[x1, y1, x2, y2, x, y]);
    }

    fn close(&mut self) {
        self.add('Z', &[]);
    }
}

fn known(name: &str) -> Option<char> {
    let has = |(_, names): &&(char, &str)| names.split(' ').any(|own| own == name);
    SIGNS.iter().find(has).map(|(sign, _)| *sign)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_name_has_one_symbol() {
        let names = SIGNS.iter().flat_map(|(_, names)| names.split(' '));
        let mut all: Vec<&str> = names.collect();
        let count = all.len();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), count);
    }

    #[test]
    fn the_first_known_name_counts() {
        let first = |icon| of(icon).next();
        assert_eq!(first("sf:there.is.none fd:list-add"), Some('\u{e710}'));
        assert_eq!(first("sf:star.fill fd:non-starred"), Some('\u{e735}'));
        assert_eq!(first("sf:trash.fill"), Some('\u{e74d}'));
        assert_eq!(first("fd:edit-copy-symbolic"), Some('\u{e8c8}'));
        assert_eq!(first("app:org.byo.Notes"), None);
    }
}
