//! Pictures of a desktop as some settings would make it, such as with a taskbar and the buttons of windows at the right.
//! It is drawn as large as a real one, with the frames, bars and icons that the theme has, where nobody sees it. The
//! picture is a live and smaller one of that, so it is never out of date.

use std::path::Path;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo_kit::formats;
use byo_kit::icons::{self, Picture};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::wallpaper::{self, Fit};
use byo_kit::{here, tr, trc_later};

use crate::matching::{
    APP_ACCENTS, BUTTONS, DOCK_LOOK, DOCK_SIDE, ICON_SHAPE, ICONS, MENU_BAR, MENU_BAR_STYLE,
    PANEL_LOOK, SYMBOLS,
};

/// How large the picture is, without the frame around it
const SHOWN: (f64, f64) = (264.0, 165.0);
/// The width of that frame. The skins have the same.
const FRAME: f64 = 2.0;
/// How large the desktop is
const DESKTOP: (f64, f64) = (880.0, 550.0);
/// Of the wallpaper. There are up to two pixels for each of the picture.
const PIXELS: (u32, u32) = (528, 330);

const PANEL: f64 = 32.0;
const TASKBAR: f64 = 40.0;
const COLUMN: f64 = 176.0;
/// Between the buttons of a taskbar, and around all of them
const PAD: f64 = 4.0;

const LOGO: &[u8] = include_bytes!("../../../assets/byo-logo.png");
/// That of the bar at the top, which is white on what is dark, and black on the rest
const PANEL_LOGOS: [&str; 2] = [
    include_str!("../../panel/src/logo-dark.b64"),
    include_str!("../../panel/src/logo-light.b64"),
];

// Icons of apps can be on tiles, so they are those of our apps, if these are installed.
const FILES: &str = "app:byo-explorer fd:system-file-manager";
const NOTES: &str = "app:byo-notes fd:org.byo.Notes";
/// The accent color of the app behind the other one, if they have their own
const NOTES_ACCENT: &str = "#b77904";
const MENUS: [&str; 5] = [
    trc_later!("menu", "File"),
    trc_later!("menu", "Edit"),
    trc_later!("menu", "View"),
    trc_later!("menu", "Go"),
    trc_later!("menu", "Window"),
];

