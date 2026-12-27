//! Which pages there are, and finding single settings on them.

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
pub static PAGES: [Info; 20] = [
    page("", "looks", "Appearance", "sf:paintbrush.fill fd:preferences-desktop-theme", "theme look"),
    page("", "desktop", "Desktop", "sf:photo fd:preferences-desktop-wallpaper", "wallpaper files background"),
    page("", "dock", "Dock and menu bar", "sf:menubar.dock.rectangle fd:user-desktop", "panel taskbar"),
    page("", "windows", "Windows", "sf:rectangle.on.rectangle fd:preferences-system-windows", "hot corners"),
    page("", "notifications", "Notifications", "sf:bell.badge.fill fd:preferences-system-notifications",
        "quiet alerts messages permissions"),
    page(INPUT, "keys", "Keyboard", "sf:keyboard.fill fd:input-keyboard", "typing languages"),
    page(INPUT, "pointer", "Mouse pointer", "sf:cursorarrow fd:input-mouse", "cursor"),
    page(DEVICES, "network", "Network", "sf:wifi fd:network-wireless", "internet"),
    page(DEVICES, "bluetooth", "Bluetooth", "sf:wave.3.right fd:bluetooth", "devices headphones"),
    page(DEVICES, "sound", "Sound", "sf:speaker.wave.2.fill fd:audio-volume-high", "audio"),
    page(DEVICES, "display", "Display", "sf:display fd:video-display", "screen monitor resolution"),
    page(DEVICES, "power", "Power", "sf:battery.100 fd:battery", "energy"),
    page(SYSTEM, "apps", "Default apps", "sf:arrow.up.forward.app fd:preferences-desktop-default-applications",
        "open with browser mail music pictures videos text PDF folders archives calendar"),
    page(SYSTEM, "programs", "Apps", "sf:square.grid.2x2.fill fd:preferences-desktop-apps",
        "programs settings permissions maps player viewer reminders contacts torrents agents"),
    page(SYSTEM, "files", "Files and search", "sf:folder fd:system-file-manager", "archives"),
    page(SYSTEM, "clipboard", "Clipboard", "sf:doc.on.clipboard fd:edit-paste", "copy paste history"),
    page(SYSTEM, "capture", "Screenshots", "sf:camera.viewfinder fd:applets-screenshooter", "recording videos screen"),
    page(SYSTEM, "lock", "Lock and passwords", "sf:lock.fill fd:system-lock-screen", "security privacy"),
    page(SYSTEM, "privacy", "Privacy and security", "sf:hand.raised.fill fd:preferences-system-privacy",
        "permissions apps sandbox contacts calendars notifications recording"),
    page(SYSTEM, "about", "About", "sf:info.circle fd:help-about", "version computer processor memory licenses"),
];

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
pub static SETTINGS: [Setting; 76] = [
    ("looks", "theme", "Theme", "style skin retro classic redmond cupertino"),
    ("looks", "scheme", "Dark or light", "colors mode theme night"),
    ("looks", "accent", "Accent color", "highlight"),
    ("looks", "icons", "Icons", "theme"),
    ("looks", "scroll-bars-r", "Scroll bars", "always show hide scrolling overlay"),
    ("looks", "overscroll-r", "At the end when scrolling", "overscroll bounce rubber band spring stop"),
    ("looks", "titlebars-r", "Title bars", "windows always caption"),
    ("looks", "scale", "Text size", "font larger smaller scale zoom"),
    ("looks", "contrast-r", "More contrast", "accessibility"),
    ("looks", "reduced-motion-r", "Less motion", "animations accessibility"),
    ("desktop", "wall", "Wallpaper", "background picture"),
    ("desktop", "wall-dark", "Wallpaper when everything is dark", "background picture"),
    ("desktop", "fit", "Size of the wallpaper", "background fill tile"),
    ("desktop", "wall-color-r", "Color around the wallpaper", "background"),
    ("desktop", "files-icons-r", "Files on the desktop", "icons hide show"),
    ("desktop", "files-size-r", "Size of icons on the desktop", "larger smaller"),
    ("desktop", "files-sort-r", "Sort files on the desktop", "order arrange"),
    ("desktop", "files-turn-r", "Sort the other way around", "descending reverse desktop files"),
    ("desktop", "files-stacks-r", "Stacks of files", "group desktop kind"),
    ("dock", "dock-position-r", "Position of the dock", "side left right bottom"),
    ("dock", "dock-autohide-r", "Hide the dock", "automatically show"),
    ("dock", "dock-minimize-r", "Minimize windows into the icon of their app", "dock"),
    ("dock", "dock-background-r", "Background of the dock", "transparent icons"),
    ("dock", "bar-hide-r", "Hide the menu bar", "automatically show full screen panel"),
    ("dock", "bar-logo-r", "Logo with its colors", "menu bar"),
    ("dock", "bar-week-r", "First day of the week", "calendar monday sunday"),
    ("dock", "kept-r", "Order of the apps in the dock", "move arrange icons"),
    ("dock", "tray-r", "Icons in the menu bar", "tray show hide order move clipboard weather tasks sound battery"),
    ("windows", "window-buttons-r", "Buttons of windows", "side left right close minimize title bar"),
    ("windows", "window-handle-r", "Bar at the bottom of windows", "touch handle finger"),
    ("windows", "corners-r", "Corners of the screen", "hot overview show desktop all windows"),
    ("notifications", "quiet-r", "Do not disturb", "notifications quiet silent"),
    ("keys", "keys", "Shortcuts", "keys mac pc command control"),
    ("keys", "key-navigation-r", "Keyboard navigation", "tab focus buttons controls accessibility"),
    ("keys", "text-editing-r", "Editing text", "emacs vim keys"),
    ("keys", "spelling-r", "Check spelling", "mistakes dictionary"),
    ("keys", "spell-add-r", "Languages of the spelling", "dictionary"),
    ("keys", "dictionaries-more-r", "Dictionaries for the spelling", "download install languages hunspell"),
    ("keys", "source-add-r", "Languages for typing", "input method layout japanese chinese korean"),
    ("keys", "typing-learn-r", "Remember what is chosen", "japanese chinese input"),
    ("pointer", "pointer-size", "Size of the mouse pointer", "cursor larger accessibility"),
    ("pointer", "pointer-color-r", "Color of the mouse pointer", "cursor"),
    ("pointer", "pointer-shake-r", "Shake to find the mouse pointer", "cursor larger"),
    ("pointer", "pointer-theme-r", "Pointers of the system", "cursor theme mouse"),
    ("network", "wifi-main", "Wi-Fi", "wireless wlan internet"),
    ("bluetooth", "blue-main", "Bluetooth", "wireless devices"),
    ("sound", "output-device", "Loudspeakers and headphones", "output sound device"),
    ("sound", "input-device", "Microphone", "input sound device"),
    ("display", "display-scale-r", "Size of everything", "larger smaller more space scale zoom resolution"),
    ("display", "display-rendering-r", "Sizes in between", "sharp even scaling fractional blurry"),
    ("power", "battery", "Battery", "charge"),
    ("power", "profile-r", "Speed", "power saving performance battery"),
    ("power", "bright", "Brightness", "screen display light"),
    ("apps", "default-web-r", "Default browser", "websites internet"),
    ("apps", "default-mail-r", "Default app for mail", "email"),
    ("files", "archives-r", "Opening an archive", "zip extract"),
    ("files", "content-r", "Look into files", "search content index"),
    ("capture", "capture-save-r", "Where screenshots go", "save folder clipboard"),
    ("capture", "capture-pointer-r", "Pointer on screenshots", "mouse cursor"),
    ("capture", "capture-thumbnail-r", "Small picture after a screenshot", "thumbnail preview"),
    ("capture", "capture-shadow-r", "Shadows of windows on screenshots", ""),
    ("capture", "capture-sound-r", "Sound of the computer in videos", "record audio"),
    ("capture", "capture-rate-r", "Pictures per second in videos", "fps record frame rate"),
    ("clipboard", "clipboard-history-r", "Keep what is copied", "clipboard history"),
    ("clipboard", "clipboard-paste-r", "Paste what is chosen at once", "clipboard history"),
    ("clipboard", "clipboard-count-r", "How much of the clipboard is kept", "number history"),
    ("clipboard", "clipboard-days-r", "For how long the clipboard is kept", "days history"),
    ("clipboard", "clipboard-pictures-r", "Pictures in the clipboard history", "images"),
    ("clipboard", "clipboard-save-r", "Keep the clipboard on the disk", "save history"),
    ("clipboard", "clipboard-share-with-host-r", "Share the clipboard with the system outside", "host mac window copy paste"),
    ("lock", "lock-after-r", "Lock the screen by itself", "minutes idle time automatically"),
    ("lock", "lock-sleep-r", "Lock the screen before sleeping", "suspend"),
    ("lock", "passwords-r", "Lock passwords by themselves", "minutes keyring time"),
    ("about", "more-device", "What is in this computer", "device info hardware processor memory"),
    ("about", "more-licenses", "Licenses", "open source credits"),
    ("about", "more-config", "All settings", "config editor defaults advanced"),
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
        assert_eq!(labels("dock")[0], "Dock and menu bar");
        assert!(labels("hot corners").contains(&"Windows"));
        assert!(labels("wallpaper").contains(&"Size of the wallpaper"));
        assert_eq!(labels("zip"), ["Opening an archive"]);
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
