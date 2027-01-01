//! The icons next to the clock: which ones there are, in which order, and what happens if there isn't enough space.
//!
//! Each is in a `slot`, which stays the same whatever is in it, so that it can be dragged. Those that are the furthest
//! from the clock go behind an arrow first, into a small card. The settings know about them from `tray-entry` objects.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;
use std::io::Write;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::order;
use byo_kit::{tr_later, tr_now};

use crate::draw::{self, HEIGHT, LOOK, Look, Part, Places};
use crate::taskbar::{Area, Side};
use crate::{Object, Panel, controls, is, live, prop, tasks, text, weather, windows};

/// The settings, in the domain `panel`
const ORDER: &str = "tray-order";
const ICONS: &str = "tray-icons";

/// What follows the pointer, and the view in it that has the icon meanwhile
const DRAG: &str = "tray-drag";
const HELD: &str = "tray-held";
/// Nobody else takes it.
const TYPE: &str = "application/x-byo-tray-icon";

/// Around the bar, and between the icons. An arrow is as wide as most of them.
const EDGE: f64 = 8.0;
const GAP: f64 = 4.0;
const ICON: f64 = 28.0;
/// Between the menus and the icons
const SPACE: f64 = 12.0;
/// However long the menus are, there is space for the arrow and three icons.
const LEAST: f64 = 4.0 * (ICON + GAP);
/// Something only comes back if there is this much more space than it needs. The clock isn't always as wide, and icons
/// shouldn't come and go with it.
const SLACK: f64 = 16.0;
/// How wide the clock is until we know it
const CLOCK: f64 = 130.0;

/// The card with the rest: how far it is from the top, how high it is, and what is around the icons in it
const TOP: f64 = 36.0;
const TALL: f64 = 40.0;
const AROUND: f64 = 5.0;
/// How far below the bar one can drop something, so that it still goes there
const OUT: f64 = 28.0;
/// In a taskbar: around everything, and how much of it icons and the clock take at most
pub const PAD: f64 = 4.0;
const SHARE: f64 = 0.4;

/// How long icons take to go back, with some more
const SETTLES: Duration = Duration::from_millis(250);
/// What is let go at the place where it was pressed is a click at once, but nobody wanted one.
const NO_CLICK: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Also if there is nothing in it. Then it looks like that.
    Show,
    Needed,
    Hide,
}

impl Mode {
    fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "show" => Self::Show,
            "needed" => Self::Needed,
            "hide" => Self::Hide,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Show => "show",
            Self::Needed => "needed",
            Self::Hide => "hide",
        }
    }

    /// What there is to see, out of what is there if it is needed, and otherwise
    fn choose(self, needed: Option<Part>, empty: impl FnOnce() -> Part) -> Option<Part> {
        match self {
            Self::Show => Some(needed.unwrap_or_else(empty)),
            Self::Needed => needed,
            Self::Hide => None,
        }
    }
}

/// Icons of our own: what they are called in the settings and for people, an icon for a list of them, and what they do
/// if nobody has chosen anything
struct Own(&'static str, &'static str, &'static str, Mode);

const MEDIA: Own = Own(
    "media",
    tr_later!("Now Playing"),
    "sf:music.note fd:multimedia-player",
    Mode::Needed,
);
const TASKS: Own = Own(
    "tasks",
    // Translators: What takes the computer a while, such as copying files
    tr_later!("Tasks"),
    "sf:hourglass fd:appointment-soon",
    Mode::Show,
);
const NOTIFICATIONS: Own = Own(
    "notifications",
    tr_later!("Notifications"),
    "sf:bell fd:preferences-system-notifications",
    Mode::Show,
);
const SPACES: Own = Own(
    "spaces",
    tr_later!("Workspaces"),
    "sf:rectangle.split.3x1 fd:preferences-desktop",
    Mode::Needed,
);
const WINDOWS: Own = Own(
    "windows",
    // Translators: Windows on the screen, not the system of Microsoft
    tr_later!("Windows"),
    "sf:rectangle.3.group fd:preferences-system-windows",
    Mode::Show,
);
const CONTROLS: Own = Own(
    "controls",
    tr_later!("Quick settings"),
    "sf:slider.horizontal.3 fd:preferences-system",
    Mode::Show,
);
const LIVE: Own = Own(
    "live",
    tr_later!("Live Activities"),
    "sf:timer fd:appointment-soon",
    Mode::Needed,
);
const SCHEME: Own = Own(
    "scheme",
    tr_later!("Appearance"),
    "sf:circle.lefthalf.filled fd:weather-clear-night",
    Mode::Show,
);

const WEATHER: Own = Own(
    "weather",
    tr_later!("Weather"),
    "sf:cloud.sun.fill fd:weather-few-clouds",
    Mode::Show,
);

/// Tray icons of our daemons, by their `app-id`. What others say about themselves can change with what they do.
const KNOWN: [Own; 2] = [
    Own(
        "org.byo.Clipboard",
        tr_later!("Clipboard"),
        "sf:doc.on.clipboard fd:edit-paste",
        Mode::Show,
    ),
    Own(
        "byo-input",
        tr_later!("Input method"),
        "sf:keyboard fd:input-keyboard",
        Mode::Show,
    ),
];

#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    /// The view that it is in
    slot: String,
    /// In the settings. It is the same whenever a program runs.
    name: String,
    label: String,
    /// Names of an icon, or a picture
    icon: String,
    usual: Mode,
    mode: Mode,
    /// It is always the same, so it is never less needed.
    is_plain: bool,
    /// One of the icons of the button with this name, which has no place of its own
    of: Option<&'static str>,
    /// It says that something is recorded, so nobody can hide it or put it elsewhere.
    is_fixed: bool,
    part: Option<Part>,
}

