//! What the home screen looks like.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::motion::{FIRM, SOFT};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::tr;

use super::pages::{self, DOTS, ICON, IN_FOLDER, Layout, TITLE, Tile};
use super::{Home, LANDS, NAME, ORDER, PULLS, Pages, VIEW, Way};
use crate::place::Area;
use crate::{Item, Launcher, Object, draw, is, local, text};

/// In front of the icons, but behind all windows, too
const SEARCH_ORDER: &str = "-790";

const ALL: &str = "absolute left-0 top-0 w-full h-full";
/// The icons fill their places in a page, so they are what the finger is on.
const STILL: &str = "pointer-events-none";

/// How many apps are suggested before anyone has typed something
const SUGGESTED: usize = 4;

/// What there is of it now
#[derive(Default)]
pub struct Drawn {
    icons: Parts,
    dock: Parts,
    dots: Parts,
    /// The folder that is open, and what is moved
    over: Parts,
    /// Patches that are only sent if they change
    sent: BTreeMap<&'static str, Vec<Prop>>,
    /// Where windows and apps go, by the names of these objects
    places: BTreeMap<String, Vec<Prop>>,
    size: (f64, f64),
}

impl Drawn {
    fn patch(&mut self, kind: &str, id: &'static str, props: Vec<Prop>, page: &mut Page) {
        if self.sent.get(id) != Some(&props) {
            page.patch(kind, id, &props);
            self.sent.insert(id, props);
        }
    }

    /// The window daemon has to know that there are no icons any more.
    pub fn leave(&mut self, page: &mut Page) {
        for name in self.places.keys() {
            page.remove("dock-place", name);
        }
        self.places.clear();
    }
}

/// Everything that is always there
fn frame(page: &mut Page) {
    let props = [
        val("order", ORDER),
        val("class", format!("{ALL} dir-auto overflow-hidden")),
        val("events", "resize, pointerdown, scroll"),
        val("touch-action", "none"),
    ];
    let inside = format!("{ALL} {STILL}");
    page.put_with("view", VIEW, &props, |page| {
        page.view("home-all", &inside, |page| {
            page.view("home-pages", &inside, |_| ());
            page.view("home-dots", "hidden", |_| ());
            page.put("layer", "home-tray", &[val("class", "hidden")]);
            page.view("home-docked", &inside, |_| ());
        });
        page.view("home-over", ALL, |_| ());
    });
}

fn at([x, y, width, height]: Area) -> [Prop; 4] {
    let side = |name, value: f64| val(name, format!("{value:.1}"));
    [
        side("start", x),
        side("top", y),
        side("width", width),
        side("height", height),
    ]
}

/// How one of them is drawn
#[derive(Clone, Copy, Default)]
struct How {
    /// It isn't in a row with a name below it.
    is_bare: bool,
    is_pressed: bool,
    /// Something is held over it, and would become a folder with it.
    is_joined: bool,
    /// The screen has another size, so everything is at its place at once.
    is_still: bool,
    /// Names are on the wallpaper, which is bright.
    is_dark: bool,
    /// They are on a panel, which has the colors of the theme.
    is_on_panel: bool,
    /// Something is on top of it, so nobody gets to it with keys or a controller.
    is_below: bool,
}

/// What is in an icon: that of an app, or small ones of those in a folder
fn picture(launcher: &Launcher, id: &str, tile: &Tile, page: &mut Page) {
    let icon = |id: &str, app: &str, class: &str, page: &mut Page| {
        draw::icon(id, launcher.app(app), class, page);
    };
    let apps = match tile {
        Tile::App(app) => {
            let is_starting = launcher.app(app).is_some_and(|a| is(a, "starting"));
            let look = if is_starting { 40 } else { 100 };
            let class = format!(
                "w-[{ICON}px] h-[{ICON}px] rounded-2xl transition-opacity duration-500 opacity-{look}"
            );
            return icon(&format!("{id}-icon"), app, &class, page);
        }
        Tile::Folder { apps, .. } => apps,
    };
    let class = format!("relative w-[{ICON}px] h-[{ICON}px] rounded-2xl bg-white/30");
    page.view(&format!("{id}-icon"), &class, |page| {
        for (i, app) in apps.iter().take(9).enumerate() {
            let [left, top] = [i % 3, i / 3].map(|n| 7 + 16 * n);
            let class = format!("absolute start-[{left}px] top-[{top}px] w-[14px] h-[14px]");
            icon(&format!("{id}-icon-{i}"), app, &class, page);
        }
    });
}

