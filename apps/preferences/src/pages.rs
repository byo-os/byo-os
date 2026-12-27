//! Which pages there are, and finding single settings on them.

use byo_kit::device;
use byo_kit::find::rank;

pub struct Info {
    /// Also in addresses such as `byo-settings:dock`
    pub name: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    /// Those next to each other with the same one are below this heading.
    pub group: &'static str,
    /// What else people could look for
    words: &'static str,
}

const fn page(
    group: &'static str,
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    words: &'static str,
) -> Info {
    Info {
        name,
        title,
        icon,
        group,
        words,
    }
}

const INPUT: &str = "Input";
const DEVICES: &str = "Devices";
const SYSTEM: &str = "System";

#[rustfmt::skip]
pub static PAGES: [Info; 31] = [
    page("", "looks", "Appearance", "sf:paintbrush.fill fd:preferences-desktop-theme", "theme look dark light"),
    page("", "desktop", "Desktop", "sf:photo fd:preferences-desktop-wallpaper", "wallpaper files background"),
    page("", crate::home::NAME, "Home Screen", "sf:square.grid.3x3.fill fd:view-app-grid", "apps folders dock reset"),
    page("", "dock", "Dock and Menu Bar", "sf:menubar.dock.rectangle fd:user-desktop", "panel taskbar"),
    page("", "windows", "Windows", "sf:rectangle.on.rectangle fd:preferences-system-windows", "hot corners"),
    page("", "notifications", "Notifications", "sf:bell.badge.fill fd:preferences-system-notifications",
        "quiet alerts messages permissions"),
    page(INPUT, "keys", "Keyboard", "sf:keyboard.fill fd:input-keyboard", "typing languages"),
    page(INPUT, "pointer", "Mouse Pointer", "sf:cursorarrow fd:input-mouse", "cursor cursors"),
    page(INPUT, "speech", "Speech", "sf:waveform fd:preferences-desktop-accessibility",
        "dictation voice voices speak read aloud text to microphone whisper piper accessibility"),
    page(DEVICES, "wifi", "Wi-Fi", "sf:wifi fd:network-wireless", "wireless wlan internet network password hidden"),
    page(DEVICES, "network", "Network", "sf:network fd:network-wired",
        "internet ethernet cable vpn wireguard openvpn ip address dhcp dns router proxy"),
    page(DEVICES, "bluetooth", "Bluetooth", "sf:wave.3.right fd:bluetooth", "devices headphones"),
    page(DEVICES, "sound", "Sound", "sf:speaker.wave.2.fill fd:audio-volume-high", "audio"),
    page(DEVICES, "display", "Display", "sf:display fd:video-display", "screen screens monitor monitors resolution arrangement"),
    page(DEVICES, "power", "Power", "sf:battery.100 fd:battery", "energy"),
    page(DEVICES, "printers", "Printers", "sf:printer.fill fd:printer", "print printing queue jobs scanner"),
    page(SYSTEM, "accessibility", "Accessibility", "sf:accessibility fd:preferences-desktop-accessibility",
        "text size contrast motion zoom pointer larger keyboard dictation"),
    page(SYSTEM, "clock", "Date and Time", "sf:clock.fill fd:preferences-system-time",
        "clock timezone time zone 24-hour calendar automatic ntp"),
    page(SYSTEM, "region", "Language and Region", "sf:globe fd:preferences-desktop-locale",
        "country formats units celsius fahrenheit metric locale"),
    page(SYSTEM, "users", "Users", "sf:person.2.fill fd:system-users", "accounts name picture avatar"),
    page(SYSTEM, "storage", "Storage", "sf:internaldrive.fill fd:drive-harddisk", "disk space free full volumes"),
    page(SYSTEM, "apps", "Default Apps", "sf:arrow.up.forward.app fd:preferences-desktop-default-applications",
        "open with browser mail music pictures videos text PDF folders archives calendar"),
    page(SYSTEM, "programs", "Apps", "sf:square.grid.2x2.fill fd:preferences-desktop-apps",
        "programs settings permissions maps player viewer reminders contacts torrents virtual machines agents remote desktop screen sharing"),
    page(SYSTEM, "components", "Components", "sf:shippingbox.fill fd:package-x-generic",
        "install uninstall remove dependencies packages downloads optional extensions ffmpeg mpv qemu podman transmission ladybird dictionaries voices"),
    page(SYSTEM, "files", "Files and Search", "sf:folder fd:system-file-manager", "archives"),
    page(SYSTEM, "writing", "Writing Tools", "sf:text.badge.checkmark fd:tools-check-spelling",
        "ai language model assistant proofread rewrite summarize translate ollama lm studio agents"),
    page(SYSTEM, "clipboard", "Clipboard", "sf:doc.on.clipboard fd:edit-paste", "copy paste history"),
    page(SYSTEM, "capture", "Screenshots", "sf:camera.viewfinder fd:applets-screenshooter", "recordings videos screen capture"),
    page(SYSTEM, "lock", "Lock Screen", "sf:lock.fill fd:system-lock-screen", "locking passwords security privacy"),
    page(SYSTEM, "privacy", "Privacy and Security", "sf:hand.raised.fill fd:preferences-system-privacy",
        "permissions apps sandbox contacts calendars notifications recording"),
    page(SYSTEM, "about", "About", "sf:info.circle fd:help-about", "version computer processor memory licenses"),
];