/// Something that someone has pressed, and maybe drags. There is only one at a time, whoever it is.
struct Carried {
    slot: String,
    seat: Option<String>,
    /// Where the pointer was on the screen, and in the slot
    from: (f64, f64),
    inside: (f64, f64),
    is_moving: bool,
    /// The name of what it would be next to, and whether it goes after that
    next_to: Option<(String, bool)>,
    /// How far others have to go for that
    shifts: HashMap<String, f64>,
}

#[derive(Default)]
pub struct Tray {
    order: Vec<String>,
    modes: BTreeMap<String, Mode>,
    /// Of slots, the menus, the clock and the bar, as the layout has them
    widths: HashMap<String, f64>,
    /// Where the screen of the bar begins
    pub corner: (f64, f64),
    /// The slots that there isn't enough space for
    rest: Vec<String>,
    pub is_open: bool,
    pub is_media_open: bool,
    carried: Option<Carried>,
    /// When something was let go
    dropped_at: Option<Instant>,
    /// The layout has to have everything back before the `drag` goes.
    ends_drag: bool,
    settles_until: Option<Instant>,
    told: Vec<Vec<Prop>>,
    /// The class of the card, as it was sent
    card: String,
    /// Where the bar is in the taskbar, if it is there
    pub area: Option<Area>,
    /// That has just gone, with the bar in it. There may be a new one already.
    pub is_lost: bool,
    /// The taskbar was told to stay.
    pub is_holding: bool,
}

/// A small button, for something that there is nothing in now
fn empty(id: &str, icon: &str, is_open: bool, look: &Look) -> Part {
    let back = if is_open { look.open } else { "" };
    let commands = format!(
        "+view {id} events=click
            class=\"flex items-center justify-center flex-none w-7 h-6 skin-menu-bar-item {back}\" {{
            +icon {id}-i name=\"{icon}\" size=18 class=\"opacity-50 pointer-events-none\" }}"
    );
    Part::new(id, commands)
}

impl Tray {
    fn mode(&self, name: &str, usual: Mode) -> Mode {
        self.modes.get(name).copied().unwrap_or(usual)
    }

    fn own(&self, own: &Own, f: impl FnOnce(Mode) -> Option<Part>) -> Entry {
        let Own(name, label, icon, usual) = *own;
        let mode = self.mode(name, usual);
        Entry {
            slot: format!("slot-{name}"),
            name: name.to_owned(),
            label: tr_now!(label).to_owned(),
            icon: icon.to_owned(),
            usual,
            mode,
            is_plain: false,
            of: None,
            is_fixed: false,
            part: f(mode),
        }
    }

    /// The same for something that is always there or never
    fn plain(&self, own: &Own, part: Part) -> Entry {
        Entry {
            is_plain: true,
            ..self.own(own, |mode| (mode != Mode::Hide).then_some(part))
        }
    }

    fn width(&self, view: &str) -> f64 {
        self.widths.get(view).copied().unwrap_or(ICON)
    }

    pub fn is_carrying(&self) -> bool {
        self.carried.as_ref().is_some_and(|c| c.is_moving)
    }

    /// The part that follows the pointer, as it isn't in its slot
    fn is_held(&self, slot: &str) -> bool {
        self.is_carrying() && self.carried.as_ref().is_some_and(|c| c.slot == slot)
    }

    /// How many have to go behind the arrow, from the start
    fn too_many(&self, slots: &[&str], room: f64) -> usize {
        let widths = slots.iter().map(|s| self.width(s) + GAP);
        let all: f64 = widths.clone().sum();
        if all <= room {
            return 0;
        }
        let mut left = all + ICON + GAP;
        let mut count = 0;
        for width in widths {
            if left <= room {
                break;
            }
            left -= width;
            count += 1;
        }
        count
    }

    /// Find out what there is space for.
    fn arrange(&mut self, entries: &[Entry]) {
        let slots: Vec<&str> = shown(entries).map(|e| e.slot.as_str()).collect();
        let old = self.rest.len();
        let count = match self.room() {
            // Nothing moves away from the pointer.
            _ if self.is_carrying() => old,
            None => 0,
            Some(room) => {
                let least = self.too_many(&slots, room);
                let most = self.too_many(&slots, room - SLACK).max(least);
                old.clamp(least, most)
            }
        };
        let rest = slots.iter().take(count).map(|s| (*s).to_owned());
        self.rest = rest.collect();
        self.is_open &= !self.rest.is_empty();
    }

