//! The taskbar: another way to show the same as the dock, all along an edge of the screen, with a button for each
//! window. See `TASKBAR.md`.
//!
//! Where everything is in it is calculated here and not left to the layout, as windows need to know where they go
//! that are minimized.

use std::ops::Range;

use byo::Prop;
use byo_kit::icons;
use byo_kit::out::{Image, val};
use byo_kit::page::{Page, Part, Parts, cut};
use byo_kit::props::{get, number};
use byo_kit::tr;

use crate::place::{Area, Side};
use crate::reorder::{Row, Thing};
use crate::{Does, Item, Launcher, Object, continuing, draw, is, status, text};

/// How high it is, if the theme doesn't say so
const USUAL: f64 = 40.0;
const HEIGHTS: std::ops::RangeInclusive<f64> = 28.0..=48.0;
/// How wide it is at the left or right
pub const COLUMN: f64 = 176.0;

/// Between its edge and what is in it
const PAD: f64 = 4.0;
/// Between two buttons
const GAP: f64 = 3.0;
/// A line, with the space around it
const LINE: f64 = 9.0;
const START: f64 = 100.0;
/// Our logo in the button for all apps: how high it is, how wide, and what is at both sides of it
const LOGO: (f64, f64, f64) = (16.0, 35.0, 11.0);
const LOGO_PICTURE: &[u8] = include_bytes!("../../../assets/byo-logo.png");
/// It is larger than that on screens with a scale.
const LOGO_PIXELS: u32 = 93;
/// Of everything if it is a column
const ROW: f64 = 32.0;
const ARROW: f64 = 18.0;

/// How long a button is that has enough space, when windows of one app share one, and at least
const WIDE: f64 = 180.0;
const NARROW: f64 = 100.0;
const LEAST: f64 = 48.0;

/// How much of a wheel is one button
const WHEEL: f64 = 40.0;

/// When windows of an app share a button
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Grouping {
    /// If there isn't enough space for all
    #[default]
    Full,
    Always,
    Never,
}

/// What is on the button for all apps, see `start-look` of themes
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StartLook {
    /// An icon and our name
    #[default]
    Label,
    /// Only the icon, in a circle. In a column, there is space for the name next to it.
    Round,
    /// Only our logo, in its colors
    Logo,
}

impl StartLook {
    pub fn parse(name: &str) -> Self {
        match name {
            "round" => Self::Round,
            "logo" => Self::Logo,
            _ => Self::Label,
        }
    }
}

pub fn thickness(side: Side, height: Option<f64>) -> f64 {
    match side.is_level() {
        true => height.filter(|h| HEIGHTS.contains(h)).unwrap_or(USUAL),
        false => COLUMN,
    }
}

/// Something in the taskbar, with its number among those of its kind
#[derive(Debug, Clone, Copy, PartialEq)]
enum Spot {
    Start,
    Pin(usize),
    Line(usize),
    /// To the buttons before those that there is space for, and after them
    Less,
    More,
    Task(usize),
    /// The app that is on a phone
    Continuing,
    Folder(usize),
    Desktop,
}

/// How large it is: along its edge of the screen, and how thick
#[derive(Debug, Clone, Copy)]
struct Shape {
    long: f64,
    thick: f64,
    is_row: bool,
    start: StartLook,
    /// What someone else has at the end takes this much of its length.
    status: f64,
    /// There is an app that is on a phone.
    has_continuing: bool,
}

impl Shape {
    fn across(&self) -> f64 {
        self.thick - 2.0 * PAD
    }

    /// The side of what only has an icon
    fn square(&self) -> f64 {
        if self.is_row { self.across() } else { ROW }
    }

    /// How many of those are next to each other in a column
    fn lanes(&self) -> usize {
        match self.is_row {
            true => 1,
            false => (((self.across() + GAP) / (ROW + GAP)) as usize).max(1),
        }
    }

    fn area(&self, along: f64, across: f64, length: f64, width: f64) -> Area {
        match self.is_row {
            true => [along, across, length, width],
            false => [across, along, width, length],
        }
    }

    fn square_at(&self, along: f64, index: usize) -> Area {
        let (unit, lanes) = (self.square() + GAP, self.lanes());
        let along = along + (index / lanes) as f64 * unit;
        let across = PAD + (index % lanes) as f64 * unit;
        self.area(along, across, self.square(), self.square())
    }

    /// How much space so many of them take, with that after them
    fn squares(&self, count: usize) -> f64 {
        count.div_ceil(self.lanes()) as f64 * (self.square() + GAP)
    }

    /// How long buttons of windows are: at most, when they should be grouped, and at least
    fn lengths(&self) -> (f64, f64, f64) {
        match self.is_row {
            true => (WIDE, NARROW, LEAST),
            false => (ROW, ROW, ROW),
        }
    }

    fn start(&self) -> f64 {
        match (self.is_row, self.start) {
            (true, StartLook::Round) => self.across(),
            (true, StartLook::Label) => START,
            (true, StartLook::Logo) => LOGO.1 + 2.0 * LOGO.2,
            (false, _) => ROW,
        }
    }

    /// Where the folders and the button at the end begin
    fn end(&self, folders: usize) -> f64 {
        self.long - self.status - PAD + GAP - self.squares(folders + 1)
    }

    /// Where there is space for windows
    fn room(&self, pins: usize, folders: usize) -> (f64, f64) {
        let start = PAD + self.start() + GAP;
        let pins = match pins {
            0 => 0.0,
            pins => self.squares(pins) + LINE,
        };
        (start + pins, self.end(folders) - LINE - self.continuing())
    }

    /// How much space the app on a phone takes, with the line before it
    fn continuing(&self) -> f64 {
        match self.has_continuing {
            true => self.squares(1) + LINE,
            false => 0.0,
        }
    }

    /// How long each of so many buttons is
    fn length(&self, count: usize, room: f64) -> f64 {
        let (most, ..) = self.lengths();
        let each = (room + GAP) / count.max(1) as f64 - GAP;
        each.floor().min(most)
    }
}

