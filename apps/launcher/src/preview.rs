//! Small live pictures of the windows of an app, while the pointer is at that in the dock or the taskbar. The compositor
//! draws them, see “Pictures of views” in its `LAYERS.md`. Nobody has any for as long as nobody looks.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts, cut};
use byo_kit::props::get;

use crate::place::Side;
use crate::{Item, Launcher, Object, draw, text};

/// How long the pointer has to be there, and how long they stay after that. In this time, it can get to them.
const OPENS: Duration = Duration::from_millis(400);
const STAYS: Duration = Duration::from_millis(250);

/// How large a picture is if there is enough space, and how small it can get
const WIDTH: f64 = 224.0;
const HEIGHT: f64 = 140.0;
const LEAST: f64 = 0.5;
/// The title above it, with the space between them
const TITLE: f64 = 28.0;
/// Around a picture, between two of them, and around all
const AROUND: f64 = 6.0;
const GAP: f64 = 4.0;
const PADDING: f64 = 8.0;
/// Between them and the dock, and the ends of the screen
const AWAY: f64 = 8.0;

/// Which app or button they are for. Those are known by their views.
#[derive(Default)]
pub struct Preview {
    /// Nobody wants them.
    pub is_off: bool,
    pub open: Option<String>,
    /// The pointer is there, and since long enough at that time.
    waits: Option<(String, Instant)>,
    closes_at: Option<Instant>,
    /// The number of the window whose picture the pointer is at
    hovered: Option<usize>,
    parts: Parts,
    /// The view that all are in, as it was sent
    sent: String,
}

impl Preview {
    fn enter(&mut self, view: &str, now: Instant) {
        self.closes_at = None;
        match &mut self.open {
            // Whoever sees some wants to see the next ones at once.
            Some(open) => view.clone_into(open),
            None => self.waits = Some((view.to_owned(), now + OPENS)),
        }
    }

    fn leave(&mut self, view: &str, now: Instant) {
        if self.waits.as_ref().is_some_and(|(waits, _)| waits == view) {
            self.waits = None;
        }
        if self.open.as_deref() == Some(view) {
            self.closes_at = Some(now + STAYS);
        }
    }

    /// Someone does something else, so they would be in the way. They only come back after the pointer has left.
    pub fn cancel(&mut self) {
        (self.open, self.waits, self.closes_at) = (None, None, None);
    }

    pub fn next(&self) -> Option<Instant> {
        let opens = self.waits.as_ref().map(|(_, at)| *at);
        [opens, self.closes_at].into_iter().flatten().min()
    }

    pub fn tick(&mut self, now: Instant) {
        if self.closes_at.is_some_and(|at| at <= now) {
            (self.open, self.closes_at) = (None, None);
        }
        if let Some((view, _)) = self.waits.take_if(|(_, at)| *at <= now) {
            self.open = Some(view);
        }
    }
}

/// How large pictures are, and how many there is space for
#[derive(Debug, PartialEq)]
struct Fit {
    count: usize,
    width: f64,
    height: f64,
    /// How long all of them are together
    length: f64,
}

fn fit(count: usize, long: f64, is_row: bool) -> Fit {
    let room = long - 2.0 * (AWAY + PADDING) + GAP;
    let (most, more) = match is_row {
        true => (WIDTH, 2.0 * AROUND + GAP),
        false => (HEIGHT, 2.0 * AROUND + TITLE + GAP),
    };
    let fits = (room / (most * LEAST + more)).floor().max(1.0) as usize;
    let count = count.clamp(1, fits);
    let each = (room / count as f64 - more).floor();
    let part = (each / most).clamp(LEAST, 1.0);
    Fit {
        count,
        width: (WIDTH * part).round(),
        height: (HEIGHT * part).round(),
        length: count as f64 * ((most * part).round() + more) - GAP + 2.0 * PADDING,
    }
}

/// What shows the window that a `window-info` is about
fn picture(info: &Object) -> Option<String> {
    let view = text(info, "view");
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if view.is_empty() || !view.chars().all(is_part) {
        return None;
    }
    // It is one of whoever says that.
    let (owner, _) = info.id.split_once(':')?;
    Some(format!("$view({owner}:{view})"))
}

fn is_button(view: &str) -> bool {
    let mut starts = ["app-", "task-", "group-"].into_iter();
    starts.any(|start| view.starts_with(start))
}

fn is_picture(view: &str) -> bool {
    view.starts_with("card-") || view.starts_with("shut-") || view == "preview"
}

impl Launcher {
    /// The windows of an app in the dock, or of a button in the taskbar
    fn windows_of(&self, view: &str, items: &[Item]) -> Vec<String> {
        if let Some(button) = self.taskbar.button(view) {
            return button.windows.clone();
        }
        let item = self.item_of(view, items);
        let mut windows = item.map_or_else(Vec::new, |(_, i)| i.windows.clone());
        // They shouldn't change their places when one is activated.
        windows.sort_by_key(|w| self.numbers.iter().position(|n| n == w));
        windows
    }