impl Info {
    /// Phones have a wallpaper, but no desktop.
    pub fn shown_title(&self) -> &'static str {
        match self.name {
            "desktop" if device::is_phone() => "Wallpaper",
            _ => self.title,
        }
    }
}

pub fn find(name: &str) -> Option<&'static Info> {
    PAGES.iter().find(|p| p.name == name)
}

/// The page in an address such as `byo-settings:dock`
pub fn of_address(address: &str) -> Option<&'static Info> {
    let name = address.strip_prefix("byo-settings:")?;
    find(name.trim_matches('/'))
}

/// The page, its row, what it is called in a list without the page around it, and what else people could look for
type Setting = (&'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
pub static SETTINGS: [Setting; 125] = [
    ("looks", "theme", "Theme", "style skin retro classic redmond cupertino"),
    ("looks", "combos", "Color scheme", "colors theme combination customize face buttons desert brick high contrast"),
    ("looks", "scheme", "Appearance", "dark or light colors mode theme night"),
    ("looks", "accent", "Accent color", "highlight"),
    ("looks", "icons", "Icon theme", "icons"),
    ("looks", "scroll-bars-r", "Scroll bars", "always show hide scrolling overlay"),
    ("looks", "overscroll-r", "Overscroll", "at the end when scrolling bounce rubber band spring stop none"),
    ("looks", "titlebars-r", "Title bars", "windows always caption"),
    ("looks", "window-animation-r", "Window animations", "open close minimize effects zoom fade glass outlines title bar none"),
    ("looks", "window-zoom-r", "Zoom button", "maximize green fit content fill screen double-click title bar"),
    ("looks", "scale", "Text size", "font larger smaller scale zoom"),
    ("looks", "contrast-r", "Increase contrast", "more high accessibility"),
    ("looks", "reduced-motion-r", "Reduce motion", "less animations accessibility"),
    ("desktop", "wall", "Wallpaper", "background picture image"),
    ("desktop", "wall-source-r", "Wallpaper source", "online web internet photos paintings museum wikimedia picture of the day"),
    ("desktop", "wall-topic-r", "Wallpaper topic", "landscapes animals cities online images"),
    ("desktop", "wall-change-r", "Change wallpaper automatically", "every hour day week next rotate slideshow"),
    ("desktop", "wall-dark", "Wallpaper in Dark Mode", "when everything is dark background picture image"),
    ("desktop", "fit", "Wallpaper scaling", "size of the background fill fit center tile stretch"),
    ("desktop", "wall-color-r", "Wallpaper background color", "around"),
    ("desktop", "files-icons-r", "Show files on the desktop", "icons hide"),
    ("desktop", "files-size-r", "Desktop icon size", "size of icons on the desktop larger smaller"),
    ("desktop", "files-sort-r", "Sort files on the desktop", "order arrange"),
    ("desktop", "files-turn-r", "Sort files in reverse order", "the other way around descending desktop"),
    ("desktop", "files-stacks-r", "Group files into stacks", "stacks of desktop kind"),
    ("home", "home-dock-r", "Apps in the dock", "home screen number of"),
    ("home", "home-reset-r", "Reset Home Screen", "default layout order folders arrange"),
    ("dock", "dock-position-r", "Position of the dock", "side left right bottom"),
    ("dock", "dock-autohide-r", "Automatically hide the dock", "show autohide"),
    ("dock", "dock-style-r", "Style of the dock", "taskbar bar buttons windows start look"),
    ("dock", "dock-previews-r", "Show window previews", "small pictures of when pointing at apps dock taskbar"),
    ("dock", "dock-minimize-r", "Minimize windows into app icon", "the of their dock application"),
    ("dock", "dock-background-r", "Show dock background", "of the transparent icons"),
    ("dock", "bar-menus-r", "App menus", "menu bar position global in windows floating vertical panel tear off"),
    ("dock", "bar-menus-style-r", "Show app menus as a button", "menu bar hamburger hide titles"),
    ("dock", "bar-hide-r", "Automatically hide the menu bar", "show full screen panel autohide"),
    ("dock", "bar-logo-r", "Show logo in color", "with its colors menu bar"),
    ("dock", "bar-week-r", "First day of the week", "calendar monday sunday"),
    ("dock", "kept-apps", "Order of apps in the dock", "the move arrange rearrange icons"),
    ("dock", "tray-r", "Menu bar icons", "in the tray show hide order move clipboard weather tasks sound battery"),
    ("windows", "window-buttons-r", "Window button position", "buttons of windows side left right close minimize title bar"),
    ("windows", "window-handle-r", "Gesture bar", "at the bottom of windows touch handle finger swipe home"),
    ("windows", "corners-r", "Hot corners", "of the screen overview show desktop all windows"),
    ("windows", "shelf-show-r", "Show the shelf", "drag and drop hold dragging staging edge shake"),
    ("windows", "shelf-side-r", "Shelf position", "drag and drop side left right edge of the screen"),
    ("notifications", "quiet-r", "Do Not Disturb", "notifications quiet silent focus"),
    ("keys", "keys", "Keyboard shortcuts", "keys mac pc command control"),
    ("keys", "key-navigation-r", "Keyboard navigation", "tab focus buttons controls accessibility"),
    ("keys", "text-editing-r", "Text editing", "editing emacs vim keys"),
    ("keys", "spelling-r", "Check spelling", "mistakes dictionary"),
    ("keys", "spell-add-r", "Spelling languages", "of the dictionary"),
    ("keys", "dictionaries-more-r", "Spelling dictionaries", "for the download install languages hunspell"),
    ("keys", "screen-keys-show-r", "On-screen keyboard", "show touch virtual phone tablet"),
    ("keys", "screen-keys-layout-r", "On-screen keyboard layout", "language qwerty azerty qwertz add"),
    ("keys", "screen-keys-size-r", "On-screen key size", "keyboard larger smaller"),
    ("keys", "screen-capitals-r", "Auto-capitalization", "capital letters sentences on-screen keyboard shift"),
    ("keys", "screen-full-stops-r", "Period shortcut", "full stop double tap space twice on-screen keyboard"),
    ("keys", "screen-previews-r", "Character previews", "pop up letters keys on-screen keyboard"),
    ("keys", "source-add-r", "Input languages", "for typing input method layout japanese chinese korean"),
    ("keys", "typing-learn-r", "Learn from your choices", "remember what is chosen japanese chinese input"),
    ("pointer", "pointer-size", "Pointer size", "of the mouse cursor larger accessibility"),
    ("pointer", "pointer-color-r", "Pointer color", "of the mouse cursor"),
    ("pointer", "pointer-shake-r", "Shake pointer to locate", "to find the mouse cursor larger"),
    ("pointer", "pointer-theme-r", "Use system pointers", "of the cursor theme mouse"),
    ("speech", "dictation-enabled-r", "Dictation", "speak voice speech recognition to text microphone typing whisper"),
    ("speech", "dictation-shortcut-r", "Dictation shortcut", "keys start control twice microphone"),
    ("speech", "dictation-language-r", "Dictation language", "of speech recognition"),
    ("speech", "dictation-model-r", "Dictation recognition model", "accuracy whisper fast accurate balanced"),
    ("speech", "speech-voice-r", "Voice for spoken text", "read aloud speak text to speech"),
    ("speech", "speech-rate-r", "Speaking rate", "speed of the voice faster slower read aloud"),
    ("speech", "speech-controls-r", "Show controls while speaking", "read aloud pause stop"),
    ("wifi", "wifi-main", "Wi-Fi", "wireless wlan internet"),
    ("wifi", "wifi-other", "Join a hidden network", "other wi-fi wireless password"),
    ("network", "vpn-import-r", "Add a VPN", "import wireguard openvpn file"),
    ("printers", "printers", "Printers", "print queue documents"),
    ("clock", "clock-sync-r", "Set date and time automatically", "ntp server internet clock"),
    ("clock", "clock-zone-r", "Time zone", "city timezone clock"),
    ("clock", "panel-clock-weekday-r", "Show day of the week in menu bar", "clock monday"),
    ("clock", "panel-clock-date-r", "Show date in menu bar", "clock day"),
    ("clock", "panel-clock-seconds-r", "Show seconds in menu bar", "clock time"),
    ("clock", "region-clock-r", "24-hour time", "12-hour clock format am pm"),
    ("region", "language-r", "Language of apps", "locale translation"),
    ("region", "region-locale-r", "Region", "country formats locale"),
    ("region", "region-date-r", "Date format", "day month first order"),
    ("region", "region-temperature-r", "Temperature unit", "celsius fahrenheit weather"),
    ("region", "region-units-r", "Measurement units", "metric imperial miles kilometers"),
    ("users", "user-name-r", "Your name", "full account user"),
    ("storage", "storage-usage", "See what takes up space", "disk usage free full"),
    ("sound", "input-meter", "Input level", "microphone loud test"),
    ("sound", "mixer-r", "App volume", "audio mixer connections"),
    ("bluetooth", "blue-main", "Bluetooth", "wireless devices"),
    ("sound", "output-device", "Output device", "loudspeakers and headphones sound"),
    ("sound", "input-device", "Input device", "microphone sound"),
    ("display", "display-scale-r", "Display scale", "size of everything larger smaller more space scaling zoom resolution"),
    ("display", "screens-main-r", "Main display", "screens monitors with the dock arrangement identify number spaces separate shared together"),
    ("display", "device-r", "Device", "phone desktop mode tablet mobile touch"),
    ("display", "display-rendering-r", "Fractional scaling", "sizes in between sharp even uniform blurry"),
    ("power", "battery", "Battery", "charge"),
    ("power", "profile-r", "Power mode", "speed low saving high performance balanced fast battery"),
    ("power", "bright", "Brightness", "screen display light"),
    ("apps", "default-web-r", "Default web browser", "websites internet"),
    ("apps", "default-mail-r", "Default email app", "for mail"),
    ("files", "archives-r", "Opening archives", "an archive zip extract"),
    ("files", "content-r", "Search file contents", "look into files content index"),
    ("capture", "capture-save-r", "Save screenshots to", "where screenshots go folder clipboard"),
    ("capture", "capture-pointer-r", "Show pointer in screenshots", "on mouse cursor"),
    ("capture", "capture-thumbnail-r", "Show floating thumbnail", "small picture after a screenshot preview"),
    ("capture", "capture-shadow-r", "Include window shadows in screenshots", "shadows of windows on"),
    ("capture", "capture-sound-r", "Record computer audio", "sound of the in videos system"),
    ("capture", "capture-rate-r", "Recording frame rate", "pictures per second in videos fps"),
    ("clipboard", "clipboard-history-r", "Keep clipboard history", "what is copied"),
    ("clipboard", "clipboard-paste-r", "Paste from clipboard history immediately", "what is chosen at once"),
    ("clipboard", "clipboard-count-r", "Clipboard history size", "how much of the is kept number of items"),
    ("clipboard", "clipboard-days-r", "Keep clipboard history for", "how long is kept days"),
    ("clipboard", "clipboard-pictures-r", "Images in clipboard history", "pictures"),
    ("clipboard", "clipboard-save-r", "Save clipboard history to disk", "keep the on"),
    ("clipboard", "clipboard-share-with-host-r", "Share clipboard with host system", "outside mac window copy paste"),
    ("writing", "writing-provider-r", "Writing Tools provider", "ai language model who local ollama agent claude codex"),
    ("writing", "writing-languages-r", "Languages in Translate menu", "translate add language"),
    ("lock", "lock-after-r", "Lock the screen automatically", "by itself minutes idle time"),
    ("lock", "lock-sleep-r", "Lock the screen before sleep", "sleeping suspend"),
    ("lock", "passwords-r", "Lock passwords automatically", "by themselves minutes keyring time"),
    ("about", "more-device", "Hardware details", "what is in this computer device info hardware processor memory"),
    ("about", "more-licenses", "Software licenses", "open source credits"),
    ("about", "more-config", "Advanced settings", "all config editor defaults expert"),
];

/// Something that fits what someone looks for
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    pub page: &'static str,
    /// None for the page itself
    pub row: Option<&'static str>,
    pub label: &'static str,
}