/// Which windows share a button. `apps` says whose each is, in the order in which they are there.
fn grouped(apps: &[&str], how: Grouping, room: f64, shape: &Shape) -> Vec<Vec<usize>> {
    let mut buttons: Vec<Vec<usize>> = (0..apps.len()).map(|i| vec![i]).collect();
    let (_, narrow, _) = shape.lengths();
    loop {
        let is_enough = match how {
            Grouping::Never => true,
            Grouping::Always => false,
            Grouping::Full => shape.length(buttons.len(), room) >= narrow,
        };
        if is_enough {
            return buttons;
        }
        // Those with the most windows first, as that helps most
        let count = |app: &str| buttons.iter().filter(|b| apps[b[0]] == app).count();
        let most = buttons.iter().rev().map(|b| apps[b[0]]);
        let most = most.max_by_key(|app| count(app));
        let Some(app) = most.filter(|app| count(app) > 1) else {
            return buttons;
        };
        let at = buttons.iter().position(|b| apps[b[0]] == app).unwrap_or(0);
        let together = (0..apps.len()).filter(|i| apps[*i] == app).collect();
        buttons.retain(|b| apps[b[0]] != app);
        buttons.insert(at, together);
    }
}

/// Where everything is, from the corner of the taskbar
#[derive(Debug, Default)]
struct Plan {
    spots: Vec<(Spot, Area)>,
    /// How long the button of a window is, and which of them there is space for
    length: f64,
    shown: Range<usize>,
}

impl Plan {
    /// `first` is the first button to show if there isn't enough space for all.
    fn new(shape: &Shape, pins: usize, folders: usize, tasks: usize, first: usize) -> Self {
        let across = shape.across();
        let long = |at: f64, length: f64| shape.area(at, PAD, length, across);
        let mut spots = vec![(Spot::Start, long(PAD, shape.start()))];
        let line = |at: f64| match shape.is_row {
            true => shape.area(at + 4.0, PAD + 2.0, 1.0, across - 4.0),
            false => shape.area(at + 4.0, PAD, 1.0, across),
        };
        let (mut start, end) = shape.room(pins, folders);
        let first_pin = PAD + shape.start() + GAP;
        spots.extend((0..pins).map(|i| (Spot::Pin(i), shape.square_at(first_pin, i))));
        if pins > 0 {
            spots.push((Spot::Line(0), line(start - LINE)));
        }

        let (_, _, least) = shape.lengths();
        let mut length = shape.length(tasks, end - start);
        let mut shown = 0..tasks;
        if length < least {
            let room = end - start - 2.0 * (ARROW + GAP);
            let count = ((room + GAP) / (least + GAP)).floor().max(1.0) as usize;
            let count = count.min(tasks);
            length = shape.length(count, room).max(0.0);
            let first = first.min(tasks - count);
            shown = first..first + count;
            spots.push((Spot::Less, long(start, ARROW)));
            spots.push((Spot::More, long(end - ARROW, ARROW)));
            start += ARROW + GAP;
        }
        for (i, task) in shown.clone().enumerate() {
            let at = start + i as f64 * (length + GAP);
            spots.push((Spot::Task(task), long(at, length)));
        }

        let last = shape.end(folders);
        if shape.has_continuing {
            let at = last - LINE - shape.squares(1);
            spots.push((Spot::Line(2), line(at - LINE)));
            spots.push((Spot::Continuing, shape.square_at(at, 0)));
        }
        spots.push((Spot::Line(1), line(last - LINE)));
        spots.extend((0..folders).map(|i| (Spot::Folder(i), shape.square_at(last, i))));
        spots.push((Spot::Desktop, shape.square_at(last, folders)));
        Self {
            spots,
            length,
            shown,
        }
    }

    fn area(&self, spot: Spot) -> Option<Area> {
        let found = self.spots.iter().find(|(s, _)| *s == spot);
        found.map(|(_, area)| *area)
    }

    fn is_too_full(&self) -> bool {
        self.area(Spot::Less).is_some()
    }
}

/// A button for a window, or for several of an app
#[derive(Debug, Clone, PartialEq)]
pub struct Button {
    /// `task-` with the number of the window, or `group-` with that of the app
    pub view: String,
    app: String,
    /// `window-info` objects
    pub windows: Vec<String>,
}

#[derive(Default)]
pub struct Taskbar {
    /// `dock`, `taskbar` or `icons`. Anything else leaves it to the theme.
    style: String,
    /// What the theme wants the button for all apps to be
    pub start: StartLook,
    /// Our logo, once a theme has wanted it there
    logo: Option<Image>,
    /// Apps that are kept in the dock aren't there.
    has_no_pins: bool,
    grouping: Grouping,
    /// Windows in the order that they have here
    order: Vec<String>,
    /// The first button that is shown, if there are too many
    first: usize,
    wheel: f64,
    /// The active window when that was looked at last
    active: Option<String>,
    buttons: Vec<Button>,
    plan: Plan,
    /// The view of a button, or the one at the end
    hovered: Option<String>,
    /// Something was dropped, and is there already.
    pub is_still: bool,
    parts: Parts,
}

impl Taskbar {
    /// Returns whether there is such a setting.
    pub fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "dock-style" => value.clone_into(&mut self.style),
            "dock-pins" => self.has_no_pins = value == "false",
            "dock-groups" => {
                self.grouping = match value {
                    "always" => Grouping::Always,
                    "never" => Grouping::Never,
                    _ => Grouping::Full,
                };
            }
            _ => return false,
        }
        true
    }

    /// `hint` is what the theme says.
    pub fn is_wanted(&self, hint: &str) -> bool {
        self.style_or(hint) == "taskbar"
    }

    /// Whether minimized windows should be icons on the desktop
    pub fn wants_icons(&self, hint: &str) -> bool {
        self.style_or(hint) == "icons"
    }

    fn style_or<'a>(&'a self, hint: &'a str) -> &'a str {
        match &*self.style {
            chosen @ ("dock" | "taskbar" | "icons") => chosen,
            _ => hint,
        }
    }

    pub fn buttons(&self) -> &[Button] {
        &self.buttons
    }

    pub fn button(&self, view: &str) -> Option<&Button> {
        self.buttons.iter().find(|b| b.view == view)
    }

    /// Someone has dragged a button to another place.
    pub fn put(&mut self, from: usize, to: usize) {
        if from >= self.buttons.len() {
            return;
        }
        let button = self.buttons.remove(from);
        self.buttons.insert(to.min(self.buttons.len()), button);
        let windows = self.buttons.iter().flat_map(|b| b.windows.clone());
        self.order = windows.collect();
    }

    /// There is a dock again.
    pub fn forget(&mut self) {
        self.parts.clear();
        self.buttons.clear();
        self.hovered = None;
    }

    /// New windows come after others of the same app. `all` has apps and their windows.
    fn arrange(&mut self, all: &[(&str, &str)]) {
        self.order.retain(|o| all.iter().any(|(_, w)| w == o));
        for (app, window) in all {
            if self.order.iter().any(|o| o == window) {
                continue;
            }
            let is_same = |o: &String| all.iter().any(|(a, w)| a == app && w == o);
            let last = self.order.iter().rposition(is_same);
            let at = last.map_or(self.order.len(), |last| last + 1);
            self.order.insert(at, (*window).to_owned());
        }
    }
}

