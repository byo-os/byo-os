//! Themes also have an opinion about how things work, such as where the menus of apps are. Another theme never changes
//! that by itself, except for what belongs to the look, see [`OF_LOOK`]: what counted before is written into the settings together with the new theme, and people are asked
//! once. In the sheet for that, all of these settings are in one place.
//!
//! The settings themselves are in the domain `appearance`. What nobody has chosen there is as the theme says.

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::formats;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_kit::wallpaper::Fit;
use byo_kit::{tr, tr_later, tr_now, trn};

use crate::devices;
use crate::looks::{self, MADE, Made};
use crate::mini::{self, Back, Source};
use crate::parts::{card, label, later, plain_row, select_as_wide};
use crate::settings::Settings;
use crate::themes::STANDARD;

/// Those of the desktop, in addition to [`WINDOWS`] and [`MADE`]. The first value is that without a theme.
static DESKTOP: [Made; 11] = [
    (
        ICONS,
        tr_later!("App and file icons"),
        &[("Nudge", "Nudge"), ("NudgeFlat", tr_later!("Nudge Flat"))],
    ),
    (
        ICON_SHAPE,
        tr_later!("App icon shape"),
        &[
            // Translators: App icons keep the shape that they have
            ("none", tr_later!("Original")),
            ("rounded", tr_later!("Rounded")),
            ("squircle", tr_later!("Squircle")),
            // Translators: The shape of app icons
            ("circle", tr_later!("Circle")),
        ],
    ),
    (
        ICON_SHADING,
        tr_later!("App icon shading"),
        &[("on", tr_later!("On")), ("off", tr_later!("Off"))],
    ),
    (
        SYMBOLS,
        tr_later!("Toolbar icons"),
        &[
            ("Nudge", "Nudge"),
            ("NudgeFlat", tr_later!("Nudge Flat")),
            ("NudgeMonochrome", tr_later!("Nudge Monochrome")),
        ],
    ),
    (
        DOCK_LOOK,
        tr_later!("Dock style"),
        &[
            ("dock", tr_later!("Dock")),
            ("taskbar", tr_later!("Taskbar")),
            ("icons", tr_later!("Icons on desktop")),
        ],
    ),
    (
        LAUNCHER_LOOK,
        tr_later!("Style of All Apps"),
        &[
            ("menu", tr_later!("Menu")),
            ("list", tr_later!("List")),
            ("two-columns", tr_later!("Two columns")),
            ("full-screen", tr_later!("Full screen")),
        ],
    ),
    (
        DOCK_SIDE,
        tr_later!("Dock position"),
        &[
            ("bottom", tr_later!("Bottom")),
            ("left", tr_later!("Left")),
            ("right", tr_later!("Right")),
            ("top", tr_later!("Top")),
        ],
    ),
    (
        MENU_BAR,
        tr_later!("App menus"),
        &[
            ("global", tr_later!("Top of screen")),
            // Translators: Where the menu bar of apps is
            ("window", tr_later!("In windows")),
            ("vertical", tr_later!("menu", "Floating")),
        ],
    ),
    (
        MENU_BAR_STYLE,
        tr_later!("App menu style"),
        &[
            // Translators: The menus of an app are shown as a row of titles, not as one button
            ("titles", tr_later!("Titles")),
            // Translators: The menus of an app are behind one button
            ("button", tr_later!("Button")),
            ("auto", tr_later!("Automatic")),
        ],
    ),
    (
        PANEL_LOOK,
        tr_later!("Clock and menu bar icons"),
        &[
            ("bar", tr_later!("In the menu bar")),
            ("corner", tr_later!("In the corner")),
            ("taskbar", tr_later!("In the taskbar")),
        ],
    ),
    (
        DESKTOP_LOOK,
        tr_later!("Desktop background"),
        &[
            ("picture", tr_later!("Default wallpaper")),
            ("plain", tr_later!("Color")),
            ("own", tr_later!("Wallpaper of the theme")),
        ],
    ),
];

static WINDOWS: [Made; 4] = [
    (
        APP_ACCENTS,
        tr_later!("App accent colors"),
        &[
            ("off", tr_later!("Same for all")),
            // Translators: Each app has another accent color
            ("multicolor", tr_later!("Different")),
        ],
    ),
    (BUTTONS, tr_later!("Button position"), &SIDES),
    (
        "sheet-look",
        tr_later!("Dialogs"),
        &[
            ("sheet", tr_later!("Attached to window")),
            ("window", tr_later!("Separate window")),
            ("box", tr_later!("Middle of screen")),
        ],
    ),
    (
        "scroll-bar-side",
        tr_later!("Scroll bar position"),
        &[("right", tr_later!("Right")), ("left", tr_later!("Left"))],
    ),
];

/// Where the buttons of windows can be
pub const SIDES: [(&str, &str); 7] = [
    ("left", tr_later!("Left")),
    ("right", tr_later!("Right")),
    ("split", tr_later!("Both sides")),
    ("split-minimize", tr_later!("Minimize, close")),
    ("split-zoom", tr_later!("Close, maximize")),
    ("menu", tr_later!("Menu button")),
    ("menu-only", tr_later!("Menu only")),
];

pub const BUTTONS: &str = "window-buttons";
pub const DOCK_LOOK: &str = "dock-look";
pub const DOCK_SIDE: &str = "dock-side";
pub const LAUNCHER_LOOK: &str = "launcher-look";
pub const DESKTOP_LOOK: &str = "desktop-look";
pub const MENU_BAR: &str = "menu-bar";
pub const MENU_BAR_STYLE: &str = "menu-bar-style";
pub const PANEL_LOOK: &str = "panel-look";
pub const ICONS: &str = "icon-theme";
pub const APP_ACCENTS: &str = "app-accents";
pub const SYMBOLS: &str = "symbol-theme";
pub const ICON_SHAPE: &str = "app-icon-shape";
pub const ICON_SHADING: &str = "app-icon-shading";

