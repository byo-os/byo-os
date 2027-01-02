//! What the window looks like.

use std::path::Path;

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::formats;
use byo_kit::lists;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if, shorten};
use byo_kit::{form, share, split, titles};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later, trn};

use crate::library::{Group, LEVELS, Level};
use crate::scan::{Photo, name_of};
use crate::show::Slide;
use crate::{APP, App, Entries, Place, edit, finger, words};

/// A `navigation-view` has only one of its two parts below that.
pub const NARROW: f64 = 672.0;

/// Narrower ones, as on a phone, have no space for anything next to the pictures.
pub const TIGHT: f64 = 480.0;

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
/// The albums that something can be put into
const ADD_TO: Item = ("add-to", tr_later!("Add to Album"), "");

pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("new-album", tr_later!("New Album"), "Ctrl+N"),
            ("add-folder", tr_later!("Add Folder…"), ""),
            ("import", tr_later!("Import…"), "Ctrl+Shift+I"),
            LINE,
            ("export", tr_later!("Export…"), "Ctrl+Shift+E"),
            ("share", share::LABEL, ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("undo", tr_later!("Undo"), "Ctrl+Z"),
            ("redo", tr_later!("Redo"), "Ctrl+Shift+Z"),
            LINE,
            ("delete", tr_later!("Move to Trash"), "Ctrl+Backspace"),
        ],
    ),
    (
        trc_later!("menu", "Photo"),
        &[
            ("edit", tr_later!("Edit"), "Ctrl+E"),
            ("right", tr_later!("Rotate Right"), "Ctrl+R"),
            ("left", tr_later!("Rotate Left"), "Ctrl+Shift+R"),
            ("revert", tr_later!("Revert to Original"), ""),
            LINE,
            ("favorite", tr_later!("Add to Favorites"), "Ctrl+Shift+F"),
            ADD_TO,
            ("take-out", tr_later!("Remove from Album"), ""),
            LINE,
            ("folder", tr_later!("Show in Files"), ""),
            ("map", tr_later!("Show in Maps"), ""),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("years", tr_later!("Years"), "Ctrl+1"),
            ("months", tr_later!("Months"), "Ctrl+2"),
            ("days", tr_later!("Days"), "Ctrl+3"),
            ("photos", tr_later!("All Photos"), "Ctrl+4"),
            LINE,
            ("larger", tr_later!("Zoom In"), "Ctrl++"),
            ("smaller", tr_later!("Zoom Out"), "Ctrl+-"),
            LINE,
            ("info", tr_later!("Show Info"), "Ctrl+I"),
            ("slideshow", tr_later!("Play Slideshow"), "Ctrl+Shift+P"),
            ("refresh", tr_later!("Refresh"), "F5"),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
            ("full", tr_later!("Enter Full Screen"), "Ctrl+Alt+F"),
        ],
    ),
];

/// The menus of the right button: for pictures, for places, and for albums at the side
const PICTURES: [Item; 14] = [
    ("open", tr_later!("Open"), ""),
    ("edit", tr_later!("Edit"), ""),
    ("right", tr_later!("Rotate Right"), ""),
    ("left", tr_later!("Rotate Left"), ""),
    LINE,
    ("favorite", tr_later!("Add to Favorites"), ""),
    ADD_TO,
    ("take-out", tr_later!("Remove from Album"), ""),
    LINE,
    ("export", tr_later!("Export…"), ""),
    ("share", share::LABEL, ""),
    ("folder", tr_later!("Show in Files"), ""),
    LINE,
    ("delete", tr_later!("Move to Trash"), ""),
];
const PLACE: [Item; 4] = [
    ("open", tr_later!("Open"), ""),
    ("name-place", tr_later!("Rename…"), ""),
    ("map", tr_later!("Show in Maps"), ""),
    ("slideshow", tr_later!("Play Slideshow"), ""),
];
const ALBUM: [Item; 4] = [
    ("slideshow", tr_later!("Play Slideshow"), ""),
    ("rename-album", tr_later!("Rename"), ""),
    LINE,
    ("delete-album", tr_later!("Delete Album"), ""),
];

/// How large pictures in the grid can be, in pixels, and which one it is at first
pub const SIZES: [u32; 5] = [80, 112, 152, 208, 288];
pub const USUAL: usize = 2;
/// Around each of them
const AROUND: u32 = 8;

/// A year, month, day or place
const CARD: (u32, u32) = (200, 248);
const COVER: u32 = 184;