/// Put the taskbar where it is, instead of the dock. The view that the dock is in still says how large the screen is.
pub fn bar(side: Side, thick: f64, below: f64, moved: &[Prop], page: &mut Page) {
    page.patch("layer", "glass", &[val("class", "hidden")]);
    let at = match side {
        Side::Bottom => format!("left-0 bottom-0 w-full h-[{thick}px]"),
        Side::Top => format!("left-0 top-[{below}px] w-full h-[{thick}px]"),
        Side::Left => format!("left-0 top-[{below}px] bottom-0 w-[{thick}px]"),
        Side::Right => format!("right-0 top-[{below}px] bottom-0 w-[{thick}px]"),
    };
    let events = "dragover, pointerdown, pointerenter, pointerleave, scroll";
    let mut props = vec![
        val("class", format!("absolute dir-auto {at} skin-taskbar")),
        val("events", events),
    ];
    // This isn't a patch, so nothing has to be taken away.
    props.extend(
        moved
            .iter()
            .filter(|p| !matches!(p, Prop::Remove { .. }))
            .cloned(),
    );
    page.put_with("view", "tasks", &props, |page| status::draw(side, page));
}

/// How everything gets to another place
fn moves(is_dragged: bool) -> String {
    let names = ["start", "left", "top", "width", "height"];
    let mut all = names.map(|n| format!("{n} 150ms ease-out")).to_vec();
    if is_dragged {
        all.extend(["start", "y"].map(|n| format!("translate-{n} 150ms ease-out")));
    }
    all.join(", ")
}

/// What is the same for all that is in it
struct Look {
    shape: Shape,
    has_moves: bool,
}

impl Look {
    /// A part of the taskbar. `shift` is how far it is from its place, while someone drags something.
    fn part(
        &self,
        id: &str,
        area: Area,
        shift: Option<f64>,
        (class, events): (&str, &str),
        f: impl FnOnce(&str, &mut Page),
    ) -> Part {
        Part::new("view", id, |id, page| {
            let mut props = vec![val("class", format!("absolute shrink-0 {class}"))];
            let side = if self.shape.is_row { "start" } else { "left" };
            let names = [side, "top", "width", "height"];
            let places = names.into_iter().zip(area);
            props.extend(places.map(|(name, value)| val(name, format!("{value}"))));
            if !events.is_empty() {
                props.push(val("events", events));
            }
            if self.has_moves {
                props.push(val("transition", moves(shift.is_some())));
            }
            if let Some(shift) = shift {
                let axis = if self.shape.is_row { "start" } else { "y" };
                props.push(val(&format!("translate-{axis}"), format!("{shift}")));
            }
            page.put_with("view", id, &props, |page| f(id, page));
        })
    }
}

const SMALL: &str = "items-center justify-center";
const HOVERS: &str = "click, pointerenter, pointerleave";
const PRESSED: &str = "click, auxclick, pointerdown, pointerenter, pointerleave, dragover";

/// The classes of a button in one of its states
fn button_class(is_pressed: bool, is_hovered: bool, wants_attention: bool) -> String {
    let mut class = "skin-taskbar-button".to_owned();
    for (is_so, name) in [
        (is_hovered, " skin-taskbar-button-hover"),
        (wants_attention, " skin-taskbar-button-attention"),
        (is_pressed, " skin-taskbar-button-pressed"),
    ] {
        if is_so {
            class += name;
        }
    }
    class
}

impl Launcher {
    /// Returns whether it was another one.
    pub fn set_start_look(&mut self, look: StartLook) -> bool {
        if look == StartLook::Logo && self.taskbar.logo.is_none() {
            let picture = icons::decode(LOGO_PICTURE, LOGO_PIXELS);
            self.taskbar.logo = picture.map(|p| self.out.lock().upload(&p));
        }
        std::mem::replace(&mut self.taskbar.start, look) != look
    }

    fn shape(&self) -> Shape {
        let is_row = self.place.side.is_level();
        Shape {
            long: match is_row {
                true => self.width,
                false => self.height - self.place.below,
            },
            thick: self.place.taskbar.unwrap_or(USUAL),
            is_row,
            start: self.taskbar.start,
            status: self.status.length,
            has_continuing: self.continuing().is_some(),
        }
    }

    /// Where all of it is on the screen
    pub fn taskbar_area(&self) -> Area {
        let shape = self.shape();
        self.seen(self.on_screen(shape.area(0.0, 0.0, shape.long, shape.thick)))
    }

    fn pin_count(&self, items: &[Item]) -> usize {
        match self.taskbar.has_no_pins {
            true => 0,
            false => items.iter().filter(|i| i.is_kept).count(),
        }
    }

