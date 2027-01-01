//! Which pages there are, which of them are inside others, and finding single settings on them.

use byo_kit::find::rank;
use byo_kit::findable::Item;

use crate::parts::app_icon;
use crate::{
    account, components, controllers, devices, home, privacy, programs, saver, speech, wallpapers,
};

pub struct Info {
    /// Also in addresses such as `byo-settings:dock`
    pub name: &'static str,
    pub title: &'static str,
    pub icon: &'static str,
    /// Those next to each other with the same one are below this heading.
    pub group: &'static str,
    /// The page that leads to it, or nothing if it is in the sidebar
    parent: &'static str,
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
        parent: "",
        words,
    }
}

/// One that a row on another page leads to. Rows are in the same order.
const fn inside(
    parent: &'static str,
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    words: &'static str,
) -> Info {
    Info {
        name,
        title,
        icon,
        group: "",
        parent,
        words,
    }
}

/// “Desktop and Dock”, which isn't there on a phone
pub const WORKSPACE: &str = "workspace";
pub const GENERAL: &str = "general";
pub const KEYBOARD: &str = "keys";
pub const ACCESSIBILITY: &str = "accessibility";
pub const INPUT: &str = "input";
pub const SPELLING: &str = "spelling";
pub const SCREEN_KEYS: &str = "screen-keys";

/// What is about the account is above all others.
const ACCOUNT: &str = "account";
const HARDWARE: &str = "Hardware";
const SYSTEM: &str = "System";

/// The one that is shown if nobody wants another
pub const FIRST: &str = "looks";

/// Pages for `byo-search`. Those about the account and people are only there once there is one.
pub fn findable(has_account: bool) -> impl Iterator<Item = Item> {
    let is_there = move |p: &&Info| has_account || !account::needs_one(p.name);
    PAGES.iter().filter(is_there).map(|page| Item {
        key: page.name.into(),
        kind: "setting",
        title: page.title.into(),
        text: page.words.into(),
        uri: format!("byo-settings:{}", page.name),
        ..Item::default()
    })
}