/// The number at the corner of the icon. A folder has that of an app in it.
fn badge(launcher: &Launcher, id: &str, tile: &Tile, page: &mut Page) {
    let mut apps = tile.apps().iter().filter_map(|a| launcher.app(a));
    let app = apps.find(|a| draw::badge_of(Some(a)).is_some());
    let place = "absolute top-[-4px] end-[-4px]";
    draw::badge(&format!("{id}-badge"), app, place, page);
}

fn name_of<'a>(launcher: &'a Launcher, tile: &'a Tile) -> &'a str {
    match tile {
        Tile::App(app) => launcher.app(app).map_or("", |a| text(a, "name")),
        Tile::Folder { name, .. } => name,
    }
}

/// An icon with its name. `area` is all of that.
fn tile(launcher: &Launcher, id: String, tile: &Tile, area: Area, how: How) -> Part {
    let name = name_of(launcher, tile);
    Part::new("view", id, |id, page| {
        let above = if how.is_bare {
            0.0
        } else {
            pages::icon_in((0.0, 0.0), 0.0)[1]
        };
        let class = format!("absolute flex-col items-center gap-1.5 pt-[{above}px] {STILL}");
        let mut props = vec![val("class", class)];
        props.extend(at(area));
        let moves = match how.is_still {
            true => "none",
            false => "left 220ms ease-out, top 220ms ease-out",
        };
        props.push(val("transition", moves));
        // What is seen of it has the focus, not all of its place. Fingers are for the whole screen, so this is only for whoever
        // has none there.
        let round = if how.is_bare {
            "rounded-2xl"
        } else {
            "w-full rounded-lg"
        };
        let class = format!("flex-col items-center gap-1.5 {round} {STILL}");
        let mut seen = vec![val("class", class)];
        if !how.is_below {
            seen.extend([
                val("events", "click, focus, keydown"),
                val("focusable", "controls"),
            ]);
        }
        let around = |page: &mut Page, inside: &mut dyn FnMut(&mut Page)| {
            page.put_with("view", id, &props, |page| {
                page.put_with("view", &format!("{id}-seen"), &seen, |page| inside(page));
            });
        };
        around(page, &mut |page| {
            let scale = match how {
                How {
                    is_joined: true, ..
                } => "scale-[1.15]",
                How {
                    is_pressed: true, ..
                } => "scale-[0.93] opacity-80",
                _ => "scale-100 opacity-100",
            };
            let class = format!("relative shrink-0 {scale}");
            let moves = "scale 150ms ease-out, opacity 150ms ease-out";
            let props = [val("class", class), val("transition", moves)];
            page.put_with("view", &format!("{id}-box"), &props, |page| {
                if how.is_joined && matches!(tile, Tile::App(_)) {
                    let class =
                        "absolute left-[-6px] top-[-6px] w-[72px] h-[72px] rounded-3xl bg-white/30";
                    page.view(&format!("{id}-ring"), class, |_| ());
                }
                picture(launcher, id, tile, page);
                badge(launcher, id, tile, page);
            });
            if how.is_bare {
                return;
            }
            let color = match how {
                How {
                    is_on_panel: true, ..
                } => "text-fg",
                How { is_dark: true, .. } => "text-zinc-900 font-medium",
                _ => "skin-desktop-name",
            };
            let class = "w-full px-1 flex-row justify-center overflow-clip";
            page.view(&format!("{id}-line"), class, |page| {
                let class = format!("text-[12px] text-center truncate {color}");
                page.text(&format!("{id}-name"), name, &class);
            });
        });
    })
}

