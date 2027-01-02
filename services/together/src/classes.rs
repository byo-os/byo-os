//! Which settings are the same on all devices of a person. This is the only place that says so, and each device looks here
//! both before it sends something and before it takes something.
//!
//! Never the same everywhere is whatever is about this computer (folders, screens, microphones, what is installed), about
//! what one did last, or about who gets something: what programs may send to servers, which servers those are, what
//! is asked before something is done, and which commands are run. Otherwise, whoever has one device could change that on
//! all others.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    /// On all devices
    Person,
    /// Only on those of the same kind, such as phones, with the same system
    Kind,
    /// Only here
    Device,
}

struct Domain {
    name: &'static str,
    /// Separated by spaces, also in the next two
    person: &'static str,
    kind: &'static str,
    /// These are only here so that nobody has to guess whether one was forgotten.
    device: &'static str,
}

const fn domain(
    name: &'static str,
    person: &'static str,
    kind: &'static str,
    device: &'static str,
) -> Domain {
    Domain {
        name,
        person,
        kind,
        device,
    }
}

/// Everything that `apps/config-editor/src/known.rs` has. A key that isn't here is only for the device.
#[rustfmt::skip]
static DOMAINS: [Domain; 68] = [
    domain("accessibility",
        "reader reader-rate reader-voice reader-detail reader-punctuation reader-emoji reader-clean \
         reader-longest reader-typing reader-notifications reader-modifier reader-quick-keys reader-navigation \
         reader-rotor reader-ring reader-captions zoom-kind zoom-filter zoom-smooth zoom-follow hover-text hover-typing \
         hover-color hover-size color-filter color-intensity color-tint invert white-point sticky-keys \
         slow-keys bounce-keys key-repeat mouse-keys mouse-keys-speed double-click dwell dwell-time \
         dwell-radius dwell-panel head-gestures switch-control switch-auto switch-time switch-rounds \
         voice-control voice-labels voice-dictation focus-dim motion-cues-more bridge shortcut-reader \
         shortcut-zoom shortcut-zoom-in shortcut-zoom-out shortcut-invert shortcut-focus",
        "",
        "zoom zoom-scale live-captions reader-touch switch-choose switch-next steady hold-still click-distance \
         key-repeat-delay head-pointer head-speed head-camera gaze single-app focus-mode motion-cues"),
    domain("agents", "thoughts notify", "", "agent folder computer-use drawing desktop-control custom-ui blocked-apps"),
    domain("appearance",
        "color-scheme accent app-accents icon-colors contrast reduced-motion differentiate-without-color phobias icon-theme app-icon-shape app-icon-background \
         app-icon-shading symbol-theme pointer-color pointer-shake pointer-theme theme theme-accent colors-redmond-classic \
         colors-cupertino-classic colors-redmond-vintage colors-cupertino-vintage colors-mountain-view-classic \
         colors-mountain-view-studio colors-workstation-classic colors-redwood-classic colors-menlo-classic colors-ceramic \
         titlebars toolbar-look window-buttons titlebar-shape titlebar-raise menu-bar menu-bar-style menu-bar-height panel-look \
         launcher-look scroll-bar-side window-frame-bottom dock-side window-title search-sign panel-logo window-signs \
         window-frame-corners sheet-look sheet-backdrop button-order dialog-buttons window-animation window-drag window-zoom titlebar-height window-button-width window-button-gap \
         window-close-width window-button-height window-frame-width window-frame-top window-box-width scroll-bars overscroll \
         scroll-arrows pixel-fonts menu-look menu-signs group-look second-language second-language-for window-labels window-words tab-look select-look navigation-look stepper-look switch-look dial-look",
        "text-scale text-smoothing text-contrast text-sharpness pointer-size", "device"),
    domain("audio-recorder", "quality", "", "input folder"),
    // Turned off on one device, it must not end the backups of the others.
    domain("backup", "", "", "automatic on-battery on-metered upload-limit include exclude folders"),
    domain("browser", "start start-page search block-pop-ups page-controls swipe tabs-at-the-side", "",
        "downloads suggestions scripts"),
    domain("calendar", "week-starts-on view length remind", "", "last-used"),
    domain("camera", "mirror save-mirrored grid", "size timer effect flash", "folder microphone camera"),
    domain("capture", "pointer thumbnail shadow", "timer pictures-per-second mode", "save-to microphone computer-sound area"),
    domain("clipboard", "count days largest total pictures paste", "shortcut", "history paused save share-with-host ignore"),
    domain("color-meter", "aperture notation", "", ""),
    domain("commands", "", "shortcut", ""),
    domain("contacts", "sort", "", "book"),
    domain("containers", "log-lines timestamps", "", "engine"),
    domain("desktop", "wallpaper wallpaper-dark fit color icons stacks stack-by sort descending", "icon-size", "folder"),
    domain("devices", "", "", "arrangement one-pointer"),
    domain("dictation", "language", "shortcut", "enabled engine model live-model address online-model allowed"),
    domain("dictionary", "", "", "order off"),
    domain("disk-usage", "size other-volumes view", "", ""),
    domain("display", "", "", "scale rendering renderer colors pixel-size hdr screens"),
    domain("controllers", "labels swap-confirm left-stick speed pointer-speed changes", "", "show place moved size opacity rest navigate rumble others"),
    domain("dock", "",
        "style position autohide minimize-into-app background previews taskbar-pinned taskbar-group apps", ""),
    domain("editor", "wrap writing font-family open-in-tabs", "font-size", "recent"),
    domain("files", "view sort descending columns info open-archives stacks", "icon-size", "widths start-folder"),
    domain("font-book", "view list-sample grid-sample grid-size", "", ""),
    domain("global", "", "", ""),
    domain("home", "", "pages dock-size", ""),
    domain("input", "sources predictions wide-space shift-switches wide-punctuation similar-sounds learn", "", ""),
    domain("keyboard",
        "never suggestions corrections learn emoji-suggestions multilingual swipe smart-punctuation stickers pad-typing",
        "show layouts size capitals full-stops previews number-row modifiers arrows number-pad \
         dictation-key writing-tools trackpad pads place place-sideways haptics sounds",
        "moved panel panel-width panel-place panel-keys panel-trackpad large-keys function-keys"),
    domain("keys", "", "keyboard-navigation style text-editing", ""),
    domain("launcher", "", "on-desktop pinned style view", ""),
    domain("lock", "", "", "after keys sleep"),
    domain("machines", "when-closed command-key", "", "folder"),
    domain("mail", "check-every send-delay notify conversations", "", "pictures"),
    domain("maps", "units dark-map wheel", "", "cache-size tiles tiles-credit tiles-max-zoom search routes"),
    domain("minefield", "marks color", "", ""),
    domain("mixer", "mode channels levels", "", "input-level"),
    domain("notes", "sort begin-with", "", "folder"),
    domain("paint", "smooth grid jpeg-quality", "", "recent"),
    domain("panel", "logo clock-weekday clock-date clock-seconds", "hide tray-icons tray-order", "do-not-disturb"),
    domain("passwords", "", "", "lock-after length symbols readable"),
    domain("photos", "order slideshow import-folders", "", "folders"),
    domain("player", "play-next fit-window", "", ""),
    domain("reader", "font spacing theme justify refresh mark-scrolled images layout writing turn", "font-size page-size zoom",
        "closed folder gutenberg-allowed wikisource-allowed archive-allowed"),
    domain("region", "locale language clock date short-date first-day numbers digits currency temperature units vertical", "", ""),
    domain("reminders", "start sort completed remind-at", "", "list"),
    domain("remote-desktop", "", "", "clipboard screens share"),
    domain("screensaver", "saver text options", "after display-off sleep-power sleep-battery", "folder"),
    domain("search", "content", "", "devices excluded pause sources-off"),
    domain("share", "recent-first", "", "order hidden shown"),
    domain("shelf", "", "show side shortcut", ""),
    domain("sidebars", "", "navigation-tabs", ""),
    domain("solitaire", "draw scoring timed cumulative turn status-bar outline back", "", ""),
    domain("speech", "rate controls", "", "voice"),
    domain("stocks", "currency gains range", "", "alpha-vantage-allowed ecb-allowed coingecko-allowed"),
    domain("task-manager", "start every confirm tree sort descending energy-sort energy-descending", "", "widths energy-widths"),
    domain("terminal", "font-family scrollback", "font-size", "folder shell confirm"),
    domain("text", "spelling learned", "", ""),
    domain("toolbars", "", "*", ""),
    domain("torrents", "notify", "",
        "folder down up ratio downloads seeds open-port find-others only-encrypted"),
    domain("video-editor", "preset details", "", "hardware"),
    domain("viewer", "zoom pages checks layout turn", "", ""),
    domain("trackpad", "", "pace keys", "device mode"),
    domain("wallpapers", "topic change dark per-screen", "", "source"),
    domain("weather", "temperature wind", "", "provider search forecast-allowed search-allowed"),
    domain("windows", "",
        "buttons handle spaces menu-bars corner-top-left corner-top-right corner-bottom-left corner-bottom-right", ""),
    domain("wine", "", "", "prefixes icons"),
    domain("writing-tools", "languages", "", "provider model effort address allowed"),
];