fn menu_title(title: &'static str) -> &'static str {
    here!().plain(Some("menu"), title)
}

/// What is behind the windows
#[derive(Debug, Clone, PartialEq)]
pub enum Back {
    Color(String),
    File(String, Fit),
    /// Our own picture
    Ours,
}

/// What a picture is of: a desktop outside of the screen, and its images. It goes when this does.
///
/// It can't be next to the picture, as whatever it is in would cut it off.
pub struct Source {
    out: SharedOut,
    id: String,
    back: Option<Image>,
    logo: Option<Image>,
    panel_logo: Option<Image>,
}

impl Drop for Source {
    fn drop(&mut self) {
        self.out.batch(|em| em.destroy("view", &self.id));
        let images = [&mut self.back, &mut self.logo, &mut self.panel_logo];
        for image in images.into_iter().filter_map(Option::take) {
            self.out.lock().forget(image);
        }
    }
}

fn source_of(id: &str) -> String {
    format!("{id}-source")
}

/// The place of the picture. There has to be a [`Source`] with the same ID.
pub fn picture(id: &str, page: &mut Page) {
    let class = "flow-horizontal shrink-0 skin-picture overflow-clip pointer-events-none";
    let frame = [
        val("class", class),
        val("width", (SHOWN.0 + 2.0 * FRAME).to_string()),
        val("height", (SHOWN.1 + 2.0 * FRAME).to_string()),
    ];
    page.put_with("view", id, &frame, |page| {
        let props = [
            val("class", "w-full h-full rounded-concentric"),
            val("background-image", format!("$view({})", source_of(id))),
        ];
        page.put("view", &format!("{id}-picture"), &props);
    });
}

impl Source {
    /// `value` says what a setting is. `theme` is the one that is on, if any.
    pub fn new(
        id: &str,
        theme: Option<&[Prop]>,
        value: impl Fn(&str) -> String,
        back: &Back,
        is_light: bool,
        out: &SharedOut,
    ) -> Self {
        let ours = || wallpaper::own(PIXELS, is_light);
        let picture = match back {
            Back::Color(_) => None,
            Back::File(path, fit) => {
                let read = wallpaper::of(Path::new(path), PIXELS, *fit, [0; 3], is_light);
                Some(read.unwrap_or_else(ours))
            }
            Back::Ours => Some(ours()),
        };
        let upload = |picture: Picture| out.lock().upload(&picture);
        let is_bright = match theme.and_then(|t| get(t, "panel-logo")) {
            Some("light") => false,
            Some("dark") => true,
            _ => is_light,
        };
        let panel_logo = BASE64.decode(PANEL_LOGOS[usize::from(is_bright)].trim());
        let source = Self {
            out: out.clone(),
            id: source_of(id),
            back: picture.map(upload),
            logo: icons::decode(LOGO, 93).map(upload),
            panel_logo: icons::decode(&panel_logo.unwrap_or_default(), 100).map(upload),
        };
        let class =
            "flow-horizontal absolute left-[-100000px] top-0 overflow-clip pointer-events-none";
        let mut props = vec![
            val("class", class),
            val("width", DESKTOP.0.to_string()),
            val("height", DESKTOP.1.to_string()),
            val("order", "-2000"),
        ];
        if let Back::Color(color) = back {
            props.push(val("background-color", color.as_str()));
        }
        props.extend(source.back.iter().map(|i| i.prop("background-image")));
        let mut page = Page::new(());
        page.put_with("view", &source.id, &props, |page| {
            let scene = Scene {
                id,
                theme,
                value: &value,
                logo: source.logo.as_ref(),
                panel_logo: source.panel_logo.as_ref(),
            };
            scene.draw(page);
        });
        page.send(out);
        source
    }
}

struct Scene<'a> {
    id: &'a str,
    theme: Option<&'a [Prop]>,
    value: &'a dyn Fn(&str) -> String,
    logo: Option<&'a Image>,
    panel_logo: Option<&'a Image>,
}

/// The rest of the desktop, without what is at its edges
#[derive(Clone, Copy)]
struct Free {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

impl Scene<'_> {
    fn part(&self, name: &str) -> String {
        format!("{}-{name}", self.id)
    }

    fn icon(&self, id: &str, name: &str, size: f64, page: &mut Page) {
        let mut props = vec![
            val("name", name),
            val("size", size.to_string()),
            val("class", "shrink-0"),
        ];
        // Those that someone has installed stay, so nothing is said about them.
        for key in [ICONS, SYMBOLS, ICON_SHAPE] {
            let theme = (self.value)(key);
            props.extend((!theme.is_empty()).then(|| val(key, theme)));
        }
        page.put("icon", &self.part(id), &props);
    }

    fn image(&self, id: &str, class: &str, image: Option<&Image>, page: &mut Page) {
        let mut props = vec![val("class", format!("shrink-0 {class}"))];
        props.extend(image.map(|i| i.prop("background-image")));
        page.put("view", &self.part(id), &props);
    }

