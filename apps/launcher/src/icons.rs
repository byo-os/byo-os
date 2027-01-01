//! Minimized windows as icons on the desktop, instead of a dock or taskbar: the third thing that `style` can be. They
//! are in rows along the edge that a dock would be at, behind all windows. The first one is for all apps. See
//! `TASKBAR.md`.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts, cut};
use byo_kit::props::get;
use byo_kit::tr;

use crate::place::{Area, Side};
use crate::{Does, Launcher, Object, continuing, draw, is, text};

/// Behind windows, and in front of the wallpaper and its files, which are at -900
const ORDER: &str = "-800";
/// How large the place of an icon is, with its title below it
const CELL: (f64, f64) = (84.0, 76.0);
const PICTURE: f64 = 32.0;
/// Above the picture, and between it and the title
const ABOVE: f64 = 6.0;
/// Around all of them
const PAD: f64 = 6.0;
/// A title has two lines then, or a bit less.
const LONGEST: usize = 26;

/// The start of the IDs of their views, and the one for all apps
const START: &str = "icon-";
const ALL: &str = "icon-all";
/// The app that is on a phone, after all others
const CONTINUING: &str = "icon-continuing";

/// Two clicks, or one with a finger, as for files on the desktop
const EVENTS: &str = "click, dblclick, pointerdown";

#[derive(Default)]
pub struct Icons {
    /// Which `window-info` is where. Empty places are for the next ones, so that nothing moves if a window comes back.
    places: Vec<String>,
    /// The view of the one that was pressed last
    selected: Option<String>,
    /// The window that was active then, or since
    active: Option<String>,
    parts: Parts,
    /// The view that all are in, as it was sent. Empty if there is none.
    sent: String,
    rows: usize,
}

/// Where the icon with this number is in a space of this size, in rows along a side of it
fn place(index: usize, side: Side, (width, height): (f64, f64)) -> Area {
    let (each, across) = match side.is_level() {
        true => CELL,
        false => (CELL.1, CELL.0),
    };
    let count = in_row(side, (width, height));
    let (row, at) = (index / count, index % count);
    let along = PAD + at as f64 * each;
    let away = PAD + row as f64 * across;
    let (x, y) = match side {
        Side::Bottom => (along, height - away - CELL.1),
        Side::Top => (along, away),
        Side::Left => (away, along),
        Side::Right => (width - away - CELL.0, along),
    };
    [x, y, CELL.0, CELL.1]
}

fn in_row(side: Side, (width, height): (f64, f64)) -> usize {
    let (long, each) = match side.is_level() {
        true => (width, CELL.0),
        false => (height, CELL.1),
    };
    ((long - 2.0 * PAD) / each).floor().max(1.0) as usize
}

impl Icons {
    /// Give a place to each of these windows. Those that have one keep it.
    fn arrange(&mut self, windows: &[String]) {
        for place in &mut self.places {
            if !windows.contains(place) {
                place.clear();
            }
        }
        for window in windows {
            if self.places.contains(window) {
                continue;
            }
            match self.places.iter_mut().find(|p| p.is_empty()) {
                Some(free) => window.clone_into(free),
                None => self.places.push(window.clone()),
            }
        }
        while self.places.last().is_some_and(String::is_empty) {
            self.places.pop();
        }
    }

    /// Where a window is, or else where it will be. The first place is that of all apps.
    fn index(&self, window: &str) -> usize {
        let is_its = |p: &String| p == window;
        let own = self.places.iter().position(is_its);
        let free = || self.places.iter().position(String::is_empty);
        1 + own.or_else(free).unwrap_or(self.places.len())
    }

    #[cfg(test)]
    pub fn is_selected(&self, number: usize) -> bool {
        self.selected == Some(format!("{START}{number}"))
    }

    /// Something else is used now.
    pub fn deselect(&mut self) {
        self.selected = None;
    }
}

impl Launcher {
    /// The space that they are in, below the menu bar
    fn icon_space(&self) -> (f64, f64) {
        (self.width, (self.height - self.place.below).max(CELL.1))
    }

    /// Where the picture of a window is on the screen, or will be
    pub fn icon_area(&self, window: &str) -> Area {
        self.icon_picture(self.icons.index(window))
    }

    fn icon_picture(&self, index: usize) -> Area {
        let [x, y, width, _] = place(index, self.place.side, self.icon_space());
        let left = x + (width - PICTURE) / 2.0;
        [left, y + self.place.below + ABOVE, PICTURE, PICTURE]
    }

