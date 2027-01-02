//! What the menu with all apps looks like in each style, and the pinned apps on the desktop.

use byo::Prop;
use byo_kit::letters::Sections;
use byo_kit::motion::FIRM;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};
use byo_kit::{tr, trc};

use super::board::At;
use super::{Entry, Line, Style};
use crate::draw::{self, BANDS, PANEL, Row};
use crate::home::pages::Tile;
use crate::place::Side;
use crate::{Does, Found, Launcher, local, text};

/// Behind windows, also those that are icons, and in front of the wallpaper
const ORDER: &str = "-810";
/// How high rows are in the list of all apps
const LINE: f64 = 36.0;
/// How long others take to make space, in milliseconds
const YIELDS: u32 = 220;

/// What there is of the pinned apps now
#[derive(Default)]
pub struct Drawn {
    tiles: Parts,
    head: Parts,
    dots: Parts,
    /// Where the pages are, or how high all of it is, as it was sent
    sent: Vec<Prop>,
    size: Option<(f64, f64)>,
}

// -- Frames ---------------------------------------------------------------------------------------

/// How large the panel is, and the classes for that. A column is as high as what is in it, so that is about right.
pub fn size(launcher: &Launcher) -> ((f64, f64), &'static str) {
    match launcher.start.style {
        Style::List => {
            let count = launcher.tiles_shown(At::Menu).len() + 3;
            let high = launcher.grid_of(At::Menu).height(count) + 90.0;
            ((264.0, high), "w-[264px] max-w-full max-h-full")
        }
        Style::TwoColumns => ((440.0, 540.0), "w-[440px] max-w-full h-[540px] max-h-full"),
        Style::Menu | Style::FullScreen => {
            ((720.0, 540.0), "w-[720px] max-w-full h-[540px] max-h-full")
        }
    }
}

/// All that is in the panel at first. What changes comes with [`Launcher::draw_start`].
pub fn inside(launcher: &Launcher, page: &mut Page) {
    match launcher.start.style {
        Style::Menu | Style::FullScreen => menu(launcher, page),
        Style::List => list(launcher, page),
        Style::TwoColumns => two_columns(launcher, page),
    }
}

fn field(page: &mut Page) {
    let props = [
        val("placeholder", tr!("Search")),
        val("purpose", "search"),
        val("spelling", "off"),
        val("events", "input"),
        val("class", "flex-1 min-w-0 rounded-concentric"),
    ];
    page.put("text-field", "query", &props);
}

/// The view with pinned apps, and what belongs to it
fn board(at: At, is_paged: bool, page: &mut Page) {
    page.view(&at.id("head"), "w-full shrink-0 flex-col", |_| ());
    let events = "click, pointerdown, resize, keydown";
    let (class, events) = match is_paged {
        true => (
            "flex-1 min-h-0 overflow-hidden",
            format!("{events}, scroll"),
        ),
        false => ("shrink-0", events.to_owned()),
    };
    let mut props = vec![
        val("class", format!("relative w-full {class}")),
        val("events", events),
        val("focusable", "controls"),
    ];
    if is_paged {
        // A finger moves pages.
        props.push(val("touch-action", "none"));
    }
    page.put_with("view", at.view(), &props, |page| {
        let class = "absolute left-0 top-0 w-full h-full";
        page.view(&at.id("all"), class, |_| ());
    });
    if is_paged {
        let class = "w-full h-6 shrink-0 flex-row items-center justify-center gap-[9px]";
        page.view(&at.id("dots"), class, |_| ());
    }
}

fn results(page: &mut Page) {
    page.scroll("results", "hidden", "", |_| ());
}

/// All apps, next to each other or in a list
fn all_apps(launcher: &Launcher, page: &mut Page) {
    let props = [val("class", "hidden"), val("events", "keydown")];
    page.put_with("view", "start-all", &props, |page| {
        page.view("often", "hidden", |_| ());
        let count = launcher.shown_apps().len();
        page.put("grid-view", "grid", &draw::grid_props(count, false));
        page.put("list-view", "list", &list_props(launcher, true));
    });
}

/// Icons next to each other, or a list
fn views(page: &mut Page) {
    page.view("start-views", "hidden", |page| {
        page.put_with("button-group", "views", &[], |_| ());
    });
}