    /// Find out what is in the taskbar, and where.
    pub fn plan_taskbar(&mut self, items: &[Item]) {
        if self.place.taskbar.is_none() {
            return;
        }
        let all = items.iter().flat_map(|item| {
            // Without an app, they have nothing to do with each other.
            let of = move |w: &String| match item.app.is_empty() {
                true => w.clone(),
                false => item.app.clone(),
            };
            item.windows.iter().map(move |w| (of(w), item, w))
        });
        let all: Vec<(String, &Item, &String)> = all.collect();
        let names: Vec<(&str, &str)> = all.iter().map(|(of, _, w)| (&**of, &***w)).collect();
        self.taskbar.arrange(&names);
        let windows = self.taskbar.order.iter();
        let windows = windows.filter_map(|o| all.iter().find(|(_, _, w)| *w == o));
        let windows: Vec<_> = windows.collect();
        let apps: Vec<&str> = windows.iter().map(|(of, ..)| &**of).collect();

        let shape = self.shape();
        let (pins, folders) = (self.pin_count(items), self.stacks.len());
        let (start, end) = shape.room(pins, folders);
        let groups = grouped(&apps, self.taskbar.grouping, end - start, &shape);
        let mut buttons = Vec::new();
        for group in groups {
            let app = windows[group[0]].1.app.clone();
            let its: Vec<String> = group.iter().map(|i| windows[*i].2.clone()).collect();
            let view = match &its[..] {
                [one] => format!("task-{}", self.number(one)),
                _ => format!("group-{}", self.number(&app)),
            };
            buttons.push(Button {
                view,
                app,
                windows: its,
            });
        }
        self.taskbar.buttons = buttons;

        let count = self.taskbar.buttons.len();
        let new = |first| Plan::new(&shape, pins, folders, count, first);
        let mut plan = new(self.taskbar.first);
        // The window that was just activated can be seen.
        let active = self.tree.objects_of_type("window-info").into_iter();
        let active = active
            .filter(|w| is(w, "active"))
            .map(|w| w.id.clone())
            .next();
        if active != self.taskbar.active {
            let mut buttons = self.taskbar.buttons.iter();
            let at = buttons.position(|b| b.windows.iter().any(|w| Some(w) == active.as_ref()));
            if let Some(at) = at.filter(|at| !plan.shown.contains(at)) {
                let first = match at < plan.shown.start {
                    true => at,
                    false => at + 1 - plan.shown.len(),
                };
                plan = new(first);
            }
            self.taskbar.active = active;
        }
        self.taskbar.first = plan.shown.start;
        self.taskbar.plan = plan;
    }

    /// Where something in the taskbar is on the screen, from where that begins
    fn on_screen(&self, [x, y, width, height]: Area) -> Area {
        let thick = self.shape().thick;
        let (left, top) = match self.place.side {
            Side::Bottom => (0.0, self.height - thick),
            Side::Top | Side::Left => (0.0, self.place.below),
            Side::Right => (self.width - thick, self.place.below),
        };
        [left + x, top + y, width, height]
    }

    /// Where a window goes that is minimized
    pub fn task_area(&self, window: &str) -> Area {
        let Taskbar { buttons, plan, .. } = &self.taskbar;
        let has_it = |b: &Button| b.windows.iter().any(|w| w == window);
        let at = buttons.iter().position(has_it);
        let last = plan.shown.end.saturating_sub(1);
        let at = at.map(|at| at.min(last).max(plan.shown.start));
        let area = at.and_then(|at| plan.area(Spot::Task(at)));
        self.seen(self.on_screen(area.or(plan.area(Spot::Start)).unwrap_or_default()))
    }

    fn middle(&self, area: Area) -> f64 {
        let [x, y, width, height] = self.on_screen(area);
        match self.place.side.is_level() {
            true => x + width / 2.0,
            false => y + height / 2.0,
        }
    }

    /// Where the middle of the first button is along the taskbar
    pub fn start_place(&self) -> f64 {
        self.middle(self.taskbar.plan.area(Spot::Start).unwrap_or_default())
    }

    /// The same for the button of windows, or that of an app that is kept there
    pub fn task_place(&self, view: &str, items: &[Item]) -> Option<f64> {
        let task = self.taskbar.buttons.iter().position(|b| b.view == view);
        let spot = match task {
            Some(at) => Spot::Task(at),
            None => {
                let number: usize = view.strip_prefix("app-")?.parse().ok()?;
                let app = self.numbers.get(number)?;
                Spot::Pin(items.iter().position(|i| i.app == *app)?)
            }
        };
        self.taskbar.plan.area(spot).map(|area| self.middle(area))
    }

    // -- Dragging -----------------------------------------------------------------------------

    /// What something in the taskbar can be next to
    pub fn task_row(&self, thing: &Thing, items: &[Item]) -> Option<Row> {
        let square = self.shape().square() + GAP;
        let (length, count, at) = match thing {
            Thing::App(name) => {
                let mut kept = items.iter().filter(|i| i.is_kept);
                let at = kept.position(|i| i.app == *name)?;
                (square, self.pin_count(items), at)
            }
            Thing::Folder(path) => {
                let at = self.stacks.iter().position(|p| p == path)?;
                (square, self.stacks.len(), at)
            }
            Thing::Task(view) => {
                let Taskbar { buttons, plan, .. } = &self.taskbar;
                let at = buttons.iter().position(|b| b.view == *view)?;
                return Some(Row {
                    lengths: vec![plan.length + GAP; buttons.len()],
                    at,
                    places: plan.shown.clone(),
                });
            }
        };
        (at < count).then(|| Row {
            lengths: vec![length; count],
            at,
            places: 0..count,
        })
    }

    /// Whether several things like this are next to each other in a taskbar at the side
    pub fn is_in_columns(&self, thing: &Thing) -> bool {
        let is_square = !matches!(thing, Thing::Task(_));
        is_square && self.place.taskbar.is_some() && !self.place.side.is_level()
    }

    /// How far something there was moved, as if all were in one row
    pub fn along_columns(&self, x: f64, y: f64) -> f64 {
        let shape = self.shape();
        let unit = shape.square() + GAP;
        ((y / unit).round() * shape.lanes() as f64 + (x / unit).round()) * unit
    }

    /// What follows the pointer
    pub fn carried_task(&self, view: &str, page: &mut Page) {
        let Taskbar { plan, .. } = &self.taskbar;
        let Some(button) = self.taskbar.button(view) else {
            return;
        };
        let shape = self.shape();
        let [_, _, width, height] = shape.area(0.0, 0.0, plan.length, shape.across());
        let look = button_class(false, true, false);
        let class = format!("w-[{width}px] h-[{height}px] {TASK} {look}");
        page.view("carried-icon", &class, |page| {
            self.draw_task("carried-icon", button, height, page);
        });
    }

    // -- What someone does -----------------------------------------------------------------------