#[rustfmt::skip]
pub static PAGES: [Info; 48] = [
    // Without an account, the first of them is the only one, so it can be found with the words of all.
    page(ACCOUNT, account::NAME, "Account", "sf:person.crop.circle.fill fd:avatar-default",
        "set up sign in out devices family friends people groups sync share shared folders recovery recover password lost pair connect"),
    inside(account::NAME, account::RECOVERY, "Sign-In and Recovery", "sf:key fd:dialog-password",
        "recover lost password email passphrase kit trusted people server devices get back"),
    inside(account::NAME, account::TOGETHER, "Shared Between My Devices",
        "sf:arrow.triangle.2.circlepath fd:emblem-synchronizing fd:view-refresh",
        "sync share clipboard notifications continue settings themes printers media phone laptop other devices pause"),
    inside(account::NAME, account::FOLDERS, "Shared Folders", "sf:folder.badge.person.crop fd:folder-publicshare fd:folder",
        "sync share files link people devices"),
    page(ACCOUNT, account::FAMILY, "Family", "sf:figure.2.and.child.holdinghands fd:system-users",
        "children child parental controls adults members organizer"),
    page(ACCOUNT, account::PEOPLE, "People and Groups", "sf:person.2.fill fd:system-users",
        "friends contacts list lists team household blocked guest pass permissions"),
    page("", "looks", "Appearance", "sf:paintbrush.fill fd:preferences-desktop-theme", "theme look dark light"),
    page("", WORKSPACE, "Desktop and Dock", "sf:menubar.dock.rectangle fd:user-desktop", "wallpaper windows menu bar"),
    inside(WORKSPACE, "desktop", "Desktop", "sf:photo fd:preferences-desktop-wallpaper", "wallpaper files background"),
    inside("desktop", wallpapers::NAME, "Online Wallpapers", "sf:photo.on.rectangle fd:folder-pictures",
        "photos paintings commons museum browse download background"),
    inside(WORKSPACE, saver::NAME, "Screen Saver", "sf:sparkles.tv fd:preferences-desktop-screensaver",
        "screensaver idle animation pipes flying"),
    inside(WORKSPACE, "dock", "Dock and Menu Bar", "sf:menubar.dock.rectangle fd:user-desktop", "panel taskbar"),
    inside(WORKSPACE, "windows", "Windows", "sf:rectangle.on.rectangle fd:preferences-system-windows", "hot corners"),
    page("", home::NAME, "Home Screen", "sf:square.grid.3x3.fill fd:view-app-grid", "apps folders dock reset"),
    page("", "notifications", "Notifications", "sf:bell.badge.fill fd:preferences-system-notifications",
        "quiet alerts messages permissions"),
    page(HARDWARE, "wifi", "Wi-Fi", "sf:wifi fd:network-wireless", "wireless wlan internet network password hidden"),
    page(HARDWARE, "network", "Network", "sf:network fd:network-wired",
        "internet ethernet cable vpn wireguard openvpn ip address dhcp dns router proxy"),
    page(HARDWARE, "bluetooth", "Bluetooth", "sf:wave.3.right fd:bluetooth", "devices headphones"),
    page(HARDWARE, "sound", "Sound", "sf:speaker.wave.2.fill fd:audio-volume-high", "audio"),
    page(HARDWARE, "display", "Display", "sf:display fd:video-display", "screen screens monitor monitors resolution arrangement"),
    page(HARDWARE, "power", "Power", "sf:battery.100 fd:battery", "energy"),
    page(HARDWARE, KEYBOARD, "Keyboard", "sf:keyboard.fill fd:input-keyboard", "typing languages shortcuts"),
    inside(KEYBOARD, SCREEN_KEYS, "On-Screen Keyboard", "sf:keyboard fd:input-keyboard-virtual", "touch virtual phone tablet"),
    inside(KEYBOARD, INPUT, "Input Sources", "sf:globe fd:preferences-desktop-locale",
        "input methods languages layout typing japanese chinese korean"),
    inside(KEYBOARD, SPELLING, "Spelling", "sf:textformat.abc.dottedunderline fd:tools-check-spelling",
        "dictionaries dictionary mistakes text"),
    inside(KEYBOARD, speech::DICTATION, "Dictation", "sf:mic.fill fd:audio-input-microphone",
        "voice speak speech to text microphone whisper accessibility"),
    page(HARDWARE, "pointer", "Mouse Pointer", "sf:cursorarrow fd:input-mouse", "cursor cursors"),
    page(HARDWARE, controllers::NAME, "Controllers", "sf:gamecontroller.fill fd:input-gaming", "gamepad joystick game pad xbox playstation nintendo"),
    page(HARDWARE, "printers", "Printers", "sf:printer.fill fd:printer", "print printing queue jobs scanner"),
    page(SYSTEM, GENERAL, "General", "sf:gearshape fd:preferences-system", "system computer"),
    inside(GENERAL, "about", "About", "sf:info.circle fd:help-about", "version computer processor memory licenses"),
    inside(GENERAL, "region", "Language and Region", "sf:globe fd:preferences-desktop-locale",
        "country formats units celsius fahrenheit metric locale"),
    inside(GENERAL, "clock", "Date and Time", "sf:clock.fill fd:preferences-system-time",
        "clock timezone time zone 24-hour calendar automatic ntp"),
    inside(GENERAL, "storage", "Storage", "sf:internaldrive.fill fd:drive-harddisk", "disk space free full volumes"),
    inside(GENERAL, "users", "Users", "sf:person.2.fill fd:system-users", "accounts name picture avatar"),
    inside(GENERAL, "files", "Files and Search", "sf:folder fd:system-file-manager", "archives"),
    inside(GENERAL, "clipboard", "Clipboard", "sf:doc.on.clipboard fd:edit-paste", "copy paste history"),
    inside(GENERAL, "capture", "Screenshots", "sf:camera.viewfinder fd:applets-screenshooter", "recordings videos screen capture"),
    inside(GENERAL, "writing", "Writing Tools", "sf:text.badge.checkmark fd:tools-check-spelling",
        "ai language model assistant proofread rewrite summarize translate ollama lm studio agents"),
    inside(GENERAL, account::MANAGEMENT, "Help and Management", "sf:wrench.and.screwdriver fd:applications-system",
        "get help support remote administrator manage setup code team"),
    page(SYSTEM, programs::NAME, "Apps", "sf:square.grid.2x2.fill fd:preferences-desktop-apps",
        "programs settings permissions maps player viewer reminders contacts torrents virtual machines agents remote desktop screen sharing"),
    inside(programs::NAME, "apps", "Default Apps", "sf:arrow.up.forward.app fd:preferences-desktop-default-applications",
        "open with browser mail music pictures videos text PDF folders archives calendar"),
    page(SYSTEM, components::NAME, "Components", "sf:shippingbox.fill fd:package-x-generic",
        "install installed uninstall remove dependencies packages downloads downloaded storage space size optional extensions engine \
         dictionary dictionaries voices models speech dictation spelling fonts ffmpeg mpv qemu podman transmission ladybird"),
    page(SYSTEM, privacy::NAME, "Privacy and Security", "sf:hand.raised.fill fd:preferences-system-privacy",
        "permissions apps sandbox contacts calendars notifications recording"),
    inside(privacy::NAME, privacy::SANDBOXES, "Sandboxes", "sf:shippingbox.fill fd:security-high",
        "sandbox restrict files network access apps"),
    inside(privacy::NAME, "lock", "Lock Screen", "sf:lock.fill fd:system-lock-screen", "locking unlocking passwords pin pattern fingerprint security key yubikey face recognition privacy"),
    page(SYSTEM, ACCESSIBILITY, "Accessibility", "sf:accessibility fd:preferences-desktop-accessibility",
        "text size contrast motion zoom pointer larger keyboard dictation"),
    inside(ACCESSIBILITY, speech::NAME, "Spoken Text", "sf:waveform fd:preferences-desktop-accessibility",
        "voice voices speak read aloud text to speech piper"),
];