impl Home {
    /// How the pages move to where they are now
    fn moves(&self, is_still: bool) -> String {
        match self.slide {
            _ if is_still || self.is_dragged() => "none".to_owned(),
            Some(slide) => format!(
                "translate-start {} velocity({:.3})",
                SOFT.name(),
                slide.speed
            ),
            None => format!("translate-start {}", FIRM.name()),
        }
    }
}

impl Launcher {
    /// What people have opened or moved may not be there any more.
    fn tidy_home(&mut self) {
        let (pages, _) = self.arranged();
        // While something is moved, there may be a new page for it.
        if self.home.carried.is_none() {
            self.home.page = self.home.page.min(pages.len().saturating_sub(1));
        }
        if self.home.folder.is_some() && self.open_folder(&pages).is_none() {
            self.home.folder = None;
        }
    }

    /// Text on the wallpaper has to be dark there.
    pub fn is_wallpaper_bright(&self) -> bool {
        let pictures = self.tree.objects_of_type("desktop-picture");
        let is_here = |p: &&&crate::Object| self.place.on.has(text(p, "screen"));
        // Without a screen, it is that of the main one.
        let of_main = || pictures.iter().find(|p| text(p, "screen").is_empty());
        let picture = pictures.iter().find(is_here).or_else(of_main);
        picture.is_some_and(|p| text(p, "names") == "dark")
    }

    pub fn draw_home(&mut self) {
        let mut page = Page::new(());
        if !std::mem::replace(&mut self.home.is_drawn, true) {
            frame(&mut page);
        }
        self.place_home(&mut page);
        self.tidy_home();
        let items = self.items();
        let mut drawn = std::mem::take(&mut self.home.drawn);
        let layout = self.layout();
        let is_still = drawn.size != (self.width, self.height);
        drawn.size = (self.width, self.height);
        let (pages, dock) = self.arranged();

        self.draw_ground(&layout, pages.len(), is_still, &mut drawn, &mut page);
        let icons = self.page_parts(&pages, &layout, is_still);
        drawn.icons.update("home-pages", icons, &mut page);
        let docked = self.dock_parts(&dock, &layout, is_still);
        drawn.dock.update("home-docked", docked, &mut page);
        let mut over = Vec::new();
        over.extend(self.open_folder_part(&pages, &layout));
        over.extend(self.carried_part());
        drawn.over.update("home-over", over, &mut page);

        self.tell_places(&items, &mut drawn, &mut page);
        self.home.drawn = drawn;
        if self.own.is_none() {
            self.tell_kept(&items, &mut page);
        }
        if std::mem::take(&mut self.home.is_naming) && self.home.folder.is_some() {
            page.focus(NAME, "");
        }
        if self.is_open {
            self.draw_search(&mut page);
        }
        page.send(&self.out);
    }

    /// Everything but the icons: where the pages are, the dots and the dock
    fn draw_ground(
        &self,
        layout: &Layout,
        count: usize,
        is_still: bool,
        drawn: &mut Drawn,
        page: &mut Page,
    ) {
        let home = &self.home;
        // They go along a bit with whoever pulls them down, and back.
        let pulled = home.pulled();
        let moves = match pulled > 0.0 {
            true => "none".to_owned(),
            false => format!("translate-y {}, opacity 200ms ease-out", FIRM.name()),
        };
        let shown = if self.is_open {
            0.0
        } else {
            1.0 - pulled / PULLS / 2.0
        };
        let all = vec![
            val("translate-y", format!("{pulled:.1}")),
            val("opacity", format!("{shown:.2}")),
            val("transition", moves),
        ];
        drawn.patch("view", "home-all", all, page);

        let x = home.dragged(count) - home.page as f64 * self.width;
        // Not -0, which is written like that
        let x = if x.abs() < 0.05 { 0.0 } else { x };
        let row = vec![
            val("translate-start", format!("{x:.1}")),
            val("transition", home.moves(is_still)),
        ];
        drawn.patch("view", "home-pages", row, page);

        let (left, width) = match layout.pages {
            (0.0, _) => ("left-0".to_owned(), "w-full".to_owned()),
            (left, width) => (format!("start-[{left}px]"), format!("w-[{width}px]")),
        };
        let class = format!(
            "absolute {left} top-[{}px] {width} h-[{DOTS}px] flex-row items-center justify-center \
             gap-[9px] {STILL}",
            layout.dots
        );
        drawn.patch("view", "home-dots", vec![val("class", class)], page);
        let color = if self.is_wallpaper_bright() {
            "black"
        } else {
            "white"
        };
        // One page needs none.
        let count = if count > 1 {
            count.max(home.page + 1)
        } else {
            0
        };
        let dots = (0..count).map(|i| {
            let look = if i == home.page { "" } else { "/40" };
            let class = format!("w-[7px] h-[7px] rounded-full rounded-always bg-{color}{look}");
            Part::new("view", format!("home-dot-{i}"), |id, page| {
                page.view(id, &class, |_| ());
            })
        });
        drawn.dots.update("home-dots", dots.collect(), page);

        let class = format!("absolute rounded-3xl skin-dock {STILL}");
        let mut tray = vec![val("class", class)];
        tray.extend(at(layout.dock));
        drawn.patch("layer", "home-tray", tray, page);
    }