    /// The one that is in front of the others
    fn front<'a>(&self, windows: &'a [String]) -> Option<&'a String> {
        let order = |w: &&String| {
            let window = self.tree.get(w);
            window.and_then(|w| text(w, "order").parse::<i64>().ok())
        };
        windows.iter().max_by_key(order)
    }

    fn has_active(&self, windows: &[String]) -> bool {
        let mut windows = windows.iter().filter_map(|w| self.tree.get(w));
        windows.any(|w| is(w, "active") && !is(w, "minimized"))
    }

    /// Something is held over a button for a while.
    pub fn raise_task(&self, view: &str, seat: Option<&str>) {
        let Some(button) = self.taskbar.button(view) else {
            return;
        };
        if let Some(front) = self.front(&button.windows)
            && !self.has_active(&button.windows)
        {
            self.tell_window("activate", front, seat);
        }
    }

    /// Returns whether it was handled, or nothing if it wasn't about anything that only the taskbar has.
    pub fn task_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> Option<bool> {
        let seat = get(props, "seat");
        let button = get(props, "button").unwrap_or("0");
        match (kind, view) {
            ("click", "desktop") => {
                self.open(false, seat);
                self.ask_windows("show-desktop", seat);
                return Some(true);
            }
            ("click", "less" | "more") => {
                // One stays, so that one can see how far that was.
                let step = self.taskbar.plan.shown.len().saturating_sub(1).max(1);
                self.scroll_tasks(step, view == "more");
                return Some(true);
            }
            ("scroll", "tasks") => {
                if !self.taskbar.plan.is_too_full() {
                    return Some(false);
                }
                let far = |name| number(props, name).unwrap_or(0.0);
                self.taskbar.wheel -= far("delta-y") + far("delta-x");
                if self.taskbar.wheel.abs() >= WHEEL {
                    let is_on = self.taskbar.wheel > 0.0;
                    self.taskbar.wheel = 0.0;
                    self.scroll_tasks(1, is_on);
                }
                return Some(true);
            }
            _ => {}
        }
        let is_group = view.starts_with("group-");
        if !is_group && !view.starts_with("task-") && view != "desktop" {
            return None;
        }
        match kind {
            "pointerenter" => self.taskbar.hovered = Some(view.to_owned()),
            "pointerleave" if self.taskbar.hovered.as_deref() == Some(view) => {
                self.taskbar.hovered = None;
            }
            _ => {}
        }
        let Some(Button { app, windows, .. }) = self.taskbar.button(view).cloned() else {
            return Some(true);
        };
        match (kind, button) {
            ("pointerenter" | "pointerleave", _) => {}
            ("pointerdown", "0") => self.grip(view, Thing::Task(view.to_owned()), props),
            ("pointerdown", "2") if is_group => self.open_menu(&app, &[val("at", view)], seat),
            ("pointerdown", "2") => self.open_window_menu(&app, &windows[0], view, seat),
            ("click", "0") => {
                self.open(false, seat);
                if is_group {
                    self.open_group(&app, &windows, view, seat);
                } else {
                    let is_active = self.has_active(&windows) && !self.is_desktop_shown();
                    let message = if is_active { "minimize" } else { "activate" };
                    self.tell_window(message, &windows[0], seat);
                }
            }
            ("auxclick", "1") if !is_group => self.tell_window("close", &windows[0], seat),
            _ => return Some(false),
        }
        Some(true)
    }

    fn scroll_tasks(&mut self, by: usize, is_on: bool) {
        let first = &mut self.taskbar.first;
        // Too far is made right when it is drawn.
        *first = match is_on {
            true => *first + by,
            false => first.saturating_sub(by),
        };
    }

    /// The windows that share a button
    fn open_group(&mut self, app: &str, windows: &[String], view: &str, seat: Option<&str>) {
        let windows = windows.iter().filter_map(|w| self.tree.get(w));
        let all = windows.map(|window| {
            let title = cut(text(window, "title"), 60);
            (
                Some(Does::Show(window.id.clone())),
                title,
                is(window, "active"),
            )
        });
        let all: Vec<_> = all.collect();
        self.show_menu(app, &all, &[val("at", view)], seat);
    }

    /// What one can do with a window
    fn open_window_menu(&mut self, app: &str, window: &String, view: &str, seat: Option<&str>) {
        let Some(info) = self.tree.get(window) else {
            return;
        };
        let item = |does, label: &str| (Some(does), label.to_owned(), false);
        let line = (None, String::new(), false);
        let is_minimized = is(info, "minimized");
        let mut all = Vec::new();
        if is_minimized || !is(info, "active") {
            all.push(item(Does::Show(window.clone()), tr!("Show")));
        }
        if !is_minimized {
            all.push(item(Does::Minimize(window.clone()), tr!("Minimize")));
        }
        all.push(line.clone());
        if let Some(known) = self.app(app) {
            // Ours say themselves whether they can have more than one.
            if !is(known, "native") {
                all.push(item(Does::Launch(None, true), tr!("New Window")));
            }
            let is_kept = self.kept.iter().flatten().any(|k| k == app);
            let label = tr!("Keep in Taskbar").to_owned();
            all.push((Some(Does::Keep(!is_kept)), label, is_kept));
            all.push(line);
        }
        all.push(item(Does::CloseWindow(window.clone()), tr!("Close")));
        self.show_menu(app, &all, &[val("at", view)], seat);
    }

    // -- Drawing --------------------------------------------------------------------------------

    /// Remove what was in the taskbar if there is none now. Some of it has the same names as in the dock,
    /// so this has to be before that is drawn.
    pub fn clear_taskbar(&mut self, page: &mut Page) {
        if self.place.taskbar.is_none() {
            self.taskbar.parts.update("tasks", Vec::new(), page);
        }
    }

    pub fn draw_taskbar(&mut self, items: &[Item], page: &mut Page) {
        if self.place.taskbar.is_none() {
            return;
        }
        let parts = self.task_parts(items);
        self.taskbar.parts.update("tasks", parts, page);
    }

    fn task_parts(&mut self, items: &[Item]) -> Vec<Part> {
        let shape = self.shape();
        let is_still = std::mem::take(&mut self.taskbar.is_still);
        let look = Look {
            shape,
            has_moves: !is_still && !self.place.is_resting(),
        };
        let moves = self.moves(items, self.stacks.len());
        let shift = |row: &Option<Vec<f64>>, at: usize| row.as_ref()?.get(at).copied();
        let is_held = |id: &str| moves.held.as_deref() == Some(id);
        let spots = self.taskbar.plan.spots.clone();
        let mut parts = Vec::new();
        for (spot, area) in spots {
            parts.push(match spot {
                Spot::Start => self.start_part(&look, area),
                Spot::Pin(at) => {
                    let number = self.number(&items[at].app);
                    let id = format!("app-{number}");
                    let shift = shift(&moves.apps, at);
                    self.pin_part(&look, &items[at], &id, area, shift, is_held(&id))
                }
                Spot::Line(at) => {
                    let class = ("skin-separator", "");
                    look.part(&format!("taskbar-line-{at}"), area, None, class, |_, _| ())
                }
                Spot::Less | Spot::More => {
                    let (id, icon) = match (spot, shape.is_row) {
                        (Spot::Less, true) => ("less", "sf:chevron.left fd:go-previous"),
                        (Spot::Less, false) => ("less", "sf:chevron.up fd:go-up"),
                        (_, true) => ("more", "sf:chevron.right fd:go-next"),
                        (_, false) => ("more", "sf:chevron.down fd:go-down"),
                    };
                    let class = format!("{SMALL} skin-taskbar-button");
                    look.part(id, area, None, (&class, "click"), |id, page| {
                        let props = [val("name", icon), val("size", "10")];
                        page.put("icon", &format!("{id}-icon"), &props);
                    })
                }
                Spot::Task(at) => {
                    let button = &self.taskbar.buttons[at];
                    let shift = shift(&moves.tasks, at);
                    self.task_part(&look, button, area, shift, is_held(&button.view))
                }
                Spot::Continuing => {
                    let states = button_class(false, self.is_continuing_hovered, false);
                    let class = format!("{SMALL} {states}");
                    look.part(
                        continuing::VIEW,
                        area,
                        None,
                        (&class, HOVERS),
                        |id, page| {
                            self.draw_continuing(
                                id,
                                icon_size(area[3], 24.0),
                                "rounded-[5px]",
                                page,
                            );
                        },
                    )
                }
                Spot::Folder(at) => {
                    let id = format!("stack-{at}");
                    let shift = shift(&moves.folders, at);
                    self.folder_part(&look, at, &id, area, shift, is_held(&id))
                }
                Spot::Desktop => {
                    let is_hovered = self.taskbar.hovered.as_deref() == Some("desktop");
                    let states = button_class(self.is_desktop_shown(), is_hovered, false);
                    let class = format!("{SMALL} {states}");
                    look.part("desktop", area, None, (&class, HOVERS), |_, page| {
                        let icon = "sf:menubar.dock.rectangle fd:user-desktop";
                        let props = [val("name", icon), val("size", "16")];
                        page.put("icon", "desktop-icon", &props);
                    })
                }
            });
        }
        parts.extend(self.hint(items));
        parts
    }

    fn start_part(&self, look: &Look, area: Area) -> Part {
        let states = match (self.is_open, self.is_all_hovered) {
            (true, _) => "skin-start-button skin-start-button-pressed",
            (_, true) => "skin-start-button skin-start-button-hover",
            _ => "skin-start-button",
        };
        let class = format!("flex-row items-center justify-center gap-1.5 {states}");
        let small = look.shape.is_row && look.shape.thick < 36.0;
        // In a column, there is space for the name next to it.
        let is_alone = look.shape.start == StartLook::Round && look.shape.is_row;
        let logo = self.taskbar.logo.as_ref();
        let logo = logo.filter(|_| look.shape.start == StartLook::Logo);
        look.part("all", area, None, (&class, HOVERS), |_, page| {
            if let Some(logo) = logo {
                let class = format!(
                    "shrink-0 w-[{}px] h-[{}px] rounded-[3px] pointer-events-none",
                    LOGO.1, LOGO.0
                );
                let props = [val("class", class), logo.prop("background-image")];
                return page.put("view", "all-logo", &props);
            }
            let size = if small { "16" } else { "20" };
            let name = "fd:org.byo.Launcher sf:square.grid.3x3.fill";
            page.put("icon", "all-icon", &[val("name", name), val("size", size)]);
            if is_alone {
                return;
            }
            let class = "text-sm font-semibold text-fg whitespace-nowrap";
            page.text("all-label", "BYO/OS", class);
        })
    }

    fn pin_part(
        &self,
        look: &Look,
        item: &Item,
        id: &str,
        area: Area,
        shift: Option<f64>,
        is_held: bool,
    ) -> Part {
        let app = self.app(&item.app);
        let number = self.numbers.iter().position(|n| *n == item.app);
        let is_hovered = number.is_some() && self.hovered == number && !self.is_carrying();
        let states = button_class(false, is_hovered, false);
        let faint = draw::faint_if(is_held);
        let class = format!("{SMALL} {states}{faint}");
        let is_starting = app.is_some_and(|a| is(a, "starting"));
        look.part(id, area, shift, (&class, PRESSED), |id, page| {
            let size = icon_size(area[3], 24.0);
            let faint = if is_starting {
                "opacity-40"
            } else {
                "opacity-100"
            };
            let class = format!(
                "w-[{size}px] h-[{size}px] rounded-[5px] transition-opacity duration-500 {faint}"
            );
            draw::icon(&format!("{id}-icon"), app, &class, page);
            let place = "absolute top-0 end-0";
            draw::badge(&format!("{id}-badge"), app, place, page);
        })
    }

    fn folder_part(
        &self,
        look: &Look,
        at: usize,
        id: &str,
        area: Area,
        shift: Option<f64>,
        is_held: bool,
    ) -> Part {
        let is_hovered = self.hovered_stack == Some(at) && !self.is_carrying();
        let states = button_class(self.stack == Some(at), is_hovered, false);
        let class = format!("{SMALL} {states}{}", draw::faint_if(is_held));
        let events = "click, pointerdown, pointerenter, pointerleave, dragover";
        look.part(id, area, shift, (&class, events), |id, page| {
            let size = icon_size(area[3], 24.0) as u32;
            draw::folder_icon(&format!("{id}-icon"), &self.stacks[at], size, page);
        })
    }

    fn task_part(
        &self,
        look: &Look,
        button: &Button,
        area: Area,
        shift: Option<f64>,
        is_held: bool,
    ) -> Part {
        let is_hovered = self.taskbar.hovered.as_deref() == Some(&*button.view);
        let is_hovered = is_hovered && !self.is_carrying();
        let is_active = self.has_active(&button.windows) && !self.is_desktop_shown();
        let mut windows = button.windows.iter().filter_map(|w| self.tree.get(w));
        let wants_attention = windows.any(|w| is(w, "attention"));
        let states = button_class(is_active, is_hovered, wants_attention);
        let class = format!("{TASK} {states}{}", draw::faint_if(is_held));
        look.part(&button.view, area, shift, (&class, PRESSED), |id, page| {
            self.draw_task(id, button, area[3], page);
        })
    }

    /// What is in the button of a window or of several
    fn draw_task(&self, id: &str, button: &Button, height: f64, page: &mut Page) {
        let windows = button.windows.iter().filter_map(|w| self.tree.get(w));
        let windows: Vec<&Object> = windows.collect();
        let app = windows.first().and_then(|w| self.app_of(w));
        let with_icon = |o: &&&Object| !text(o, "icon").is_empty();
        let pictured = app.iter().chain(&windows).find(with_icon).copied();
        let size = icon_size(height, 20.0);
        let class = format!("w-[{size}px] h-[{size}px] shrink-0 rounded-[4px]");
        draw::icon(&format!("{id}-icon"), pictured, &class, page);
        let small = if height < 28.0 { "text-xs" } else { "text-sm" };
        if windows.len() > 1 {
            let class = format!("{small} font-semibold text-fg shrink-0");
            page.text(&format!("{id}-count"), &windows.len().to_string(), &class);
        }
        let name = match (app, &windows[..]) {
            (_, [window]) => text(window, "title"),
            (Some(app), _) => text(app, "name"),
            _ => &button.app,
        };
        let class = format!("flex-1 min-w-0 truncate {small} text-fg");
        page.text(&format!("{id}-title"), &cut(name, 80), &class);
        draw::badge(&format!("{id}-badge"), app, "shrink-0", page);
        if let Some(share) = self.progress(app, &button.app) {
            let class = "absolute left-1 right-1 bottom-[2px] h-[3px] rounded-full overflow-hidden \
                         bg-surface";
            page.view(&format!("{id}-far"), class, |page| {
                let props = [
                    val("class", "h-full rounded-full bg-accent"),
                    val("width", format!("{:.0}%", share * 100.0)),
                ];
                page.put("view", &format!("{id}-done"), &props);
            });
        }
    }

    /// The name of what the pointer is at, next to it. It isn't in that, as buttons cut off what is in them.
    fn hint(&self, items: &[Item]) -> Option<Part> {
        let is_busy = self.is_carrying() || self.is_open || self.menu.is_some();
        if is_busy || self.stack.is_some() || self.preview.open.is_some() {
            return None;
        }
        let plan = &self.taskbar.plan;
        let (spot, name) = if self.is_all_hovered {
            (Spot::Start, tr!("All Apps").to_owned())
        } else if self.is_continuing_hovered {
            (Spot::Continuing, self.continuing_name()?)
        } else if let Some(at) = self.hovered_stack {
            let path = self.stacks.get(at)?;
            let is_trash = draw::is_trash(path);
            let name = if is_trash {
                tr!("Trash").into()
            } else {
                draw::file_name(path)
            };
            (Spot::Folder(at), name)
        } else if let Some(app) = self.hovered.and_then(|number| self.numbers.get(number)) {
            let at = items.iter().position(|i| i.app == *app && i.is_kept)?;
            let name = self.app(app).map_or("", |a| text(a, "name"));
            (Spot::Pin(at), name.to_owned())
        } else {
            let view = self.taskbar.hovered.as_deref()?;
            if view == "desktop" {
                (Spot::Desktop, tr!("Show Desktop").to_owned())
            } else {
                let at = self.taskbar.buttons.iter().position(|b| b.view == view)?;
                let [window] = &self.taskbar.buttons[at].windows[..] else {
                    return None;
                };
                (
                    Spot::Task(at),
                    text(self.tree.get(window)?, "title").to_owned(),
                )
            }
        };
        let [x, y, width, height] = plan.area(spot)?;
        let middle = x + width / 2.0;
        let (up, down) = (y + height / 2.0 - 14.0, self.shape().thick + 6.0);
        // Not over the end of the screen
        let along = match middle {
            m if m < 130.0 => format!("start-[{PAD}px] justify-start"),
            m if m > self.width - 130.0 => format!("end-[{PAD}px] justify-end"),
            m => format!("start-[{}px] justify-center", (m - 130.0).round()),
        };
        let at = match self.place.side {
            Side::Bottom => format!("dir-auto bottom-[{down}px] {along}"),
            Side::Top => format!("dir-auto top-[{down}px] {along}"),
            Side::Left => format!("left-[{down}px] top-[{up}px] justify-start"),
            Side::Right => format!("right-[{down}px] top-[{up}px] justify-end"),
        };
        let class = format!("flex absolute w-[260px] {at} flex-row pointer-events-none");
        Some(Part::new("view", "hint-tip", |_, page| {
            draw::tip_in("hint", &name, &class, page);
        }))
    }
}