/// These always come with a theme, unless someone has chosen something themselves: nothing is in another place then,
/// and windows of one theme with the dialogs, scroll bars or icons of another look like a mistake.
const OF_LOOK: [&str; 11] = [
    APP_ACCENTS,
    ICONS,
    ICON_SHAPE,
    ICON_SHADING,
    SYMBOLS,
    "sheet-look",
    "titlebars",
    "toolbar-look",
    "scroll-bars",
    "window-animation",
    "window-drag",
];

const SHEET: &str = "match-sheet";
/// What has all rows in it
const CARD: &str = "match-card";
const ASK: &str = "match-ask";

/// The window of the question: two pictures next to each other, and how high it is until that is known
const QUESTION: (f64, f64) = (628.0, 340.0);

/// How large the sheet is at most
const SIZE: (f64, f64) = (560.0, 600.0);
/// How high it is as long as all groups are closed
const CLOSED: f64 = 400.0;

/// Settings that belong together. In the sheet, people can change all of a group at once, or open it.
struct Group {
    id: &'static str,
    title: &'static str,
    keys: &'static [&'static str],
}

static GROUPS: [Group; 5] = [
    Group {
        id: "icons",
        title: tr_later!("Colors and Icons"),
        keys: &[APP_ACCENTS, ICONS, ICON_SHAPE, ICON_SHADING, SYMBOLS],
    },
    Group {
        id: "desktop",
        title: tr_later!("Desktop and Dock"),
        keys: &[DESKTOP_LOOK, DOCK_LOOK, DOCK_SIDE, LAUNCHER_LOOK],
    },
    Group {
        id: "menus",
        title: tr_later!("Menus"),
        keys: &[MENU_BAR, MENU_BAR_STYLE, PANEL_LOOK],
    },
    Group {
        id: "windows",
        title: tr_later!("Windows"),
        keys: &[
            BUTTONS,
            "titlebars",
            "toolbar-look",
            "sheet-look",
            "window-animation",
            "window-drag",
            "window-zoom",
        ],
    },
    Group {
        id: "scrolling",
        title: tr_later!("Scrolling"),
        keys: &["scroll-bars", "scroll-bar-side", "overscroll"],
    },
];

type Theme<'a> = Option<&'a [Prop]>;

/// What the pictures of the question also depend on
pub struct Scene<'a> {
    pub out: &'a SharedOut,
    pub is_light: bool,
    /// The wallpaper from the web that is there now
    pub from_web: Option<&'a str>,
}

impl Scene<'_> {
    /// What someone has chosen to have behind their windows
    fn own(&self, settings: &Settings) -> Option<Back> {
        let set = |name| Some(settings.get(name)).filter(|v| !v.is_empty());
        let fit = Fit::parse(settings.get("desktop-fit"));
        if let Some(path) = self.from_web {
            return Some(Back::File(path.to_owned(), fit));
        }
        let dark = set("desktop-wallpaper-dark").filter(|_| !self.is_light);
        if let Some(path) = dark.or(set("desktop-wallpaper")) {
            return Some(Back::File(path.to_owned(), fit));
        }
        set("desktop-color").map(|color| Back::Color(color.to_owned()))
    }
}

fn name(theme: Theme<'_>) -> &str {
    theme.map_or(tr_now!(STANDARD), |t| get(t, "name").unwrap_or_default())
}

/// Whether nobody has chosen one color for everything
fn is_multicolor(theme: Theme, settings: &Settings) -> bool {
    let accent = settings.chosen("appearance-accent").unwrap_or("multicolor");
    let own = settings
        .chosen("appearance-theme-accent")
        .unwrap_or_default();
    looks::is_multicolor(theme, accent, own)
}

/// Whether it does anything now
fn is_shown(key: &str, theme: Theme, settings: &Settings) -> bool {
    counts(key, theme, settings, devices::on_desktop())
}

/// The same for screens with or without a desktop
fn counts(key: &str, theme: Theme, settings: &Settings, on_desktop: bool) -> bool {
    match key {
        // `on` is for an accent color as well, and only for those who change the file.
        APP_ACCENTS => {
            is_multicolor(theme, settings)
                && settings.chosen("appearance-app-accents") != Some("on")
        }
        // It is only there if nobody has chosen another one.
        DESKTOP_LOOK => {
            on_desktop
                && settings.get("desktop-wallpaper").is_empty()
                && settings.get("desktop-color").is_empty()
                && settings.get("wallpapers-source") == "off"
        }
        // Only the tiles have any.
        ICON_SHADING => effective(ICON_SHAPE, theme, settings) != "none",
        SYMBOLS | ICON_SHAPE | "scroll-bars" | "scroll-bar-side" | "overscroll" => true,
        // Those that someone has installed have nothing to do with themes, and stay.
        ICONS => {
            let chosen = settings.chosen("appearance-icon-theme");
            chosen.is_none_or(|name| is_value(ICONS, name))
        }
        _ => on_desktop,
    }
}

fn all() -> impl Iterator<Item = &'static Made> {
    DESKTOP.iter().chain(&WINDOWS).chain(&MADE)
}

fn keys(theme: Theme, settings: &Settings) -> impl Iterator<Item = &'static str> {
    let shown = all().filter(move |(key, ..)| is_shown(key, theme, settings));
    shown.map(|(key, ..)| *key)
}

pub fn values(key: &str) -> &'static [(&'static str, &'static str)] {
    match all().find(|(k, ..)| *k == key) {
        Some((.., values)) => values,
        None => &[],
    }
}