/// Settings with the path of a picture, which goes along
const PICTURES: [(&str, &str); 2] = [("desktop", "wallpaper"), ("desktop", "wallpaper-dark")];

fn find(domain: &str) -> Option<&'static Domain> {
    DOMAINS.iter().find(|d| d.name == domain)
}

pub fn class(domain: &str, key: &str) -> Class {
    let Some(domain) = find(domain) else {
        return Class::Device;
    };
    let has = |keys: &str, key: &str| keys.split_whitespace().any(|k| k == key);
    // This one goes first, in case something is in two by mistake.
    if has(domain.device, key) {
        Class::Device
    } else if has(domain.kind, key) || has(domain.kind, "*") {
        Class::Kind
    } else if has(domain.person, key) {
        Class::Person
    } else {
        Class::Device
    }
}

/// Whether anything in it is for other devices
pub fn is_shared(domain: &str) -> bool {
    find(domain).is_some_and(|d| !d.person.is_empty() || !d.kind.is_empty())
}

pub fn is_picture(domain: &str, key: &str) -> bool {
    PICTURES.contains(&(domain, key))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    fn is_listed(domain: &str, key: &str) -> bool {
        find(domain).is_some_and(|d| {
            let all = [d.person, d.kind, d.device].join(" ");
            all.split_whitespace().any(|k| k == key || k == "*")
        })
    }

    /// Someone who adds a setting has to think about this, too.
    #[test]
    fn all_settings_have_a_class() {
        let known = include_str!("../../../apps/config-editor/src/known.rs");
        let mut count = 0;
        for part in known.split("key(\"").skip(1) {
            let mut words = part.split('"');
            let (Some(domain), Some(key)) = (words.next(), words.nth(1)) else {
                continue;
            };
            count += 1;
            let is_fine = key == "*" || domain == "together" || is_listed(domain, key);
            assert!(is_fine, "`{domain} {key}` is missing in classes.rs");
        }
        assert!(count > 300, "the list has another form now: {count}");
    }

    #[test]
    fn nothing_is_there_twice() {
        let mut domains = HashSet::new();
        for d in &DOMAINS {
            assert!(domains.insert(d.name), "{}", d.name);
            let mut keys = HashSet::new();
            for key in [d.person, d.kind, d.device].join(" ").split_whitespace() {
                assert!(keys.insert(key.to_owned()), "{} {key}", d.name);
            }
        }
    }

    #[test]
    fn what_must_stay_here() {
        let own = [
            ("dictation", "allowed"),
            ("writing-tools", "provider"),
            ("writing-tools", "address"),
            ("terminal", "shell"),
            ("lock", "after"),
            ("passwords", "lock-after"),
            ("maps", "tiles"),
            ("weather", "search-allowed"),
            ("mail", "pictures"),
            ("remote-desktop", "share"),
            ("appearance", "device"),
            ("appearance", "something-new"),
            ("org.byo.New", "color"),
            ("together", "settings"),
            ("global", "accent"),
        ];
        for (domain, key) in own {
            assert_eq!(class(domain, key), Class::Device, "{domain} {key}");
        }
        assert_eq!(class("appearance", "accent"), Class::Person);
        assert_eq!(class("dock", "apps"), Class::Kind);
        assert_eq!(class("toolbars", "byo-notes"), Class::Kind);
        assert!(is_shared("dock") && !is_shared("lock") && !is_shared("x"));
    }
}