const TASK: &str = "flex-row items-center gap-1.5 px-1.5 overflow-clip";

/// How large an icon is in a button of this height
fn icon_size(height: f64, most: f64) -> f64 {
    (height - 6.0).clamp(16.0, most)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROW_SHAPE: Shape = Shape {
        long: 1000.0,
        thick: 40.0,
        is_row: true,
        start: StartLook::Label,
        status: 0.0,
        has_continuing: false,
    };

    #[test]
    fn an_app_on_a_phone_is_before_the_folders() {
        let shape = Shape {
            has_continuing: true,
            ..ROW_SHAPE
        };
        let (_, end) = shape.room(0, 1);
        let plan = Plan::new(&shape, 0, 1, 50, 0);
        let left = |spot| plan.area(spot).unwrap()[0];
        assert_eq!(left(Spot::Folder(0)), 929.0);
        assert_eq!(left(Spot::Continuing), 885.0);
        assert_eq!(end, 876.0);
        assert!(left(Spot::More) < left(Spot::Line(2)));
        assert!(left(Spot::Line(2)) < left(Spot::Continuing));
        assert!(left(Spot::Continuing) < left(Spot::Line(1)));
        // Without one, there is nothing of it.
        assert_eq!(
            Plan::new(&ROW_SHAPE, 0, 1, 50, 0).area(Spot::Continuing),
            None
        );
    }

    #[test]
    fn buttons_get_shorter() {
        let (start, end) = ROW_SHAPE.room(0, 0);
        assert_eq!((start, end), (107.0, 955.0));
        let room = end - start;
        assert_eq!(ROW_SHAPE.length(1, room), WIDE);
        assert_eq!(ROW_SHAPE.length(4, room), WIDE);
        assert_eq!(ROW_SHAPE.length(8, room), 103.0);
        let plan = Plan::new(&ROW_SHAPE, 0, 0, 8, 0);
        assert_eq!(plan.area(Spot::Task(0)), Some([107.0, 4.0, 103.0, 32.0]));
        assert_eq!(plan.area(Spot::Task(1)), Some([213.0, 4.0, 103.0, 32.0]));
        assert_eq!(plan.area(Spot::Desktop), Some([964.0, 4.0, 32.0, 32.0]));
        assert!(!plan.is_too_full());
        // The clock and so on are after all of that.
        let shape = Shape {
            status: 200.0,
            ..ROW_SHAPE
        };
        let plan = Plan::new(&shape, 0, 0, 1, 0);
        assert_eq!(plan.area(Spot::Desktop), Some([764.0, 4.0, 32.0, 32.0]));
        assert_eq!(shape.room(0, 0), (107.0, 755.0));
    }

    #[test]
    fn too_many_buttons() {
        let plan = Plan::new(&ROW_SHAPE, 0, 0, 50, 0);
        assert!(plan.is_too_full());
        assert_eq!(plan.shown, 0..15);
        assert!(plan.length >= LEAST);
        // Nothing goes over the arrow at the end.
        let last = plan.area(Spot::Task(14)).unwrap();
        assert!(last[0] + last[2] <= plan.area(Spot::More).unwrap()[0]);
        // Not further than to the last one
        assert_eq!(Plan::new(&ROW_SHAPE, 0, 0, 50, 99).shown, 35..50);
        // There is always one, on whatever screen.
        let tiny = Shape {
            long: 100.0,
            ..ROW_SHAPE
        };
        assert_eq!(Plan::new(&tiny, 3, 2, 5, 9).shown.len(), 1);
    }

    #[test]
    fn a_round_button_for_all_apps() {
        let shape = Shape {
            start: StartLook::Round,
            ..ROW_SHAPE
        };
        let plan = Plan::new(&shape, 1, 0, 1, 0);
        assert_eq!(plan.area(Spot::Start), Some([4.0, 4.0, 32.0, 32.0]));
        assert_eq!(plan.area(Spot::Pin(0)), Some([39.0, 4.0, 32.0, 32.0]));
        // As wide as the logo, with some space at both sides
        let shape = Shape {
            start: StartLook::Logo,
            ..ROW_SHAPE
        };
        let plan = Plan::new(&shape, 1, 0, 1, 0);
        assert_eq!(plan.area(Spot::Start), Some([4.0, 4.0, 57.0, 32.0]));
        assert_eq!(plan.area(Spot::Pin(0)), Some([64.0, 4.0, 32.0, 32.0]));
        assert_eq!(StartLook::parse("logo"), StartLook::Logo);
        assert_eq!(StartLook::parse("other"), StartLook::Label);
    }

    #[test]
    fn a_column() {
        let shape = Shape {
            long: 800.0,
            thick: COLUMN,
            is_row: false,
            start: StartLook::Label,
            status: 0.0,
            has_continuing: false,
        };
        assert_eq!(shape.lanes(), 4);
        let plan = Plan::new(&shape, 5, 0, 2, 0);
        assert_eq!(plan.area(Spot::Start), Some([4.0, 4.0, 168.0, 32.0]));
        assert_eq!(plan.area(Spot::Pin(1)), Some([39.0, 39.0, 32.0, 32.0]));
        assert_eq!(plan.area(Spot::Pin(4)), Some([4.0, 74.0, 32.0, 32.0]));
        assert_eq!(plan.area(Spot::Task(0)), Some([4.0, 118.0, 168.0, 32.0]));
        assert_eq!(plan.area(Spot::Task(1)), Some([4.0, 153.0, 168.0, 32.0]));
    }

    #[test]
    fn windows_of_an_app_share_a_button() {
        let apps = ["a", "b", "a", "c", "b", "a"];
        let of = |how, room| grouped(&apps, how, room, &ROW_SHAPE);
        let each: Vec<Vec<usize>> = (0..6).map(|i| vec![i]).collect();
        assert_eq!(of(Grouping::Never, 10.0), each);
        assert_eq!(of(Grouping::Full, 1000.0), each);
        // Only as much as is needed, and the one with the most first
        let some = [vec![0, 2, 5], vec![1], vec![3], vec![4]];
        assert_eq!(of(Grouping::Full, 450.0), some);
        let all = [vec![0, 2, 5], vec![1, 4], vec![3]];
        assert_eq!(of(Grouping::Full, 10.0), all);
        assert_eq!(of(Grouping::Always, 1000.0), all);
        assert!(grouped(&[], Grouping::Always, 10.0, &ROW_SHAPE).is_empty());
    }

    #[test]
    fn new_windows_are_next_to_those_of_their_app() {
        let mut bar = Taskbar::default();
        bar.arrange(&[("a", "1"), ("b", "2")]);
        bar.arrange(&[("a", "1"), ("a", "3"), ("b", "2"), ("c", "4")]);
        assert_eq!(bar.order, ["1", "3", "2", "4"]);
        let button = |window: &str| Button {
            view: format!("task-{window}"),
            app: String::new(),
            windows: vec![window.into()],
        };
        bar.buttons = ["1", "3", "2", "4"].map(button).to_vec();
        bar.put(0, 2);
        assert_eq!(bar.order, ["3", "2", "1", "4"]);
        bar.arrange(&[("a", "1"), ("b", "2"), ("c", "4")]);
        assert_eq!(bar.order, ["2", "1", "4"]);
    }

    #[test]
    fn the_theme_decides_if_nobody_has_chosen() {
        let mut bar = Taskbar::default();
        assert!(!bar.is_wanted("") && bar.is_wanted("taskbar"));
        assert!(bar.set("dock-style", "dock") && !bar.is_wanted("taskbar"));
        assert!(bar.set("dock-style", "taskbar") && bar.is_wanted(""));
        assert!(bar.set("dock-style", "auto") && !bar.is_wanted("dock"));
        assert!(bar.wants_icons("icons") && !bar.wants_icons("taskbar"));
        assert!(bar.set("dock-style", "icons") && bar.wants_icons("") && !bar.is_wanted("taskbar"));
        assert!(!bar.set("dock-what", "x"));
        assert_eq!(thickness(Side::Top, Some(30.0)), 30.0);
        assert_eq!(thickness(Side::Bottom, Some(500.0)), USUAL);
        assert_eq!(thickness(Side::Left, Some(30.0)), COLUMN);
    }
}