fn is_value(key: &str, value: &str) -> bool {
    values(key).iter().any(|(v, _)| *v == value)
}

/// A setting of the dock or the menu itself, which counts more if someone has chosen something there
fn above(key: &str, settings: &Settings) -> Option<&'static str> {
    let name = match key {
        DOCK_LOOK => "dock-style",
        DOCK_SIDE => "dock-position",
        LAUNCHER_LOOK => "launcher-style",
        _ => return None,
    };
    let is_chosen = settings.chosen(name).is_some_and(|v| is_value(key, v));
    is_chosen.then_some(name)
}

fn of_theme<'a>(key: &str, theme: Theme<'a>) -> Option<&'a str> {
    get(theme?, key).filter(|v| is_value(key, v))
}

/// What a theme recommends. What it doesn't say is as without one.
pub fn recommended<'a>(key: &str, theme: Theme<'a>) -> &'a str {
    let usual = || values(key).first().map_or("", |(value, _)| *value);
    of_theme(key, theme).unwrap_or_else(usual)
}

/// What counts if nobody has chosen anything
fn unset<'a>(key: &str, theme: Theme<'a>, settings: &Settings) -> &'a str {
    let is_right = key == BUTTONS && settings.get("windows-buttons") == "right";
    match of_theme(key, theme) {
        Some(value) => value,
        // `byo-windows` reads this one then.
        None if is_right => "right",
        None => recommended(key, None),
    }
}

/// What someone has chosen in the domain `appearance`
fn chosen<'a>(key: &str, settings: &'a Settings) -> Option<&'a str> {
    let chosen = settings.chosen(&format!("appearance-{key}"));
    chosen.filter(|v| is_value(key, v))
}

/// What counts now, with a theme
pub fn effective<'a>(key: &str, theme: Theme<'a>, settings: &'a Settings) -> &'a str {
    let above = above(key, settings).map(|name| settings.get(name));
    let own = above.or_else(|| chosen(key, settings));
    own.unwrap_or_else(|| unset(key, theme, settings))
}

/// Whether something can stay with another theme. The wallpaper of a theme can't, and it has to have a color.
fn can_have(key: &str, value: &str, theme: Theme) -> bool {
    match (key, value) {
        (DESKTOP_LOOK, "own") => of_theme(key, theme) == Some("own"),
        (DESKTOP_LOOK, "plain") => theme.is_some_and(|t| get(t, "backdrop").is_some()),
        _ => true,
    }
}

/// The settings for which a theme recommends something else than what counts
fn different(theme: Theme, settings: &Settings) -> Vec<&'static str> {
    keys(theme, settings)
        .filter(|key| effective(key, theme, settings) != recommended(key, theme))
        .collect()
}

/// What to change in the settings
#[derive(Default, Debug, PartialEq)]
pub struct Edits {
    /// In the `appearance` object
    pub look: Vec<Prop>,
    /// The names of others that should be as if nobody had chosen anything, and those that get a value
    pub unset: Vec<&'static str>,
    pub set: Vec<(&'static str, String)>,
}

impl Edits {
    fn put(&mut self, key: &'static str, value: &str, theme: Theme, settings: &Settings) {
        self.unset.extend(above(key, settings));
        let has_own = settings.chosen(&format!("appearance-{key}")).is_some();
        if value == unset(key, theme, settings) {
            // It goes with the theme, also if that is changed somewhere else.
            self.look
                .extend(has_own.then(|| Prop::remove(key.to_owned())));
            return;
        }
        self.look.push(val(key, value));
        // GTK and others read this one.
        if key == BUTTONS && matches!(value, "left" | "right") {
            self.set.push(("windows-buttons", value.to_owned()));
        }
    }
}

/// How everything was before someone chose another theme
struct Before {
    theme: Option<String>,
    /// The keys, what was in the file, and what counted
    all: Vec<(&'static str, Option<String>, String)>,
}

impl Before {
    fn new(theme: Theme, settings: &Settings) -> Self {
        // On a phone, people aren't asked about the monitor next to it, but it must not change either.
        let has_desktop = devices::has_desktop();
        let all = all().map(|(key, ..)| *key);
        let all = all.filter(|key| counts(key, theme, settings, has_desktop));
        let all = all.filter(|key| above(key, settings).is_none());
        let all = all.map(|key| {
            let own = settings.chosen(&format!("appearance-{key}"));
            let counted = effective(key, theme, settings).to_owned();
            (key, own.map(str::to_owned), counted)
        });
        Self {
            theme: theme.and_then(|t| get(t, "theme")).map(str::to_owned),
            all: all.collect(),
        }
    }