impl Info {
    /// Phones have a wallpaper, but no desktop.
    pub fn shown_title(&self) -> &'static str {
        match self.name {
            "desktop" if devices::on_phone() => "Wallpaper",
            _ => self.title,
        }
    }

    pub fn parent(&self) -> Option<&'static Info> {
        // The others there aren't for phones, so a page for one alone would only be in the way.
        match self.parent {
            WORKSPACE if devices::on_phone() => None,
            parent => find(parent),
        }
    }
}

pub fn find(name: &str) -> Option<&'static Info> {
    PAGES.iter().find(|p| p.name == name)
}

/// The pages that rows on another one lead to
pub fn all_inside(parent: &str) -> Vec<&'static Info> {
    let is_inside = |p: &&Info| p.parent().is_some_and(|p| p.name == parent);
    PAGES.iter().filter(is_inside).collect()
}

/// One page: that of a name, or one that is only about a single app or permission
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Place {
    /// One of [`PAGES`]. For a single app or permission, it is the page that has all of them.
    pub page: &'static str,
    /// The name of the app or permission, or nothing
    pub of: String,
}

/// How names of pages about single things begin, and which page has all of these
const SINGLE: [(&str, &str); 2] = [("app-", programs::NAME), ("permission-", privacy::NAME)];

impl Place {
    pub fn page(page: &'static str) -> Self {
        let of = String::new();
        Self { page, of }
    }

    pub fn app(name: &str) -> Self {
        Self {
            page: programs::NAME,
            of: name.to_owned(),
        }
    }

    /// One person, group and so on, as `byo-devices-pages` calls them. `page` is the one that led there.
    pub fn someone(page: &'static str, name: String) -> Self {
        Self { page, of: name }
    }