    /// Whether a finger is on it, and hasn't gone away
    fn is_pressed(&self, tile: &Tile) -> bool {
        let press = self.home.press.as_ref();
        let press = press.filter(|p| matches!(p.way, Way::Open | Way::Held));
        press.is_some_and(|p| p.on.as_ref().is_some_and(|s| s.tile == *tile))
    }

    /// The search, or a folder that is open
    fn has_something_over(&self) -> bool {
        self.is_open || self.home.folder.is_some()
    }

    /// It is with the finger, or still on its way.
    fn is_in_motion(&self, tile: &Tile) -> bool {
        let home = &self.home;
        let landing = home.landing.as_ref().filter(|l| l.is_hidden);
        let is_carried = home
            .carried
            .as_ref()
            .is_some_and(|c| c.tile.key() == tile.key());
        is_carried || landing.is_some_and(|l| l.tile.key() == tile.key())
    }

    fn page_parts(&mut self, pages: &Pages, layout: &Layout, is_still: bool) -> Vec<Part> {
        let is_dark = self.is_wallpaper_bright();
        let mut parts = Vec::new();
        for (number, tiles) in pages.iter().enumerate() {
            for (i, each) in tiles.iter().enumerate() {
                if self.is_in_motion(each) {
                    continue;
                }
                let kind = match each {
                    Tile::App(_) => "app",
                    Tile::Folder { .. } => "folder",
                };
                let id = format!("home-{kind}-{}", self.number(each.key()));
                let (x, y) = layout.place(i);
                let x = x + number as f64 * self.width;
                let carried = self.home.carried.as_ref();
                let joins = carried.and_then(|c| c.joins.as_deref());
                let how = How {
                    is_pressed: self.is_pressed(each),
                    is_joined: joins == Some(each.key()),
                    is_still,
                    is_dark,
                    is_below: self.has_something_over(),
                    ..How::default()
                };
                let area = [x, y, layout.cell.0, layout.cell.1];
                parts.push(tile(self, id, each, area, how));
            }
        }
        parts
    }

    fn dock_parts(&mut self, dock: &[String], layout: &Layout, is_still: bool) -> Vec<Part> {
        let mut parts = Vec::new();
        for (i, app) in dock.iter().enumerate() {
            let each = Tile::App(app.clone());
            if self.is_in_motion(&each) {
                continue;
            }
            let id = format!("home-dock-{}", self.number(app));
            let how = How {
                is_bare: true,
                is_below: self.has_something_over(),
                is_pressed: self.is_pressed(&each),
                is_still,
                ..How::default()
            };
            parts.push(tile(self, id, &each, layout.in_dock(i, dock.len()), how));
        }
        parts
    }