fn view_parts(launcher: &Launcher) -> Vec<Part> {
    let all = [
        ("grid", "sf:square.grid.2x2 fd:view-grid", tr!("Icons")),
        ("list", "sf:list.bullet fd:view-list", tr!("List")),
    ];
    let parts = all.map(|(name, icon, label)| {
        let is_chosen = (name == "list") == launcher.start.is_list;
        Part::new("button", format!("view-{name}"), |id, page| {
            let mut props = vec![val("icon", icon), val("label", label)];
            flag_if(&mut props, "selected", is_chosen);
            page.put("button", id, &props);
        })
    });
    parts.into()
}

fn power(launcher: &Launcher, page: &mut Page) {
    let menu = launcher.system().map_or("", |s| text(s, "menu"));
    if !menu.is_empty() {
        foot_button("power", "sf:power", page);
    }
}

fn foot_button(name: &str, icon: &str, page: &mut Page) {
    let props = [
        val("class", "shrink-0 p-1.5 rounded-lg hover:bg-hover"),
        val("events", "click"),
    ];
    page.put_with("view", &format!("foot-{name}"), &props, |page| {
        let props = [val("name", icon), val("size", "20")];
        page.put("icon", &format!("foot-{name}-icon"), &props);
    });
}

fn menu(launcher: &Launcher, page: &mut Page) {
    let class = "w-full shrink-0 p-3 flex-row items-center gap-2";
    page.view("start-top", class, |page| {
        field(page);
        views(page);
    });
    page.view("start-body", "w-full flex-1 min-h-0 flex-row", |page| {
        let class = "flow-normal w-44 shrink-0 h-full max-sm:hidden";
        let inside = format!("flex-col gap-0.5 px-3 {BANDS}");
        page.scroll("side", class, &inside, |_| ());
        let class = "flex-1 min-w-0 h-full flex-col skin-launcher-main";
        page.view("start-main", class, |page| {
            results(page);
            page.scroll("pins-area", "hidden", "", |page| {
                board(At::Menu, false, page);
            });
            all_apps(launcher, page);
        });
    });
    let class = "w-full shrink-0 flex-row items-center gap-1 px-3 py-2 border-t border-line-faint";
    page.view("start-foot", class, |page| {
        let props = [val("name", "sf:person.fill"), val("size", "20")];
        page.put("icon", "me-icon", &props);
        page.text("me", &launcher.user, "text-sm text-fg ps-1");
        page.view("foot-space", "flex-1", |_| ());
        if launcher.system().is_some() {
            foot_button("settings", "sf:gearshape.fill", page);
            power(launcher, page);
        }
    });
}

/// One column, with the field at its lower end
fn list(launcher: &Launcher, page: &mut Page) {
    let class = "w-full shrink min-h-0 flex-col skin-launcher-pins";
    page.view("start-main", class, |page| {
        results(page);
        page.scroll("pins-area", "hidden", "", |page| {
            board(At::Menu, false, page);
        });
        page.view("rows", "hidden", |_| ());
    });
    search_and_power(launcher, page);
}

fn two_columns(launcher: &Launcher, page: &mut Page) {
    let class = "w-full shrink-0 flex-row items-center gap-2 px-4 py-3 skin-launcher-header";
    page.view("start-head", class, |page| {
        let props = [val("name", "sf:person.fill"), val("size", "24")];
        page.put("icon", "me-icon", &props);
        page.text(
            "me",
            &launcher.user,
            "text-base font-semibold text-fg truncate",
        );
    });
    page.view("start-body", "w-full flex-1 min-h-0 flex-row", |page| {
        let class = "flex-1 min-w-0 h-full flex-col skin-launcher-pins";
        page.view("start-main", class, |page| {
            results(page);
            page.scroll("pins-area", "hidden", "", |page| {
                board(At::Menu, false, page);
                page.view("often", "hidden", |_| ());
            });
            let props = [val("class", "hidden"), val("events", "keydown")];
            page.put_with("view", "start-all", &props, |page| {
                page.put("list-view", "list", &list_props(launcher, false));
            });
            page.view("rows", "hidden", |_| ());
        });
        let inside = format!("flex-col gap-0.5 p-2 skin-launcher-side {BANDS}");
        page.scroll("side", "flow-normal w-40 shrink-0 h-full", &inside, |_| ());
    });
    search_and_power(launcher, page);
}