/// How many are of use. Whoever wants others types more.
const MOST: usize = 12;

/// The best first. `is_there` says whether something can be seen now.
pub fn search(query: &str, is_there: impl Fn(&Found) -> bool) -> Vec<Found> {
    let pages = PAGES.iter().map(|p| {
        let found = Found {
            page: p.name,
            row: None,
            label: p.title,
        };
        (found, p.words)
    });
    let settings = SETTINGS.iter().map(|&(page, row, label, words)| {
        let found = Found {
            page,
            row: Some(row),
            label,
        };
        (found, words)
    });
    let all = pages.chain(settings).filter_map(|(found, words)| {
        let rank = rank(&[found.label, words], query)?;
        Some((rank, found))
    });
    let mut all: Vec<_> = all.collect();
    // Those that are as good stay in the order of the pages.
    all.sort_by_key(|(rank, _)| std::cmp::Reverse(*rank));
    let all = all.into_iter().map(|(_, found)| found);
    all.filter(|f| is_there(f)).take(MOST).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding() {
        let labels =
            |query| -> Vec<_> { search(query, |_| true).iter().map(|f| f.label).collect() };
        assert_eq!(labels("dock")[0], "Dock and Menu Bar");
        assert!(labels("hot corners").contains(&"Windows"));
        assert!(labels("wallpaper").contains(&"Wallpaper scaling"));
        assert_eq!(labels("zip"), ["Opening archives"]);
        assert!(labels("xyzzy").is_empty());
        assert!(labels("e").len() <= MOST);
        let some = search("dock", |f| f.row.is_some());
        assert!(!some.is_empty() && some.iter().all(|f| f.row.is_some()));
    }

    #[test]
    fn names() {
        for (page, row, ..) in &SETTINGS {
            assert!(find(page).is_some(), "{row}");
        }
        assert_eq!(of_address("byo-settings:dock").unwrap().name, "dock");
        assert!(of_address("byo-settings:no").is_none() && of_address("dock").is_none());
    }
}