    fn draw(&self, page: &mut Page) {
        let value = self.value;
        let (dock, side, panel) = (value(DOCK_LOOK), value(DOCK_SIDE), value(PANEL_LOOK));
        let menus = value(MENU_BAR);
        let has_taskbar = dock == "taskbar";
        let mut free = Free {
            left: 0.0,
            top: 0.0,
            right: DESKTOP.0,
            bottom: DESKTOP.1,
        };
        // The clock is somewhere in any case.
        let is_in_taskbar = panel == "taskbar" && has_taskbar;
        if !is_in_taskbar {
            let is_corner = panel != "bar";
            if !is_corner {
                free.top = PANEL;
            }
            self.panel(is_corner, menus == "global", page);
        }
        match dock.as_str() {
            "taskbar" => self.taskbar(&side, is_in_taskbar, &mut free, page),
            "icons" => {
                self.icons(page);
                free.bottom -= 76.0;
            }
            _ => self.dock(&side, &mut free, page),
        }
        if menus == "vertical" {
            self.palette(free, page);
            free.left += 150.0;
        }
        self.windows(free, page);
    }

    // -- Around the windows ----------------------------------------------------------------------

    fn panel(&self, is_corner: bool, has_menus: bool, page: &mut Page) {
        let place = match is_corner {
            true => "right-0 px-1 skin-menu-bar skin-panel-corner",
            false => "left-0 w-full px-2 skin-menu-bar",
        };
        let class = format!("absolute top-0 h-[{PANEL}px] flex-row items-center {place}");
        page.view(&self.part("panel"), &class, |page| {
            if !is_corner {
                let class = "flex-1 min-w-0 flex-row items-center";
                page.view(&self.part("menus"), class, |page| {
                    let class = "h-6 px-2 items-center justify-center";
                    page.view(&self.part("logo"), class, |page| {
                        self.image("logo-image", "w-[33px] h-[13px]", self.panel_logo, page);
                    });
                    let app = [tr!("Files")].into_iter().filter(|_| has_menus);
                    let menus = MENUS.into_iter().filter(|_| has_menus);
                    for (i, title) in app.chain(menus.map(menu_title)).enumerate() {
                        let id = self.part(&format!("menu{i}"));
                        let class = "h-6 px-2 flex-row items-center skin-menu-bar-item";
                        page.view(&id, class, |page| {
                            let weight = if i == 0 { "font-semibold" } else { "" };
                            let class =
                                format!("text-sm whitespace-nowrap {weight} skin-menu-bar-label");
                            page.text(&format!("{id}-t"), title, &class);
                        });
                    }
                });
            }
            self.status(("skin-menu-bar-label", "px-2"), page);
        });
    }

    /// The clock, and what is next to it
    fn status(&self, (label, around): (&str, &str), page: &mut Page) {
        let class = format!("flex-none flex-row items-center gap-3 {around}");
        page.view(&self.part("status"), &class, |page| {
            for (id, name) in [
                ("sound", "sf:speaker.wave.2.fill fd:audio-volume-medium"),
                ("wifi", "sf:wifi fd:network-wireless"),
                ("battery", "sf:battery.100 fd:battery-full"),
            ] {
                self.icon(id, name, 18.0, page);
            }
            let time = formats::time(&jiff::Zoned::now(), "%H:%M");
            let class = format!("text-sm whitespace-nowrap {label}");
            page.text(&self.part("clock"), &time, &class);
        });
    }