fn search_and_power(launcher: &Launcher, page: &mut Page) {
    let class = "w-full shrink-0 flex-row items-center gap-1 p-2 border-t border-line-faint";
    page.view("start-foot", class, |page| {
        field(page);
        power(launcher, page);
    });
}

/// All of the screen, with what is behind it out of focus. `props` are those of what is around everything.
pub fn full_screen(launcher: &Launcher, mut props: Vec<Prop>, page: &mut Page) {
    let fades = [
        val("class", "absolute dir-auto left-0 top-0 w-full h-full"),
        val("enter", "opacity-0"),
        val("exit", "opacity-0"),
        val("transition", "opacity 200ms ease-out"),
    ];
    props.extend(fades);
    let [top, right, bottom, left] =
        [Side::Top, Side::Right, Side::Bottom, Side::Left].map(|side| {
            // The dock is always there while this is open.
            let is_dock = side == launcher.place.side;
            let dock = if is_dock { launcher.place.space() } else { 0.0 };
            launcher.taken(side).max(dock)
        });
    page.put_with("view", "screen", &props, |page| {
        let class = "absolute left-0 top-0 w-full h-full bg-surface/65 contrast-more:bg-surface \
                     backdrop-blur-[28px]";
        page.put_with("layer", "start-glass", &[val("class", class)], |page| {
            let class = format!(
                "w-full h-full flex-col items-center pt-[{top}px] pr-[{right}px] pb-[{bottom}px] \
                 pl-[{left}px]"
            );
            page.view("start-inside", &class, |page| {
                // A press next to all of these closes it.
                let class =
                    "w-[440px] max-w-full shrink-0 flex-col items-center gap-3 px-3 pt-8 pb-6";
                let props = [val("class", class), val("events", "pointerdown")];
                page.put_with("view", "start-top", &props, |page| {
                    let class = "w-full flex-row items-center gap-2";
                    page.view("start-line", class, |page| {
                        field(page);
                        views(page);
                    });
                    let options =
                        format!("pinned={}\nall={}", trc!("apps", "Pinned"), tr!("All Apps"));
                    let props = [
                        val("options", options),
                        val("value", "pinned"),
                        val("events", "change"),
                        val("class", "w-60"),
                    ];
                    page.put("segmented", "show", &props);
                });
                let class = "w-full max-w-[1100px] flex-1 min-h-0 flex-col px-3";
                let props = [val("class", class), val("events", "pointerdown")];
                page.put_with("view", "start-main", &props, |page| {
                    results(page);
                    page.view("pins-area", "hidden", |page| {
                        board(At::Menu, true, page);
                    });
                    all_apps(launcher, page);
                });
            });
        });
    });
}

// -- What changes ---------------------------------------------------------------------------------

fn list_props(launcher: &Launcher, is_hidden: bool) -> Vec<Prop> {
    let lines = launcher.lines();
    let mut sections = Sections::default();
    for (i, line) in lines.iter().enumerate() {
        if let Line::Letter(letter) = line {
            sections.add(i, letter);
        }
    }
    let class = if is_hidden {
        "hidden"
    } else {
        "w-full flex-1 min-h-0"
    };
    // A narrow one has less space for them.
    let letters = match launcher.start.style {
        Style::TwoColumns => "auto",
        _ => "always",
    };
    vec![
        val("count", lines.len().to_string()),
        val("item-height", LINE.to_string()),
        sections.prop(lines.len()),
        val("letters", letters),
        val("class", class),
    ]
}

/// The apps in the list, and the letters above them
fn line_parts(launcher: &Launcher) -> Vec<Part> {
    // Those next to each other have views with the same names.
    if !launcher.start.has_list() {
        return Vec::new();
    }
    let (first, last) = launcher.start.range;
    let lines = launcher.lines().into_iter().enumerate();
    let mut parts = Vec::new();
    for (i, line) in lines.take(last).skip(first) {
        let index = val("index", i.to_string());
        let app = match line {
            Line::App(app) => app,
            Line::Letter(letter) => {
                parts.push(Part::new("list-item", format!("letter-{i}"), |id, page| {
                    let props = [index, val("class", "px-2 flex-row items-end pb-1")];
                    page.put_with("list-item", id, &props, |page| {
                        let class = "text-xs font-semibold skin-list-detail-label";
                        page.text(&format!("{id}-t"), &letter, class);
                    });
                }));
                continue;
            }
        };
        let object = launcher.app(&app);
        parts.push(Part::new("list-item", format!("line-{app}"), |id, page| {
            page.put_with("list-item", id, &[index], |page| {
                let class = "w-full h-full flex-row items-center gap-2 px-2";
                let props = [val("class", class), val("events", "click, pointerdown")];
                let pick = format!("pick-{app}");
                page.put_with("view", &pick, &props, |page| {
                    let class = "w-6 h-6 shrink-0 pointer-events-none";
                    draw::icon(&format!("{id}-icon"), object, class, page);
                    let name = object.map_or("", |a| text(a, "name"));
                    let class = "text-sm whitespace-nowrap pointer-events-none skin-list-label";
                    page.text(&format!("{id}-name"), &cut(name, 40), class);
                });
            });
        }));
    }
    parts
}

