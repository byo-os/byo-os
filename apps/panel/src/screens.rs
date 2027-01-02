//! A menu bar on each screen. The one that does something is on the screen that someone uses. The
//! others only show what is in it, a bit fainter, and become it once someone presses them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::io::Write;

use byo::Prop;

use crate::draw::{HEIGHT, quote};
use crate::{Panel, apart, is, prop, system, text};

/// The start of the IDs of the other bars, with the number of their screen, and of what is in them
const OTHER: &str = "other-";

/// One of several screens
#[derive(Debug, Clone, PartialEq)]
struct Screen {
    id: String,
    /// The main one, or the first of our own if that is a phone. Its space is our object `space`.
    is_main: bool,
    at: [f64; 2],
    size: [f64; 2],
}

#[derive(Default)]
pub struct Screens {
    /// The one with the bar, or nothing if there is only one
    active: String,
    /// What the window daemon has said about that
    told: String,
    /// The first one, if it has to be said that `space` is about it, and where it begins
    first: String,
    corner: [f64; 2],
    /// Where all of our places are, as it was sent
    placed: String,
    /// The bars of the others, by the number of their screen, as they were sent
    others: BTreeMap<u32, String>,
}

impl Screens {
    /// The bar is a new one, so say once more where everything is.
    pub fn forget_places(&mut self) {
        self.placed = "new".to_owned();
    }
}

impl<W: Write> Panel<W> {
    /// There are no bars any more. Returns how to get rid of those of other screens.
    pub fn leave_screens(&mut self) -> String {
        let mut out = String::new();
        for (number, old) in std::mem::take(&mut self.screens).others {
            if old.contains(&format!("+view {OTHER}")) {
                let _ = writeln!(out, "-view {OTHER}{number}");
            }
            if old.contains("+reserve") {
                let _ = writeln!(out, "-reserve space-{number}");
            }
        }
        out
    }

    /// All monitors if there are several screens, the main one first
    fn several(&self) -> Vec<Screen> {
        let all = self.tree.objects_of_type("screen");
        if all.len() < 2 {
            return Vec::new();
        }
        let mut all: Vec<_> = (all.into_iter())
            .filter(|s| !apart::is_phone(text(s, "device")))
            .map(|s| {
                let sides = |names: [&str; 2]| names.map(|n| text(s, n).parse().unwrap_or(0.0));
                Screen {
                    id: s.id.clone(),
                    is_main: is(s, "main"),
                    at: sides(["x", "y"]),
                    size: sides(["width", "height"]),
                }
            })
            .collect();
        all.sort_by(|a, b| b.is_main.cmp(&a.is_main).then_with(|| a.id.cmp(&b.id)));
        all
    }

    /// Whether the bar is on this one
    pub fn is_active_screen(&self, screen: &str) -> bool {
        self.screens.active == screen
    }

    /// ` screen=…` for our object `space`, if that isn't about the main screen
    pub fn space_screen(&self) -> String {
        match self.screens.first.as_str() {
            "" => String::new(),
            id => format!(" screen={}", quote(id)),
        }
    }

    /// Where the first of our screens begins
    pub fn first_corner(&self) -> (f64, f64) {
        (self.screens.corner[0], self.screens.corner[1])
    }

    /// The main screen may be a phone, so our first one is another.
    fn notice_first(&mut self, all: &mut [Screen]) {
        let Some(first) = all.first_mut() else {
            self.screens.corner = [0.0, 0.0];
            if !std::mem::take(&mut self.screens.first).is_empty() {
                self.write_reserve();
            }
            return;
        };
        let is_main = std::mem::replace(&mut first.is_main, true);
        let id = if is_main { "" } else { &first.id };
        self.screens.corner = first.at;
        if self.screens.first != id {
            id.clone_into(&mut self.screens.first);
            self.write_reserve();
        }
    }

    /// `screen=compositor:dp-1` for something that belongs to the bar, or nothing if there is only one
    pub fn on_screen(&self) -> String {
        match self.screens.active.as_str() {
            "" => String::new(),
            id => format!("screen={}", quote(id)),
        }
    }

    /// The bar is on another screen than the main one, whose space is our own object `space`.
    pub fn is_elsewhere(&self) -> bool {
        self.several()
            .first()
            .is_some_and(|main| main.id != self.screens.active)
    }

    /// Put all of our places on their screens, if there are several, and draw the other bars.
    pub fn place_screens(&mut self) {
        let mut all = self.several();
        self.notice_first(&mut all);
        let told = self.tree.objects_of_type("window-manager").pop();
        let told = told.map_or("", |m| text(m, "screen")).to_owned();
        let is_there = |id: &str| all.iter().any(|s| s.id == id);
        let was_on = self.screens.active.clone();
        if told != self.screens.told {
            // While someone uses a phone, it stays where it is.
            if is_there(&told) || !self.role.is_apart {
                self.screens.active.clone_from(&told);
            }
            self.screens.told = told;
        }
        if !is_there(&self.screens.active) {
            self.screens.active = all.first().map(|s| s.id.clone()).unwrap_or_default();
        }
        // The taskbar goes from one to another by itself.
        let of_taskbar = self.tray.area.as_ref().map(|a| a.screen.as_str());
        if let Some(screen) = of_taskbar.filter(|s| is_there(s)) {
            self.screens.active = screen.to_owned();
        }
        if was_on != self.screens.active && self.is_bar_over() {
            // It was over a window of the other one.
            self.write_reserve();
        }
        let corner = all.iter().find(|s| s.id == self.screens.active);
        self.tray.corner = corner.map_or((0.0, 0.0), |s| (s.at[0], s.at[1]));

        let mut out = String::new();
        let placed = self.places(&all);
        if placed != self.screens.placed {
            out += &placed;
            if placed.is_empty() {
                out += "@view bar ~screen @view rest ~screen @view notes ~screen
                    @view under ~left ~top ~width ~height\n";
            }
            self.screens.placed = placed;
        }
        let mut others = BTreeMap::new();
        for screen in &all {
            let number = self.number(&screen.id);
            let bar = self.other_bar(screen, number);
            if !bar.is_empty() {
                others.insert(number, bar);
            }
        }
        for (number, old) in &self.screens.others {
            if !others.contains_key(number) {
                if old.contains(&format!("+view {OTHER}")) {
                    let _ = writeln!(out, "-view {OTHER}{number}");
                }
                if old.contains("+reserve") {
                    let _ = writeln!(out, "-reserve space-{number}");
                }
            }
        }
        for (number, new) in &others {
            let old = self.screens.others.get(number);
            if old == Some(new) {
                continue;
            }
            // There may be other titles in it, or none of it any more.
            if old.is_some_and(|o| o.contains(&format!("+view {OTHER}"))) {
                let _ = writeln!(out, "-view {OTHER}{number}");
            }
            out += new;
        }
        self.screens.others = others;
        if !out.is_empty() {
            self.batch(|em| em.raw(out.as_bytes()));
        }
    }