    /// The folder that is open: its name, which one can change, and its apps
    fn open_folder_part(&mut self, pages: &Pages, layout: &Layout) -> Option<Part> {
        let (name, apps) = self.open_folder(pages)?;
        let [left, top, width, height] = layout.folder(apps.len());
        let mut tiles = Vec::new();
        for (i, app) in apps.iter().enumerate().take(IN_FOLDER) {
            let each = Tile::App(app.clone());
            let id = format!("home-in-{}", self.number(app));
            let [x, y, w, h] = layout.in_folder(i, apps.len());
            let how = How {
                is_pressed: self.is_pressed(&each),
                is_on_panel: true,
                ..How::default()
            };
            tiles.push(tile(self, id, &each, [x - left, y - top, w, h], how));
        }
        Some(Part::new("view", "home-folder", |id, page| {
            let fades = [
                val("enter", "opacity-0"),
                val("exit", "opacity-0"),
                val("transition", "opacity 180ms ease-out"),
            ];
            let mut props = vec![val("class", format!("{ALL} bg-black/40"))];
            props.extend(fades);
            page.put_with("view", id, &props, |page| {
                let mut props = vec![
                    val("value", name.as_str()),
                    val("placeholder", tr!("Folder")),
                    val("label", tr!("Name")),
                    val("spelling", "off"),
                    val("variant", "plain"),
                    val("events", "input, change"),
                    val(
                        "class",
                        "absolute text-center text-xl font-semibold text-white",
                    ),
                ];
                props.extend(at([left, top - TITLE, width, TITLE - 12.0]));
                page.put("text-field", NAME, &props);
                let mut props = vec![
                    val(
                        "class",
                        format!("absolute rounded-3xl skin-launcher {STILL}"),
                    ),
                    val("enter", "scale-[0.8]"),
                    val("transition", format!("scale {}", FIRM.name())),
                ];
                props.extend(at([left, top, width, height]));
                page.put_with("view", "home-folder-in", &props, |page| {
                    tiles.into_iter().for_each(|t| t.draw(page));
                });
            });
        }))
    }

    /// What is below the finger, or on the way to its place
    fn carried_part(&self) -> Option<Part> {
        let home = &self.home;
        let (what, area, look, moves) = match (&home.carried, &home.press, &home.landing) {
            (Some(carried), Some(press), _) => {
                let middle = self.carried_middle(press.at);
                let area = [middle.x - ICON / 2.0, middle.y - ICON / 2.0, ICON, ICON];
                let moves = "scale 150ms ease-out".to_owned();
                (&carried.tile, area, "scale-[1.12] opacity-90", moves)
            }
            (_, _, Some(landing)) => {
                let moves = ["start", "top", "scale", "opacity"];
                let moves = moves.map(|name| format!("{name} {LANDS}ms ease-out"));
                let look = match landing.is_hidden {
                    true => "scale-100 opacity-100",
                    // Into its folder
                    false => "scale-[0.25] opacity-0",
                };
                (&landing.tile, landing.at, look, moves.join(", "))
            }
            _ => return None,
        };
        Some(Part::new("view", "home-carried", |id, page| {
            let mut props = vec![
                val("class", format!("absolute {look} {STILL}")),
                val("enter", "scale-100"),
                val("transition", moves),
            ];
            props.extend(at(area));
            page.put_with("view", id, &props, |page| picture(self, id, what, page));
        }))
    }

    // -- For the window daemon ------------------------------------------------------------------

    /// Say where windows go, and where apps are that have none yet. An icon that one can't see has no place.
    fn tell_places(&mut self, items: &[Item], drawn: &mut Drawn, page: &mut Page) {
        let mut places = BTreeMap::new();
        // They would go somewhere else a moment later.
        let is_moving = self.home.carried.is_some() || self.home.press.is_some();
        if is_moving && !drawn.places.is_empty() {
            return;
        }
        let (x, y) = self.place.on.corner;
        let place = |area: Area, of: Prop| {
            let side = |name, value: f64| val(name, format!("{value:.1}"));
            let [left, top, width, height] = area;
            vec![
                of,
                side("x", left + x),
                side("y", top + y),
                side("width", width),
                side("height", height),
            ]
        };
        let apps = self.apps().into_iter().map(|a| a.id.clone());
        let apps: Vec<String> = apps.collect();
        for id in apps {
            if let Some(area) = self.home_icon(local(&id)) {
                let number = self.number(local(&id));
                places.insert(
                    format!("home-place-{number}"),
                    place(self.seen_at_home(area), val("app", id)),
                );
            }
        }
        for item in items {
            let Some(area) = self.home_icon(&item.app) else {
                continue;
            };
            for id in &item.windows {
                if let Some(window) = self.tree.get(id).map(|w| text(w, "window").to_owned()) {
                    let number = self.number(id);
                    places.insert(
                        format!("spot-{number}"),
                        place(self.seen_at_home(area), val("window", window)),
                    );
                }
            }
        }
        for (name, props) in &places {
            if drawn.places.get(name) != Some(props) {
                page.put("dock-place", name, props);
            }
        }
        for name in drawn.places.keys().filter(|n| !places.contains_key(*n)) {
            page.remove("dock-place", name);
        }
        drawn.places = places;
    }