    /// The bar has a new place, and so another size.
    pub fn forget_bar(&mut self) {
        self.widths.remove("bar");
        self.is_holding = false;
    }

    /// There is no bar any more, and no icons in it.
    pub fn leave(&mut self) {
        self.forget_bar();
        self.card.clear();
        self.area = None;
    }

    fn clock(&self) -> f64 {
        self.widths.get("time").copied().unwrap_or(CLOCK)
    }

    /// How much space there is for icons, once that is known
    fn room(&self) -> Option<f64> {
        if let Some(area) = &self.area {
            return Some(match area.side.is_level() {
                true => (area.width * SHARE - 2.0 * PAD - self.clock()).max(LEAST),
                // The clock is below them.
                false => area.width - 2.0 * PAD + GAP,
            });
        }
        let menus = self.widths.get("menus").copied().unwrap_or(0.0);
        let all = self.widths.get("bar")? - 2.0 * EDGE - self.clock();
        Some((all - menus - SPACE).max(LEAST).min(all))
    }

    /// Where what the bar is in ends on the right
    fn right(&self) -> f64 {
        match &self.area {
            Some(area) => area.x + area.width,
            None => self.widths.get("bar").copied().unwrap_or(0.0),
        }
    }

    /// Where a pointer is on the screen. In a bar that begins at the right, it is how far from there: everything here is as if it
    /// began at the left.
    fn point(&self, props: &[Prop]) -> Option<(f64, f64)> {
        let side = |name| byo_kit::props::number(props, name);
        let (x, y) = (
            side("client-x")? - self.corner.0,
            side("client-y")? - self.corner.1,
        );
        let start = self.area.as_ref().map_or(0.0, |a| a.x);
        let is_level = self.area.as_ref().is_none_or(|a| a.side.is_level());
        Some(match is_level && byo_kit::mirror::is_rtl(props) {
            true => (start + self.right() - x, y),
            false => (x, y),
        })
    }

    /// Where the clock begins, or whatever is after the last icon and its gap
    fn end(&self) -> f64 {
        match &self.area {
            Some(area) if !area.side.is_level() => self.right() - PAD + GAP,
            Some(_) => self.right() - PAD - self.clock(),
            None => self.right() - EDGE - self.clock(),
        }
    }

    /// Where the icons in the bar begin, from the left to the right, and then where what is after them does
    fn places(&self, slots: &[&str]) -> Vec<f64> {
        let mut at = self.end();
        let mut places = vec![at];
        for slot in slots.iter().rev() {
            at -= self.width(slot) + GAP;
            places.push(at);
        }
        places.reverse();
        places
    }

    /// Where the card is: its left and right side
    fn card(&self, bar: &[&str]) -> (f64, f64) {
        let width: f64 = self.rest.iter().map(|s| self.width(s) + GAP).sum();
        let width = width - GAP + 2.0 * AROUND;
        match &self.area {
            Some(area) if area.side == Side::Left => {
                let left = area.x + area.width + EDGE;
                return (left, left + width);
            }
            Some(area) if area.side == Side::Right => {
                return (area.x - EDGE - width, area.x - EDGE);
            }
            _ => {}
        }
        // Below the arrow
        let right = self.places(bar)[0] - GAP;
        let left = (right - width).max(EDGE);
        (left, left + width)
    }

    /// From where to where the card is, from the top
    fn card_rows(&self) -> std::ops::Range<f64> {
        let top = match &self.area {
            None => TOP,
            Some(area) => match area.side {
                Side::Top => area.y + area.height + GAP,
                Side::Bottom => area.y - GAP - TALL,
                Side::Left | Side::Right => area.y + area.height - EDGE - TALL,
            },
        };
        top..top + TALL
    }

    /// The pointer is too far away from the bar for something to go there.
    fn is_far(&self, x: f64, y: f64) -> bool {
        match &self.area {
            None => y > HEIGHT as f64 + OUT,
            Some(area) => match area.side {
                Side::Top => y > area.y + area.height + OUT,
                Side::Bottom => y < area.y - OUT,
                Side::Left => x > area.x + area.width + OUT,
                Side::Right => x < area.x - OUT,
            },
        }
    }

    /// The class of what the rest is in
    fn card_class(&self, entries: &[Entry]) -> String {
        if !self.is_open {
            return "hidden".to_owned();
        }
        let slots: Vec<&str> = shown(entries).map(|e| e.slot.as_str()).collect();
        let (left, right) = self.card(&slots[self.rest.len().min(slots.len())..]);
        let right = (self.right() - right).max(EDGE);
        let at = match &self.area {
            None => format!("top-[{TOP}px] end-[{right:.0}px]"),
            Some(area) => match area.side {
                Side::Top => {
                    let top = self.card_rows().start;
                    format!("top-[{top:.0}px] end-[{right:.0}px]")
                }
                Side::Bottom => {
                    let far = area.height + GAP;
                    format!("bottom-[{far:.0}px] end-[{right:.0}px]")
                }
                Side::Left => format!("bottom-[{EDGE}px] left-[{left:.0}px]"),
                Side::Right => format!("bottom-[{EDGE}px] right-[{right:.0}px]"),
            },
        };
        let direction = match &self.area {
            Some(area) if !area.side.is_level() => "dir-ltr",
            _ => "dir-auto",
        };
        format!(
            "absolute {at} h-[{TALL}px] {direction} px-1 flex flex-row items-center \
             gap-1 pointer-events-auto {}",
            LOOK.card
        )
    }

