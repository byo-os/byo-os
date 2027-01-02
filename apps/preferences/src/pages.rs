//! Which pages there are, which of them are inside others, and finding single settings on them.

use byo_kit::find::rank;
use byo_kit::findable::Item;
use byo_kit::localized::source;
use byo_kit::{here, tr, tr_later, tr_now, trc_later};

use crate::parts::app_icon;
use crate::{
    access, account, components, controllers, devices, home, privacy, programs, saver, speech,
    wallpapers,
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
const HARDWARE: &str = tr_later!("Hardware");
const SYSTEM: &str = tr_later!("System");

/// The one that is shown if nobody wants another
pub const FIRST: &str = "looks";

/// What else people could look for, in their language
fn shown_words(words: &'static str) -> &'static str {
    here!().plain(Some("search"), words)
}

/// Pages for `byo-search`. Those about the account and people are only there once there is one.
pub fn findable(has_account: bool) -> impl Iterator<Item = Item> {
    let is_there = move |p: &&Info| has_account || !account::needs_one(p.name);
    PAGES.iter().filter(is_there).map(|page| Item {
        key: page.name.into(),
        kind: "setting",
        title: page.shown_title().into(),
        text: format!(
            "{} {} {}",
            shown_words(page.words),
            source(page.title),
            page.words
        ),
        uri: format!("byo-settings:{}", page.name),
        ..Item::default()
    })
}

#[rustfmt::skip]
pub static PAGES: [Info; 57] = [
    // Without an account, the first of them is the only one, so it can be found with the words of all.
    page(ACCOUNT, account::NAME, tr_later!("Account"), "sf:person.crop.circle.fill fd:avatar-default",
        trc_later!("search", "set up sign in out devices family friends people groups sync share shared folders recovery recover password lost pair connect")),
    inside(account::NAME, account::RECOVERY, tr_later!("Sign-In and Recovery"), "sf:key fd:dialog-password",
        trc_later!("search", "recover lost password email passphrase kit trusted people server devices get back")),
    inside(account::NAME, account::TOGETHER, tr_later!("Shared Between My Devices"),
        "sf:arrow.triangle.2.circlepath fd:emblem-synchronizing fd:view-refresh",
        trc_later!("search", "sync share clipboard notifications continue settings themes printers media phone laptop other devices pause")),
    inside(account::NAME, account::FOLDERS, tr_later!("Shared Folders"), "sf:folder.badge.person.crop fd:folder-publicshare fd:folder",
        trc_later!("search", "sync share files link people devices")),
    page(ACCOUNT, account::FAMILY, tr_later!("Family"), "sf:figure.2.and.child.holdinghands fd:system-users",
        trc_later!("search", "children child parental controls adults members organizer")),
    page(ACCOUNT, account::PEOPLE, tr_later!("People and Groups"), "sf:person.2.fill fd:system-users",
        trc_later!("search", "friends contacts list lists team household blocked guest pass permissions")),
    page("", "looks", tr_later!("Appearance"), "sf:paintbrush.fill fd:preferences-desktop-theme", trc_later!("search", "theme look dark light")),
    page("", WORKSPACE, tr_later!("Desktop and Dock"), "sf:menubar.dock.rectangle fd:user-desktop", trc_later!("search", "wallpaper windows menu bar")),
    inside(WORKSPACE, "desktop", tr_later!("Desktop"), "sf:photo fd:preferences-desktop-wallpaper", trc_later!("search", "wallpaper files background")),
    inside("desktop", wallpapers::NAME, tr_later!("Online Wallpapers"), "sf:photo.on.rectangle fd:folder-pictures",
        trc_later!("search", "photos paintings commons museum browse download background")),
    inside(WORKSPACE, saver::NAME, tr_later!("Screen Saver"), "sf:sparkles.tv fd:preferences-desktop-screensaver",
        trc_later!("search", "screensaver idle animation pipes flying")),
    inside(WORKSPACE, "dock", tr_later!("Dock and Menu Bar"), "sf:menubar.dock.rectangle fd:user-desktop", trc_later!("search", "panel taskbar")),
    // Translators: Windows on the screen, not the system of Microsoft
    inside(WORKSPACE, "windows", tr_later!("Windows"), "sf:rectangle.on.rectangle fd:preferences-system-windows", trc_later!("search", "hot corners")),
    page("", home::NAME, tr_later!("Home Screen"), "sf:square.grid.3x3.fill fd:view-app-grid", trc_later!("search", "apps folders dock reset")),
    page("", "notifications", tr_later!("Notifications"), "sf:bell.badge.fill fd:preferences-system-notifications",
        trc_later!("search", "quiet alerts messages permissions")),
    page(HARDWARE, "wifi", "Wi-Fi", "sf:wifi fd:network-wireless", trc_later!("search", "wireless wlan internet network password hidden")),
    page(HARDWARE, "network", tr_later!("Network"), "sf:network fd:network-wired",
        trc_later!("search", "internet ethernet cable vpn wireguard openvpn ip address dhcp dns router proxy")),
    page(HARDWARE, "bluetooth", tr_later!("Bluetooth"), "sf:wave.3.right fd:bluetooth", trc_later!("search", "devices headphones")),
    page(HARDWARE, "sound", tr_later!("Sound"), "sf:speaker.wave.2.fill fd:audio-volume-high", trc_later!("search", "audio")),
    page(HARDWARE, "display", tr_later!("Display"), "sf:display fd:video-display", trc_later!("search", "screen screens monitor monitors resolution arrangement")),
    page(HARDWARE, "power", tr_later!("battery", "Power"), "sf:battery.100 fd:battery", trc_later!("search", "energy")),
    page(HARDWARE, KEYBOARD, tr_later!("Keyboard"), "sf:keyboard.fill fd:input-keyboard", trc_later!("search", "typing languages shortcuts")),
    inside(KEYBOARD, SCREEN_KEYS, tr_later!("On-Screen Keyboard"), "sf:keyboard fd:input-keyboard-virtual", trc_later!("search", "touch virtual phone tablet")),
    inside(KEYBOARD, INPUT, tr_later!("Input Sources"), "sf:globe fd:preferences-desktop-locale",
        trc_later!("search", "input methods languages layout typing japanese chinese korean")),
    inside(KEYBOARD, SPELLING, tr_later!("Spelling"), "sf:textformat.abc.dottedunderline fd:tools-check-spelling",
        trc_later!("search", "dictionaries dictionary mistakes text")),
    inside(KEYBOARD, speech::DICTATION, tr_later!("Dictation"), "sf:mic.fill fd:audio-input-microphone",
        trc_later!("search", "voice speak speech to text microphone whisper accessibility")),
    page(HARDWARE, "pointer", tr_later!("Mouse Pointer"), "sf:cursorarrow fd:input-mouse", trc_later!("search", "cursor cursors")),
    page(HARDWARE, controllers::NAME, tr_later!("Controllers"), "sf:gamecontroller.fill fd:input-gaming", trc_later!("search", "gamepad joystick game pad xbox playstation nintendo")),
    page(HARDWARE, "printers", tr_later!("Printers"), "sf:printer.fill fd:printer", trc_later!("search", "print printing queue jobs scanner")),
    page(SYSTEM, GENERAL, tr_later!("General"), "sf:gearshape fd:preferences-system", trc_later!("search", "system computer")),
    // Translators: A page with information about this computer
    inside(GENERAL, "about", tr_later!("About"), "sf:info.circle fd:help-about", trc_later!("search", "version computer processor memory licenses")),
    inside(GENERAL, "region", tr_later!("Language and Region"), "sf:globe fd:preferences-desktop-locale",
        trc_later!("search", "country formats units celsius fahrenheit metric locale")),
    inside(GENERAL, "clock", tr_later!("Date and Time"), "sf:clock.fill fd:preferences-system-time",
        trc_later!("search", "clock timezone time zone 24-hour calendar automatic ntp")),
    inside(GENERAL, "storage", tr_later!("Storage"), "sf:internaldrive.fill fd:drive-harddisk", trc_later!("search", "disk space free full volumes")),
    inside(GENERAL, "users", tr_later!("Users"), "sf:person.2.fill fd:system-users", trc_later!("search", "accounts name picture avatar")),
    inside(GENERAL, "files", tr_later!("Files and Search"), "sf:folder fd:system-file-manager", trc_later!("search", "archives")),
    inside(GENERAL, "clipboard", tr_later!("Clipboard"), "sf:doc.on.clipboard fd:edit-paste", trc_later!("search", "copy paste history")),
    inside(GENERAL, "capture", tr_later!("Screenshots"), "sf:camera.viewfinder fd:applets-screenshooter", trc_later!("search", "recordings videos screen capture")),
    inside(GENERAL, "writing", tr_later!("Writing Tools"), "sf:text.badge.checkmark fd:tools-check-spelling",
        trc_later!("search", "ai language model assistant proofread rewrite summarize translate ollama lm studio agents")),
    inside(GENERAL, account::MANAGEMENT, tr_later!("Help and Management"), "sf:wrench.and.screwdriver fd:applications-system",
        trc_later!("search", "get help support remote administrator manage setup code team")),
    page(SYSTEM, programs::NAME, tr_later!("Apps"), "sf:square.grid.2x2.fill fd:preferences-desktop-apps",
        trc_later!("search", "programs settings permissions maps player viewer reminders contacts torrents virtual machines agents remote desktop screen sharing")),
    inside(programs::NAME, "apps", tr_later!("Default Apps"), "sf:arrow.up.forward.app fd:preferences-desktop-default-applications",
        trc_later!("search", "open with browser mail music pictures videos text PDF folders archives calendar")),
    page(SYSTEM, components::NAME, tr_later!("Components"), "sf:shippingbox.fill fd:package-x-generic",
        trc_later!("search", "install installed uninstall remove dependencies packages downloads downloaded storage space size optional extensions engine \
         dictionary dictionaries voices models speech dictation spelling fonts ffmpeg mpv qemu podman transmission ladybird")),
    page(SYSTEM, privacy::NAME, tr_later!("Privacy and Security"), "sf:hand.raised.fill fd:preferences-system-privacy",
        trc_later!("search", "permissions apps sandbox contacts calendars notifications recording")),
    inside(privacy::NAME, privacy::SANDBOXES, tr_later!("Sandboxes"), "sf:shippingbox.fill fd:security-high",
        trc_later!("search", "sandbox restrict files network access apps")),
    // Translators: What is shown while the screen is locked. A noun
    inside(privacy::NAME, "lock", tr_later!("Lock Screen"), "sf:lock.fill fd:system-lock-screen", trc_later!("search", "locking unlocking passwords pin pattern fingerprint security key yubikey face recognition privacy")),
    page(SYSTEM, ACCESSIBILITY, tr_later!("Accessibility"), "sf:accessibility fd:preferences-desktop-accessibility",
        trc_later!("search", "text size contrast motion zoom pointer larger keyboard dictation")),
    inside(ACCESSIBILITY, access::READER, tr_later!("Screen Reader"), "sf:speaker.wave.3.fill fd:preferences-desktop-accessibility",
        trc_later!("search", "voiceover talkback nvda orca jaws narrator blind read aloud voice rotor braille")),
    inside(ACCESSIBILITY, access::ZOOM, tr_later!("Zoom and Hover Text"), "sf:plus.magnifyingglass fd:zoom-in",
        trc_later!("search", "magnifier magnify lens larger hover typing color low vision")),
    inside(ACCESSIBILITY, access::FILTERS, tr_later!("Color Filters"), "sf:circle.lefthalf.filled fd:preferences-desktop-color",
        trc_later!("search", "invert smart inverted color blind blindness grayscale daltonize white point tint")),
    inside(ACCESSIBILITY, access::CAPTIONS, tr_later!("Live Captions"), "sf:captions.bubble.fill fd:media-view-subtitles-symbolic",
        trc_later!("search", "subtitles deaf hard of hearing transcript video calls speech to text")),
    inside(ACCESSIBILITY, access::VOICE, tr_later!("Voice Control"), "sf:mic.fill fd:audio-input-microphone",
        trc_later!("search", "speak commands hands free numbers grid")),
    inside(ACCESSIBILITY, access::KEYS, tr_later!("Sticky Keys and Slow Keys"), "sf:keyboard.fill fd:preferences-desktop-keyboard",
        trc_later!("search", "modifier bounce filter keys mouse keys repeat typing")),
    inside(ACCESSIBILITY, access::POINTER, tr_later!("Pointer Control"), "sf:cursorarrow.motionlines fd:preferences-desktop-mouse",
        trc_later!("search", "mouse double-click speed dwell head face eye tracking tremor shaking steady stabilization camera")),
    inside(ACCESSIBILITY, access::SWITCHES, tr_later!("Switch Control"), "sf:square.grid.2x2.fill fd:preferences-desktop-accessibility",
        trc_later!("search", "switch access scanning one button adaptive")),
    inside(ACCESSIBILITY, access::FOCUS, tr_later!("Distractions and Motion"), "sf:moon.fill fd:preferences-desktop-accessibility",
        trc_later!("search", "focus mode single app guided access kiosk phobia spiders clowns snakes fear hide images emoji car motion sickness")),
    inside(ACCESSIBILITY, speech::NAME, tr_later!("Spoken Text"), "sf:waveform fd:preferences-desktop-accessibility",
        trc_later!("search", "voice voices speak read aloud text to speech piper")),
];

impl Info {
    /// Phones have a wallpaper, but no desktop.
    pub fn shown_title(&self) -> &'static str {
        match self.name {
            "desktop" if devices::on_phone() => tr!("Wallpaper"),
            _ => tr_now!(self.title),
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
pub static SETTINGS: [Setting; 221] = [
    ("looks", "theme", tr_later!("Theme"), trc_later!("search", "style skin retro classic redmond cupertino paper match")),
    ("looks", "combos", tr_later!("Color scheme"), trc_later!("search", "colors theme combination customize face buttons desert brick high contrast")),
    ("looks", "scheme", tr_later!("Appearance"), trc_later!("search", "dark or light colors mode theme night")),
    ("looks", "accent", tr_later!("Accent color"), trc_later!("search", "highlight")),
    ("looks", "icons", tr_later!("Icon theme"), trc_later!("search", "icons")),
    ("looks", "icon-shape-r", tr_later!("App icon shape"), trc_later!("search", "icons tiles rounded squircle circle ios android squares corners")),
    ("looks", "icon-back-r", tr_later!("App icon background"), trc_later!("search", "icons tiles color white black")),
    ("looks", "live-icons-r", tr_later!("Live app icons"), trc_later!("search", "widgets dynamic calendar day weather clock changing")),
    ("looks", "icon-shading-r", tr_later!("App icon shading"), trc_later!("search", "icons tiles light shadows depth gradient flat")),
    ("looks", "scroll-bars-r", tr_later!("Scroll bars"), trc_later!("search", "always show hide scrolling overlay")),
    ("looks", "overscroll-r", tr_later!("Overscroll"), trc_later!("search", "at the end when scrolling bounce rubber band spring stretch glow light stop none")),
    ("looks", "titlebars-r", tr_later!("Title bars"), trc_later!("search", "windows always caption")),
    ("looks", "window-animation-r", tr_later!("Window animations"), trc_later!("search", "open close minimize effects zoom fade glass outlines title bar none")),
    ("looks", "window-drag-r", tr_later!("Moving windows"), trc_later!("search", "move resize drag outline content live wireframe")),
    ("looks", "window-zoom-r", tr_later!("Maximize button"), trc_later!("search", "zoom green full screen fullscreen fit content fill size option window double-click title bar")),
    ("looks", "scale", tr_later!("Text size"), trc_later!("search", "font larger smaller scale zoom")),
    ("looks", "text-smoothing-r", tr_later!("Smooth text"), trc_later!("search", "font antialiasing anti-aliased smoothing pixels sharp crisp cleartype")),
    ("looks", "text-contrast", tr_later!("Text contrast"), trc_later!("search", "font faint bold thin thick weight gamma blurry subpixel cleartype")),
    ("looks", "contrast-r", tr_later!("Increase contrast"), trc_later!("search", "more high accessibility")),
    ("looks", "reduced-motion-r", tr_later!("Reduce motion"), trc_later!("search", "less animations accessibility")),
    ("looks", "differentiate-without-color-r", tr_later!("Differentiate without color"), trc_later!("search", "color blind blindness shapes status lights accessibility")),
    ("desktop", "wall", tr_later!("Wallpaper"), trc_later!("search", "background picture image")),
    ("desktop", "wall-source-r", tr_later!("Wallpaper source"), trc_later!("search", "online web internet photos paintings museum wikimedia picture of the day")),
    ("desktop", "wall-topic-r", tr_later!("Wallpaper topic"), trc_later!("search", "landscapes animals cities online images")),
    ("desktop", "wall-change-r", tr_later!("Change wallpaper automatically"), trc_later!("search", "every hour day week next rotate slideshow")),
    ("desktop", "wall-dark", tr_later!("Wallpaper in Dark Mode"), trc_later!("search", "when everything is dark background picture image")),
    ("desktop", "plain", tr_later!("Solid color as wallpaper"), trc_later!("search", "plain background")),
    ("desktop", "fit", tr_later!("Wallpaper scaling"), trc_later!("search", "size of the background fill fit center tile stretch")),
    ("desktop", "wall-color-r", tr_later!("Wallpaper background color"), trc_later!("search", "around")),
    ("desktop", "files-icons-r", tr_later!("Show files on the desktop"), trc_later!("search", "icons hide")),
    ("desktop", "files-size-r", tr_later!("Desktop icon size"), trc_later!("search", "size of icons on the desktop larger smaller")),
    ("desktop", "files-sort-r", tr_later!("Sort files on the desktop"), trc_later!("search", "order arrange")),
    ("desktop", "files-turn-r", tr_later!("Sort files in reverse order"), trc_later!("search", "the other way around descending desktop")),
    ("desktop", "files-stacks-r", tr_later!("Group files into stacks"), trc_later!("search", "stacks of desktop kind")),
    ("home", "home-dock-r", tr_later!("Apps in the dock"), trc_later!("search", "home screen number of")),
    ("home", "home-reset-r", tr_later!("Reset Home Screen"), trc_later!("search", "default layout order folders arrange")),
    ("dock", "dock-position-r", tr_later!("Position of the dock"), trc_later!("search", "side left right bottom")),
    ("dock", "dock-autohide-r", tr_later!("Automatically hide the dock"), trc_later!("search", "show autohide")),
    ("dock", "dock-style-r", tr_later!("Style of the dock"), trc_later!("search", "taskbar bar buttons windows start look")),
    ("dock", "dock-previews-r", tr_later!("Show window previews"), trc_later!("search", "small pictures of when pointing at apps dock taskbar")),
    ("dock", "dock-minimize-r", tr_later!("Minimize windows into app icon"), trc_later!("search", "dock application program")),
    ("dock", "dock-background-r", tr_later!("Show dock background"), trc_later!("search", "of the transparent icons")),
    ("dock", "launcher-style-r", tr_later!("Style of All Apps"), trc_later!("search", "launcher menu list two columns full screen start")),
    ("dock", "launcher-desktop-r", tr_later!("Show pinned apps on the desktop"), trc_later!("search", "launcher home screen icons instead of files wallpaper")),
    ("dock", "launcher-reset-r", tr_later!("Reset pinned apps"), trc_later!("search", "launcher default folders order all")),
    ("dock", "bar-menus-r", tr_later!("App menus"), trc_later!("search", "menu bar position global in windows floating vertical panel tear off")),
    ("dock", "bar-menus-style-r", tr_later!("Show app menus as a button"), trc_later!("search", "menu bar hamburger hide titles")),
    ("dock", "bar-hide-r", tr_later!("Automatically hide the menu bar"), trc_later!("search", "show full screen panel autohide")),
    ("dock", "bar-logo-r", tr_later!("Show logo in color"), trc_later!("search", "with its colors menu bar")),
    ("dock", "bar-week-r", tr_later!("First day of the week"), trc_later!("search", "calendar monday sunday")),
    ("dock", "kept-apps", tr_later!("Order of apps in the dock"), trc_later!("search", "the move arrange rearrange icons")),
    ("dock", "tray-r", tr_later!("Menu bar icons"), trc_later!("search", "in the tray show hide order move clipboard weather tasks sound battery")),
    ("windows", "window-buttons-r", tr_later!("Window button position"), trc_later!("search", "buttons of windows side left right close minimize title bar")),
    ("windows", "window-handle-r", tr_later!("Gesture bar"), trc_later!("search", "at the bottom of windows touch handle finger swipe home")),
    ("windows", "corners-r", tr_later!("Hot corners"), trc_later!("search", "of the screen overview show desktop all windows")),
    ("windows", "shelf-show-r", tr_later!("Show the shelf"), trc_later!("search", "drag and drop hold dragging staging edge shake")),
    ("windows", "shelf-side-r", tr_later!("Shelf position"), trc_later!("search", "drag and drop side left right edge of the screen")),
    ("notifications", "quiet-r", tr_later!("Do Not Disturb"), trc_later!("search", "notifications quiet silent focus")),
    ("programs", "background-r", tr_later!("Refresh apps in the background"), trc_later!("search", "background refresh update fetch news battery data closed")),
    ("notifications", "badge-r", tr_later!("Show badges on app icons"), trc_later!("search", "badge count number unread dock taskbar red dot")),
    ("keys", "keys", tr_later!("Keyboard shortcuts"), trc_later!("search", "keys mac pc command control")),
    ("keys", "key-navigation-r", tr_later!("Keyboard navigation"), trc_later!("search", "tab focus buttons controls accessibility")),
    ("keys", "text-editing-r", tr_later!("Text editing"), trc_later!("search", "editing emacs vim keys")),
    (SPELLING, "spelling-r", tr_later!("Check spelling"), trc_later!("search", "mistakes dictionary")),
    (SPELLING, "spell-add-r", tr_later!("Spelling languages"), trc_later!("search", "of the dictionary")),
    (SPELLING, "dictionaries-more-r", tr_later!("Spelling dictionaries"), trc_later!("search", "for the download install languages hunspell")),
    (SCREEN_KEYS, "screen-keys-show-r", tr_later!("On-screen keyboard"), trc_later!("search", "show touch virtual phone tablet")),
    (SCREEN_KEYS, "screen-keys-layout-r", tr_later!("Add on-screen keyboard"), trc_later!("search", "layout language qwerty azerty qwertz dvorak japanese chinese korean")),
    (SCREEN_KEYS, "screen-keys-size-r", tr_later!("On-screen key size"), trc_later!("search", "keyboard larger smaller")),
    (SCREEN_KEYS, "screen-capitals-r", tr_later!("Auto-capitalization"), trc_later!("search", "capital letters sentences on-screen keyboard shift")),
    // Translators: Pressing the space bar twice writes a period (.)
    (SCREEN_KEYS, "screen-full-stops-r", tr_later!("Period shortcut"), trc_later!("search", "full stop double tap space twice on-screen keyboard")),
    (SCREEN_KEYS, "screen-previews-r", tr_later!("Character previews"), trc_later!("search", "pop up letters keys on-screen keyboard")),
    (SCREEN_KEYS, "screen-place-r", tr_later!("On-screen keyboard position"), trc_later!("search", "one hand left right split floating landscape")),
    (SCREEN_KEYS, "screen-suggestions-r", tr_later!("Suggestions while typing"), trc_later!("search", "words predictive completions on-screen keyboard")),
    (SCREEN_KEYS, "screen-corrections-r", tr_later!("Auto-correction"), trc_later!("search", "autocorrect typos mistakes on-screen keyboard")),
    (SCREEN_KEYS, "screen-swipe-r", tr_later!("Slide to type"), trc_later!("search", "swipe glide gesture on-screen keyboard")),
    (SCREEN_KEYS, "screen-phrases-r", tr_later!("Suggest phrases"), trc_later!("search", "predict sentences words ai language model on-screen keyboard")),
    (SCREEN_KEYS, "screen-smart-punctuation-r", tr_later!("Smart punctuation"), trc_later!("search", "quotes dashes on-screen keyboard")),
    (SCREEN_KEYS, "screen-number-row-r", tr_later!("Number row"), trc_later!("search", "digits on-screen keyboard")),
    (SCREEN_KEYS, "screen-modifiers-r", tr_later!("On-screen modifier keys"), trc_later!("search", "control option command escape tab terminal code")),
    // Translators: Sounds of the keyboard on the screen
    (SCREEN_KEYS, "screen-sounds-r", tr_later!("Key clicks"), trc_later!("search", "sound of the on-screen keyboard")),
    (SCREEN_KEYS, "screen-haptics-r", tr_later!("Vibration of the on-screen keyboard"), trc_later!("search", "haptics haptic feedback touch")),
    (SCREEN_KEYS, "screen-stickers-r", tr_later!("Stickers"), trc_later!("search", "on-screen keyboard pictures")),
    (SCREEN_KEYS, "screen-panel-r", tr_later!("Show keyboard panel"), trc_later!("search", "on-screen virtual desktop mouse window accessibility")),
    (SCREEN_KEYS, "screen-function-keys-r", tr_later!("Function keys"), trc_later!("search", "f1 f12 escape on-screen keyboard panel")),
    (controllers::NAME, "pads-navigate-r", tr_later!("Navigate with controllers"), trc_later!("search", "gamepad d-pad stick console")),
    (controllers::NAME, "pads-swap-confirm-r", tr_later!("Swap confirm and back"), trc_later!("search", "controller buttons a b cross circle")),
    (controllers::NAME, "pads-left-stick-r", tr_later!("Left stick"), trc_later!("search", "controller mouse pointer cursor focus")),
    (controllers::NAME, "pads-rumble-r", tr_later!("Controller vibration"), trc_later!("search", "rumble haptics")),
    (controllers::NAME, "pads-rest-r", tr_later!("Stick dead zone"), trc_later!("search", "controller drift")),
    (controllers::NAME, "pads-labels-r", tr_later!("Controller button labels"), trc_later!("search", "xbox playstation nintendo")),
    (controllers::NAME, "pads-show-r", tr_later!("On-screen controller"), trc_later!("search", "virtual gamepad joystick touch games")),
    (controllers::NAME, "pads-place-r", tr_later!("On-screen controller position"), trc_later!("search", "docked split overlay floating")),
    (controllers::NAME, "pads-others-r", tr_later!("Controllers in other apps"), trc_later!("search", "wayland x11 wine keyboard mouse")),
    (INPUT, "source-add-r", tr_later!("Input languages"), trc_later!("search", "for typing input method layout japanese chinese korean")),
    (INPUT, "typing-learn-r", tr_later!("Learn from your choices"), trc_later!("search", "remember what is chosen japanese chinese input")),
    ("pointer", "pointer-size", tr_later!("Pointer size"), trc_later!("search", "of the mouse cursor larger accessibility")),
    ("pointer", "pointer-color-r", tr_later!("Pointer color"), trc_later!("search", "of the mouse cursor")),
    ("pointer", "pointer-shake-r", tr_later!("Shake pointer to locate"), trc_later!("search", "to find the mouse cursor larger")),
    ("pointer", "pointer-theme-r", tr_later!("Use system pointers"), trc_later!("search", "of the cursor theme mouse")),
    (access::READER, "accessibility-reader-r", tr_later!("Screen reader"), trc_later!("search", "voiceover talkback nvda orca jaws narrator blind")),
    (access::READER, "accessibility-reader-rate-r", tr_later!("Speaking rate"), trc_later!("search", "screen reader speed voice")),
    (access::ZOOM, "accessibility-zoom-r", tr_later!("Zoom"), trc_later!("search", "magnifier magnify larger")),
    (access::ZOOM, "accessibility-hover-text-r", tr_later!("Hover Text"), trc_later!("search", "larger magnify pointer")),
    (access::ZOOM, "accessibility-hover-typing-r", tr_later!("Hover Typing"), trc_later!("search", "larger magnify text")),
    (access::ZOOM, "accessibility-hover-color-r", tr_later!("Hover Color"), trc_later!("search", "name of the color blind")),
    (access::FILTERS, "accessibility-invert-r", tr_later!("Invert colors"), trc_later!("search", "smart classic inverted negative")),
    (access::FILTERS, "accessibility-color-filter-r", tr_later!("Filter"), trc_later!("search", "color blind blindness protanopia deuteranopia tritanopia grayscale red green")),
    (access::FILTERS, "accessibility-white-point-r", tr_later!("White point"), trc_later!("search", "dim reduce bright intensity")),
    (access::KEYS, "accessibility-sticky-keys-r", tr_later!("Sticky Keys"), trc_later!("search", "modifier shift control one hand")),
    (access::KEYS, "accessibility-slow-keys-r", tr_later!("Slow Keys"), trc_later!("search", "hold delay tremor")),
    (access::KEYS, "accessibility-bounce-keys-r", tr_later!("Bounce Keys"), trc_later!("search", "filter repeated double tremor")),
    (access::KEYS, "accessibility-mouse-keys-r", tr_later!("Mouse Keys"), trc_later!("search", "number pad numpad pointer")),
    (access::POINTER, "accessibility-double-click-r", tr_later!("Double-click interval"), trc_later!("search", "speed mouse time")),
    (access::POINTER, "accessibility-steady-r", tr_later!("Reduce shaking"), trc_later!("search", "tremor stabilization smooth mouse")),
    (access::POINTER, "accessibility-dwell-r", tr_later!("Dwell Control"), trc_later!("search", "click without pressing hover hands free")),
    (access::POINTER, "accessibility-head-pointer-r", tr_later!("Move the pointer with"), trc_later!("search", "head face eye tracking camera gaze")),
    (access::CAPTIONS, "accessibility-live-captions-r", tr_later!("Live Captions"), trc_later!("search", "subtitles deaf hard of hearing transcript video calls speech to text")),
    (access::READER, "accessibility-reader-captions-r", tr_later!("Show captions"), trc_later!("search", "screen reader developer test")),
    (access::VOICE, "accessibility-voice-control-r", tr_later!("Voice Control"), trc_later!("search", "speak commands hands free")),
    (access::SWITCHES, "accessibility-switch-control-r", tr_later!("Switch Control"), trc_later!("search", "switch access scanning")),
    (access::FOCUS, "accessibility-focus-mode-r", tr_later!("Dim everything except"), trc_later!("search", "focus mode window distraction adhd")),
    (access::FOCUS, "accessibility-single-app-r", tr_later!("Single App Mode"), trc_later!("search", "guided access kiosk child")),
    (access::FOCUS, "accessibility-motion-cues-r", tr_later!("Vehicle Motion Cues"), trc_later!("search", "car sickness dots nausea travel")),
    (access::FOCUS, "access-hidden", tr_later!("Hide Images Of"), trc_later!("search", "phobia fear spiders arachnophobia clowns snakes insects cockroaches blood needles emoji")),
    (speech::DICTATION, "dictation-enabled-r", tr_later!("Dictation"), trc_later!("search", "speak voice speech recognition to text microphone typing whisper")),
    (speech::DICTATION, "dictation-shortcut-r", tr_later!("Dictation shortcut"), trc_later!("search", "keys start control twice microphone")),
    (speech::DICTATION, "dictation-language-r", tr_later!("Dictation language"), trc_later!("search", "of speech recognition")),
    (speech::DICTATION, "dictation-engine-r", tr_later!("Speech recognition"), trc_later!("search", "dictation engine live streaming online openai server whisper sherpa")),
    (speech::DICTATION, "dictation-model-r", tr_later!("Dictation recognition model"), trc_later!("search", "accuracy whisper fast accurate balanced")),
    ("speech", "speech-voice-r", tr_later!("Voice for spoken text"), trc_later!("search", "read aloud speak text to speech")),
    ("speech", "speech-rate-r", tr_later!("Speaking rate"), trc_later!("search", "speed of the voice faster slower read aloud")),
    ("speech", "speech-controls-r", tr_later!("Show controls while speaking"), trc_later!("search", "read aloud pause stop")),
    ("wifi", "wifi-main", "Wi-Fi", trc_later!("search", "wireless wlan internet")),
    ("wifi", "wifi-other", tr_later!("Join a hidden network"), trc_later!("search", "other wi-fi wireless password")),
    ("network", "vpn-import-r", tr_later!("Add a VPN"), trc_later!("search", "import wireguard openvpn file")),
    ("printers", "printers", tr_later!("Printers"), trc_later!("search", "print queue documents")),
    ("clock", "clock-sync-r", tr_later!("Set date and time automatically"), trc_later!("search", "ntp server internet clock")),
    ("clock", "clock-zone-r", tr_later!("Time zone"), trc_later!("search", "city timezone clock")),
    ("clock", "panel-clock-weekday-r", tr_later!("Show day of the week in menu bar"), trc_later!("search", "clock monday")),
    ("clock", "panel-clock-date-r", tr_later!("Show date in menu bar"), trc_later!("search", "clock day")),
    ("clock", "panel-clock-seconds-r", tr_later!("Show seconds in menu bar"), trc_later!("search", "clock time")),
    ("clock", "region-clock-r", "24-hour time", trc_later!("search", "12-hour clock format am pm")),
    ("region", "region-language-r", tr_later!("Language"), trc_later!("search", "locale translation translate")),
    ("region", "missing-texts-r", tr_later!("Missing texts"), trc_later!("search", "language translation incomplete fallback")),
    ("region", "second-language-r", tr_later!("Second language"), trc_later!("search", "learn bilingual translation labels")),
    ("region", "region-vertical-r", tr_later!("Vertical layout (Beta)"), trc_later!("search", "mongolian columns direction")),
    ("region", "language-r", tr_later!("Language of the system"), trc_later!("search", "locale translation")),
    ("region", "region-short-date-r", tr_later!("Short dates"), trc_later!("search", "format year")),
    ("region", "region-numbers-r", tr_later!("Numbers"), trc_later!("search", "decimal separator comma point thousands")),
    ("region", "region-currency-r", tr_later!("Currency"), trc_later!("search", "money euro dollar")),
    ("region", "region-locale-r", tr_later!("Region"), trc_later!("search", "country formats locale")),
    ("region", "region-date-r", tr_later!("Date format"), trc_later!("search", "day month first order")),
    ("region", "region-temperature-r", tr_later!("Temperature unit"), trc_later!("search", "celsius fahrenheit weather")),
    ("region", "region-units-r", tr_later!("Measurement units"), trc_later!("search", "metric imperial miles kilometers")),
    ("users", "user-name-r", tr_later!("Your name"), trc_later!("search", "full account user")),
    ("storage", "storage-usage", tr_later!("See what takes up space"), trc_later!("search", "disk usage free full")),
    ("sound", "input-meter", tr_later!("Input level"), trc_later!("search", "microphone loud test")),
    ("sound", "mixer-r", tr_later!("App volume"), trc_later!("search", "audio mixer connections")),
    ("bluetooth", "blue-main", tr_later!("Bluetooth"), trc_later!("search", "wireless devices")),
    ("sound", "output-device", tr_later!("Output device"), trc_later!("search", "loudspeakers and headphones sound")),
    ("sound", "input-device", tr_later!("Input device"), trc_later!("search", "microphone sound")),
    ("display", "display-scale-r", tr_later!("Display scale"), trc_later!("search", "size of everything larger smaller more space scaling zoom resolution percent recommended retina hidpi")),
    ("display", "screens-main-r", tr_later!("Main display"), trc_later!("search", "screens monitors with the dock arrangement identify number spaces separate shared together")),
    ("display", "neighbors-r", tr_later!("One Keyboard and Pointer for All Devices"), trc_later!("search", "mouse trackpad share control laptop computer next to edge arrangement")),
    ("display", "device-r", tr_later!("Device"), trc_later!("search", "use as phone desktop automatic mode tablet mobile touch")),
    ("display", "display-rendering-r", tr_later!("Fractional scaling"), trc_later!("search", "sizes in between sharp even uniform blurry")),
    ("display", "display-mode-r", tr_later!("Resolution"), trc_later!("search", "display screen size pixels refresh rate hz mode")),
    ("display", "display-depth-r", tr_later!("Colors"), trc_later!("search", "display screen color depth bits 16 256 palette")),
    ("display", "display-renderer-r", tr_later!("Rendering"), trc_later!("search", "gpu graphics processor card software hardware acceleration composited direct simple slow fast")),
    ("display", "display-colors-r", tr_later!("Limit colors"), trc_later!("search", "display screen color depth 16 256 thousands millions grayscale black white monochrome palette retro e-ink inks paper")),
    ("display", "display-pixel-size-r", tr_later!("Pixel size"), trc_later!("search", "display screen large pixels double triple retro low resolution integer scaling")),
    ("display", "display-hdr-r", tr_later!("High dynamic range"), trc_later!("search", "hdr brighter than white xdr edr wide gamut colors videos")),
    ("power", "battery", tr_later!("Battery"), trc_later!("search", "charge")),
    ("power", "profile-r", tr_later!("Power mode"), trc_later!("search", "speed low saving high performance balanced fast battery")),
    ("power", "bright", tr_later!("Brightness"), trc_later!("search", "screen display light")),
    ("power", "display-off-r", tr_later!("Turn the display off"), trc_later!("search", "screen black idle minutes time energy")),
    ("power", "sleep-battery-r", tr_later!("Sleep on battery power"), trc_later!("search", "suspend idle minutes time standby")),
    ("power", "sleep-power-r", tr_later!("Sleep automatically"), trc_later!("search", "suspend when plugged in idle minutes time standby")),
    (saver::NAME, "saver-after-r", tr_later!("Start screen saver"), trc_later!("search", "screensaver idle minutes time never")),
    ("apps", "default-web-r", tr_later!("Default web browser"), trc_later!("search", "websites internet")),
    ("apps", "default-mail-r", tr_later!("Default email app"), trc_later!("search", "for mail")),
    ("together", "together-clipboard-r", tr_later!("Shared Clipboard"), trc_later!("search", "copy paste other devices")),
    ("together", "together-notifications-r", tr_later!("Show notifications on my other devices"), trc_later!("search", "phone laptop allow")),
    ("together", "dp-pause", tr_later!("Pause sharing with this device"), trc_later!("search", "stop all other devices offline")),
    ("together", "together-players-r", tr_later!("Media controls"), trc_later!("search", "music video play pause other devices")),
    ("together", "together-continue-r", tr_later!("Continue on Other Devices"), trc_later!("search", "go on dock apps windows")),
    ("together", "together-settings-r", tr_later!("Settings and themes"), trc_later!("search", "sync same wallpaper look other devices")),
    ("together", "together-printers-r", tr_later!("Printers"), trc_later!("search", "share print other devices")),
    // Translators: What happens when someone opens an archive
    ("files", "archives-r", tr_later!("Opening archives"), trc_later!("search", "an archive zip extract")),
    ("files", "content-r", tr_later!("Search file contents"), trc_later!("search", "look into files content index")),
    ("files", "search-devices-r", tr_later!("Search your other devices"), trc_later!("search", "files on laptop phone")),
    ("files", "search-pause-r", tr_later!("Pause indexing"), trc_later!("search", "stop index battery")),
    // Translators: What makes finding files fast. The noun
    ("files", "search-index-r", tr_later!("Index"), trc_later!("search", "rebuild search missing results")),
    ("capture", "capture-save-r", tr_later!("Save screenshots to"), trc_later!("search", "where screenshots go folder clipboard")),
    ("capture", "capture-pointer-r", tr_later!("Show pointer in screenshots"), trc_later!("search", "on mouse cursor")),
    ("capture", "capture-thumbnail-r", tr_later!("Show floating thumbnail"), trc_later!("search", "small picture after a screenshot preview")),
    ("capture", "capture-shadow-r", tr_later!("Include window shadows in screenshots"), trc_later!("search", "shadows of windows on")),
    ("capture", "capture-sound-r", tr_later!("Record computer audio"), trc_later!("search", "sound of the in videos system")),
    ("capture", "capture-rate-r", tr_later!("Recording frame rate"), trc_later!("search", "pictures per second in videos fps")),
    ("clipboard", "clipboard-history-r", tr_later!("Keep clipboard history"), trc_later!("search", "what is copied")),
    ("clipboard", "clipboard-paste-r", tr_later!("Paste from clipboard history immediately"), trc_later!("search", "what is chosen at once")),
    ("clipboard", "clipboard-count-r", tr_later!("Clipboard history size"), trc_later!("search", "how much of the is kept number of items")),
    ("clipboard", "clipboard-days-r", tr_later!("Keep clipboard history for"), trc_later!("search", "how long is kept days")),
    ("clipboard", "clipboard-pictures-r", tr_later!("Images in clipboard history"), trc_later!("search", "pictures")),
    ("clipboard", "clipboard-save-r", tr_later!("Save clipboard history to disk"), trc_later!("search", "keep store remember")),
    ("clipboard", "clipboard-share-with-host-r", tr_later!("Share clipboard with host system"), trc_later!("search", "outside mac window copy paste")),
    ("writing", "writing-provider-r", tr_later!("Writing Tools provider"), trc_later!("search", "ai language model who local ollama agent claude codex")),
    ("writing", "writing-languages-r", tr_later!("Languages in Translate menu"), trc_later!("search", "translate add language")),
    (privacy::NAME, "dp-receive", tr_later!("Receive from anyone nearby"), trc_later!("search", "files send strangers localsend unknown")),
    ("lock", "unlock-pin-r", tr_later!("Unlock with a PIN"), trc_later!("search", "passcode digits code")),
    ("lock", "unlock-pattern-r", tr_later!("Unlock with a pattern"), trc_later!("search", "dots draw gesture")),
    ("lock", "unlock-fingerprint-r", tr_later!("Unlock with a fingerprint"), trc_later!("search", "finger reader touch biometric")),
    ("lock", "unlock-key-r", tr_later!("Unlock with a security key"), trc_later!("search", "yubikey fido u2f usb passkey nitrokey")),
    ("lock", "unlock-face-r", tr_later!("Unlock with your face"), trc_later!("search", "face recognition camera biometric")),
    ("lock", "lock-after-r", tr_later!("Lock the screen automatically"), trc_later!("search", "by itself minutes idle time")),
    ("lock", "lock-sleep-r", tr_later!("Lock the screen before sleep"), trc_later!("search", "sleeping suspend")),
    ("lock", "passwords-r", tr_later!("Lock passwords automatically"), trc_later!("search", "by themselves minutes keyring time")),
    ("about", "more-device", tr_later!("Hardware details"), trc_later!("search", "what is in this computer device info hardware processor memory")),
    ("about", "more-licenses", tr_later!("Software licenses"), trc_later!("search", "open source credits")),
    ("about", "more-config", tr_later!("Advanced settings"), trc_later!("search", "all config editor defaults expert")),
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
            label: p.shown_title().to_owned(),
        };
        (found, source(p.title), p.words)
    });
    let settings = SETTINGS.iter().map(|&(page, row, label, words)| {
        let found = Found {
            place: Place::page(page),
            row: Some(row),
            label: tr_now!(label).to_owned(),
        };
        (found, label, words)
    });
    let singles = singles.into_iter().map(|(place, label)| {
        let row = None;
        (Found { place, row, label }, "", "")
    });
    let all = pages.chain(settings).chain(singles);
    // The English words are for those who read about it in English.
    let all = all.filter_map(|(found, name, words)| {
        let words = [&*found.label, shown_words(words), name, words];
        let rank = rank(&words, query)?;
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