    fn taskbar(&self, side: &str, has_status: bool, free: &mut Free, page: &mut Page) {
        let of = |name| self.theme.and_then(|t| get(t, name));
        let is_row = !matches!(side, "left" | "right");
        let thick = self.theme.and_then(|t| number(t, "taskbar-height"));
        let thick = if is_row {
            thick.unwrap_or(TASKBAR)
        } else {
            COLUMN
        };
        let place = match side {
            "top" => format!("left-0 top-[{}px] w-full", free.top),
            "left" => format!("left-0 top-[{}px] bottom-0", free.top),
            "right" => format!("right-0 top-[{}px] bottom-0", free.top),
            _ => "left-0 bottom-0 w-full".to_owned(),
        };
        let long = match is_row {
            true => format!("h-[{thick}px] flex-row items-center"),
            false => format!("w-[{thick}px] flex-col items-stretch"),
        };
        match side {
            "top" => free.top += thick,
            "left" => free.left += thick,
            "right" => free.right -= thick,
            _ => free.bottom -= thick,
        }
        let high = if is_row { thick - 2.0 * PAD } else { 32.0 };
        let class = format!("absolute {place} {long} p-[{PAD}px] gap-[3px] skin-taskbar");
        page.view(&self.part("taskbar"), &class, |page| {
            let look = of("start-look").unwrap_or("label");
            let width = match look {
                _ if !is_row => "w-full".to_owned(),
                "round" => format!("w-[{high}px]"),
                "logo" => "w-[57px]".to_owned(),
                _ => "w-[100px]".to_owned(),
            };
            let class = format!(
                "{width} h-[{high}px] shrink-0 flex-row items-center justify-center gap-1.5 \
                 skin-start-button"
            );
            page.view(&self.part("start"), &class, |page| {
                if look == "logo" {
                    let class = "w-[35px] h-[16px] rounded-[3px]";
                    return self.image("start-logo", class, self.logo, page);
                }
                let size = if high < 28.0 { 16.0 } else { 20.0 };
                let name = "fd:org.byo.Launcher sf:square.grid.3x3.fill";
                self.icon("start-icon", name, size, page);
                if look != "round" {
                    let class = "text-sm font-semibold text-fg whitespace-nowrap";
                    page.text(&self.part("start-label"), "BYO/OS", class);
                }
            });
            for (id, icon, title, pressed) in [
                (
                    "task-a",
                    FILES,
                    tr!("Documents"),
                    " skin-taskbar-button-pressed",
                ),
                ("task-b", NOTES, tr!("Notes"), ""),
            ] {
                let width = if is_row { "w-[160px]" } else { "w-full" };
                let class = format!(
                    "{width} h-[{high}px] shrink-0 flex-row items-center gap-1.5 px-2 \
                     skin-taskbar-button{pressed}"
                );
                page.view(&self.part(id), &class, |page| {
                    let (size, text) = match high < 28.0 {
                        true => (16.0, "text-xs"),
                        false => (20.0, "text-sm"),
                    };
                    self.icon(&format!("{id}-icon"), icon, size, page);
                    let class = format!("flex-1 min-w-0 truncate {text} text-fg");
                    page.text(&self.part(&format!("{id}-title")), title, &class);
                });
            }
            page.view(&self.part("rest"), "flex-1", |_| ());
            if has_status {
                // It has all of the end of the taskbar.
                let around = match is_row {
                    true => "self-stretch my-[-4px] mr-[-4px] px-3 skin-panel-taskbar",
                    false => "justify-center p-2 mx-[-4px] mb-[-4px] skin-panel-taskbar",
                };
                self.status(("text-fg", around), page);
            }
        });
    }

    fn dock(&self, side: &str, free: &mut Free, page: &mut Page) {
        let of = |name| self.theme.and_then(|t| number(t, name));
        let (square, gap) = (of("dock-tile"), of("dock-gap").unwrap_or(4.0));
        let margin = of("dock-margin").unwrap_or(8.0);
        let (width, height) = square.map_or((52.0, 60.0), |s| (s, s));
        let (place, way) = match side {
            "left" => (
                format!("left-[{margin}px] top-0 h-full flex-col"),
                "flex-col",
            ),
            "right" => (
                format!("right-[{margin}px] top-0 h-full flex-col"),
                "flex-col",
            ),
            _ => (
                format!("bottom-[{margin}px] left-0 w-full flex-row"),
                "flex-row",
            ),
        };
        let space = margin + 12.0;
        match side {
            "left" => free.left += width + space,
            "right" => free.right -= width + space,
            _ => free.bottom -= height + space,
        }
        let class = format!("absolute {place} justify-center");
        page.view(&self.part("dock-place"), &class, |page| {
            let class = format!("{way} gap-[{gap}px] skin-dock");
            page.view(&self.part("dock"), &class, |page| {
                let apps = [
                    "fd:org.byo.Launcher sf:square.grid.3x3.fill",
                    FILES,
                    "app:byo-browser fd:web-browser",
                    "app:byo-mailbox fd:org.byo.Mail",
                    NOTES,
                    "app:byo-photos fd:org.byo.Photos",
                    "app:byo-preferences fd:preferences-system",
                ];
                for (i, name) in apps.into_iter().enumerate() {
                    let class = format!(
                        "relative shrink-0 items-center justify-center w-[{width}px] h-[{height}px] \
                         skin-dock-item"
                    );
                    page.view(&self.part(&format!("dock{i}")), &class, |page| {
                        self.icon(&format!("dock{i}-icon"), name, 44.0, page);
                        let look = match name {
                            FILES => "skin-dock-dot skin-dock-dot-active",
                            NOTES => "skin-dock-dot",
                            _ => return,
                        };
                        let up = if square.is_some() { 4 } else { 1 };
                        let class = format!(
                            "absolute bottom-[{up}px] w-1 h-1 rounded-full rounded-always bg-fg {look}"
                        );
                        page.view(&self.part(&format!("dock{i}-dot")), &class, |_| ());
                    });
                }
            });
        });
    }