    /// Find the place that something would go to if it was let go here.
    fn aim(&mut self, entries: &[Entry], (x, y): (f64, f64)) {
        let Some(mut carried) = self.carried.take() else {
            return;
        };
        (carried.next_to, carried.shifts) = self.find_place(entries, &carried, (x, y));
        self.carried = Some(carried);
    }

    fn find_place(
        &self,
        entries: &[Entry],
        carried: &Carried,
        (x, y): (f64, f64),
    ) -> (Option<(String, bool)>, HashMap<String, f64>) {
        let nowhere = || (None, HashMap::new());
        let all: Vec<&Entry> = shown(entries).collect();
        let (rest, bar) = all.split_at(self.rest.len().min(all.len()));
        let slots: Vec<&str> = bar.iter().map(|e| e.slot.as_str()).collect();
        // Some stay next to the clock.
        let bar = &bar[..bar.iter().filter(|e| !e.is_fixed).count()];
        let (left, right) = self.card(&slots);
        // Also between it and the bar
        let rows = self.card_rows();
        let rows = rows.start - GAP..rows.end;
        let is_on_card = self.is_open && (left..right).contains(&x) && rows.contains(&y);
        if !is_on_card && self.is_far(x, y) {
            return nowhere();
        }
        let row = if is_on_card { rest } else { bar };
        let own = self.width(&carried.slot) + GAP;
        let mut shifts = HashMap::new();
        if let Some(from) = row.iter().position(|e| e.slot == carried.slot) {
            let lengths = row.iter().map(|e| self.width(&e.slot) + GAP);
            let lengths: Vec<f64> = lengths.collect();
            let to = order::nearest(&lengths, from, x - carried.from.0, 0..row.len());
            let moves = order::shifts(&lengths, from, to);
            shifts.extend(row.iter().zip(moves).map(|(e, by)| (e.slot.clone(), by)));
            let others = row.iter().filter(|e| e.slot != carried.slot);
            let others: Vec<&&Entry> = others.collect();
            let next = match to.checked_sub(1) {
                Some(before) => others.get(before).map(|e| (e.name.clone(), true)),
                None => others.first().map(|e| (e.name.clone(), false)),
            };
            return (next, shifts);
        }
        // It comes from the other row. Its middle is there now:
        let middle = x - carried.inside.0 + (own - GAP) / 2.0;
        if is_on_card {
            // Something else has to come out of there, or nothing changes. So it can't be the last one.
            let mut at = left + AROUND;
            for entry in row {
                at += self.width(&entry.slot) + GAP;
                if middle < at {
                    return (Some((entry.name.clone(), false)), shifts);
                }
            }
            return (row.last().map(|e| (e.name.clone(), false)), shifts);
        }
        let places = self.places(&slots);
        let far = |at: &usize| (places[*at] - own + (own - GAP) / 2.0 - middle).abs();
        let to = (0..=row.len()).min_by(|a, b| far(a).total_cmp(&far(b)));
        let to = to.unwrap_or(0);
        // The bar grows to the left.
        shifts.extend(row[..to].iter().map(|e| (e.slot.clone(), -own)));
        shifts.insert("slot-more".to_owned(), -own);
        let next = match to.checked_sub(1) {
            Some(before) => row.get(before).map(|e| (e.name.clone(), true)),
            None => row.first().map(|e| (e.name.clone(), false)),
        };
        (next, shifts)
    }

    /// A view that something is in. It only moves while someone drags something.
    fn slot(&self, id: &str, is_fixed: bool) -> Part {
        let events = if is_fixed {
            "resize"
        } else {
            "resize, pointerdown"
        };
        let size = match self.is_held(id) {
            true => format!("w-[{:.1}px]", self.width(id)),
            false => String::new(),
        };
        let mut moves = String::new();
        if self.is_carrying() || self.settles_until.is_some() {
            let shifts = self.carried.as_ref().map(|c| &c.shifts);
            let shift = shifts.and_then(|s| s.get(id)).copied().unwrap_or(0.0);
            let _ = write!(
                moves,
                "translate-start={shift} transition=\"translate-start 150ms ease-out\""
            );
        }
        let commands = format!(
            "+view {id} events=\"{events}\" {moves}
                class=\"flex flex-row items-center flex-none {size}\""
        );
        Part {
            keeps: true,
            ..Part::new(id, commands)
        }
    }

    pub fn next_move(&self) -> Option<Instant> {
        self.settles_until
    }