    fn places(&self, all: &[Screen]) -> String {
        let Some(main) = all.first() else {
            return String::new();
        };
        let bar = self.on_screen();
        // Notifications are on the main one, but what the bar has opened is below that.
        let notes = match self.has_card() {
            true => bar.clone(),
            false => format!("screen={}", quote(&main.id)),
        };
        // What is behind cards covers all of them.
        let least = |i: usize| all.iter().map(|s| s.at[i]).fold(f64::INFINITY, f64::min);
        let most = |i: usize| {
            let ends = all.iter().map(|s| s.at[i] + s.size[i]);
            ends.fold(f64::NEG_INFINITY, f64::max)
        };
        let (left, top) = (least(0), least(1));
        let own = match self.tray.area {
            Some(_) => String::new(),
            None => format!("@view bar {bar}"),
        };
        format!(
            "{own} @view rest {bar} @view notes {notes}
             @view under left={left} top={top} width={} height={}\n",
            most(0) - left,
            most(1) - top
        )
    }

    /// The bar of a screen that nobody uses now, and the space that a bar takes on one that isn't
    /// the main one
    fn other_bar(&self, screen: &Screen, number: u32) -> String {
        let (id, mut out) = (quote(&screen.id), String::new());
        let is_active = screen.id == self.screens.active;
        if !screen.is_main {
            let over = is_active && self.is_bar_over();
            let over = if over {
                format!(" over={HEIGHT}")
            } else {
                String::new()
            };
            let _ = writeln!(
                out,
                "+reserve space-{number} screen={id} {}{over}",
                self.reserves()
            );
        }
        let is_only_one = self.is_in_corner() || self.tray.area.is_some();
        if is_active || self.always_hides() || is_only_one {
            return out;
        }
        let bar = format!("{OTHER}{number}");
        let mut inside = String::new();
        let (image, class) = self.logo();
        let logo = format!("{bar}-{}", system::NUMBER);
        let _ = writeln!(
            inside,
            "+view {logo} class=\"flex items-center justify-center flex-none h-6 px-2\" {{
                +view {logo}-i background-image=\"$img({image})\" class=\"{class}\" }}"
        );
        for title in self.titles() {
            let Some(n) = self.numbers.get(&title.id) else {
                continue;
            };
            let weight = if title.is_app { "font-semibold" } else { "" };
            let _ = writeln!(
                inside,
                "+view {bar}-{n} class=\"flex items-center flex-none h-6 px-2\" {{
                    +text {bar}-{n}-t content={}
                        class=\"text-sm whitespace-nowrap {weight} skin-menu-bar-label\" }}",
                quote(title.label)
            );
        }
        let _ = writeln!(
            out,
            "+view {bar} screen={id} order=540000 events=pointerdown
                class=\"absolute left-0 top-0 w-full h-[{HEIGHT}px] dir-auto\" {{
                +view {bar}-back class=\"absolute left-0 top-0 w-full h-full pointer-events-none skin-menu-bar\"
                +view {bar}-in class=\"flex flex-row items-center w-full h-full px-2 opacity-50 skin-menu-bar-content\" {{
                    {inside}
                    +view {bar}-space class=\"flex-1 min-w-0\"
                    +text {bar}-clock content={} class=\"text-sm px-2 text-fg\"
                }}
            }}",
            quote(&self.time)
        );
        out
    }

    /// Someone presses one of the other bars, which becomes the one that does something. What was
    /// pressed in it opens. Returns whether it was about one of them.
    pub fn screens_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        let Some(number) = view.strip_prefix(OTHER) else {
            return false;
        };
        if kind != "pointerdown" {
            return true;
        }
        let number = number.parse::<u32>().ok();
        let found = self.numbers.iter().find(|(_, n)| Some(**n) == number);
        let Some(screen) = found.map(|(id, _)| id.clone()) else {
            return true;
        };
        let seat = prop(props, "seat");
        self.close_menu(seat);
        self.close_cards();
        self.screens.active = screen;
        self.place_screens();
        // The target is the title, or something in it.
        let target = prop(props, "target").unwrap_or_default();
        let target = target.rsplit(':').next().unwrap_or(target);
        let title = target.strip_prefix(view).and_then(|t| t.strip_prefix('-'));
        let title = title.and_then(|t| t.split('-').next());
        let is_left = prop(props, "button").unwrap_or("0") == "0";
        if let Some(n) = title.filter(|n| is_left && n.parse::<u32>().is_ok()) {
            let title = self.object_of(&format!("title-{n}"));
            self.open_title(title, seat);
        }
        true
    }
}