    fn item_of<'a>(&self, view: &str, items: &'a [Item]) -> Option<(usize, &'a Item)> {
        let number: usize = view.strip_prefix("app-")?.parse().ok()?;
        let app = self.numbers.get(number)?;
        items.iter().enumerate().find(|(_, i)| i.app == *app)
    }

    /// Those that someone sees small pictures of
    pub fn previewed(&self, items: &[Item]) -> Vec<String> {
        let open = self.preview.open.as_deref();
        open.map_or_else(Vec::new, |view| self.windows_of(view, items))
    }

    /// Look at all events, as anything that someone does may be about something else than this.
    pub fn preview_event(&mut self, kind: &str, view: &str, now: Instant) {
        match kind {
            "pointerenter" if is_button(view) => {
                let is_busy = self.menu.is_some() || self.stack.is_some() || self.carried.is_some();
                let is_wanted = !self.preview.is_off && !is_busy && !self.is_open;
                let items = self.items();
                if is_wanted && !self.windows_of(view, &items).is_empty() {
                    self.preview.enter(view, now);
                } else {
                    self.preview.cancel();
                }
            }
            "pointerleave" if is_button(view) => self.preview.leave(view, now),
            "pointerdown" if !is_picture(view) => self.preview.cancel(),
            _ => {}
        }
    }

    /// Something about the pictures themselves. Returns whether it was handled, or nothing if it wasn't about them.
    pub fn card_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        if !is_picture(view) {
            return None;
        }
        if view == "preview" {
            match kind {
                "pointerenter" => self.preview.closes_at = None,
                "pointerleave" => self.preview.closes_at = Some(Instant::now() + STAYS),
                _ => return Some(false),
            }
            return Some(true);
        }
        let (part, number) = view.split_once('-')?;
        let number: usize = number.parse().ok()?;
        let window = self.numbers.get(number)?.clone();
        let seat = get(props, "seat");
        match (kind, get(props, "button").unwrap_or("0")) {
            ("pointerenter", _) => self.preview.hovered = Some(number),
            ("pointerleave", _) if part == "card" && self.preview.hovered == Some(number) => {
                self.preview.hovered = None;
            }
            ("click", "0") if part == "shut" => self.tell_window("close", &window, seat),
            ("click", "0") => {
                self.preview.cancel();
                self.tell_window("activate", &window, seat);
            }
            ("auxclick", "1") => self.tell_window("close", &window, seat),
            _ => {}
        }
        Some(true)
    }

    pub fn draw_preview(&mut self, items: &[Item], minis: &[(usize, String)], page: &mut Page) {
        let windows = self.previewed(items);
        let view = self.preview.open.clone().filter(|_| !windows.is_empty());
        let Some(view) = view else {
            if self.preview.open.is_some() {
                // The last window was closed.
                self.preview.cancel();
            }
            if !self.preview.sent.is_empty() {
                page.remove("view", "preview");
                self.preview.sent.clear();
                self.preview.parts.clear();
                self.preview.hovered = None;
            }
            return;
        };
        let place = match self.place.taskbar {
            Some(_) => self.task_place(&view, items),
            None => {
                let item = self.item_of(&view, items);
                item.map(|(at, _)| self.app_place(items, minis, at))
            }
        };
        let side = self.place.side;
        let long = if side.is_level() {
            self.width
        } else {
            self.height
        };
        let fit = fit(windows.len(), long, side.is_level());
        let start = place.unwrap_or(long / 2.0) - fit.length / 2.0;
        let start = start.min(long - fit.length - AWAY).max(AWAY).round();
        let mut own = Page::new(());
        own.put("view", "preview", &self.preview_props(side, start));
        // It is only text, and always valid.
        let new = String::from_utf8_lossy(&own.commands).into_owned();
        if self.preview.sent != new {
            page.commands.extend(new.bytes());
            self.preview.sent = new;
        }
        let mut cards = Vec::new();
        for window in windows.iter().take(fit.count) {
            let number = self.number(window);
            cards.extend(self.tree.get(window).map(|w| self.card(number, w, &fit)));
        }
        self.preview.parts.update("preview", cards, page);
    }

    fn preview_props(&self, side: Side, start: f64) -> Vec<Prop> {
        let far = self.place.space() + AWAY;
        let (at, way) = match side {
            Side::Bottom => (format!("start-[{start}px] bottom-[{far}px]"), "row"),
            Side::Top => (format!("start-[{start}px] top-[{far}px]"), "row"),
            Side::Left => (format!("left-[{far}px] top-[{start}px]"), "col"),
            Side::Right => (format!("right-[{far}px] top-[{start}px]"), "col"),
        };
        let look = draw::PANEL;
        let class = format!(
            "absolute dir-auto {at} flex-{way} gap-[{GAP}px] p-[{PADDING}px] pointer-events-auto {look}"
        );
        let mut props = vec![
            self.panel_order(),
            val("class", class),
            val("events", "pointerenter, pointerleave"),
            val("enter", "opacity-0"),
            val("exit", "opacity-0"),
            val("transition", "opacity 120ms ease-out"),
        ];
        props.extend(self.place.on.prop());
        props
    }

    /// The picture of a window, with its title above it
    fn card(&self, number: usize, window: &Object, fit: &Fit) -> Part {
        let is_hovered = self.preview.hovered == Some(number);
        let app = self.app_of(window);
        let with_icon = app.filter(|a| !text(a, "icon").is_empty());
        let pictured = with_icon.or(Some(window));
        let picture = picture(window);
        let Fit { width, height, .. } = fit;
        Part::new("view", format!("card-{number}"), |id, page| {
            let look = if is_hovered { "bg-hover" } else { "" };
            let class = format!(
                "shrink-0 flex-col w-[{}px] p-[{AROUND}px] gap-1 rounded-[14px] {look}",
                width + 2.0 * AROUND
            );
            let events = "click, auxclick, pointerdown, pointerenter, pointerleave";
            let props = [val("class", class), val("events", events)];
            page.put_with("view", id, &props, |page| {
                let class = "w-full h-6 shrink-0 flex-row items-center gap-1.5";
                page.view(&format!("{id}-top"), class, |page| {
                    let class = "w-4 h-4 shrink-0 rounded-[3px]";
                    draw::icon(&format!("{id}-icon"), pictured, class, page);
                    let class = "flex-1 min-w-0 truncate text-sm text-fg";
                    let title = cut(text(window, "title"), 80);
                    page.text(&format!("{id}-title"), &title, class);
                    let shown = if is_hovered { "flex" } else { "hidden" };
                    let class = format!(
                        "{shown} w-5 h-5 shrink-0 items-center justify-center rounded-md \
                         hover:bg-control"
                    );
                    let props = [val("class", class), val("events", "click, pointerdown")];
                    page.put_with("view", &format!("shut-{number}"), &props, |page| {
                        let props = [val("name", "sf:xmark fd:window-close"), val("size", "10")];
                        page.put("icon", &format!("shut-{number}-icon"), &props);
                    });
                });
                let class = format!(
                    "w-[{width}px] h-[{height}px] shrink-0 items-center justify-center rounded-lg \
                     overflow-clip"
                );
                let mut props = vec![val("class", class)];
                let has_picture = picture.is_some();
                props.extend(picture.map(|p| val("background-image", p)));
                page.put_with("view", &format!("{id}-picture"), &props, |page| {
                    if !has_picture {
                        draw::icon(&format!("{id}-large"), pictured, "w-12 h-12", page);
                    }
                });
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn they_come_after_a_moment_and_stay_for_one() {
        let now = Instant::now();
        let mut preview = Preview::default();
        preview.enter("app-1", now);
        assert_eq!(preview.next(), Some(now + OPENS));
        preview.tick(now + OPENS - MS);
        assert_eq!(preview.open, None);
        preview.tick(now + OPENS);
        assert_eq!(preview.open.as_deref(), Some("app-1"));
        assert_eq!(preview.next(), None);

        // The next one at once
        preview.leave("app-1", now);
        preview.enter("app-2", now + 5 * MS);
        assert_eq!(preview.open.as_deref(), Some("app-2"));
        preview.tick(now + 2 * STAYS);
        assert!(preview.open.is_some());
        preview.leave("app-2", now);
        preview.tick(now + STAYS - MS);
        assert!(preview.open.is_some());
        preview.tick(now + STAYS);
        assert!(preview.open.is_none() && preview.next().is_none());
    }

    #[test]
    fn whoever_only_passes_by_sees_nothing() {
        let now = Instant::now();
        let mut preview = Preview::default();
        preview.enter("app-1", now);
        preview.leave("app-1", now + 100 * MS);
        preview.tick(now + OPENS);
        assert!(preview.open.is_none());
        // Events of two that are next to each other can come in any order.
        preview.enter("app-1", now);
        preview.enter("app-2", now);
        preview.leave("app-1", now);
        preview.tick(now + OPENS);
        assert_eq!(preview.open.as_deref(), Some("app-2"));
        preview.leave("app-1", now);
        assert_eq!(preview.next(), None);
        preview.enter("app-3", now);
        preview.cancel();
        assert!(preview.open.is_none() && preview.next().is_none());
    }

    #[test]
    fn many_are_smaller() {
        let one = fit(1, 1280.0, true);
        assert_eq!((one.width, one.height, one.length), (224.0, 140.0, 252.0));
        let many = fit(7, 1280.0, true);
        assert_eq!(many.count, 7);
        assert!(many.width < 224.0 && many.length <= 1264.0);
        // There isn't space for all.
        let few = fit(50, 1280.0, true);
        assert!(few.count < 50 && few.width >= 112.0 && few.length <= 1264.0);
        let column = fit(9, 700.0, false);
        assert!(column.length <= 684.0 && column.height >= 70.0);
        assert_eq!(fit(3, 50.0, true).count, 1);
    }
}