/// Rows below the pinned apps, for what is next to them in other styles
fn row_parts(launcher: &Launcher, chosen: Option<&str>) -> Vec<Part> {
    let mut parts = vec![Part::new("view", "rows-line", |id, page| {
        page.view(id, "w-full h-px my-1 shrink-0 skin-separator", |_| ());
    })];
    let mut add = |id: &'static str, label: &str, icon: &'static str, has_more| {
        let look = Row {
            is_chosen: chosen == Some(id),
            has_more,
            longest: 28,
        };
        parts.push(Part::new("view", id, |id, page| {
            let icon = |page: &mut Page| {
                let props = [val("name", icon), val("size", "20")];
                page.put("icon", &format!("{id}-icon"), &props);
            };
            draw::row(id, label, look, icon, page);
        }));
    };
    let all = "sf:square.grid.2x2.fill fd:view-app-grid";
    if launcher.start.style == Style::TwoColumns {
        match launcher.start.is_all {
            true => add(
                "row-all",
                tr!("Back"),
                "sf:chevron.left fd:go-previous",
                false,
            ),
            false => add("row-all", tr!("All Apps"), all, true),
        }
        return parts;
    }
    add("row-all", tr!("All Apps"), all, true);
    add(
        "row-places",
        tr!("Folders"),
        "fd:folder sf:folder.fill",
        true,
    );
    if launcher.system().is_some() {
        add("foot-settings", tr!("Settings"), "sf:gearshape.fill", false);
    }
    parts
}

/// The items of a menu, and of those in it. What they do is added to `does`, in the order of their numbers.
pub(super) fn entries(all: &[Entry], start: &str, does: &mut Vec<Does>, page: &mut Page) {
    for (i, entry) in all.iter().enumerate() {
        let mut props = vec![val("label", entry.label.as_str())];
        if !entry.icon.is_empty() {
            props.push(val("icon", entry.icon.as_str()));
        }
        let id = format!("{start}-in-{i}");
        match &entry.does {
            Some(it) => {
                page.put("menu-item", &format!("menu-{}", does.len()), &props);
                does.push(it.clone());
            }
            None if entry.inside.is_empty() => {
                page.put("menu-item", &id, &[val("type", "separator")]);
            }
            None => page.put_with("menu-item", &id, &props, |page| {
                entries(&entry.inside, &id, does, page);
            }),
        }
    }
}

/// An icon of any size, or small ones of the apps in a folder
pub(super) fn picture(launcher: &Launcher, id: &str, tile: &Tile, size: f64, page: &mut Page) {
    let apps = match tile {
        Tile::App(app) => {
            let is_starting = launcher.app(app).is_some_and(|a| crate::is(a, "starting"));
            let look = if is_starting { 40 } else { 100 };
            let class = format!(
                "w-[{size}px] h-[{size}px] shrink-0 pointer-events-none transition-opacity \
                 duration-500 opacity-{look}"
            );
            return draw::icon(id, launcher.app(app), &class, page);
        }
        Tile::Folder { apps, .. } => apps,
    };
    // Whole pixels, and large enough to see what they are
    let columns = if size < 40.0 { 2 } else { 3 };
    let around = (size / 10.0).round();
    let each = ((size - around * (columns + 1) as f64) / columns as f64).floor();
    let start = ((size - columns as f64 * (each + around) + around) / 2.0).floor();
    let round = (size / 4.0).round();
    let class = format!(
        "relative w-[{size}px] h-[{size}px] shrink-0 rounded-[{round}px] bg-fg/12 pointer-events-none"
    );
    page.view(id, &class, |page| {
        for (i, app) in apps.iter().take(columns * columns).enumerate() {
            let [left, top] =
                [i % columns, i / columns].map(|n| start + n as f64 * (each + around));
            let class =
                format!("absolute start-[{left}px] top-[{top}px] w-[{each}px] h-[{each}px]");
            draw::icon(&format!("{id}-{i}"), launcher.app(app), &class, page);
        }
    });
}