const HEART: &str = "emoji:🤍 sf:heart fd:emblem-favorite";
const FULL_HEART: &str = "sf:heart.fill fd:emblem-favorite";
const PHOTOS: &str = "sf:photo.on.rectangle fd:folder-pictures";
const VIDEO: &str = "sf:video fd:video-x-generic";
const PIN: &str = "sf:mappin.and.ellipse fd:mark-location";
const CHANGED: &str = "sf:slider.horizontal.3 fd:document-edit";
const ALBUM_ICON: &str = "sf:rectangle.stack fd:folder-pictures";
const CARD_ICON: &str = "sf:sdcard fd:media-flash";
const BACK: &str = "sf:chevron.left fd:go-previous";
const FORWARD: &str = "sf:chevron.right fd:go-next";
const INFO: &str = "sf:info.circle fd:help-about";
const PLAY: &str = "sf:play.rectangle fd:media-playback-start";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    sent: byo_kit::page::Sent,
    /// The toolbar that is there, as each mode has its own
    bar: Option<&'static str>,
    tools: Parts,
    sides: Parts,
    stage: Parts,
    /// Which grid is there, and what is in it
    round: u64,
    items: Parts,
    over: Parts,
    panel: Parts,
    picture: Parts,
    show: Parts,
    slides: Parts,
    /// The picture on a phone, and those next to it
    shots: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Photos")),
        val("app-id", APP),
        val("width", "1080"),
        val("height", "720"),
        val("min-width", "420"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = byo_kit::page::window("col", "keydown,resize");
    let rest = [
        val("class", "relative w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.view("top", "w-full shrink-0 flex-col", |_| ());
            page.put_with("view", "rest", &rest, |page| {
                page.put_with("navigation-view", "nav", &navigation(None), |page| {
                    page.slot("sidebar", sidebar);
                    let main = [
                        val("class", "relative w-full h-full flex-col"),
                        val("events", "pointerdown"),
                    ];
                    page.put_with("view", "middle", &main, |_| ());
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

fn sidebar(page: &mut Page) {
    let class = "w-full h-full flex-col skin-sidebar-back rounded-es-concentric";
    page.view("side", class, |page| {
        let class = "w-full flex-1 min-h-0";
        page.put("source-list", "places", &[val("class", class)]);
    });
}

fn navigation(app: Option<&App>) -> [Prop; 10] {
    let is_choosing = app.is_some_and(|a| a.is_choosing);
    // A month or place has its own button to go back, and its title next to it.
    let has_own = app.is_some_and(|a| a.period.is_some());
    let title = match has_own {
        true => String::new(),
        false => app.map_or(tr!("Photos").to_owned(), App::title),
    };
    let can_go_back = !has_own && app.is_none_or(|a| a.one.is_none());
    [
        val("route", app.map_or_else(|| "/".into(), App::route)),
        val("title", title),
        val("class", "w-full h-full"),
        val("showing", if is_choosing { "sidebar" } else { "content" }),
        val("name", APP),
        val("sidebar-width", "210"),
        flag("collapsible"),
        // With space for only one of the two, the title and the button to go back are in the toolbar.
        val("toolbar", "bar-all"),
        // On a phone
        val("compact", "tabs"),
        // One picture is in front of all of it.
        val("can-go-back", can_go_back.to_string()),
    ]
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        let path = [titles::path(app.one_photo().map(|p| &*p.path))];
        self.sent.patch("app-window", "w", &path, page);
        self.sent
            .patch("navigation-view", "nav", &navigation(Some(app)), page);
        self.toolbar(app, page);
        let class = match app.is_bare && app.one.is_some() && app.editor.is_none() {
            true => "hidden",
            false => "w-full shrink-0 flex-col",
        };
        self.sent.patch("view", "top", &[val("class", class)], page);
        let list = [
            val("count", app.sides.len().to_string()),
            val("selected", selected_side(app)),
        ];
        self.sent.patch("source-list", "places", &list, page);
        let sides = (0..app.sides.len()).map(|i| side(app, i)).collect();
        self.sides.update_in("source-list", "places", sides, page);
        self.main(app, page);
        self.over(app, page);
        self.show.update("body", slideshow(app), page);
        match &app.show {
            Some(s) => {
                let slides = s.slides().into_iter().map(slide).collect();
                self.slides.update("show", slides, page);
            }
            None => self.slides.clear(),
        }
        self.titles.update_in("menu", "bar", titles(app), page);
    }

    /// Whether the grid of this round is there. An empty list has none.
    pub fn has_grid(&self, round: u64) -> bool {
        self.stage.has(&grid_id(round))
    }

    pub fn bar(&self) -> Option<&'static str> {
        self.bar
    }

    fn toolbar(&mut self, app: &App, page: &mut Page) {
        let (bar, tools) = match (&app.editor, &app.one) {
            (Some(editor), _) => ("bar-edit", edit::tools(editor)),
            (None, Some(_)) => ("bar-one", tools_of_one(app)),
            (None, None) => ("bar-all", tools_of_all(app)),
        };
        if self.bar != Some(bar) {
            if let Some(old) = self.bar.replace(bar) {
                page.remove("toolbar", old);
            }
            self.tools.clear();
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let mut props = vec![val("window", "w"), val("class", class)];
            // Nobody can change the one for editing, as it only has what is needed there.
            let name = match bar {
                "bar-all" => Some(APP.to_owned()),
                "bar-one" => Some(format!("{APP}.photo")),
                _ => None,
            };
            props.extend(name.map(|name| val("name", name)));
            page.patch_with("view", "top", |page| page.put("toolbar", bar, &props));
        }
        self.tools.update_in("toolbar", bar, tools, page);
    }

    /// The grid, or that there is nothing to see
    fn main(&mut self, app: &App, page: &mut Page) {
        let mut parts: Vec<_> = notice(app).into_iter().collect();
        match app.count() {
            0 => parts.push(empty(app)),
            _ => parts.push(grid(app)),
        }
        if self.round != app.round {
            self.round = app.round;
            // They go with the old one.
            self.items.clear();
        }
        self.stage.update("middle", parts, page);
        if app.count() > 0 {
            let last = (app.range.1 + 1).min(app.count());
            let items = (app.range.0.min(last)..last).map(|i| item(app, i));
            let id = grid_id(app.round);
            self.items
                .update_in("grid-view", &id, items.collect(), page);
        } else {
            self.items.clear();
        }
    }

    /// What is in front of the grid: one picture, or what changes it
    fn over(&mut self, app: &App, page: &mut Page) {
        let over = match (&app.editor, &app.one) {
            (Some(editor), _) => vec![edit::frame(editor, app.is_tight())],
            (None, Some(_)) => vec![one(app)],
            (None, None) => Vec::new(),
        };
        self.over.update("rest", over, page);
        match app.one.is_some() && app.editor.is_none() && app.is_phone {
            true => self.shots.update("one-stage", finger::pictures(app), page),
            false => self.shots.clear(),
        }
        match &app.editor {
            Some(editor) => {
                self.panel.update("edit-panel", edit::panel(editor), page);
                self.picture.update("edit-stage", edit::stage(editor), page);
            }
            None => {
                self.panel.clear();
                self.picture.clear();
            }
        }
    }
}

pub fn icon(id: &str, name: &str, size: &str, class: &str, page: &mut Page) {
    let props = [val("name", name), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

pub fn button(id: &str, label: &str, variant: &str, page: &mut Page) {
    let mut props = vec![val("label", label), val("class", "shrink-0")];
    if !variant.is_empty() {
        props.push(val("variant", variant));
    }
    page.put("button", id, &props);
}

/// Something in a toolbar. Without an icon, one sees the label.
pub fn tool(name: &str, icon: &str, label: &str, more: &[Prop]) -> Part {
    let mut props = vec![val("name", name), val("label", label)];
    if !icon.is_empty() {
        props.push(val("icon", icon));
    }
    props.extend_from_slice(more);
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

/// What one looks at, with something fainter after it
pub fn title(name: &str, detail: &str) -> Part {
    let props = [val("label", tr!("Title")), flag("flexible"), flag("always")];
    Part::new("toolbar-item", "title", |id, page| {
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "w-full min-w-0 flex-row items-baseline gap-2 pointer-events-none";
            page.view("title-in", class, |page| {
                let class = "text-base font-semibold text-fg truncate";
                page.text("title-name", name, class);
                if !detail.is_empty() {
                    // It would only be a letter or two on a phone.
                    let class = "text-xs text-fg-muted truncate phone:hidden";
                    page.text("title-detail", detail, class);
                }
            });
        });
    })
}

/// A button that can't always do something
fn usual(app: &App, name: &str, icon: &str, label: &str) -> Part {
    let mut props = Vec::new();
    flag_if(&mut props, "disabled", !app.can(name));
    tool(name, icon, label, &props)
}

fn heart(app: &App) -> Part {
    let is_on = app.are_favorites();
    let (icon, label) = match is_on {
        true => (FULL_HEART, tr!("Remove from Favorites")),
        false => (HEART, tr!("Add to Favorites")),
    };
    let mut props = Vec::new();
    flag_if(&mut props, "disabled", !app.can("favorite"));
    flag_if(&mut props, "selected", is_on);
    tool("favorite", icon, label, &props)
}

fn tools_of_all(app: &App) -> Vec<Part> {
    let mut all = vec![split::toggle("nav")];
    if app.period.is_some() {
        all.push(tool("back", BACK, tr!("Back"), &[flag("always")]));
    }
    match app.is_narrow() && app.period.is_none() {
        // The name is there already.
        true => all.push(Part::new("toolbar-space", "title-space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        })),
        false => all.push(title(&app.title(), &app.detail())),
    }
    if app.place == Place::All && app.period.is_none() {
        all.push(Part::new("button-group", "levels", |id, page| {
            page.put_with(
                "button-group",
                id,
                &[val("label", tr!("Group By"))],
                |page| {
                    for (level, name, label) in LEVELS {
                        let mut props = vec![val("label", tr_now!(label))];
                        flag_if(&mut props, "selected", app.level == level);
                        page.put("button", &format!("do-{name}"), &props);
                    }
                },
            );
        }));
    }
    if app.is_card() {
        all.push(usual(app, "import-selected", "", tr!("Import Selected")));
        let count = app.new_on_card.len();
        let label = match count {
            0 => tr!("Import All New Items").to_owned(),
            count => trn!("Import {count} New Item", "Import {count} New Items", count),
        };
        all.push(usual(app, "import-new", "", &label));
        return all;
    }
    all.push(usual(app, "slideshow", PLAY, tr!("Play Slideshow")));
    all.push(heart(app));
    all.push(share::button("do-share", app.can("share")));
    all
}

fn tools_of_one(app: &App) -> Vec<Part> {
    let Some(photo) = app.one_photo() else {
        return Vec::new();
    };
    let mut info = Vec::new();
    flag_if(&mut info, "selected", app.has_info);
    let detail = byo_kit::formats::time(photo.taken, "%H:%M");
    let mut all = vec![
        tool("back", BACK, tr!("Back"), &[flag("always")]),
        titles::item("w", Some(&photo.path), &words::day(photo.taken), &detail),
        usual(app, "previous", BACK, tr!("Previous")),
        usual(app, "next", FORWARD, tr!("Next")),
        usual(app, "edit", CHANGED, tr!("Edit")),
        heart(app),
        tool("info", INFO, tr!("Info"), &info),
        share::button("do-share", app.can("share")),
    ];
    if app.is_phone {
        // Fingers push the pictures.
        all.retain(|part| !matches!(part.id(), "do-previous" | "do-next"));
    }
    all
}

// -- The side -------------------------------------------------------------------

/// A line at the side
#[derive(Debug, Clone, PartialEq)]
pub enum Side {
    Albums,
    Devices,
    Place(Place),
}

fn selected_side(app: &App) -> String {
    let is_it = |s: &Side| matches!(s, Side::Place(place) if *place == app.place);
    let at = app.sides.iter().position(is_it);
    at.map_or(String::new(), |at| at.to_string())
}

fn side(app: &App, i: usize) -> Part {
    let index = val("index", i.to_string());
    let is_albums = app.sides[i] == Side::Albums;
    let place = match &app.sides[i] {
        Side::Albums | Side::Devices => {
            let label = if is_albums {
                tr!("Albums")
            } else {
                tr!("Devices")
            };
            return Part::new("source-item", format!("side-{i}"), |id, page| {
                let props = [index, flag("heading"), val("label", label)];
                page.put_with("source-item", id, &props, |page| {
                    if is_albums {
                        page.slot("end", |page| {
                            let props = [
                                val("sign", "add"),
                                val("label", tr!("New Album")),
                                val("variant", "ghost"),
                                val("size", "sm"),
                                val("class", "ms-auto"),
                            ];
                            page.put("button", "do-new-album", &props);
                        });
                    }
                });
            });
        }
        Side::Place(place) => place,
    };
    let icon = match place {
        Place::All => PHOTOS,
        Place::Favorites => FULL_HEART,
        Place::Videos => VIDEO,
        Place::Edited => CHANGED,
        Place::Places => PIN,
        Place::Album(_) => ALBUM_ICON,
        Place::Card(_) => CARD_ICON,
    };
    let is_renamed = matches!(place, Place::Album(id) if app.renaming.as_ref() == Some(id));
    let label = app.name_of(place);
    Part::new("source-item", format!("side-{i}"), |id, page| {
        let mut props = vec![index, val("label", &*label), val("icon", icon)];
        flag_if(&mut props, "editing", is_renamed);
        flag_if(&mut props, "highlighted", app.over == Some(i));
        page.put_with("source-item", id, &props, |page| {
            if is_renamed {
                return page.slot("label", |page| {
                    let props = [
                        val("value", &*label),
                        val("variant", "inline"),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("text-field", "album-name", &props);
                });
            }
            let over = [
                val("class", "absolute inset-0"),
                val("events", "dragover,pointerdown"),
            ];
            page.put_with("view", &format!("{id}-in"), &over, |_| ());
        });
    })
}

// -- The grid -------------------------------------------------------------------

pub fn grid_id(round: u64) -> String {
    format!("grid{round}")
}

/// What goes on now, above the pictures
fn notice(app: &App) -> Option<Part> {
    let text = app.notice()?;
    Some(Part::new("view", "notice", |id, page| {
        let class =
            "w-full shrink-0 flex-row items-center gap-2 px-4 py-1.5 border-b border-line-faint";
        page.view(id, class, |page| {
            let class = "flex-1 min-w-0 text-xs text-fg-muted truncate";
            page.text("notice-text", &text, class);
        });
    }))
}

fn empty(app: &App) -> Part {
    if app.is_waiting() {
        return Empty::busy(tr!("Loading Photos…")).part("nothing");
    }
    let nothing = app.nothing();
    let mut empty = Empty::new(nothing.title).icon(PHOTOS).note(nothing.text);
    for (name, label) in nothing.buttons {
        empty = empty.button(&format!("do-{name}"), tr_now!(label), "");
    }
    empty.part("nothing")
}

/// There is nothing to see, and what one can do about it.
pub struct Nothing {
    pub title: &'static str,
    pub text: &'static str,
    pub buttons: &'static [(&'static str, &'static str)],
}

/// How much space each has in the grid, and its picture in that
struct Sizes {
    tile: (u32, u32),
    picture: u32,
    card: (u32, u32),
    cover: u32,
}

fn sizes(app: &App) -> Sizes {
    let size = SIZES[app.size];
    if !app.is_tight() {
        return Sizes {
            tile: (size + AROUND, size + AROUND),
            picture: size,
            card: CARD,
            cover: COVER,
        };
    }
    // The pictures fill the width, usually with three next to each other, and almost nothing between them.
    let across = (SIZES.len() - app.size) as f64;
    let side = (app.width / across).floor().max(48.0) as u32;
    let half = ((app.width - 16.0) / 2.0).floor().max(100.0) as u32;
    Sizes {
        // A bit less than there is, as the last one has to fit, too.
        tile: (side - 1, side),
        picture: side - 2,
        card: (half - 1, half + 52),
        cover: half - 12,
    }
}

fn grid(app: &App) -> Part {
    let sizes = sizes(app);
    let ((width, height), selection) = match app.entries {
        Entries::Photos(_) => (sizes.tile, "multiple"),
        Entries::Groups(_) => (sizes.card, "single"),
    };
    let class = match app.is_tight() && matches!(app.entries, Entries::Photos(_)) {
        true => "w-full flex-1 min-h-0",
        false => "w-full flex-1 min-h-0 p-2",
    };
    let props = [
        val("count", app.count().to_string()),
        val("item-width", width.to_string()),
        val("item-height", height.to_string()),
        val("selection", selection),
        val("class", class),
        // Nobody double-clicks on a phone.
        val("tap", "open"),
        flag("draggable"),
    ];
    Part::new("grid-view", grid_id(app.round), |id, page| {
        page.put("grid-view", id, &props);
    })
}

fn item(app: &App, i: usize) -> Part {
    let id = format!("item{}-{i}", app.round);
    match &app.entries {
        Entries::Photos(all) => tile(app, &app.photos()[all[i]], i, id),
        Entries::Groups(all) => card(app, &all[i], i, id),
    }
}

/// The picture of a file, cut to a square
fn thumbnail(app: &App, photo: &Photo, id: &str, size: u32, page: &mut Page) {
    let (path, version) = app.library.shown(photo);
    let round = match app.is_tight() && matches!(app.entries, Entries::Photos(_)) {
        true => "",
        false => "rounded-md",
    };
    let side = format!("shrink-0 {round} overflow-clip bg-control/40 w-[{size}px] h-[{size}px]");
    page.view(&format!("{id}-place"), &side, |page| {
        let props = [
            val("path", path.to_string_lossy()),
            val("size", size.to_string()),
            val("modified", version),
            flag("fill"),
        ];
        page.put("thumbnail", &format!("{id}-picture"), &props);
    });
}

/// Something small on a picture that one can read on any of them
fn badge(id: &str, place: &str, page: &mut Page, content: impl FnOnce(&mut Page)) {
    let class = format!(
        "absolute {place} h-4 px-1 flex-row items-center gap-1 rounded bg-black/50 pointer-events-none"
    );
    page.view(id, &class, content);
}

const ON_BADGE: &str = "text-[10px] font-medium text-white whitespace-nowrap";

fn tile(app: &App, photo: &Photo, i: usize, id: String) -> Part {
    let size = sizes(app).picture;
    let start = app.starts(i);
    Part::new("list-item", id, |id, page| {
        let props = [
            val("index", i.to_string()),
            val("class", "flex-row items-center justify-center"),
        ];
        page.put_with("list-item", id, &props, |page| {
            page.view(&format!("{id}-in"), "relative shrink-0", |page| {
                thumbnail(app, photo, id, size, page);
                if let Some(start) = &start {
                    badge(&format!("{id}-date"), "start-1 top-1", page, |page| {
                        page.text(&format!("{id}-date-text"), start, ON_BADGE);
                    });
                }
                if app.library.favorites.contains(&photo.path) {
                    let class = "absolute start-1 bottom-1 pointer-events-none";
                    page.view(&format!("{id}-heart"), class, |page| {
                        icon(
                            &format!("{id}-heart-icon"),
                            FULL_HEART,
                            "14",
                            "text-white",
                            page,
                        );
                    });
                }
                if photo.is_video {
                    let length = photo.length.map_or(tr!("Video").to_owned(), words::length);
                    badge(&format!("{id}-video"), "end-1 bottom-1", page, |page| {
                        page.text(&format!("{id}-length"), &length, ON_BADGE);
                    });
                }
                if app.is_card() && !app.is_new(i) {
                    badge(&format!("{id}-old"), "end-1 top-1", page, |page| {
                        // Translators: On a photo of a memory card that is in the library already
                        page.text(&format!("{id}-old-text"), tr!("Imported"), ON_BADGE);
                    });
                }
            });
        });
    })
}

fn card(app: &App, group: &Group, i: usize, id: String) -> Part {
    let photos = app.photos();
    let cover = crate::library::cover(photos, &group.members, &app.library.favorites);
    let is_selected = app.selected.contains(&i);
    let (name, detail) = app.words_of(group);
    Part::new("list-item", id, |id, page| {
        let props = [
            val("index", i.to_string()),
            val("class", "flex-col items-center pt-2"),
        ];
        page.put_with("list-item", id, &props, |page| {
            if let Some(cover) = cover {
                thumbnail(app, &photos[cover], id, sizes(app).cover, page);
            }
            page.view(
                &format!("{id}-words"),
                "w-full flex-col px-2 pt-1.5",
                |page| {
                    let look = format!(
                        "w-full text-sm font-medium truncate {}",
                        lists::label(is_selected)
                    );
                    page.text(&format!("{id}-name"), &name, &look);
                    let look = format!("w-full text-xs truncate {}", lists::detail(is_selected));
                    page.text(&format!("{id}-detail"), &detail, &look);
                },
            );
        });
    })
}

// -- One picture ----------------------------------------------------------------

fn one(app: &App) -> Part {
    Part::new("view", "one", |id, page| {
        let class = match app.is_bare {
            true => "absolute inset-0 flex-row bg-black overflow-clip",
            false => "absolute inset-0 flex-row bg-surface rounded-b-concentric overflow-clip",
        };
        page.view(id, class, |page| {
            let (Some(photo), Some(one)) = (app.one_photo(), &app.one) else {
                return;
            };
            if app.is_phone {
                let events = "pointerdown capture, pointermove capture, pointerup capture, \
                              pointercancel capture";
                let props = [
                    val("class", "relative flex-1 min-w-0 h-full overflow-clip"),
                    val("events", events),
                    val("touch-action", "none"),
                ];
                // What is in it is moved by itself.
                page.put("view", "one-stage", &props);
            } else {
                page.view(
                    "one-stage",
                    "flex-1 min-w-0 h-full p-2 pb-safe-offset-2",
                    |page| {
                        let (path, version) = app.library.shown(photo);
                        let props = [
                            val("path", path.to_string_lossy()),
                            val("modified", version),
                            val("events", "load"),
                            val("class", "w-full h-full"),
                        ];
                        page.put("file-preview", "one-preview", &props);
                    },
                );
            }
            if app.has_info {
                let class = match app.is_tight() {
                    true => {
                        "absolute left-0 bottom-0 w-full h-1/2 border-t border-line-faint bg-raised"
                    }
                    false => "w-72 h-full shrink-0 border-s border-line-faint bg-raised",
                };
                page.scroll("info", class, "flex-col p-page gap-stack pb-safe", |page| {
                    info(app, photo, &one.details, one.size, page);
                });
            }
        });
    })
}

fn info(
    app: &App,
    photo: &Photo,
    details: &crate::exif::Facts,
    size: Option<(u32, u32)>,
    page: &mut Page,
) {
    page.view("info-names", "w-full flex-col shrink-0 pb-2", |page| {
        page.text(
            "info-name",
            &photo.name(),
            "text-sm font-semibold text-fg w-full",
        );
        page.text(
            "info-time",
            &words::time(photo.taken),
            "text-xs text-fg-muted w-full",
        );
    });
    let mut file = Vec::new();
    file.extend(size.map(|(w, h)| (tr!("Dimensions"), format!("{w} × {h}"))));
    file.push((tr!("Size"), formats::bytes(photo.size)));
    file.extend(photo.length.map(|l| (tr!("Duration"), words::length(l))));
    let folder = photo.path.parent().map(|f| shorten(&name_of(f), 24));
    file.extend(folder.map(|f| (tr!("Folder"), f)));
    card_of("info-file", tr!("File"), &file, page);
    let mut camera = Vec::new();
    if !details.camera.is_empty() {
        camera.push((tr!("Camera"), details.camera.clone()));
    }
    if !details.lens.is_empty() {
        camera.push((tr!("Lens"), shorten(&details.lens, 40)));
    }
    camera.extend(
        details
            .exposure
            .map(|e| (trc!("time", "Exposure"), words::exposure(e))),
    );
    camera.extend(
        details
            .aperture
            .map(|a| (tr!("Aperture"), format!("f/{}", words::short(a)))),
    );
    camera.extend(details.focal.map(|f| {
        (
            tr!("Focal length"),
            tr!("{length} mm", length = words::short(f)),
        )
    }));
    camera.extend(details.iso.map(|iso| ("ISO", iso.to_string())));
    card_of("info-camera", tr!("Camera"), &camera, page);
    if let Some(spot) = photo.spot {
        form::card("info-place", tr!("Location"), page, |page| {
            form::plain_row("info-place-row", page, |page| {
                page.view("info-place-in", "w-full flex-col gap-2", |page| {
                    page.text("info-spot", &words::spot(spot), "text-sm text-fg");
                    page.view("info-place-do", "flex-row", |page| {
                        button("do-map", tr!("Show in Maps"), "", page);
                    });
                });
            });
        });
    }
    let albums: Vec<_> = app.library.albums.iter().collect();
    let albums = albums.iter().filter(|a| a.files.contains(&photo.path));
    let albums: Vec<_> = albums.map(|a| a.name.as_str()).collect();
    if !albums.is_empty() {
        card_of(
            "info-albums",
            "",
            &[(tr!("Albums"), formats::list(&albums))],
            page,
        );
    }
}

fn card_of(id: &str, title: &str, rows: &[(&str, String)], page: &mut Page) {
    if rows.is_empty() {
        return;
    }
    form::card(id, title, page, |page| {
        for (i, (label, value)) in rows.iter().enumerate() {
            form::row(&format!("{id}-{i}"), label, "", page, |page| {
                page.text(
                    &format!("{id}-{i}-value"),
                    value,
                    "text-sm text-fg-muted text-end",
                );
            });
        }
    });
}

// -- The slideshow --------------------------------------------------------------

fn slideshow(app: &App) -> Vec<Part> {
    let show = app.show.iter().map(|s| {
        Part::new("view", "show", |id, page| {
            let props = [
                val("class", "absolute inset-0 bg-black"),
                val("events", "pointerdown"),
                val("cursor", if s.is_paused { "default" } else { "none" }),
            ];
            page.put_with("view", id, &props, |_| ());
        })
    });
    show.collect()
}

/// One slide. Those before and after it are there as well, so that it can come and go smoothly.
fn slide(slide: Slide) -> Part {
    Part::new("view", format!("slide{}", slide.number), |id, page| {
        let look = if slide.is_shown {
            "opacity-100"
        } else {
            "opacity-0"
        };
        let class = format!(
            "absolute inset-0 flex-row items-center justify-center pointer-events-none \
             transition-opacity duration-700 {look}"
        );
        page.view(id, &class, |page| {
            let path = val("path", slide.path.to_string_lossy());
            let class = val("class", "w-full h-full");
            match slide.is_video {
                true if slide.is_shown => {
                    let props = [path, class, flag("autoplay"), val("events", "state")];
                    page.put("media-view", &format!("{id}-video"), &props);
                }
                true => {}
                false => {
                    let props = [path, val("modified", slide.version), class];
                    page.put("file-preview", &format!("{id}-picture"), &props);
                }
            }
        });
    })
}

// -- Menus ----------------------------------------------------------------------

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, all)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    items(app, "menu", title, all, page);
                },
            );
        })
    });
    menus.collect()
}

fn items(app: &App, start: &str, title: &str, all: &[Item], page: &mut Page) {
    for (i, (name, label, keys)) in all.iter().enumerate() {
        if *name == "-" {
            let line = [val("type", "separator")];
            page.put("menu-item", &format!("{start}-line-{title}-{i}"), &line);
            continue;
        }
        let is_special = matches!(*name, "name-place" | "take-out" | "map");
        if start == "pop" && is_special && !app.can(name) {
            continue;
        }
        let mut props = vec![val("label", app.label(name, label))];
        if !keys.is_empty() {
            props.push(val("shortcut", *keys));
        }
        if LEVELS.iter().any(|(_, level, _)| level == name) {
            props.push(val("type", "radio"));
            let is_it = |l: &(Level, &str, &str)| l.1 == *name && l.0 == app.level;
            let is_on = LEVELS.iter().any(is_it);
            flag_if(&mut props, "checked", is_on && app.place == Place::All);
        }
        props.extend(byo_kit::bar::standard(title, name));
        flag_if(&mut props, "disabled", !app.can(name));
        if *name != "add-to" {
            page.put("menu-item", &format!("{start}-{name}"), &props);
            continue;
        }
        page.put_with("menu-item", &format!("{start}-{name}"), &props, |page| {
            let new = [val("label", tr!("New Album"))];
            page.put("menu-item", &format!("{start}-into-new"), &new);
            if !app.library.albums.is_empty() {
                let line = [val("type", "separator")];
                page.put("menu-item", &format!("{start}-into-line"), &line);
            }
            for album in &app.library.albums {
                let props = [val("label", &*album.name)];
                page.put("menu-item", &format!("{start}-into-{}", album.id), &props);
            }
        });
    }
}

/// Which menu the right button opens
#[derive(Clone, Copy)]
pub enum Menu {
    Pictures,
    Place,
    Album,
}

pub fn menu(app: &App, which: Menu, event: &[Prop], page: &mut Page) {
    let all: &[Item] = match which {
        Menu::Pictures => &PICTURES,
        Menu::Place => &PLACE,
        Menu::Album => &ALBUM,
    };
    byo_kit::context::open_with("popup", event, page, |page| {
        items(app, "pop", "more", all, page);
    });
}

/// What is at the pointer while someone drags pictures
pub fn dragged(app: &App, id: &str, photo: &Photo, count: usize, seat: &str, page: &mut Page) {
    let name = match count {
        1 => photo.name(),
        count => words::count(count),
    };
    let mut props = vec![
        val("types", crate::URIS),
        val("actions", "copy"),
        val("name", name),
        val("x", "-32"),
        val("y", "-32"),
    ];
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put_with("drag", id, &props, |page| {
        page.view(&format!("{id}-box"), "relative rounded-md shadow-lg", |page| {
            thumbnail(app, photo, id, 64, page);
            if count > 1 {
                let class = "absolute -right-2 -top-2 h-5 min-w-5 px-1.5 rounded-full bg-accent \
                             flex-row items-center justify-center";
                page.view(&format!("{id}-count"), class, |page| {
                    let class = "text-xs font-medium text-on-accent";
                    page.text(&format!("{id}-count-text"), &count.to_string(), class);
                });
            }
        });
    });
}

// -- Settings -------------------------------------------------------------------

/// What can be imported, as `filters` of a dialog
pub fn filters() -> String {
    let all = "*.jpg *.jpeg *.png *.gif *.webp *.heic *.heif *.avif *.mp4 *.mov *.m4v *.webm";
    format!("{}:{all}", tr!("Photos and videos"))
}

/// How high the list of folders is there
pub const FOLDERS_HEIGHT: u32 = 200;

/// The folders that are looked into, above the other settings
pub fn folders(folders: &[impl AsRef<Path>], page: &mut Page) {
    form::card("folders", tr!("Folders"), page, |page| {
        for (i, folder) in folders.iter().enumerate() {
            let folder = folder.as_ref();
            let name = name_of(folder);
            let place = shorten(&folder.to_string_lossy(), 48);
            let icon = "fd:folder-pictures fd:folder";
            form::row_with_icon(&format!("folder-{i}"), icon, &name, &place, page, |page| {
                form::remove(&format!("folder-no-{i}"), &name, folders.len() < 2, page);
            });
        }
        form::plain_row("folder-new-row", page, |page| {
            button("folder-new", tr!("Add Folder…"), "", page);
        });
    });
}