    /// What has to be written together with another theme so that all of it stays as it was
    fn kept(&self, theme: Theme, settings: &Settings) -> Vec<Prop> {
        let is_back = self.theme.as_deref() == theme.and_then(|t| get(t, "theme"));
        let mut props = Vec::new();
        for (key, own, counted) in &self.all {
            let stays = is_back
                || OF_LOOK.contains(key)
                || *counted == unset(key, theme, settings)
                || !can_have(key, counted, theme);
            let wanted = match stays {
                true => own.as_deref(),
                false => Some(counted.as_str()),
            };
            let now = settings.chosen(&format!("appearance-{key}"));
            if wanted == now {
                continue;
            }
            props.push(match wanted {
                Some(value) => val(key, value),
                None => Prop::remove((*key).to_owned()),
            });
        }
        props
    }
}

#[derive(Default)]
enum Stage {
    #[default]
    Closed,
    /// People choose a theme.
    Choosing(Before),
    Asking,
    /// The sheet is open. These are the settings, and what they were at first.
    Tuning(Vec<(&'static str, String)>),
}

/// How high the sheet, the space for the rows in it, and all of these are
#[derive(Default)]
struct Heights {
    sheet: f64,
    space: Option<f64>,
    rows: Option<f64>,
}

impl Heights {
    /// How high the sheet should be so that all of it fits, but not for ever
    fn wanted(&self) -> Option<f64> {
        let wanted = (self.sheet + self.rows? - self.space?).min(SIZE.1).round();
        (wanted != self.sheet).then_some(wanted)
    }
}

#[derive(Default)]
pub struct Matching {
    stage: Stage,
    /// The step that everything belongs to that can be undone
    group: u32,
    /// The one that is chosen, or `None` for ours. The `appearance` object can still have the one before.
    theme: Option<String>,
    rows: Parts,
    /// The IDs of the groups that are open in the sheet
    opened: Vec<&'static str>,
    heights: Heights,
    /// What the pictures of the question are of
    sources: Vec<Source>,
}

impl Matching {
    pub fn group(&self) -> u32 {
        self.group
    }

    /// Whether people still have something to decide
    pub fn is_open(&self) -> bool {
        !matches!(self.stage, Stage::Closed)
    }

    /// The ID of the theme that this is about
    pub fn theme(&self) -> Option<&str> {
        self.theme.as_deref()
    }

    fn start(&mut self, theme: Theme) {
        self.group += 1;
        self.theme = theme.and_then(|t| get(t, "theme")).map(str::to_owned);
    }

    /// People are going to choose a theme.
    pub fn begin(&mut self, theme: Theme, settings: &Settings) {
        self.start(theme);
        self.stage = Stage::Choosing(Before::new(theme, settings));
    }

    /// They have chosen one. Returns what else to write.
    pub fn choose(&mut self, theme: Theme, settings: &Settings) -> Vec<Prop> {
        let Stage::Choosing(before) = &self.stage else {
            return Vec::new();
        };
        self.theme = theme.and_then(|t| get(t, "theme")).map(str::to_owned);
        before.kept(theme, settings)
    }

    /// They are done with that. It may have to be asked now what about the rest.
    pub fn ask(&mut self, theme: Theme, settings: &Settings, scene: &Scene, page: &mut Page) {
        let old = match std::mem::take(&mut self.stage) {
            Stage::Choosing(before) => before.theme,
            _ => return,
        };
        let different = different(theme, settings);
        if old == self.theme || different.is_empty() {
            return;
        }
        self.stage = Stage::Asking;
        self.sources.clear();
        // Translators: {theme} is the name of a theme.
        let title = tr!("Match other settings to “{theme}”?", theme = name(theme));
        // Like an `alert`, which can't have pictures.
        let window = [
            val("title", title.as_str()),
            flag("heading"),
            flag("fixed"),
            val("app-id", crate::APP),
            val("parent", "settings"),
            flag("sheet"),
            flag("modal"),
            val("width", QUESTION.0.to_string()),
            val("height", QUESTION.1.to_string()),
        ];
        page.put_with("app-window", ASK, &window, |page| {
            let class = "w-full h-full flex-col skin-alert rounded-concentric overflow-clip";
            let body = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
                flag("autofocus"),
            ];
            let column = [
                val("class", "w-full shrink-0 flex-col gap-4 p-dialog"),
                val("events", "resize"),
            ];
            let actions = Actions::new()
                .also("match-ask-customize", tr!("Customize…"))
                .cancel("match-ask-keep", tr_now!(KEEP))
                .confirm("match-ask-match", tr_now!(MATCH));
            let dialog = Dialog::new("match-ask-dialog", "", actions);
            let dialog = dialog.fills().question();
            let inside = |page: &mut Page| {
                page.view("match-ask-words", "w-full flex-col gap-2", |page| {
                    let class = "text-base font-semibold text-fg break-words";
                    page.text("match-ask-title", &title, class);
                    let class = "text-sm text-fg-muted break-words";
                    page.text("match-ask-text", &describe(&different), class);
                });
                // There, they would be the same.
                if devices::on_desktop() {
                    self.sources = pictures(theme, settings, scene, page);
                }
            };
            page.put_with("view", "match-ask-body", &body, |page| {
                page.put_with("view", "match-ask-column", &column, |page| {
                    dialog.draw(page, inside);
                });
            });
        });
    }

    /// The window has gone, and everything with it. What was there before stays.
    pub fn end(&mut self) {
        self.forget();
        self.sources.clear();
    }

    /// The pictures of the question are still there, as one can see it for a moment, see [`Self::update`].
    fn forget(&mut self) {
        self.stage = Stage::Closed;
        self.rows.clear();
    }

    /// Open the sheet.
    pub fn open(&mut self, theme: Theme, width: f64, settings: &Settings, page: &mut Page) {
        if !matches!(self.stage, Stage::Asking) {
            self.start(theme);
        }
        let now =
            keys(theme, settings).map(|key| (key, effective(key, theme, settings).to_owned()));
        self.stage = Stage::Tuning(now.collect());
        self.rows.clear();
        self.opened.clear();
        self.heights = Heights {
            sheet: CLOSED,
            ..Heights::default()
        };
        let width = (width - 24.0).clamp(300.0, SIZE.0);
        // Translators: {theme} is the name of a theme.
        let title = tr!("Match Settings to “{theme}”", theme = name(theme));
        let window = [
            val("title", title.as_str()),
            val("app-id", crate::APP),
            val("parent", "settings"),
            flag("sheet"),
            flag("modal"),
            val("width", width.to_string()),
            val("height", CLOSED.to_string()),
            val("min-width", "300"),
            val("min-height", "260"),
        ];
        page.put_with("app-window", SHEET, &window, |page| {
            let body = [
                val("class", byo_kit::page::SHEET),
                val("events", "keydown"),
                flag("focusable"),
                flag("autofocus"),
            ];
            let actions = Actions::new()
                .extra("match-all", tr!("Match All"))
                .confirm("match-done", tr!("Done"))
                .all_with(&val("size", "sm"));
            let dialog = Dialog::new("match-dialog", &title, actions).fills();
            let inside = |page: &mut Page| {
                let class = "w-full flex-1 min-h-0";
                let space = [val("class", class), val("events", "resize")];
                page.put_with("view", "match-room", &space, |page| {
                    page.scroll("match-rows", "w-full h-full", "flex flex-col", |page| {
                        let all = [
                            val("class", "w-full shrink-0 flex-col"),
                            val("events", "resize"),
                        ];
                        page.put_with("view", "match-all-rows", &all, |page| {
                            card(CARD, "", page, |_| ());
                        });
                    });
                });
            };
            page.put_with("view", "match-body", &body, |page| {
                dialog.draw(page, inside);
            });
        });
    }

    /// Make the sheet as high as what is in it.
    fn fit(&mut self, page: &mut Page) {
        if let Some(height) = self.heights.wanted() {
            self.heights.sheet = height;
            page.patch("app-window", SHEET, &[val("height", height.to_string())]);
        }
    }

    fn close(&mut self, page: &mut Page) {
        self.forget();
        page.remove("app-window", SHEET);
    }

    /// What is in the sheet, if it is open
    pub fn update(&mut self, theme: Theme, settings: &Settings, page: &mut Page) {
        if !matches!(self.stage, Stage::Asking) {
            self.sources.clear();
        }
        let Stage::Tuning(before) = &self.stage else {
            return;
        };
        let mut rows = Vec::new();
        for group in &GROUPS {
            let is_there =
                |key: &&str| before.iter().any(|(k, _)| k == key) && is_shown(key, theme, settings);
            let there: Vec<&str> = group.keys.iter().copied().filter(is_there).collect();
            if there.is_empty() {
                continue;
            }
            let is_open = self.opened.contains(&group.id);
            let state = State::of(&there, before, theme, settings);
            let id = format!("match-group-{}-row", group.id);
            rows.push(Part::new("form-row", id, |id, page| {
                plain_row(id, page, |page| {
                    let class = "w-full flex-row items-center gap-3";
                    page.view(&format!("match-both-{}", group.id), class, |page| {
                        draw_group(group, &there, state, is_open, page);
                    });
                });
            }));
            for key in there.iter().filter(|_| is_open) {
                let Some(made) = all().find(|(k, ..)| k == key) else {
                    continue;
                };
                rows.push(Part::new(
                    "form-row",
                    format!("match-{key}-row"),
                    |id, page| {
                        draw_row(id, made, theme, settings, page);
                    },
                ));
            }
        }
        self.rows.update_in("form-group", CARD, rows, page);
    }

    /// `None` if it wasn't about any of this. `width` is that of the window.
    pub fn event(
        &mut self,
        (kind, id): (&str, &str),
        props: &[Prop],
        theme: Theme,
        width: f64,
        settings: &Settings,
    ) -> Option<(Edits, Page)> {
        let mut edits = Edits::default();
        let mut page = Page::new(());
        let mut match_all = || {
            for key in different(theme, settings) {
                edits.put(key, recommended(key, theme), theme, settings);
            }
        };
        match (&self.stage, kind, id) {
            (Stage::Asking, "resize", "match-ask-column") => {
                // It is as high as what is in it.
                let size = val("height", get(props, "height")?);
                page.patch("app-window", ASK, &[size]);
            }
            (Stage::Asking, "activate", ASK) => {
                let seat = get(props, "seat").unwrap_or_default();
                page.focus("match-ask-body", seat);
            }
            (Stage::Asking, _, _) => {
                match answer((kind, id), props)? {
                    "match" => match_all(),
                    "customize" => {
                        page.remove("app-window", ASK);
                        self.open(theme, width, settings, &mut page);
                        return Some((edits, page));
                    }
                    _ => {}
                }
                page.remove("app-window", ASK);
                self.forget();
            }
            (Stage::Closed, "press", "theme-match") => {
                self.open(theme, width, settings, &mut page);
            }
            (Stage::Tuning(_), "press", "match-all") => match_all(),
            (Stage::Tuning(_), "press", "match-done") | (Stage::Tuning(_), "close", SHEET) => {
                self.close(&mut page);
            }
            (Stage::Tuning(before), "change", id) => {
                if let Some(group) = id.strip_prefix("match-group-") {
                    let group = GROUPS.iter().find(|g| g.id == group)?;
                    let is_on = get(props, "checked") == Some("true");
                    for (key, was) in before.iter().filter(|(key, _)| group.keys.contains(key)) {
                        let wanted = if is_on { recommended(key, theme) } else { was };
                        if effective(key, theme, settings) != wanted {
                            edits.put(key, wanted, theme, settings);
                        }
                    }
                } else {
                    let name = id.strip_prefix("match-set-")?;
                    let &(key, _) = before.iter().find(|(key, _)| *key == name)?;
                    let value = get(props, "value").filter(|v| is_value(key, v))?;
                    edits.put(key, value, theme, settings);
                }
            }
            (Stage::Tuning(_), "press", id) => {
                let id = id.strip_prefix("match-open-")?;
                let group = GROUPS.iter().find(|g| g.id == id)?;
                match self.opened.iter().position(|open| *open == group.id) {
                    Some(at) => {
                        self.opened.remove(at);
                    }
                    None => self.opened.push(group.id),
                }
            }
            (Stage::Tuning(_), "keydown", "match-body") => match get(props, "key")? {
                "Escape" | "Enter" => self.close(&mut page),
                _ => return None,
            },
            (Stage::Tuning(_), "activate", SHEET) => {
                page.focus("match-body", get(props, "seat").unwrap_or_default());
            }
            (Stage::Tuning(_), "resize", "match-room") => {
                let is_first = self.heights.space.is_none();
                self.heights.space = Some(get(props, "height")?.parse().ok()?);
                // Later only if there are other rows, as the sheet may not get more space than this.
                if is_first {
                    self.fit(&mut page);
                }
            }
            (Stage::Tuning(_), "resize", "match-all-rows") => {
                self.heights.rows = Some(get(props, "height")?.parse().ok()?);
                self.fit(&mut page);
            }
            (Stage::Tuning(_), "configure", SHEET) => {
                if let Some(height) = get(props, "height").and_then(|h| h.parse().ok()) {
                    self.heights.sheet = height;
                }
                let size = ["width", "height"].map(|name| Some(val(name, get(props, name)?)));
                let size: Vec<Prop> = size.into_iter().flatten().collect();
                page.patch("app-window", SHEET, &size);
            }
            _ => return None,
        }
        Some((edits, page))
    }
}

/// What someone has answered, if they have
fn answer<'a>((kind, id): (&str, &'a str), props: &[Prop]) -> Option<&'a str> {
    match (kind, id) {
        ("close", ASK) => Some("keep"),
        ("press", id) => id.strip_prefix("match-ask-"),
        ("pointerdown", id) => id.strip_prefix("match-picture-"),
        ("keydown", "match-ask-body") => match get(props, "key")? {
            // It can still be held from what was before this.
            "Enter" if !has(props, "repeat") => Some("match"),
            "Escape" => Some("keep"),
            _ => None,
        },
        _ => None,
    }
}