/// How a pinned app or folder is drawn
#[derive(Clone, Copy)]
struct How {
    at: At,
    is_list: bool,
    icon: f64,
    /// The keyboard has got there.
    is_current: bool,
    /// What is held over it would become a folder with it.
    is_joined: bool,
    /// Everything has another size, so it is at its place at once.
    is_still: bool,
    /// The wallpaper is bright.
    is_dark: bool,
}

fn tile_part(launcher: &Launcher, id: String, tile: &Tile, area: [f64; 4], how: How) -> Part {
    let name: &str = match tile {
        Tile::App(app) => launcher.app(app).map_or("", |a| text(a, "name")),
        Tile::Folder { name, .. } => name,
    };
    Part::new("view", id, |id, page| {
        let is_marked = how.is_current || how.is_joined;
        let look = match (how.is_list, how.at) {
            (true, _) if is_marked => "skin-launcher-item skin-launcher-item-selected",
            (true, _) => "skin-launcher-item hover:bg-hover",
            (false, At::Menu) if is_marked => "rounded-xl bg-highlight",
            (false, At::Menu) => "rounded-xl hover:bg-hover",
            (false, At::Desktop) if is_marked => "rounded-xl bg-white/30",
            (false, At::Desktop) => "rounded-xl",
        };
        let inside = match how.is_list {
            true => "flex-row items-center gap-2 px-2",
            false => "flex-col items-center gap-1.5 pt-[10px]",
        };
        let moves = match how.is_still {
            true => "none".to_owned(),
            false => format!("start {YIELDS}ms ease-out, top {YIELDS}ms ease-out"),
        };
        let [x, y, width, height] = area;
        let side = |name, value: f64| val(name, format!("{value:.1}"));
        let mut props = vec![
            val("class", format!("absolute overflow-clip {inside} {look}")),
            side("start", x),
            side("top", y),
            side("width", width),
            side("height", height),
            val("transition", moves),
        ];
        // With a controller, the ring is around this one.
        flag_if(&mut props, "focus-mark", how.is_current);
        page.put_with("view", id, &props, |page| {
            let scale = if how.is_joined && !how.is_list {
                "scale-[1.12]"
            } else {
                "scale-100"
            };
            let props = [
                val("class", format!("relative shrink-0 {scale}")),
                val("transition", "scale 150ms ease-out"),
            ];
            page.put_with("view", &format!("{id}-box"), &props, |page| {
                picture(launcher, &format!("{id}-icon"), tile, how.icon, page);
                let mut apps = tile.apps().iter().filter_map(|a| launcher.app(a));
                let app = apps.find(|a| draw::badge_of(Some(*a)).is_some());
                let place = "absolute top-[-2px] end-[-2px]";
                draw::badge(&format!("{id}-badge"), app, place, page);
            });
            let color = match how {
                How {
                    at: At::Desktop,
                    is_dark: true,
                    ..
                } => "text-zinc-900 font-medium",
                How {
                    at: At::Desktop, ..
                } => "skin-desktop-name",
                _ => "text-fg",
            };
            if how.is_list {
                let class = format!("flex-1 min-w-0 text-sm truncate {color}");
                page.text(&format!("{id}-name"), name, &class);
                if matches!(tile, Tile::Folder { .. }) {
                    more(id, page);
                }
                return;
            }
            let class = "w-full px-1 flex-row justify-center overflow-clip pointer-events-none";
            page.view(&format!("{id}-line"), class, |page| {
                let class = format!("text-xs text-center truncate {color}");
                page.text(&format!("{id}-name"), name, &class);
            });
        });
    })
}

/// The sign that there is more behind a row
pub fn more(id: &str, page: &mut Page) {
    let props = [
        val("name", "sf:chevron.right fd:go-next"),
        val("size", "12"),
    ];
    page.put("icon", &format!("{id}-more"), &props);
}