    pub fn permission(name: &str) -> Self {
        Self {
            page: privacy::NAME,
            of: name.to_owned(),
        }
    }

    /// The one with this name, such as `dock` or `app-byo-notes`. Nobody has checked if there is such an app.
    pub fn find(name: &str) -> Option<Self> {
        if let Some(info) = find(name) {
            return Some(Self::page(info.name));
        }
        SINGLE.iter().find_map(|&(start, page)| {
            let of = name.strip_prefix(start).filter(|of| !of.is_empty())?;
            Some(Self {
                page,
                of: of.to_owned(),
            })
        })
    }

    /// The page in an address such as `byo-settings:dock`
    pub fn of_address(address: &str) -> Option<Self> {
        let name = address.strip_prefix("byo-settings:")?;
        if components::of_address(address).is_some() {
            return Some(Self::page(components::NAME));
        }
        // What follows, such as which person it is, is up to `account.rs`.
        let name = name.split('?').next().unwrap_or_default();
        Self::find(name.trim_matches('/'))
    }

    /// Also the end of IDs
    pub fn name(&self) -> String {
        if account::has(self.page) && !self.of.is_empty() {
            return format!("{}-{}", self.page, self.of.replace([':', '/'], "_"));
        }
        let start = SINGLE.iter().find(|(_, page)| *page == self.page);
        match start.filter(|_| !self.of.is_empty()) {
            Some((start, _)) => format!("{start}{}", self.of),
            None => self.page.to_owned(),
        }
    }

    pub fn info(&self) -> &'static Info {
        find(self.page).or_else(|| find(FIRST)).unwrap_or(&PAGES[0])
    }

    /// The page that one gets to when going back
    pub fn parent(&self) -> Option<Self> {
        match self.of.is_empty() {
            true => self.info().parent().map(|p| Self::page(p.name)),
            false => Some(self.around()),
        }
    }

    /// What someone may do is one step behind their own page. The family itself is a page in the sidebar.
    fn around(&self) -> Self {
        let whose = self.of.strip_prefix("allowed:");
        let is_shown = |of: &&str| self.page != account::FAMILY || of.starts_with("person:");
        match whose.filter(is_shown).filter(|of| *of != "group:own") {
            Some(whose) if account::has(self.page) => Self::someone(self.page, whose.to_owned()),
            _ => Self::page(self.page),
        }
    }

    /// The one in the sidebar that it belongs to
    pub fn root(&self) -> &'static Info {
        self.parent().map_or_else(|| self.info(), |p| p.root())
    }

    pub fn icon(&self) -> String {
        match self.page {
            programs::NAME if !self.of.is_empty() => app_icon(&self.of),
            _ => self.info().icon.to_owned(),
        }
    }
}

/// The page, its row, what it is called in a list without the page around it, and what else people could look for
type Setting = (&'static str, &'static str, &'static str, &'static str);