    /// Minimized windows on the desktop
    fn icons(&self, page: &mut Page) {
        for (i, (name, title)) in [
            (
                "fd:org.byo.Launcher sf:square.grid.3x3.fill",
                tr!("All Apps"),
            ),
            ("app:byo-mailbox fd:org.byo.Mail", tr!("Inbox")),
            ("app:byo-photos fd:org.byo.Photos", tr!("Photos")),
        ]
        .into_iter()
        .enumerate()
        {
            let id = self.part(&format!("icon{i}"));
            let class = format!(
                "absolute left-[{}px] bottom-[6px] w-[84px] h-[76px] flex-col items-center pt-[6px] \
                 gap-[3px] skin-desktop-icon",
                6 + 84 * i
            );
            page.view(&id, &class, |page| {
                self.icon(&format!("icon{i}-picture"), name, 32.0, page);
                let class = "px-[3px] skin-desktop-icon-label";
                page.view(&format!("{id}-label"), class, |page| {
                    page.text(&format!("{id}-t"), title, "skin-desktop-icon-text");
                });
            });
        }
    }

    /// The menus of the app, on top of everything
    fn palette(&self, free: Free, page: &mut Page) {
        let class = format!(
            "absolute left-[{}px] top-[{}px] w-[130px] flex-col skin-menu skin-menu-plain",
            free.left + 14.0,
            free.top + 14.0
        );
        page.view(&self.part("palette"), &class, |page| {
            for (i, title) in [tr!("Files")]
                .into_iter()
                .chain(MENUS.map(menu_title))
                .enumerate()
            {
                let id = self.part(&format!("palette{i}"));
                let class = match i {
                    0 => "h-[26px] px-3 flex-row items-center skin-menu-title",
                    _ => "h-[26px] px-3 flex-row items-center skin-menu-item",
                };
                page.view(&id, class, |page| {
                    let class = match i {
                        0 => "text-sm font-semibold skin-menu-title-label",
                        _ => "text-sm skin-menu-item-label",
                    };
                    page.text(&format!("{id}-t"), title, class);
                    if i > 0 {
                        page.view(&format!("{id}-space"), "flex-1", |_| ());
                        page.view(&format!("{id}-arrow"), "skin-menu-arrow", |_| ());
                    }
                });
            }
        });
    }

    // -- Windows ---------------------------------------------------------------------------------

    fn windows(&self, free: Free, page: &mut Page) {
        let (width, height) = (free.right - free.left, free.bottom - free.top);
        let size = ((width * 0.62).min(540.0), (height * 0.78).min(360.0));
        let (aside, above) = (width * 0.07, height * 0.05);
        // One sees the sidebar of the one behind, with its color.
        let back = (free.left + aside, free.top + above);
        let front = (free.right - size.0 - aside, free.bottom - size.1 - above);
        self.window(
            ("back", tr!("Notes"), "byo-notes"),
            back,
            size,
            page,
            |page| self.notes(page),
        );
        let app = ("front", tr!("Documents"), "byo-explorer");
        self.window(app, front, size, page, |page| self.files(page));
    }