const KEEP: &str = tr_later!("Keep Current Settings");
const MATCH: &str = tr_later!("Match Theme");

/// What the desktop is like with either answer. They can be pressed, too.
fn pictures(theme: Theme, settings: &Settings, scene: &Scene, page: &mut Page) -> Vec<Source> {
    let mut all = Vec::new();
    let class = "w-full flex-row flex-wrap justify-between gap-3";
    page.view("match-ask-pictures", class, |page| {
        for (answer, label) in [("keep", KEEP), ("match", MATCH)] {
            let id = format!("match-picture-{answer}");
            page.press(&id, "flex-col items-center gap-1.5", |page| {
                let value = |key: &str| {
                    if key == ICONS && !is_shown(key, theme, settings) {
                        return String::new();
                    }
                    let value = match answer == "match" && is_shown(key, theme, settings) {
                        true => recommended(key, theme),
                        false => effective(key, theme, settings),
                    };
                    value.to_owned()
                };
                let back = mini::back(theme, &value(DESKTOP_LOOK), scene.own(settings));
                let desktop = format!("{id}-desktop");
                mini::picture(&desktop, page);
                let is_light = scene.is_light;
                let source = Source::new(&desktop, theme, value, &back, is_light, scene.out);
                all.push(source);
                page.text(&format!("{id}-label"), tr_now!(label), "text-xs text-fg");
            });
        }
    });
    all
}