#[rustfmt::skip]
pub static SETTINGS: [Setting; 186] = [
    ("looks", "theme", "Theme", "style skin retro classic redmond cupertino paper match"),
    ("looks", "combos", "Color scheme", "colors theme combination customize face buttons desert brick high contrast"),
    ("looks", "scheme", "Appearance", "dark or light colors mode theme night"),
    ("looks", "accent", "Accent color", "highlight"),
    ("looks", "icons", "Icon theme", "icons"),
    ("looks", "icon-shape-r", "App icon shape", "icons tiles rounded squircle circle ios android squares corners"),
    ("looks", "icon-back-r", "App icon background", "icons tiles color white black"),
    ("looks", "live-icons-r", "Live app icons", "widgets dynamic calendar day weather clock changing"),
    ("looks", "icon-shading-r", "App icon shading", "icons tiles light shadows depth gradient flat"),
    ("looks", "scroll-bars-r", "Scroll bars", "always show hide scrolling overlay"),
    ("looks", "overscroll-r", "Overscroll", "at the end when scrolling bounce rubber band spring stretch glow light stop none"),
    ("looks", "titlebars-r", "Title bars", "windows always caption"),
    ("looks", "window-animation-r", "Window animations", "open close minimize effects zoom fade glass outlines title bar none"),
    ("looks", "window-drag-r", "Moving windows", "move resize drag outline content live wireframe"),
    ("looks", "window-zoom-r", "Maximize button", "zoom green full screen fullscreen fit content fill size option window double-click title bar"),
    ("looks", "scale", "Text size", "font larger smaller scale zoom"),
    ("looks", "text-smoothing-r", "Smooth text", "font antialiasing anti-aliased smoothing pixels sharp crisp cleartype"),
    ("looks", "contrast-r", "Increase contrast", "more high accessibility"),
    ("looks", "reduced-motion-r", "Reduce motion", "less animations accessibility"),
    ("desktop", "wall", "Wallpaper", "background picture image"),
    ("desktop", "wall-source-r", "Wallpaper source", "online web internet photos paintings museum wikimedia picture of the day"),
    ("desktop", "wall-topic-r", "Wallpaper topic", "landscapes animals cities online images"),
    ("desktop", "wall-change-r", "Change wallpaper automatically", "every hour day week next rotate slideshow"),
    ("desktop", "wall-dark", "Wallpaper in Dark Mode", "when everything is dark background picture image"),
    ("desktop", "plain", "Solid color as wallpaper", "plain background"),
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
    ("dock", "launcher-style-r", "Style of All Apps", "launcher menu list two columns full screen start"),
    ("dock", "launcher-desktop-r", "Show pinned apps on the desktop", "launcher home screen icons instead of files wallpaper"),
    ("dock", "launcher-reset-r", "Reset pinned apps", "launcher default folders order all"),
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
    ("programs", "background-r", "Refresh apps in the background", "background refresh update fetch news battery data closed"),
    ("notifications", "badge-r", "Show badges on app icons", "badge count number unread dock taskbar red dot"),
    ("keys", "keys", "Keyboard shortcuts", "keys mac pc command control"),
    ("keys", "key-navigation-r", "Keyboard navigation", "tab focus buttons controls accessibility"),
    ("keys", "text-editing-r", "Text editing", "editing emacs vim keys"),
    (SPELLING, "spelling-r", "Check spelling", "mistakes dictionary"),
    (SPELLING, "spell-add-r", "Spelling languages", "of the dictionary"),
    (SPELLING, "dictionaries-more-r", "Spelling dictionaries", "for the download install languages hunspell"),
    (SCREEN_KEYS, "screen-keys-show-r", "On-screen keyboard", "show touch virtual phone tablet"),
    (SCREEN_KEYS, "screen-keys-layout-r", "Add on-screen keyboard", "layout language qwerty azerty qwertz dvorak japanese chinese korean"),
    (SCREEN_KEYS, "screen-keys-size-r", "On-screen key size", "keyboard larger smaller"),
    (SCREEN_KEYS, "screen-capitals-r", "Auto-capitalization", "capital letters sentences on-screen keyboard shift"),
    (SCREEN_KEYS, "screen-full-stops-r", "Period shortcut", "full stop double tap space twice on-screen keyboard"),
    (SCREEN_KEYS, "screen-previews-r", "Character previews", "pop up letters keys on-screen keyboard"),
    (SCREEN_KEYS, "screen-place-r", "On-screen keyboard position", "one hand left right split floating landscape"),
    (SCREEN_KEYS, "screen-suggestions-r", "Suggestions while typing", "words predictive completions on-screen keyboard"),
    (SCREEN_KEYS, "screen-corrections-r", "Auto-correction", "autocorrect typos mistakes on-screen keyboard"),
    (SCREEN_KEYS, "screen-swipe-r", "Slide to type", "swipe glide gesture on-screen keyboard"),
    (SCREEN_KEYS, "screen-phrases-r", "Suggest phrases", "predict sentences words ai language model on-screen keyboard"),
    (SCREEN_KEYS, "screen-smart-punctuation-r", "Smart punctuation", "quotes dashes on-screen keyboard"),
    (SCREEN_KEYS, "screen-number-row-r", "Number row", "digits on-screen keyboard"),
    (SCREEN_KEYS, "screen-modifiers-r", "On-screen modifier keys", "control option command escape tab terminal code"),
    (SCREEN_KEYS, "screen-sounds-r", "Key clicks", "sound of the on-screen keyboard"),
    (SCREEN_KEYS, "screen-haptics-r", "Vibration of the on-screen keyboard", "haptics haptic feedback touch"),
    (SCREEN_KEYS, "screen-stickers-r", "Stickers", "on-screen keyboard pictures"),
    (SCREEN_KEYS, "screen-panel-r", "Show keyboard panel", "on-screen virtual desktop mouse window accessibility"),
    (SCREEN_KEYS, "screen-function-keys-r", "Function keys", "f1 f12 escape on-screen keyboard panel"),
    (controllers::NAME, "pads-navigate-r", "Navigate with controllers", "gamepad d-pad stick console"),
    (controllers::NAME, "pads-swap-confirm-r", "Swap confirm and back", "controller buttons a b cross circle"),
    (controllers::NAME, "pads-rumble-r", "Controller vibration", "rumble haptics"),
    (controllers::NAME, "pads-rest-r", "Stick dead zone", "controller drift"),
    (controllers::NAME, "pads-labels-r", "Controller button labels", "xbox playstation nintendo"),
    (controllers::NAME, "pads-show-r", "On-screen controller", "virtual gamepad joystick touch games"),
    (controllers::NAME, "pads-place-r", "On-screen controller position", "docked split overlay"),
    (controllers::NAME, "pads-others-r", "Controllers in other apps", "wayland x11 wine keyboard mouse"),
    (INPUT, "source-add-r", "Input languages", "for typing input method layout japanese chinese korean"),
    (INPUT, "typing-learn-r", "Learn from your choices", "remember what is chosen japanese chinese input"),
    ("pointer", "pointer-size", "Pointer size", "of the mouse cursor larger accessibility"),
    ("pointer", "pointer-color-r", "Pointer color", "of the mouse cursor"),
    ("pointer", "pointer-shake-r", "Shake pointer to locate", "to find the mouse cursor larger"),
    ("pointer", "pointer-theme-r", "Use system pointers", "of the cursor theme mouse"),
    (speech::DICTATION, "dictation-enabled-r", "Dictation", "speak voice speech recognition to text microphone typing whisper"),
    (speech::DICTATION, "dictation-shortcut-r", "Dictation shortcut", "keys start control twice microphone"),
    (speech::DICTATION, "dictation-language-r", "Dictation language", "of speech recognition"),
    (speech::DICTATION, "dictation-engine-r", "Speech recognition", "dictation engine live streaming online openai server whisper sherpa"),
    (speech::DICTATION, "dictation-model-r", "Dictation recognition model", "accuracy whisper fast accurate balanced"),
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
    ("display", "display-scale-r", "Display scale", "size of everything larger smaller more space scaling zoom resolution percent recommended retina hidpi"),
    ("display", "screens-main-r", "Main display", "screens monitors with the dock arrangement identify number spaces separate shared together"),
    ("display", "neighbors-r", "One Keyboard and Pointer for All Devices", "mouse trackpad share control laptop computer next to edge arrangement"),
    ("display", "device-r", "Device", "use as phone desktop automatic mode tablet mobile touch"),
    ("display", "display-rendering-r", "Fractional scaling", "sizes in between sharp even uniform blurry"),
    ("display", "display-mode-r", "Resolution", "display screen size pixels refresh rate hz mode"),
    ("display", "display-depth-r", "Colors", "display screen color depth bits 16 256 palette"),
    ("display", "display-renderer-r", "Rendering", "gpu graphics processor card software hardware acceleration composited direct simple slow fast"),
    ("display", "display-colors-r", "Limit colors", "display screen color depth 16 256 thousands millions grayscale black white monochrome palette retro"),
    ("display", "display-pixel-size-r", "Pixel size", "display screen large pixels double triple retro low resolution integer scaling"),
    ("display", "display-hdr-r", "High dynamic range", "hdr brighter than white xdr edr wide gamut colors videos"),
    ("power", "battery", "Battery", "charge"),
    ("power", "profile-r", "Power mode", "speed low saving high performance balanced fast battery"),
    ("power", "bright", "Brightness", "screen display light"),
    ("power", "display-off-r", "Turn the display off", "screen black idle minutes time energy"),
    ("power", "sleep-battery-r", "Sleep on battery power", "suspend idle minutes time standby"),
    ("power", "sleep-power-r", "Sleep automatically", "suspend when plugged in idle minutes time standby"),
    (saver::NAME, "saver-after-r", "Start screen saver", "screensaver idle minutes time never"),
    ("apps", "default-web-r", "Default web browser", "websites internet"),
    ("apps", "default-mail-r", "Default email app", "for mail"),
    ("together", "together-clipboard-r", "Shared Clipboard", "copy paste other devices"),
    ("together", "together-notifications-r", "Show notifications on my other devices", "phone laptop allow"),
    ("together", "dp-pause", "Pause sharing with this device", "stop all other devices offline"),
    ("together", "together-players-r", "Media controls", "music video play pause other devices"),
    ("together", "together-continue-r", "Continue on Other Devices", "go on dock apps windows"),
    ("together", "together-settings-r", "Settings and themes", "sync same wallpaper look other devices"),
    ("together", "together-printers-r", "Printers", "share print other devices"),
    ("files", "archives-r", "Opening archives", "an archive zip extract"),
    ("files", "content-r", "Search file contents", "look into files content index"),
    ("files", "search-devices-r", "Search your other devices", "files on laptop phone"),
    ("files", "search-pause-r", "Pause indexing", "stop index battery"),
    ("files", "search-index-r", "Index", "rebuild search missing results"),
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
    (privacy::NAME, "dp-receive", "Receive from anyone nearby", "files send strangers localsend unknown"),
    ("lock", "unlock-pin-r", "Unlock with a PIN", "passcode digits code"),
    ("lock", "unlock-pattern-r", "Unlock with a pattern", "dots draw gesture"),
    ("lock", "unlock-fingerprint-r", "Unlock with a fingerprint", "finger reader touch biometric"),
    ("lock", "unlock-key-r", "Unlock with a security key", "yubikey fido u2f usb passkey nitrokey"),
    ("lock", "unlock-face-r", "Unlock with your face", "face recognition camera biometric"),
    ("lock", "lock-after-r", "Lock the screen automatically", "by itself minutes idle time"),
    ("lock", "lock-sleep-r", "Lock the screen before sleep", "sleeping suspend"),
    ("lock", "passwords-r", "Lock passwords automatically", "by themselves minutes keyring time"),
    ("about", "more-device", "Hardware details", "what is in this computer device info hardware processor memory"),
    ("about", "more-licenses", "Software licenses", "open source credits"),
    ("about", "more-config", "Advanced settings", "all config editor defaults expert"),
];