/// The way back from a folder, and its name, which one can change
fn head_part(at: At, name: &str) -> Part {
    Part::new("view", at.id("title"), |id, page| {
        let color = match at {
            At::Menu => "",
            At::Desktop => " bg-raised rounded-xl",
        };
        let class = format!("w-full max-w-[420px] flex-row items-center gap-2 p-2{color}");
        page.view(id, &class, |page| {
            let props = [
                val("icon", "sf:chevron.left fd:go-previous"),
                val("label", tr!("Back")),
                val("variant", "ghost"),
            ];
            page.put("button", &at.id("back"), &props);
            let props = [
                val("value", name),
                val("placeholder", tr!("Folder")),
                val("label", tr!("Name")),
                val("spelling", "off"),
                val("variant", "plain"),
                val("events", "input, change"),
                val("class", "flex-1 min-w-0 text-base font-semibold text-fg"),
            ];
            page.put("text-field", &at.id("name"), &props);
        });
    })
}

impl Launcher {
    /// How much others take at an edge of our screen, with the dock
    pub(super) fn taken(&self, side: Side) -> f64 {
        let is_here = |r: &&crate::Object| {
            let screen = text(r, "screen");
            let is_main = screen.is_empty() && self.has_main();
            !crate::is(r, "dock") && (is_main || self.place.on.has(screen))
        };
        let others = self.tree.objects_of_type("reserve").into_iter();
        let others = others.filter(is_here);
        let others = others.filter_map(|r| text(r, side.name()).parse().ok());
        let own = match side == self.place.side {
            true if self.place.has_icons => self.icons_take(),
            true if !self.place.hides => self.place.space(),
            _ => 0.0,
        };
        others.fold(own, f64::max)
    }

    /// The pinned apps in the view that `board` has made
    fn draw_board(&mut self, at: At, page: &mut Page) {
        let grid = self.grid_of(at);
        let (pages, gap) = self.arranged_pins(at);
        let is_paged = grid.rows.is_some();
        let folder = self.open_pins(at).map(|(name, _)| name);
        let current = self.start.cursor.filter(|_| at == At::Menu);
        let is_dark = at == At::Desktop && self.is_wallpaper_bright();
        let board = self.start.board_mut(at);
        if folder.is_none() {
            // It may be gone.
            board.folder = None;
        }
        if gap.is_none() {
            board.page = board.page.min(pages.len().saturating_sub(1));
        }
        let shown = board.page;
        let joins = board.carried().and_then(|c| c.joins.clone());
        let carried = board.carried().map(|c| c.tile.key().to_owned());
        let is_naming = std::mem::take(&mut board.is_naming);
        let mut drawn = std::mem::take(&mut board.drawn);
        let is_still = drawn.size.replace(grid.cell) != Some(grid.cell);
        let width = board.size.map_or(self.width, |(width, _)| width);

        let mut tiles = Vec::new();
        for (number, all) in pages.iter().enumerate() {
            for (i, tile) in all.iter().enumerate() {
                if carried.as_deref() == Some(tile.key()) {
                    continue;
                }
                let (x, y) = grid.place(i);
                let x = x + number as f64 * width;
                let how = How {
                    at,
                    is_list: grid.is_list,
                    icon: grid.icon,
                    is_current: number == shown && current == Some(super::Cursor::Main(i)),
                    is_joined: joins.as_deref() == Some(tile.key()),
                    is_still,
                    is_dark,
                };
                let id = self.pin_view(at, tile);
                let area = [x, y, grid.cell.0, grid.cell.1];
                tiles.push(tile_part(self, id, tile, area, how));
            }
        }
        let count = pages.iter().map(Vec::len).sum::<usize>();
        let mut head = Vec::new();
        if let Some(name) = &folder {
            head.push(head_part(at, name));
        } else if count == 0 && at == At::Menu {
            head.push(Part::new("view", at.id("none"), |id, page| {
                page.view(id, "w-full p-6 flex-row justify-center", |page| {
                    let class = "text-sm text-fg-muted";
                    page.text(&format!("{id}-text"), tr!("No pinned apps"), class);
                });
            }));
        }
        drawn.head.update(&at.id("head"), head, page);
        drawn.tiles.update(&at.id("all"), tiles, page);

        let sent = match is_paged {
            false => vec![val("height", format!("{:.0}", grid.height(count)))],
            true => vec![
                // Not -0, which is written like that
                val(
                    "translate-start",
                    format!("{:.1}", 0.0 - shown as f64 * width),
                ),
                val("transition", format!("translate-start {}", FIRM.name())),
            ],
        };
        if drawn.sent != sent {
            let id = if is_paged {
                at.id("all")
            } else {
                at.view().to_owned()
            };
            page.patch("view", &id, &sent);
            drawn.sent = sent;
        }
        if is_paged {
            // One page needs none.
            let many = if pages.len() > 1 { pages.len() } else { 0 };
            let color = match (at, is_dark) {
                (At::Menu, _) => "fg",
                (At::Desktop, true) => "black",
                (At::Desktop, false) => "white",
            };
            let dots = (0..many).map(|i| {
                let look = if i == shown { "" } else { "/40" };
                Part::new("view", at.id(&format!("dot-{i}")), |id, page| {
                    let class = format!(
                        "w-[8px] h-[8px] rounded-full rounded-always bg-{color}{look} \
                         pointer-events-auto"
                    );
                    page.put("view", id, &[val("class", class), val("events", "click")]);
                })
            });
            drawn.dots.update(&at.id("dots"), dots.collect(), page);
        }
        if is_naming && folder.is_some() {
            page.focus(&at.id("name"), "");
        }
        self.start.board_mut(at).drawn = drawn;
    }