    fn window(
        &self,
        (name, title, app): (&str, &str, &str),
        (left, top): (f64, f64),
        (width, height): (f64, f64),
        page: &mut Page,
        inside: impl FnOnce(&mut Page),
    ) {
        let value = self.value;
        let mut props = vec![
            val("title", title),
            val("app-id", app),
            val("left", left.round().to_string()),
            val("top", top.round().to_string()),
            val("width", width.round().to_string()),
            val("height", height.round().to_string()),
            val("decorations", "overlay"),
            val("menus", MENUS.map(menu_title).join("\n")),
        ];
        for key in [BUTTONS, MENU_BAR, MENU_BAR_STYLE] {
            props.push(val(key, value(key)));
        }
        if name == "front" {
            props.push(flag("active"));
        } else if value(APP_ACCENTS) == "multicolor" {
            props.push(val("accent", NOTES_ACCENT));
        }
        page.put_with("window-sample", &self.part(name), &props, |page| {
            let class = "w-full h-full flex-row overflow-clip bg-surface";
            page.view(&self.part(&format!("{name}-page")), class, inside);
        });
    }

    fn side(&self, name: &str, rows: &[(&str, &str)], page: &mut Page) {
        let class = "w-[150px] h-full shrink-0 flex-col skin-sidebar border-e border-line-faint";
        page.view(&self.part(&format!("{name}-side")), class, |page| {
            let class = "w-full flex-1 flex-col pt-safe skin-source-list";
            page.view(&self.part(&format!("{name}-list")), class, |page| {
                let class = "w-full flex-col gap-px p-sidebar";
                page.view(&self.part(&format!("{name}-rows")), class, |page| {
                    for (i, (icon, label)) in rows.iter().enumerate() {
                        let id = format!("{name}-row{i}");
                        let selected = if i == 1 {
                            " skin-side-item-selected"
                        } else {
                            ""
                        };
                        let class = format!(
                            "w-full h-item flex-row items-center px-side-item gap-group \
                             skin-side-item{selected}"
                        );
                        page.view(&self.part(&id), &class, |page| {
                            self.icon(&format!("{id}-icon"), icon, 16.0, page);
                            let class = "flex-1 min-w-0 truncate text-sm text-fg";
                            page.text(&self.part(&format!("{id}-label")), label, class);
                        });
                    }
                });
            });
        });
    }

    fn toolbar(&self, name: &str, title: &str, signs: [&str; 2], page: &mut Page) {
        let class =
            "w-full h-11 shrink-0 flex-row items-center gap-3 px-safe-top-or-3 skin-toolbar";
        page.view(&self.part(&format!("{name}-bar")), class, |page| {
            let class = "flex-1 min-w-0 truncate text-sm font-semibold text-fg";
            page.text(&self.part(&format!("{name}-title")), title, class);
            for (i, sign) in signs.into_iter().enumerate() {
                self.icon(&format!("{name}-sign{i}"), sign, 18.0, page);
            }
        });
    }