    // -- Searching ------------------------------------------------------------------------------

    /// The field, and what was found, on all of the screen
    pub fn home_search(&self, page: &mut Page) {
        let mut props = vec![
            val("order", SEARCH_ORDER),
            val("class", format!("{ALL} dir-auto")),
            val("events", "pointerdown, keydown"),
            flag("focus-over"),
            val("enter", "opacity-0"),
            val("exit", "opacity-0"),
            val("transition", "opacity 180ms ease-out"),
        ];
        props.extend(self.place.on.prop());
        page.put_with("view", "screen", &props, |page| {
            let class = format!("{ALL} bg-surface/70 backdrop-blur-[24px]");
            page.put_with("layer", "search-glass", &[val("class", class)], |page| {
                page.put_with("view", "search-in", &[self.search_in()], |page| {
                    let class = "w-full shrink-0 flex-row items-center gap-2 p-3";
                    page.view("search-top", class, |page| {
                        let props = [
                            val("placeholder", tr!("Search")),
                            val("purpose", "search"),
                            val("spelling", "off"),
                            val("events", "input"),
                            val("class", "flex-1 min-w-0"),
                        ];
                        page.put("text-field", "query", &props);
                        let props = [val("label", tr!("Cancel")), val("variant", "ghost")];
                        page.put("button", "search-cancel", &props);
                    });
                    page.scroll("results", "hidden", "", |_| ());
                    page.view("often", "hidden", |_| ());
                });
            });
        });
    }

    fn search_in(&self) -> Prop {
        let [top, bottom, left, right] =
            ["top", "bottom", "left", "right"].map(|side| self.reserved(side));
        let mut class = format!("w-full h-full flex-col pt-[{top}px] pb-[{bottom}px]");
        // A camera, if the phone is on its side
        if left > 0.0 || right > 0.0 {
            class += &format!(" pl-[{left}px] pr-[{right}px]");
        }
        val("class", class)
    }

    fn draw_search(&mut self, page: &mut Page) {
        let found = self.found();
        self.current = self.current.min(found.len().saturating_sub(1));
        // The keyboard comes only after the field.
        page.patch("view", "search-in", &[self.search_in()]);
        let has_query = !self.query.trim().is_empty();
        let class = if has_query {
            "w-full flex-1 min-h-0"
        } else {
            "hidden"
        };
        page.patch_scroll("results", class, "flex-col px-3 pb-3");
        let mut often = self.often();
        often.truncate(SUGGESTED);
        let class = match has_query || often.is_empty() {
            true => "hidden",
            false => "w-full shrink-0 flex-row px-3",
        };
        page.patch("view", "often", &[val("class", class)]);
        let suggested = often.into_iter().map(suggestion).collect();
        let mut results = draw::results(self, &found);
        if has_query && found.is_empty() {
            results.push(Part::new("view", "nothing", |id, page| {
                page.view(id, "w-full p-6 flex-row justify-center", |page| {
                    page.text("nothing-text", tr!("No results"), "text-sm text-fg-muted");
                });
            }));
        }
        self.often.update("often", suggested, page);
        self.results.update("results", results, page);
    }
}

fn suggestion(app: &Object) -> Part {
    Part::new("view", format!("often-{}", local(&app.id)), |id, page| {
        let class = "w-1/4 h-24 rounded-xl";
        let props = [val("class", class), val("events", "click, pointerdown")];
        page.put_with("view", id, &props, |page| draw::cell(id, app, page));
    })
}