    /// All that can be different in the menu while it is open
    pub fn draw_start(&mut self, found: &[Found], page: &mut Page) {
        let style = self.start.style;
        let has_query = !self.query.trim().is_empty();
        let is_all = self.start.is_all && style != Style::List;
        let chosen = self.cursor_row();
        let chosen = chosen.as_deref();

        let outside = match (has_query, style) {
            (false, _) => "hidden",
            (true, Style::List) => "w-full h-[340px] shrink min-h-0",
            (true, Style::FullScreen) => "w-full max-w-[640px] self-center flex-1 min-h-0",
            (true, _) => "w-full flex-1 min-h-0",
        };
        page.patch_scroll("results", outside, "flex-col px-3 py-1");
        // Text can't be hidden, but what it is in can.
        let shown = if has_query && found.is_empty() {
            "flex"
        } else {
            "hidden"
        };
        page.patch_with("view", "results", |page| {
            let class = format!("w-full p-6 {shown} flex-row justify-center");
            page.view("nothing", &class, |page| {
                page.text("nothing-text", tr!("No results"), "text-sm text-fg-muted");
            });
        });
        let results = draw::results(self, found);
        self.results.update("results", results, page);

        let is_shown = !has_query && !is_all;
        let (outside, inside) = match style {
            Style::Menu => ("w-full flex-1 min-h-0", "flex-col px-3 pb-3"),
            Style::List => ("w-full shrink min-h-0", "flex-col p-2 pb-0"),
            Style::TwoColumns => ("w-full flex-1 min-h-0", "flex-col p-2"),
            Style::FullScreen => ("w-full flex-1 min-h-0 flex-col", ""),
        };
        let outside = if is_shown { outside } else { "hidden" };
        match style {
            Style::FullScreen => page.patch("view", "pins-area", &[val("class", outside)]),
            _ => page.patch_scroll("pins-area", outside, inside),
        }
        self.draw_board(At::Menu, page);

        if style != Style::List {
            self.draw_all(is_all && !has_query, page);
            let has_folder = self.start.menu.folder.is_some();
            self.draw_often(is_shown && !has_folder, page);
        }
        if matches!(style, Style::Menu | Style::TwoColumns) {
            let side = draw::side(self, chosen);
            self.side.update("side", side, page);
        }
        if matches!(style, Style::List | Style::TwoColumns) {
            let class = match has_query {
                true => "hidden",
                false => "w-full shrink-0 flex-col px-2 pb-2",
            };
            page.patch("view", "rows", &[val("class", class)]);
            let rows = row_parts(self, chosen);
            self.start.rows.update("rows", rows, page);
        }
        if style == Style::FullScreen {
            let show = if is_all { "all" } else { "pinned" };
            page.patch("segmented", "show", &[val("value", show)]);
        }
    }