    pub fn settle(&mut self, now: Instant) {
        self.settles_until = self.settles_until.filter(|at| *at > now);
    }
}

/// Those that there is something to see of, from the left to the right
fn shown(entries: &[Entry]) -> impl Iterator<Item = &Entry> {
    entries.iter().filter(|e| e.part.is_some())
}

/// The places that slots are in, and what is in the slots
pub fn places(tray: &Tray, entries: &[Entry], look: &Look, clock: Part) -> Places {
    let (mut right, mut rest, mut inside) = (Vec::new(), Vec::new(), Vec::new());
    let mut held = Vec::new();
    if !tray.rest.is_empty() {
        let back = if tray.is_open { look.open } else { "" };
        let arrow = format!(
            "+view more events=\"click, pointerdown\"
                class=\"flex items-center justify-center flex-none w-7 h-6 skin-menu-bar-item {back}\" {{
                +icon more-i name=\"{}\" size=14 class=\"pointer-events-none\" }}",
            // Where the card opens
            match tray.area.as_ref().map(|a| a.side) {
                None | Some(Side::Top) => "sf:chevron.down fd:pan-down",
                Some(Side::Bottom) => "sf:chevron.up fd:pan-up",
                Some(Side::Left) => "sf:chevron.right fd:pan-end",
                Some(Side::Right) => "sf:chevron.left fd:pan-start",
            }
        );
        right.push(tray.slot("slot-more", true));
        inside.push(("slot-more".to_owned(), vec![Part::new("more", arrow)]));
    }
    for entry in shown(entries) {
        let slot = tray.slot(&entry.slot, entry.is_fixed);
        match tray.rest.contains(&entry.slot) {
            true => rest.push(slot),
            false => right.push(slot),
        }
        let part = entry.part.clone().into_iter().collect();
        match tray.is_held(&entry.slot) {
            true => {
                inside.push((entry.slot.clone(), Vec::new()));
                held = part;
            }
            false => inside.push((entry.slot.clone(), part)),
        }
    }
    // In a column, it is below the icons.
    let is_below = tray.area.as_ref().is_some_and(|a| !a.side.is_level());
    let mut below = Vec::new();
    match is_below {
        true => below.push(clock),
        false => right.push(clock),
    }
    let mut places = vec![("right".to_owned(), right), ("rest".to_owned(), rest)];
    places.push(("clock-place".to_owned(), below));
    places.extend(inside);
    if tray.is_carrying() {
        places.push((HELD.to_owned(), held));
    }
    places
}

impl<W: Write> Panel<W> {
    /// All that there could be, in the order that people have chosen. What the computer doesn't have isn't here.
    pub fn tray_entries(&self, look: &Look) -> Vec<Entry> {
        let tray = &self.tray;
        let number = |o: &Object| self.numbers.get(&o.id).copied().unwrap_or_default();
        let mut entries = Vec::new();

        // What plays is more interesting than what doesn't.
        let players = self.all("media-player");
        let with = |status: &str| players.iter().rfind(|p| text(p, "status") == status);
        let player = with("playing").or_else(|| with("paused"));
        let player = player.map(|p| draw::player(p, number(p), look));
        entries.push(tray.own(&MEDIA, |mode| {
            mode.choose(player, || empty("media", MEDIA.2, tray.is_media_open, look))
        }));
        for item in self.all("tray-item") {
            entries.push(self.tray_entry(item, number(item), look));
        }
        // Those of programs that don't run now, so that one can change one's mind
        for (name, mode) in &tray.modes {
            let is_own = OWN_NAMES.contains(&name.as_str());
            if is_own || entries.iter().any(|e| e.name == *name) {
                continue;
            }
            entries.push(Entry {
                slot: String::new(),
                name: name.clone(),
                label: self.name_of_app(name).unwrap_or(name).to_owned(),
                icon: String::new(),
                usual: Mode::Needed,
                mode: *mode,
                is_plain: false,
                of: None,
                is_fixed: false,
                part: None,
            });
        }
        // They are around the camera, if there is one.
        let live = match self.bar_cutout() {
            None => live::in_bar(&live::active(self)),
            Some(_) => None,
        };
        let all = self.all("task");
        let button = (!all.is_empty()).then(|| tasks::button(&all, self.are_tasks_open, look));
        entries.push(tray.own(&TASKS, |mode| {
            mode.choose(button, || {
                empty("tasks", TASKS.2, self.are_tasks_open, look)
            })
        }));
        entries.push(tray.own(&LIVE, |mode| live.filter(|_| mode != Mode::Hide)));
        let count = self.all("notification").len();
        let bell = (count > 0).then(|| draw::bell(count, look));
        entries.push(tray.own(&NOTIFICATIONS, |mode| {
            mode.choose(bell, || {
                empty("bell", NOTIFICATIONS.2, self.is_list_open, look)
            })
        }));
        if let Some((spaces, button)) = windows::buttons(self, look) {
            entries.push(tray.own(&SPACES, |mode| {
                let is_needed = self.spaces_here().len() > 1;
                let is_shown = match mode {
                    Mode::Show => true,
                    Mode::Needed => is_needed,
                    Mode::Hide => false,
                };
                is_shown.then_some(spaces)
            }));
            entries.push(tray.plain(&WINDOWS, button));
        }
        let is_shown = |name: &str, is_needed: bool| match tray.mode(name, Mode::Show) {
            Mode::Show => true,
            Mode::Needed => is_needed,
            Mode::Hide => false,
        };
        let button = controls::button(&self.controls, &self.tree, is_shown, look);
        entries.push(tray.plain(&CONTROLS, button));
        if self.look().is_some() {
            entries.push(tray.plain(&SCHEME, draw::scheme(look)));
        }
        if weather::has_place(&self.tree) {
            entries.push(Entry {
                is_plain: true,
                ..tray.own(&WEATHER, |_| {
                    weather::button(&self.forecast, &self.tree, look)
                })
            });
        }

        let usual: Vec<String> = entries.iter().map(|e| e.name.clone()).collect();
        let order = order::merged(&tray.order, &usual);
        entries.sort_by_key(|e| (e.is_fixed, order.iter().position(|n| *n == e.name)));
        entries
    }

