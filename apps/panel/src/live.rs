//! What goes on now, and has something of its own to show for that: a small pill in the bar, or around the camera of a screen. A
//! `task` says what is in it with `ui-leading`, `ui-trailing` and `ui-minimal`, which `byo-widgets` draws. See `WIDGETS.md`.

use std::io::Write;

use crate::draw::{Part, quote};
use crate::{Object, Panel, is, text};

pub const PILL: &str = "live";

/// Where it is if the screen of the bar has a camera in the middle of its upper edge
pub const PLACE: &str = "live-place";

/// What is at each side of a camera on a phone, and how high all of it is
pub const SIDE: f64 = 42.0;
const TALL: f64 = 34.0;
/// How much of the pill there is around a camera
const AROUND: f64 = 3.0;

/// On a computer, where there is more space
const WIDE: f64 = 64.0;

/// Where a camera is: left, top, width and height
pub type Cutout = [f64; 4];

pub fn cutout_of(screen: &Object) -> Option<Cutout> {
    let all = text(screen, "cutout").split_whitespace();
    let all = all.map_while(|n| n.parse::<f64>().ok().filter(|n| n.is_finite()));
    match all.collect::<Vec<_>>()[..] {
        [x, y, w, h] if w > 0.0 && h > 0.0 => Some([x, y, w, h]),
        _ => None,
    }
}

/// A view that `byo-widgets` draws something of an object in
pub fn view(id: &str, object: &Object, part: &str, class: &str) -> String {
    format!(
        "+widget-view {id} of={} part={part} class=\"{class}\"\n",
        quote(&object.id)
    )
}

/// The same in what is always black, so it has the colors of dark mode
fn in_the_dark(id: &str, object: &Object, part: &str) -> String {
    format!(
        "+widget-view {id} of={} part={part} dark class=\"max-w-full\"\n",
        quote(&object.id)
    )
}

/// The tasks that have something for the bar, the latest first
pub fn active<W: Write>(panel: &Panel<W>) -> Vec<&Object> {
    let mut all = panel.all("task");
    all.retain(|t| {
        let is_over = matches!(text(t, "state"), "done" | "failed");
        !is_over
            && ["ui-leading", "ui-trailing", "ui-minimal"]
                .iter()
                .any(|p| is(t, p))
    });
    all.reverse();
    all
}

/// What is at both sides: of one of them, or the smallest of two
fn sides(all: &[&Object]) -> Option<(String, String)> {
    let leading = |t: &Object| match is(t, "ui-leading") {
        true => "ui-leading",
        false => "ui-minimal",
    };
    let minimal = |t: &Object| match is(t, "ui-minimal") {
        true => "ui-minimal",
        false => "ui-leading",
    };
    Some(match all {
        [] => return None,
        [one] => (
            in_the_dark("live-leading", one, leading(one)),
            in_the_dark("live-trailing", one, "ui-trailing"),
        ),
        [first, second, ..] => (
            in_the_dark("live-leading", first, leading(first)),
            in_the_dark("live-trailing", second, minimal(second)),
        ),
    })
}

/// The pill. `gap` is what stays free in the middle.
fn pill(all: &[&Object], gap: f64, side: Option<f64>, class: &str) -> Option<Part> {
    let (leading, trailing) = sides(all)?;
    let titles: Vec<&str> = all.iter().map(|t| text(t, "title")).collect();
    let width = side.map_or(String::new(), |s| format!("w-[{s}px]"));
    let commands = format!(
        "+view {PILL} events=click aria-label={} enter=\"opacity-0 scale-75\" exit=\"opacity-0 scale-75\"
            transition=\"opacity 200ms ease-out, scale 300ms ease-out\"
            class=\"flex flex-row items-center justify-center flex-none rounded-full bg-black text-white
                overflow-clip pointer-events-auto cursor-pointer {class}\" {{
            +view live-start class=\"{width} flex flex-row items-center justify-center flex-none pointer-events-none\" {{
                {leading} }}
            +view live-middle class=\"w-[{gap}px] flex-none pointer-events-none\"
            +view live-end class=\"{width} flex flex-row items-center justify-center flex-none pointer-events-none\" {{
                {trailing} }} }}",
        quote(&titles.join(", "))
    );
    Some(Part::new(PILL, commands))
}

/// In the bar of a computer
pub fn in_bar(all: &[&Object]) -> Option<Part> {
    pill(all, 8.0, None, "h-6 px-2 max-w-[200px]")
}

/// Around a camera in the middle of the upper edge of a screen
pub fn around(all: &[&Object], [x, y, w, h]: Cutout) -> Option<Part> {
    let left = x - WIDE;
    // Its upper side is the edge of the screen.
    let tall = y + h + AROUND;
    let class = format!("absolute left-[{left}px] top-0 h-[{tall}px] rounded-t-none rounded-b-xl");
    pill(all, w, Some(WIDE), &class)
}

/// In the bar of a phone, where it is also there without a camera
pub fn on_phone(all: &[&Object], cutout: Option<Cutout>, gap: f64) -> Option<Part> {
    let place = match cutout {
        Some([_, y, _, h]) => {
            let tall = (h + 2.0 * AROUND).max(TALL);
            let top = (y + h / 2.0 - tall / 2.0).max(0.0);
            format!("absolute top-[{top}px] h-[{tall}px]")
        }
        None => format!("h-[{TALL}px]"),
    };
    pill(all, gap, Some(SIDE), &place)
}

impl<W: Write> Panel<W> {
    /// The camera in the middle of the upper edge, if the bar is there
    pub fn bar_cutout(&self) -> Option<Cutout> {
        if self.tray.area.is_some() {
            return None;
        }
        let screens = self.tree.objects_of_type("screen");
        let screen = screens.iter().find(|s| is(s, "main")).or(screens.first())?;
        let width: f64 = text(screen, "width").parse().ok()?;
        cutout_of(screen).filter(|[x, y, w, _]| {
            let middle = x + w / 2.0;
            *y < 4.0 && (width / 3.0..width * 2.0 / 3.0).contains(&middle)
        })
    }

    /// Show what it is about, where there is more space for that.
    pub fn live_event(&mut self, kind: &str, view: &str) -> bool {
        if view != PILL {
            return false;
        }
        if kind == "click" {
            let was_open = self.are_tasks_open;
            self.close_cards();
            self.are_tasks_open = !was_open;
            self.popups.retain(|id, _| !self.paces.contains_key(id));
        }
        true
    }
}

/// The row of a task that draws itself. Only its buttons are ours.
pub fn row(task: &Object, number: u32, buttons: &str, events: &str, line: &str) -> Part {
    let id = format!("task-{number}");
    let commands = format!(
        "+view {id} {events} class=\"flex flex-row items-center gap-2 p-3 w-full {line}\" {{
            {} {buttons} }}",
        view(
            &format!("{id}-ui"),
            task,
            "ui",
            "flex flex-col flex-1 min-w-0"
        )
    );
    Part::new(id, commands)
}

/// What a notification has below its text
pub fn in_notification(object: &Object, number: u32) -> String {
    match is(object, "ui") {
        true => view(
            &format!("ui-{number}"),
            object,
            "ui",
            "flex flex-col w-full mt-1",
        ),
        false => String::new(),
    }
}