    /// All apps, if they are shown
    fn draw_all(&mut self, is_shown: bool, page: &mut Page) {
        let class = match is_shown {
            true => "w-full flex-1 min-h-0 flex-col",
            false => "hidden",
        };
        page.patch("view", "start-all", &[val("class", class)]);
        let has_list = self.start.has_list();
        page.patch("list-view", "list", &list_props(self, !has_list));
        let lines = line_parts(self);
        self.start.lines.update_in("list-view", "list", lines, page);
        if self.start.style == Style::TwoColumns {
            return;
        }
        let count = self.shown_apps().len();
        let props = draw::grid_props(count, has_list);
        page.patch("grid-view", "grid", &props);
        // Those in the list have views with the same names.
        let apps = if has_list {
            Vec::new()
        } else {
            draw::grid(self)
        };
        self.grid.update_in("grid-view", "grid", apps, page);
        let class = match is_shown {
            true => "shrink-0 flex-row",
            false => "hidden",
        };
        page.patch("view", "start-views", &[val("class", class)]);
        let views = view_parts(self);
        self.start
            .views
            .update_in("button-group", "views", views, page);
    }

    /// What is used the most: above all apps, or below those that are pinned if there are two columns
    fn draw_often(&mut self, has_pins: bool, page: &mut Page) {
        let is_column = self.start.style == Style::TwoColumns;
        let is_first = self.kind == 0 && self.query.trim().is_empty() && !has_pins;
        let is_shown = match is_column {
            true => has_pins,
            false => is_first && self.start.is_all,
        };
        let class = match (is_shown && !self.often().is_empty(), is_column) {
            (false, _) => "hidden",
            (true, true) => "w-full shrink-0 flex-col pt-1 mt-1 border-t border-line-faint",
            (true, false) => "w-full shrink-0 flex-row px-3 pb-2 mb-2 border-b border-line-faint",
        };
        page.patch("view", "often", &[val("class", class)]);
        let often = match is_column {
            true => self.often_rows(),
            false => draw::often(self),
        };
        self.often.update("often", often, page);
    }

    fn often_rows(&self) -> Vec<Part> {
        let chosen = self.cursor_row();
        let apps = self.often().into_iter();
        let parts = apps.map(|app| {
            let id = format!("often-{}", local(&app.id));
            let look = Row {
                is_chosen: chosen.as_deref() == Some(&*id),
                has_more: false,
                longest: 28,
            };
            Part::new("view", id, |id, page| {
                let icon = |page: &mut Page| {
                    let class = "w-6 h-6 shrink-0 pointer-events-none";
                    draw::icon(&format!("{id}-icon"), Some(app), class, page);
                };
                draw::row(id, text(app, "name"), look, icon, page);
            })
        });
        parts.collect()
    }

    // -- The desktop ------------------------------------------------------------------------------

    /// The pinned apps on the desktop, behind all windows, or nothing if nobody wants them there
    pub fn draw_desktop(&mut self, page: &mut Page) {
        if !self.covers_desktop() {
            return self.leave_desktop(page);
        }
        let [top, right, bottom, left] =
            [Side::Top, Side::Right, Side::Bottom, Side::Left].map(|side| self.taken(side) + 12.0);
        let class = format!(
            "absolute dir-auto left-[{left}px] right-[{right}px] top-[{top}px] bottom-[{bottom}px] flex-col \
             items-center"
        );
        let mut props = vec![val("order", ORDER), val("class", class)];
        // With a phone next to them, the main screen may be that.
        props.extend(self.asked_here());
        let mut own = Page::new(());
        own.put("view", "desk-around", &props);
        // It is only text, and always valid.
        let new = String::from_utf8_lossy(&own.commands).into_owned();
        if self.start.sent != new {
            let is_there = !self.start.sent.is_empty();
            page.commands.extend(new.bytes());
            self.start.sent = new;
            if !is_there {
                page.patch_with("view", "desk-around", |page| {
                    board(At::Desktop, true, page);
                });
            }
        }
        self.draw_board(At::Desktop, page);
    }

    pub fn leave_desktop(&mut self, page: &mut Page) {
        if !self.start.sent.is_empty() {
            page.remove("view", "desk-around");
            self.start.sent.clear();
            *self.start.board_mut(At::Desktop) = super::Board::default();
        }
    }
}

/// The panel that all but the full screen are in, with where it comes from. See `draw::screen`.
pub fn panel_class(launcher: &Launcher) -> String {
    format!("{} dir-auto flex-col {PANEL}", size(launcher).1)
}

/// What had the focus has it again afterwards.
pub fn around(launcher: &Launcher) -> Vec<Prop> {
    let mut props = vec![
        launcher.panel_order(),
        val("events", "pointerdown, keydown"),
        flag("focus-over"),
    ];
    props.extend(launcher.place.on.prop());
    props
}