    fn tray_entry(&self, item: &Object, number: u32, look: &Look) -> Entry {
        // Someone has to see it for as long as something is recorded.
        let is_fixed = item.id.starts_with("capture:");
        let name = ["app-id", "title"].map(|n| text(item, n));
        let name = name.into_iter().find(|n| !n.is_empty()).unwrap_or("?");
        let known = KNOWN.iter().find(|k| k.0 == name);
        let usual = known.map_or(Mode::Needed, |k| k.3);
        // Not one of ours that is only called like that
        let name = match OWN_NAMES.contains(&name) {
            true => format!("app {name}"),
            // Each has a line of its own in the settings.
            false => name.replace('\n', " "),
        };
        let mode = match is_fixed {
            true => Mode::Show,
            false => self.tray.mode(&name, usual),
        };
        let is_empty = text(item, "status") == "passive" || is(item, "empty");
        let is_shown = match mode {
            Mode::Show => true,
            Mode::Needed => !is_empty,
            Mode::Hide => false,
        };
        let is_open = self.menu.as_ref().is_some_and(|(m, _)| *m == item.id);
        let app = byo_kit::apps::find(self.tree.objects_of_type("application"), item);
        let labels = [
            known.map_or("", |k| k.1),
            app.map_or("", |a| text(a, "name")),
            text(item, "title"),
        ];
        let label = labels.into_iter().find(|l| !l.is_empty()).unwrap_or(&name);
        Entry {
            slot: format!("slot-t{number}"),
            label: label.to_owned(),
            icon: known.map_or(text(item, "icon"), |k| k.2).to_owned(),
            usual,
            mode,
            is_plain: false,
            of: None,
            is_fixed,
            part: is_shown.then(|| draw::tray_item(item, number, is_open, is_empty, look)),
            name,
        }
    }

    /// Those of others that people want to see, with their numbers and what they are called, for a phone
    pub fn tray_of_others(&self, look: &Look) -> Vec<(&Object, u32, String)> {
        let items = self.all("tray-item").into_iter();
        let entries = items.map(|item| {
            let number = self.numbers.get(&item.id).copied().unwrap_or_default();
            (item, number, self.tray_entry(item, number, look))
        });
        // What is recorded has a sign of its own there.
        let shown = entries.filter(|(.., entry)| entry.part.is_some() && !entry.is_fixed);
        shown.map(|(o, n, entry)| (o, n, entry.label)).collect()
    }

    fn name_of_app(&self, name: &str) -> Option<&str> {
        let apps = self.tree.objects_of_type("application").into_iter();
        let ranked = apps.filter_map(|a| {
            let rank = byo_kit::apps::rank(name, text(a, "app-id"), &a.id)?;
            Some((rank, text(a, "name")))
        });
        let name = ranked.min().map(|(_, name)| name);
        name.filter(|n| !n.is_empty())
    }

    /// Find out where everything goes. This comes before it is drawn.
    pub fn arrange_tray(&mut self) -> Vec<Entry> {
        let entries = self.tray_entries(&LOOK);
        let is_gone = |c: &Carried| !shown(&entries).any(|e| e.slot == c.slot);
        if self.tray.carried.as_ref().is_some_and(is_gone) {
            self.end_carrying(Instant::now());
        }
        let is_silent = |e: &Entry| e.part.as_ref().is_some_and(|p| p.id == MEDIA.0);
        self.tray.is_media_open &= entries.iter().any(is_silent);
        self.tray.arrange(&entries);
        let card = self.tray.card_class(&entries);
        if card != self.tray.card {
            let class = [Prop::val("class", card.as_str())];
            self.batch(|em| em.patch("view", "rest", &class));
            self.tray.card = card;
        }
        self.tell_tray(&entries);
        entries
    }