    fn files(&self, page: &mut Page) {
        let rows = [
            // Translators: The folder with all files of a person
            ("sf:house fd:user-home", tr!("Home")),
            ("sf:doc fd:folder-documents", tr!("Documents")),
            ("sf:arrow.down.circle fd:folder-download", tr!("Downloads")),
            ("sf:photo fd:folder-pictures", tr!("Pictures")),
            ("sf:trash fd:user-trash", tr!("Trash")),
        ];
        self.side("files", &rows, page);
        page.view(
            &self.part("files-main"),
            "flex-1 min-w-0 h-full flex-col",
            |page| {
                let signs = [
                    "sf:square.grid.2x2 fd:view-grid",
                    "sf:magnifyingglass fd:edit-find",
                ];
                self.toolbar("files", tr!("Documents"), signs, page);
                let class = "w-full flex-1 min-h-0 overflow-clip skin-list";
                page.view(&self.part("files-area"), class, |page| {
                    let class = "w-full flex-row flex-wrap gap-2 p-3";
                    page.view(&self.part("files-grid"), class, |page| self.grid(page));
                });
            },
        );
    }

    fn grid(&self, page: &mut Page) {
        let files = [
            ("fd:folder", tr!("Invoices")),
            ("fd:folder", tr!("Recipes")),
            ("fd:folder", tr!("Travel")),
            ("mime:text/plain", "Ideas.txt"),
            ("mime:application/pdf", "Contract.pdf"),
            ("mime:image/jpeg", "Beach.jpg"),
        ];
        for (i, (icon, title)) in files.into_iter().enumerate() {
            let id = format!("file{i}");
            let class = "w-[84px] shrink-0 flex-col items-center gap-1 p-1 skin-grid-item";
            page.view(&self.part(&id), class, |page| {
                self.icon(&format!("{id}-icon"), icon, 48.0, page);
                let look = match i {
                    1 => "skin-list-selected",
                    _ => "",
                };
                let class = format!("max-w-full px-1.5 rounded-item {look}");
                page.view(&self.part(&format!("{id}-label")), &class, |page| {
                    let class = "text-xs whitespace-nowrap text-fg";
                    page.text(&self.part(&format!("{id}-t")), title, class);
                });
            });
        }
    }

    fn notes(&self, page: &mut Page) {
        let rows = [
            ("sf:note.text fd:folder", tr!("All Notes")),
            ("sf:cart fd:folder", tr!("Shopping")),
            ("sf:airplane fd:folder", tr!("Travel")),
        ];
        self.side("notes", &rows, page);
        page.view(
            &self.part("notes-main"),
            "flex-1 min-w-0 h-full flex-col",
            |page| {
                let signs = [
                    "sf:square.and.pencil fd:document-new",
                    "sf:magnifyingglass fd:edit-find",
                ];
                self.toolbar("notes", tr!("Shopping"), signs, page);
                let class = "w-full flex-1 min-h-0 overflow-clip flex-col gap-2 p-4 skin-list";
                page.view(&self.part("notes-text"), class, |page| {
                    let class = "text-lg font-semibold text-fg";
                    page.text(&self.part("notes-head"), tr!("Shopping"), class);
                    let lines = [
                        tr!("Apples"),
                        tr!("Bread"),
                        tr!("Coffee"),
                        tr!("Olive oil"),
                        tr!("Tomatoes"),
                    ];
                    for (i, line) in lines.into_iter().enumerate() {
                        let id = self.part(&format!("note{i}"));
                        page.view(&id, "flex-row items-center gap-2", |page| {
                            let class = "w-3 h-3 shrink-0 rounded-full rounded-always bg-accent";
                            page.view(&format!("{id}-dot"), class, |_| ());
                            page.text(&format!("{id}-t"), line, "text-sm text-fg");
                        });
                    }
                });
            },
        );
    }
}

/// What someone has behind their windows, if `look` is what the desktop has for those who haven't chosen anything
pub fn back(theme: Option<&[Prop]>, look: &str, own: Option<Back>) -> Back {
    if let Some(own) = own {
        return own;
    }
    let of = |name| theme.and_then(|t| get(t, name)).map(str::to_owned);
    let color = || of("backdrop").map(Back::Color);
    let found = match look {
        "own" => (of("wallpaper").map(|path| Back::File(path, Fit::Cover))).or_else(color),
        "plain" => color(),
        _ => None,
    };
    found.unwrap_or(Back::Ours)
}