    /// Where the middle of the one for all apps is, along its side
    pub fn first_icon(&self) -> f64 {
        let [x, y, width, height] = self.icon_picture(0);
        match self.place.side.is_level() {
            true => x + width / 2.0,
            false => y + height / 2.0,
        }
    }

    /// How much space they take at their side, which files on the desktop leave free
    pub fn icons_take(&self) -> f64 {
        let across = if self.place.side.is_level() {
            CELL.1
        } else {
            CELL.0
        };
        let rows = self.icons.rows.max(1);
        let below = if self.place.side == Side::Top {
            self.place.below
        } else {
            0.0
        };
        below + PAD + rows as f64 * across
    }

    /// Returns whether it was handled, or nothing if it wasn't about any of them.
    pub fn icon_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        let name = view.strip_prefix(START)?;
        if !self.place.has_icons {
            return None;
        }
        let seat = get(props, "seat");
        let is_continuing = view == CONTINUING;
        let window = match name {
            "all" | continuing::VIEW => None,
            number => Some(self.numbers.get(number.parse::<usize>().ok()?)?.clone()),
        };
        let is_touch = get(props, "pointer-type") == Some("touch");
        match (kind, get(props, "button").unwrap_or("0")) {
            ("pointerdown", button) => {
                self.icons.selected = Some(view.to_owned());
                // Whoever uses these uses the desktop.
                self.ask_windows("deactivate", seat);
                if let Some(window) = window.filter(|_| button == "2") {
                    let all = [
                        (
                            Some(Does::Show(window.clone())),
                            tr!("Show").to_owned(),
                            false,
                        ),
                        (None, String::new(), false),
                        (
                            Some(Does::CloseWindow(window)),
                            tr!("Close").to_owned(),
                            false,
                        ),
                    ];
                    self.show_menu("", &all, &[val("at", view)], seat);
                }
            }
            ("dblclick", "0") if is_continuing => self.use_continuing(seat),
            ("click", "0") if is_continuing && is_touch => self.use_continuing(seat),
            ("dblclick", "0") => self.open_icon(window.as_ref(), seat),
            ("click", "0") if is_touch => self.open_icon(window.as_ref(), seat),
            ("click", _) => {}
            _ => return Some(false),
        }
        Some(true)
    }

    fn open_icon(&mut self, window: Option<&String>, seat: Option<&str>) {
        self.icons.deselect();
        match window {
            Some(window) => {
                self.open(false, seat);
                self.tell_window("activate", window, seat);
            }
            None => self.open(!self.is_open, seat),
        }
    }

    /// Give all minimized windows their places. This comes before anything is drawn.
    pub fn plan_icons(&mut self, minis: &[(usize, String)]) {
        if !self.place.has_icons {
            return;
        }
        let windows: Vec<String> = minis.iter().map(|(_, id)| id.clone()).collect();
        self.icons.arrange(&windows);
        let is_active = |w: &Object| is(w, "active") && !is(w, "minimized");
        let windows = self.tree.objects_of_type("window-info");
        let active = windows.into_iter().find(|w| is_active(w));
        let active = active.map(|w| w.id.clone());
        // The one that was active stays that for a moment after an icon was pressed.
        if active.is_some() && active != self.icons.active {
            self.icons.deselect();
        }
        self.icons.active = active;
        let count = self.icons.places.len() + 1 + usize::from(self.continuing().is_some());
        let rows = count.div_ceil(in_row(self.place.side, self.icon_space()));
        if std::mem::replace(&mut self.icons.rows, rows) != rows {
            self.reserve();
        }
    }

    pub fn draw_icons(&mut self, page: &mut Page) {
        let Launcher { place, icons, .. } = self;
        if !place.has_icons {
            if !icons.sent.is_empty() {
                page.remove("view", "icons");
                *icons = Icons::default();
            }
            return;
        }
        let below = place.below;
        let class = format!("absolute left-0 right-0 top-[{below}px] bottom-0 pointer-events-none");
        let mut props = vec![val("order", ORDER), val("class", class)];
        // On the only screen, there is nothing about it, so nothing has to be taken away either: this is no patch.
        props.extend(place.on.prop());
        let mut own = Page::new(());
        own.put("view", "icons", &props);
        // It is only text, and always valid.
        let new = String::from_utf8_lossy(&own.commands).into_owned();
        if icons.sent != new {
            page.commands.extend(new.bytes());
            icons.sent = new;
        }
        let parts = self.icon_parts();
        self.icons.parts.update("icons", parts, page);
    }

    fn icon_parts(&self) -> Vec<Part> {
        let all = self.icon_part(ALL, 0, tr!("All Apps"), self.is_open, |id, page| {
            let name = "fd:org.byo.Launcher sf:square.grid.3x3.fill";
            page.put("icon", id, &[val("name", name), val("size", "32")]);
        });
        let mut parts = vec![all];
        for (i, window) in self.icons.places.iter().enumerate() {
            let info = self.tree.get(window);
            let number = self.numbers.iter().position(|n| n == window);
            let Some((info, number)) = info.zip(number) else {
                continue;
            };
            let app = self.app_of(info);
            let with_icon = app.filter(|a| !text(a, "icon").is_empty());
            let pictured = with_icon.or(Some(info));
            let title = match text(info, "title") {
                "" => app.map_or("", |a| text(a, "name")),
                title => title,
            };
            let id = format!("{START}{number}");
            let wants_attention = is(info, "attention");
            parts.push(
                self.icon_part(&id, i + 1, title, wants_attention, |id, page| {
                    draw::icon(id, pictured, "w-8 h-8 shrink-0", page);
                }),
            );
        }
        if let Some(name) = self.continuing_name() {
            let at = self.icons.places.len() + 1;
            parts.push(self.icon_part(CONTINUING, at, &name, false, |id, page| {
                self.draw_continuing(id, 32.0, "", page);
            }));
        }
        parts
    }

    fn icon_part(
        &self,
        id: &str,
        index: usize,
        title: &str,
        is_lit: bool,
        picture: impl FnOnce(&str, &mut Page),
    ) -> Part {
        let is_selected = is_lit || self.icons.selected.as_deref() == Some(id);
        let [x, y, width, height] = place(index, self.place.side, self.icon_space());
        let look = |name: &str| match is_selected {
            true => format!("skin-desktop-icon{name} skin-desktop-icon{name}-selected"),
            false => format!("skin-desktop-icon{name}"),
        };
        Part::new("view", id, |id, page| {
            let class = format!(
                "absolute left-[{x}px] top-[{y}px] w-[{width}px] h-[{height}px] flex-col \
                 items-center justify-start pt-[{ABOVE}px] gap-[3px] pointer-events-auto {}",
                look("")
            );
            let props = [val("class", class), val("events", EVENTS)];
            page.put_with("view", id, &props, |page| {
                let class = "w-8 h-8 shrink-0 pointer-events-none";
                page.view(&format!("{id}-picture"), class, |page| {
                    picture(&format!("{id}-drawn"), page);
                });
                let class = format!(
                    "max-w-full min-h-0 px-[3px] overflow-hidden pointer-events-none {}",
                    look("-label")
                );
                page.view(&format!("{id}-label"), &class, |page| {
                    let class = format!("text-center break-words {}", look("-text"));
                    page.text(&format!("{id}-title"), &cut(title, LONGEST), &class);
                });
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_begin_at_the_edge() {
        let space = (300.0, 400.0);
        // Three of 84 fit into 288.
        assert_eq!(in_row(Side::Bottom, space), 3);
        assert_eq!(place(0, Side::Bottom, space), [6.0, 318.0, 84.0, 76.0]);
        assert_eq!(place(4, Side::Bottom, space), [90.0, 242.0, 84.0, 76.0]);
        assert_eq!(place(3, Side::Top, space), [6.0, 82.0, 84.0, 76.0]);
        assert_eq!(in_row(Side::Left, space), 5);
        assert_eq!(place(5, Side::Left, space), [90.0, 6.0, 84.0, 76.0]);
        assert_eq!(place(1, Side::Right, space), [210.0, 82.0, 84.0, 76.0]);
        assert_eq!(in_row(Side::Bottom, (10.0, 10.0)), 1);
    }

    #[test]
    fn they_stay_where_they_are() {
        let all = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        let mut icons = Icons::default();
        icons.arrange(&all(&["a", "b", "c"]));
        assert_eq!(icons.index("c"), 3);
        icons.arrange(&all(&["a", "c"]));
        assert_eq!((icons.index("a"), icons.index("c")), (1, 3));
        // The next one gets the place that is free.
        assert_eq!(icons.index("d"), 2);
        icons.arrange(&all(&["a", "c", "d"]));
        assert_eq!(icons.places, ["a", "d", "c"]);
        icons.arrange(&all(&["a"]));
        assert_eq!(icons.places, ["a"]);
    }
}