    /// Say which ones there are, for whoever lets people choose.
    fn tell_tray(&mut self, entries: &[Entry]) {
        let mut all: Vec<Entry> = Vec::new();
        for entry in entries.iter().filter(|e| !e.is_fixed) {
            // Several with the same name are one there.
            if all.iter().any(|a| a.name == entry.name) {
                continue;
            }
            all.push(entry.clone());
            if entry.name != CONTROLS.0 {
                continue;
            }
            for (name, label, icon) in controls::icons(&self.tree) {
                let own = Own(name, label, icon, Mode::Show);
                all.push(Entry {
                    of: Some(CONTROLS.0),
                    ..self.tray.own(&own, |_| None)
                });
            }
        }
        let new: Vec<Vec<Prop>> = all
            .iter()
            .enumerate()
            .map(|(i, entry)| {
                let modes = match entry.is_plain {
                    true => "show hide",
                    false => "show needed hide",
                };
                let mut props = vec![
                    Prop::val("name", entry.name.as_str()),
                    Prop::val("label", entry.label.as_str()),
                    Prop::val("order", i.to_string()),
                    Prop::val("mode", entry.mode.name()),
                    Prop::val("usual", entry.usual.name()),
                    Prop::val("modes", modes),
                ];
                if !entry.icon.is_empty() {
                    props.push(Prop::val("icon", entry.icon.as_str()));
                }
                props.extend(entry.of.map(|of| Prop::val("of", of)));
                props
            })
            .collect();
        if new == self.tray.told {
            return;
        }
        let old = std::mem::replace(&mut self.tray.told, new.clone());
        self.batch(|em| {
            for (i, props) in new.iter().enumerate() {
                if old.get(i) != Some(props) {
                    em.upsert("tray-entry", &format!("entry-{i}"), props)?;
                }
            }
            for i in new.len()..old.len() {
                em.destroy("tray-entry", &format!("entry-{i}"))?;
            }
            Ok(())
        });
    }

    /// After everything was drawn: nothing is in it any more.
    pub fn end_tray_drag(&mut self) {
        if std::mem::take(&mut self.tray.ends_drag) {
            self.batch(|em| em.destroy("drag", DRAG));
        }
    }

    /// Whether what was clicked is behind the arrow, by the view in its slot
    pub fn is_in_rest(&self, view: &str) -> bool {
        let slot = match view.strip_prefix("tray-") {
            Some(number) => format!("slot-t{number}"),
            None => format!("slot-{view}"),
        };
        self.tray.rest.contains(&slot)
    }

    /// Close all that can be open below the bar.
    pub fn close_cards(&mut self) {
        self.is_list_open = false;
        self.are_tasks_open = false;
        self.controls.is_open = false;
        self.calendar.is_open = false;
        self.forecast.close();
        self.tray.is_open = false;
        self.tray.is_media_open = false;
    }