/// What the question is about. A few names are enough, as Customize shows all of them.
fn describe(different: &[&'static str]) -> String {
    let labels = all().filter(|(key, ..)| different.contains(key));
    // In the middle of a sentence
    let labels: Vec<String> = labels
        .map(|(_, label, _)| in_sentence(tr_now!(label)))
        .collect();
    match labels.as_slice() {
        [a, b, _, rest @ ..] if !rest.is_empty() => trn!(
            // Translators: {a} and {b} are names of settings, such as “dock” and “icons”.
            "This theme recommends different settings for {a}, {b} and {count} other.",
            "This theme recommends different settings for {a}, {b} and {count} others.",
            rest.len() + 1,
            a,
            b
        ),
        all => tr!(
            // Translators: {settings} are names of some settings, such as “dock and icons”.
            "This theme recommends different settings for {settings}.",
            settings = formats::list(all)
        ),
    }
}

/// How much of a group is as the theme recommends. What was so from the beginning doesn't count, as nobody has to
/// decide about it.
#[derive(Clone, Copy, PartialEq)]
enum State {
    /// There is nothing else to go back to.
    Always,
    All,
    Some,
    None,
}

impl State {
    fn of(
        keys: &[&str],
        before: &[(&'static str, String)],
        theme: Theme,
        settings: &Settings,
    ) -> Self {
        let (mut matching, mut other) = (0, 0);
        for (key, was) in before.iter().filter(|(key, _)| keys.contains(key)) {
            let wanted = recommended(key, theme);
            match effective(key, theme, settings) == wanted {
                true if was == wanted => {}
                true => matching += 1,
                false => other += 1,
            }
        }
        match (matching, other) {
            (0, 0) => Self::Always,
            (_, 0) => Self::All,
            (0, _) => Self::None,
            _ => Self::Some,
        }
    }
}

/// The row of a group. A press opens or closes it, and the box is for all of it.
fn draw_group(group: &Group, keys: &[&str], state: State, is_open: bool, page: &mut Page) {
    let id = group.id;
    let labels = keys
        .iter()
        .filter_map(|key| all().find(|(k, ..)| k == key))
        .map(|(_, label, _)| tr_now!(label));
    let class = "relative flex-1 min-w-0 flex-row items-center";
    page.view(&format!("match-head-{id}"), class, |page| {
        // It is below the text, which lets everything through.
        let class = "absolute -start-2 end-0 inset-y-0 w-auto h-auto";
        let props = [
            val("aria-label", group.title),
            val("variant", "row"),
            val("class", class),
        ];
        page.put("button", &format!("match-open-{id}"), &props);
        let class = "relative w-full flex-row items-center gap-2 py-1 pointer-events-none";
        page.view(&format!("match-head-{id}-in"), class, |page| {
            let class = "w-4 shrink-0 flex-row items-center justify-center";
            page.view(&format!("match-head-{id}-sign"), class, |page| {
                page.row_sign(&format!("match-sign-{id}"), is_open);
            });
            label(
                &format!("match-head-{id}"),
                tr_now!(group.title),
                &listed(labels),
                page,
            );
        });
    });
    let checked = match state {
        State::Always | State::All => "true",
        State::Some => "mixed",
        State::None => "false",
    };
    let mut props = vec![
        val("label", tr!("Match theme")),
        val("checked", checked),
        val("events", "change"),
        val("class", "shrink-0"),
    ];
    flag_if(&mut props, "disabled", state == State::Always);
    page.put("checkbox", &format!("match-group-{id}"), &props);
}

/// The first word is as at the start of a sentence, and all others as in the middle.
fn listed<'a>(labels: impl Iterator<Item = &'a str>) -> String {
    let words = labels.enumerate().map(|(i, label)| match i {
        0 => label.to_owned(),
        _ => in_sentence(label),
    });
    words.collect::<Vec<_>>().join(", ")
}

fn in_sentence(label: &str) -> String {
    // German has capitals in the middle, too.
    if byo_kit::localized::code().starts_with("de") {
        return label.to_owned();
    }
    let mut letters = label.chars();
    let first = letters.next().map(|c| c.to_lowercase().to_string());
    first.unwrap_or_default() + letters.as_str()
}

fn draw_row(
    id: &str,
    (key, label, _): &'static Made,
    theme: Theme,
    settings: &Settings,
    page: &mut Page,
) {
    let now = effective(key, theme, settings);
    let wanted = recommended(key, theme);
    let word = |value: &str| {
        let found = values(key).iter().find(|(v, _)| *v == value);
        found.map_or("", |(_, label)| tr_now!(label))
    };
    let options = values(key).iter().filter(|(value, _)| {
        // The dock itself can't be there.
        let is_dock = effective(DOCK_LOOK, theme, settings) == "dock";
        let is_possible = *key != DOCK_SIDE || *value != "top" || !is_dock;
        *value == now || (is_possible && can_have(key, value, theme))
    });
    let options: Vec<_> = options.copied().collect();
    // Below the title of the group
    let mut props = vec![val("label", tr_now!(label)), val("class", "ps-6")];
    if now != wanted {
        props.push(val(
            "note",
            tr!("Recommended: {value}", value = word(wanted)),
        ));
    }
    page.put_with("form-row", id, &props, |page| {
        let id = format!("match-set-{key}");
        select_as_wide(&id, &later(&options), now, "w-[180px]", page);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::test_out;

    fn scene(out: &SharedOut) -> Scene<'_> {
        Scene {
            out,
            is_light: true,
            from_web: None,
        }
    }

    fn classic() -> Vec<Prop> {
        vec![
            val("theme", "classic"),
            val("scroll-bars", "always"),
            val(BUTTONS, "right"),
            val(DOCK_LOOK, "taskbar"),
            val(DESKTOP_LOOK, "plain"),
            val("backdrop", "#008080"),
        ]
    }

    fn vintage() -> Vec<Prop> {
        vec![
            val("theme", "vintage"),
            val("scroll-bars", "always"),
            val(BUTTONS, "menu"),
            val(DOCK_LOOK, "icons"),
            val(DESKTOP_LOOK, "own"),
        ]
    }

    /// Everything that people see
    fn now(theme: Theme, settings: &Settings) -> Vec<String> {
        let all = keys(theme, settings).filter(|key| !OF_LOOK.contains(key));
        let all = all.map(|key| effective(key, theme, settings).to_owned());
        all.collect()
    }

    #[test]
    fn nothing_changes_before_it_is_asked() {
        let (out, _) = test_out();
        let scene = scene(&out);
        let mut settings = Settings::default();
        let mut matching = Matching::default();
        let (classic, vintage) = (classic(), vintage());
        let before = now(None, &settings);
        matching.begin(None, &settings);
        let props = matching.choose(Some(&classic), &settings);
        assert!(props.contains(&val(DOCK_LOOK, "dock")), "{props:?}");
        // That belongs to the look.
        assert!(!props.iter().any(|p| p.key() == "scroll-bars"), "{props:?}");
        assert!(!props.iter().any(|p| p.key() == "overscroll"), "{props:?}");
        settings.note("appearance", &props);
        assert_eq!(now(Some(&classic), &settings), before);
        // One after the other, as someone looks at them
        let props = matching.choose(Some(&vintage), &settings);
        settings.note("appearance", &props);
        assert_eq!(now(Some(&vintage), &settings), before);
        // Back at the first one, there is nothing in the file that wasn't there.
        let props = matching.choose(None, &settings);
        settings.note("appearance", &props);
        assert!(keys(None, &settings).all(|key| chosen(key, &settings).is_none()));
        let mut page = Page::new(());
        matching.ask(None, &settings, &scene, &mut page);
        assert!(page.commands.is_empty() && !matching.is_open());
    }

    #[test]
    fn matching_goes_with_the_theme() {
        let mut settings = Settings::default();
        let mut matching = Matching::default();
        let (classic, vintage) = (classic(), vintage());
        fn answer(matching: &mut Matching, settings: &mut Settings, theme: Theme, button: &str) {
            let mut page = Page::new(());
            let (out, _) = test_out();
            matching.ask(theme, settings, &scene(&out), &mut page);
            let text = String::from_utf8(page.commands).unwrap();
            assert!(text.contains("+app-window match-ask"), "{text}");
            let button = format!("match-ask-{button}");
            let event = matching.event(("press", &button), &[], theme, 800.0, settings);
            let (edits, _) = event.unwrap();
            settings.note("appearance", &edits.look);
        }
        matching.begin(None, &settings);
        let props = matching.choose(Some(&classic), &settings);
        settings.note("appearance", &props);
        answer(&mut matching, &mut settings, Some(&classic), "match");
        assert!(different(Some(&classic), &settings).is_empty());
        assert!(keys(Some(&classic), &settings).all(|key| chosen(key, &settings).is_none()));

        // The next one is compared with what this one has said.
        matching.begin(Some(&classic), &settings);
        let props = matching.choose(Some(&vintage), &settings);
        assert!(props.contains(&val(DOCK_LOOK, "taskbar")), "{props:?}");
        assert!(!props.iter().any(|p| p.key() == "scroll-bars"), "{props:?}");
        // There is no color for this.
        assert!(!props.iter().any(|p| p.key() == DESKTOP_LOOK), "{props:?}");
        settings.note("appearance", &props);
        answer(&mut matching, &mut settings, Some(&vintage), "keep");
        assert_eq!(effective(DOCK_LOOK, Some(&vintage), &settings), "taskbar");
        assert_eq!(different(Some(&vintage), &settings), [DOCK_LOOK, BUTTONS]);
    }

    #[test]
    fn scroll_bars_that_someone_has_chosen_stay() {
        let mut settings = Settings::default();
        settings.note("appearance", &[val("scroll-bars", "overlay")]);
        let (mut matching, classic) = (Matching::default(), classic());
        matching.begin(None, &settings);
        let props = matching.choose(Some(&classic), &settings);
        settings.note("appearance", &props);
        let theme = Some(&*classic);
        assert_eq!(effective("scroll-bars", theme, &settings), "overlay");
        assert!(different(theme, &settings).contains(&"scroll-bars"));
    }

    #[test]
    fn what_is_chosen_for_the_dock_counts_more() {
        let (out, _) = test_out();
        let mut settings = Settings::default();
        settings.set("dock-style", "auto", &out);
        let classic = classic();
        assert_eq!(effective(DOCK_LOOK, Some(&classic), &settings), "taskbar");
        settings.set("dock-style", "dock", &out);
        assert_eq!(effective(DOCK_LOOK, Some(&classic), &settings), "dock");
        let mut edits = Edits::default();
        edits.put(DOCK_LOOK, "taskbar", Some(&classic), &settings);
        assert_eq!((edits.look, edits.unset), (vec![], vec!["dock-style"]));
        let mut edits = Edits::default();
        edits.put(BUTTONS, "left", Some(&classic), &settings);
        assert_eq!(edits.look, [val(BUTTONS, "left")]);
        // Files can still have the word for that nobody has chosen.
        settings.note("appearance", &[val("scroll-bars", "usual")]);
        assert_eq!(
            effective("scroll-bars", Some(&classic), &settings),
            "always"
        );
        assert_eq!(effective("scroll-bars", None, &settings), "overlay");
    }

    #[test]
    fn icons_of_others_stay() {
        let mut settings = Settings::default();
        let mut matching = Matching::default();
        let paper = vec![val("theme", "paper"), val(ICONS, "NudgeFlat")];
        assert_eq!(effective(ICONS, None, &settings), "Nudge");
        matching.begin(None, &settings);
        let props = matching.choose(Some(&paper), &settings);
        // They belong to the look, but aren't those of a theme that someone has chosen before.
        assert!(!props.iter().any(|p| p.key() == ICONS), "{props:?}");
        assert_eq!(effective(ICONS, Some(&paper), &settings), "NudgeFlat");
        settings.note("appearance", &[val(ICONS, "Papirus")]);
        let mut matching = Matching::default();
        matching.begin(None, &settings);
        let props = matching.choose(Some(&paper), &settings);
        assert!(!props.iter().any(|p| p.key() == ICONS), "{props:?}");
        assert!(different(Some(&paper), &settings).is_empty());
    }

    #[test]
    fn accents_of_apps() {
        let mut settings = Settings::default();
        let mut classic = classic();
        classic.push(val(APP_ACCENTS, "off"));
        classic.push(val("accents", "sea #000080 Sea\nmoss #004000 Moss"));
        let theme = Some(&*classic);
        let mut matching = Matching::default();
        matching.begin(None, &settings);
        let props = matching.choose(theme, &settings);
        assert!(!props.iter().any(|p| p.key() == APP_ACCENTS), "{props:?}");
        // Without a theme, all have the same as well.
        assert_eq!(effective(APP_ACCENTS, None, &settings), "off");
        settings.note("appearance", &[val(APP_ACCENTS, "multicolor")]);
        assert!(different(theme, &settings).contains(&APP_ACCENTS));
        // There is nothing to decide while everything has one color, or if someone has said more in the file.
        settings.note("appearance", &[val("theme-accent", "moss")]);
        assert!(!different(theme, &settings).contains(&APP_ACCENTS));
        settings.note("appearance", &[val("theme-accent", "of another theme")]);
        assert!(different(theme, &settings).contains(&APP_ACCENTS));
        settings.note("appearance", &[val(APP_ACCENTS, "on")]);
        assert!(!different(theme, &settings).contains(&APP_ACCENTS));
    }

    #[test]
    fn what_the_question_says() {
        let text = describe(&["scroll-bars"]);
        assert!(text.ends_with("for scroll bars."), "{text}");
        let text = describe(&["scroll-bars", "overscroll", "menu-bar", BUTTONS]);
        let wanted = "for app menus, button position and 2 others.";
        assert!(text.ends_with(wanted), "{text}");
    }
}