/// Something that fits what someone looks for
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub place: Place,
    /// None for the page itself
    pub row: Option<&'static str>,
    pub label: String,
}

/// How many are of use. Whoever wants others types more.
const MOST: usize = 12;

/// The best first. `singles` are the pages about single things, and what they are called. `is_there` says whether
/// something can be seen now.
pub fn search(
    query: &str,
    singles: Vec<(Place, String)>,
    is_there: impl Fn(&Found) -> bool,
) -> Vec<Found> {
    let pages = PAGES.iter().map(|p| {
        let found = Found {
            place: Place::page(p.name),
            row: None,
            label: p.title.to_owned(),
        };
        (found, p.words)
    });
    let settings = SETTINGS.iter().map(|&(page, row, label, words)| {
        let found = Found {
            place: Place::page(page),
            row: Some(row),
            label: label.to_owned(),
        };
        (found, words)
    });
    let singles = singles.into_iter().map(|(place, label)| {
        let row = None;
        (Found { place, row, label }, "")
    });
    let all = pages.chain(settings).chain(singles);
    let all = all.filter_map(|(found, words)| {
        let rank = rank(&[&found.label, words], query)?;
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
        let labels = |query| -> Vec<_> {
            let singles = vec![(Place::app("byo-maps"), "Maps".to_owned())];
            let found = search(query, singles, |_| true).into_iter();
            found.map(|f| f.label).collect()
        };
        assert_eq!(labels("dock")[0], "Dock and Menu Bar");
        let has = |query, label: &str| labels(query).iter().any(|l| l == label);
        for query in ["downloads", "installed", "dictionary", "voices", "storage"] {
            assert!(has(query, "Components"), "{query}");
        }
        assert!(has("hot corners", "Windows") && has("wallpaper", "Wallpaper scaling"));
        assert_eq!(labels("maps")[0], "Maps");
        assert_eq!(labels("zip"), ["Opening archives"]);
        assert!(labels("xyzzy").is_empty());
        assert!(labels("e").len() <= MOST);
        let some = search("dock", Vec::new(), |f| f.row.is_some());
        assert!(!some.is_empty() && some.iter().all(|f| f.row.is_some()));
    }

    #[test]
    fn names() {
        for (page, row, ..) in &SETTINGS {
            assert!(find(page).is_some(), "{row}");
        }
        let at = |address: &str| Place::of_address(address).map(|p| p.name());
        // Those of single things are names as well.
        for name in ["dock", "apps", "app-byo-notes", "permission-calendars"] {
            assert_eq!(at(&format!("byo-settings:{name}")).as_deref(), Some(name));
        }
        let one = at("byo-settings:components/ffmpeg");
        assert_eq!(one.as_deref(), Some("components"));
        assert!(at("byo-settings:no").is_none() && at("dock").is_none());
        assert!(at("byo-settings:app-").is_none());
    }

    #[test]
    fn pages_inside_others() {
        for info in &PAGES {
            let place = Place::page(info.name);
            assert!(info.parent.is_empty() || find(info.parent).is_some());
            // There are two pages above each other in the window, and not more.
            let parent = place.parent().map(|p| p.parent());
            // One of them is behind another one, and takes its place.
            let is_third = info.name == wallpapers::NAME;
            assert!(
                parent.is_none_or(|p| p.is_none() || is_third),
                "{}",
                info.name
            );
            // A name of a page never means a single app.
            assert!(
                SINGLE
                    .iter()
                    .all(|(start, _)| !info.name.starts_with(start))
            );
        }
        let person = |page| Place::someone(page, "allowed:person:ana".to_owned());
        for page in [account::PEOPLE, account::FAMILY] {
            let ana = person(page).parent().unwrap();
            assert_eq!(ana, Place::someone(page, "person:ana".to_owned()));
            assert_eq!(person(page).root().name, page);
        }
        let family = Place::someone(account::FAMILY, "allowed:group:lee".to_owned());
        assert_eq!(family.parent(), Some(Place::page(account::FAMILY)));
        assert_eq!(person(account::PEOPLE).name(), "people-allowed_person_ana");
        let app = Place::app("byo-notes");
        assert_eq!(app.parent(), Some(Place::page(programs::NAME)));
        assert_eq!(app.root().name, programs::NAME);
        assert_eq!(Place::page("lock").root().name, privacy::NAME);
        assert_eq!(all_inside(WORKSPACE).len(), 4);
    }
}