    /// Returns whether it was about the icons as such, and not about what is in them.
    pub fn tray_event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) -> bool {
        let seat = prop(props, "seat");
        let is_slot = view.starts_with("slot-");
        let is_held = |c: &Carried| c.slot == view && c.seat.as_deref() == seat;
        match (kind, view) {
            ("resize", "bar" | "menus" | "time") => self.measure_tray(view, props),
            ("resize", _) if is_slot => self.measure_tray(view, props),
            ("change", ORDER) => {
                let value = prop(props, "value").unwrap_or_default();
                let names = value.lines().filter(|n| !n.is_empty());
                self.tray.order = names.map(str::to_owned).collect();
            }
            ("change", ICONS) => {
                let value = prop(props, "value").unwrap_or_default();
                let modes = value.lines().filter_map(|line| {
                    let (name, mode) = line.rsplit_once('=')?;
                    Some((name.to_owned(), Mode::parse(mode)?))
                });
                self.tray.modes = modes.collect();
                self.forecast.is_wanted = self.tray.mode(WEATHER.0, WEATHER.3) != Mode::Hide;
                self.follow_weather();
            }
            ("click", _) if self.was_dropped(now) => {}
            ("click", "more") => {
                let was_open = self.tray.is_open;
                self.close_cards();
                self.tray.is_open = !was_open;
            }
            ("click", "media") => {
                let was_open = self.tray.is_media_open;
                self.close_cards();
                self.tray.is_media_open = !was_open;
            }
            // Otherwise the bar would close what they are about to.
            ("pointerdown", "more" | "time") => {}
            ("pointerdown", _) if is_slot => {
                if prop(props, "button").unwrap_or("0") == "0" {
                    self.grip_icon(view, props);
                }
            }
            ("pointermove", _) if is_slot => {
                if self.tray.carried.as_ref().is_some_and(is_held) {
                    self.carry_icon(props);
                }
            }
            ("pointerup", _) if is_slot => {
                if self.tray.carried.as_ref().is_some_and(is_held) {
                    self.carry_icon(props);
                    self.drop_icon(now);
                }
            }
            // These don't say whose they are.
            ("lostpointercapture" | "pointercancel", _) if is_slot => {
                if self.tray.carried.as_ref().is_some_and(|c| c.slot == view) {
                    self.put_icon_back(now);
                }
            }
            // The escape key. Otherwise the pointer has said before that it was released.
            ("dragend", DRAG) => self.put_icon_back(now),
            _ => return is_slot,
        }
        true
    }

    fn was_dropped(&mut self, now: Instant) -> bool {
        let at = self.tray.dropped_at.take();
        at.is_some_and(|at| now.saturating_duration_since(at) < NO_CLICK)
    }

    fn measure_tray(&mut self, view: &str, props: &[Prop]) {
        let width = prop(props, "width").and_then(|w| w.parse::<f64>().ok());
        // What is hidden has none, but still needs as much space.
        if let Some(width) = width.filter(|w| *w > 0.0) {
            self.tray.widths.insert(view.to_owned(), width);
        }
    }

    fn grip_icon(&mut self, slot: &str, props: &[Prop]) {
        self.tray.dropped_at = None;
        if self.tray.is_carrying() {
            return;
        }
        let side = |name| byo_kit::props::number(props, name).unwrap_or(0.0);
        let Some(from) = self.tray.point(props) else {
            return;
        };
        self.tray.carried = Some(Carried {
            slot: slot.to_owned(),
            seat: prop(props, "seat").map(str::to_owned),
            from,
            inside: (side("x"), side("y")),
            is_moving: false,
            next_to: None,
            shifts: HashMap::new(),
        });
    }

    fn carry_icon(&mut self, props: &[Prop]) {
        let at = self.tray.point(props);
        let Some(carried) = &mut self.tray.carried else {
            return;
        };
        let (x, y) = at.unwrap_or(carried.from);
        let far = (x - carried.from.0).hypot(y - carried.from.1);
        if !carried.is_moving && far < order::FAR {
            return;
        }
        if !std::mem::replace(&mut carried.is_moving, true) {
            // Under the pointer as it was before. The icon itself goes there, and comes back afterwards.
            let mut drag = vec![
                Prop::val("types", TYPE),
                Prop::val("actions", "move"),
                Prop::val("hold", "none"),
                Prop::val("x", format!("{:.1}", -carried.inside.0)),
                Prop::val("y", format!("{:.1}", -carried.inside.1)),
            ];
            for name in ["seat", "pointer-id"] {
                drag.extend(prop(props, name).map(|v| Prop::val(name, v)));
            }
            let is_in_rest = self.tray.rest.contains(&carried.slot);
            self.tray.settles_until = None;
            self.batch(|em| {
                em.upsert_with("drag", DRAG, &drag, |em| {
                    let class = Prop::val("class", "flex flex-row items-center");
                    em.upsert("view", HELD, &[class])
                })
            });
            // What opens below others doesn't move with them.
            let seat = prop(props, "seat");
            self.close_menu(seat);
            self.close_cards();
            self.tray.is_open = is_in_rest;
        }
        let entries = self.tray_entries(&LOOK);
        self.tray.aim(&entries, (x, y));
    }

    /// What was dragged, if it was, and not only pressed
    fn end_carrying(&mut self, now: Instant) -> Option<Carried> {
        let carried = self.tray.carried.take().filter(|c| c.is_moving)?;
        self.tray.dropped_at = Some(now);
        self.tray.ends_drag = true;
        Some(carried)
    }

    pub fn put_icon_back(&mut self, now: Instant) {
        if self.end_carrying(now).is_some() {
            self.tray.settles_until = Some(now + SETTLES);
        }
    }

    fn drop_icon(&mut self, now: Instant) {
        let Some(carried) = self.end_carrying(now) else {
            return;
        };
        let entries = self.tray_entries(&LOOK);
        let own = entries.iter().find(|e| e.slot == carried.slot);
        let Some((own, (next, is_after))) = own.zip(carried.next_to) else {
            self.tray.settles_until = Some(now + SETTLES);
            return;
        };
        let names = entries.iter().filter(|e| !e.is_fixed);
        let names: Vec<String> = names.map(|e| e.name.clone()).collect();
        let old = order::merged(&self.tray.order, &names);
        let mut new = old.clone();
        order::put(&mut new, &own.name, &next, is_after);
        if new == old {
            self.tray.settles_until = Some(now + SETTLES);
            return;
        }
        let props = [
            Prop::val("value", new.join("\n")),
            Prop::val("type", "list"),
        ];
        self.tray.order = new;
        self.batch(|em| em.message("set", ORDER, &props));
    }
}

/// What nothing else may be called
const OWN_NAMES: [&str; 12] = [
    MEDIA.0,
    TASKS.0,
    NOTIFICATIONS.0,
    SPACES.0,
    LIVE.0,
    WINDOWS.0,
    CONTROLS.0,
    SCHEME.0,
    WEATHER.0,
    "network",
    "sound",
    "battery",
];

/// The settings that it needs, as `setting` objects
pub fn settings() -> [(&'static str, [Prop; 2]); 2] {
    [ORDER, ICONS].map(|key| {
        let props = [Prop::val("domain", "panel"), Prop::val("key", key)];
        (key, props)
    })
}
