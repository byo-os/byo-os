//! What one can do with all windows and spaces: a button with a menu, a mark for each space, and the
//! bar itself, which can be out of the way.

use std::fmt::Write as _;
use std::io::Write;
use std::time::{Duration, Instant};

use byo::Prop;

use crate::draw::{HEIGHT, Look, Part, quote};
use crate::{Object, Panel, STEP, is, prop, text};
use byo_kit::tr;

/// The menu of the button, and the start of the IDs of what is in it
const MENU: &str = "windows-menu";
const ITEM: &str = "win-";

/// How long the pointer has to be at the edge until the bar comes, and how long it stays
const COMES: Duration = Duration::from_millis(150);
const STAYS: Duration = Duration::from_millis(500);

/// Two times to scroll are apart if there is nothing for this long between them.
const PAUSE: Duration = Duration::from_millis(200);

/// When the bar is only there if one asks for it
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Hide {
    /// It is there in the full screen, too.
    Never,
    #[default]
    Fullscreen,
    Always,
}

#[derive(Default)]
pub struct Windows {
    is_open: bool,
    hide: Hide,
    /// The bar is there although it would be hidden.
    is_revealed: bool,
    /// When it comes or goes
    comes_at: Option<Instant>,
    goes_at: Option<Instant>,
    /// It comes at once, as something that belongs to it opens.
    is_hasty: bool,
    /// Where the bar is, as it was sent
    placed: String,
    /// Windows in the full screen know that it is over them.
    is_over: bool,
    scrolled: f64,
    scrolled_at: Option<Instant>,
}

impl<W: Write> Panel<W> {
    pub fn manager(&self) -> Option<&Object> {
        self.tree.objects_of_type("window-manager").pop()
    }

    /// From left to right
    fn spaces(&self) -> Vec<&Object> {
        let mut spaces = self.tree.objects_of_type("space");
        spaces.sort_by_key(|s| text(s, "order").parse::<u32>().unwrap_or(0));
        spaces
    }

    /// Whether something with a `screen` is on one of ours
    pub fn is_ours(&self, object: &Object) -> bool {
        self.role.has(&self.tree, text(object, "screen"))
    }

    /// Whether the window daemon says something about what is shown on our screens. It is always about those that someone uses.
    pub fn manager_says(&self, what: &str) -> bool {
        self.manager()
            .is_some_and(|m| is(m, what) && self.is_ours(m))
    }

    /// The one that is shown where the bar is
    fn current_space(&self) -> Option<&Object> {
        let mut spaces = self.spaces();
        spaces.retain(|s| self.is_ours(s));
        let current = spaces.iter().find(|s| is(s, "current"));
        // Someone uses a phone meanwhile, but the monitors still show theirs.
        let is_shown = |s: &&&Object| is(s, "shown") && self.is_active_screen(text(s, "screen"));
        let shown = || spaces.iter().find(is_shown).filter(|_| self.role.is_apart);
        current.or_else(shown).copied()
    }

    /// Those of the screen with the bar
    pub fn spaces_here(&self) -> Vec<&Object> {
        let current = self.current_space();
        let screen = current.map_or("", |s| text(s, "screen")).to_owned();
        let all = self.spaces().into_iter();
        all.filter(|s| text(s, "screen") == screen).collect()
    }

    /// The window that one uses, or would use here if one uses another device now
    pub fn active_window(&self) -> Option<&Object> {
        let windows = self.tree.objects_of_type("window-info").into_iter();
        let ours: Vec<_> = windows.filter(|w| self.is_ours(w)).collect();
        let active = byo_kit::bar::active(&self.tree).filter(|w| self.is_ours(w));
        let is_used = self.manager().is_none_or(|m| self.is_ours(m));
        if !self.role.is_apart || active.is_some() || is_used {
            return active;
        }
        let is_here = |w: &Object| match self.role.is_phone {
            true => true,
            false => self.is_active_screen(text(w, "screen")),
        };
        let front = |w: &&&Object| is(w, "front") && !is(w, "minimized") && is_here(w);
        ours.iter().rfind(front).copied()
    }

    /// Someone uses the window in front here from now on, instead of one on another device. Only then there are all of its menus.
    pub fn use_window(&mut self, seat: Option<&str>) {
        let window = self.active_window().filter(|w| !is(w, "active"));
        let Some(window) = window.map(|w| text(w, "window").to_owned()) else {
            return;
        };
        let seat = seat.map(|s| Prop::val("seat", s.to_owned()));
        self.batch(|em| em.message("activate", &window, seat.as_slice()));
    }

    /// A window covers the bar. While all windows are shown, none does.
    pub fn is_full(&self) -> bool {
        if self.manager_says("overview") {
            return false;
        }
        self.current_space()
            .is_some_and(|s| !text(s, "window").is_empty())
    }

    /// Whether the bar isn't always there now
    fn can_hide(&self) -> bool {
        match self.windows.hide {
            // It hides together with the taskbar.
            _ if self.tray.area.is_some() => false,
            Hide::Never => false,
            Hide::Fullscreen => self.is_full(),
            Hide::Always => true,
        }
    }

    pub fn set_hide(&mut self, value: &str) {
        self.windows.hide = match value {
            "never" => Hide::Never,
            "always" => Hide::Always,
            _ => Hide::Fullscreen,
        };
        self.write_reserve();
    }

    /// What the bar takes on the main screen
    pub fn write_reserve(&mut self) {
        if self.phone.is_on {
            return self.write_phone_reserve();
        }
        let is_over = self.windows.is_over && !self.is_elsewhere();
        let over = if is_over {
            format!(" over={HEIGHT}")
        } else {
            String::new()
        };
        let screen = self.space_screen();
        let all = format!("+reserve space {}{over}{screen}", self.reserves());
        self.batch(|em| em.raw(all.as_bytes()));
    }

    /// What a bar takes from its screen
    pub fn reserves(&self) -> String {
        match self.windows.hide {
            _ if self.tray.area.is_some() => "side=top".to_owned(),
            Hide::Never => format!("top={HEIGHT} always"),
            Hide::Fullscreen => format!("top={HEIGHT}"),
            Hide::Always => "side=top".to_owned(),
        }
    }

    /// Something of the panel is open, so the taskbar with it has to stay.
    pub fn uses_taskbar(&self) -> bool {
        self.has_card() || self.windows.is_open || self.popup.is_some() || self.tray.is_carrying()
    }

    /// The bar is a new one.
    pub fn forget_bar(&mut self) {
        self.windows.placed.insert_str(0, "new ");
    }

    pub fn always_hides(&self) -> bool {
        self.windows.hide == Hide::Always
    }

    /// It is in front of a window in the full screen.
    pub fn is_bar_over(&self) -> bool {
        self.windows.is_over
    }

    /// Something that belongs to the bar is open.
    fn is_in_use(&self) -> bool {
        self.windows.is_open
            || self.is_list_open
            || self.are_tasks_open
            || self.controls.is_open
            || self.calendar.is_open
            || self.forecast.is_open
            || self.tray.is_open
            || self.tray.is_media_open
            || self.tray.is_carrying()
            || self.menu.is_some()
            || self.open.is_some()
            // The title bar of a window in the full screen is below the bar then.
            || self.manager_says("title-bar-used")
    }

    /// The bar has to be there now, as a key has opened something in it that is placed next to it.
    pub fn reveal_bar(&mut self) {
        if self.can_hide() && !self.windows.is_revealed {
            (self.windows.is_revealed, self.windows.is_hasty) = (true, true);
            self.windows.goes_at = Some(Instant::now() + STAYS);
            self.place_bar();
        }
    }

    pub fn next_move(&self) -> Option<Instant> {
        let times = [self.windows.comes_at, self.windows.goes_at];
        times.into_iter().flatten().min()
    }

    /// The bar comes or goes if it is time.
    pub fn move_bar(&mut self, now: Instant) {
        if self.windows.comes_at.is_some_and(|at| at <= now) {
            self.windows.comes_at = None;
            self.windows.is_revealed = true;
        }
        if self.windows.goes_at.is_some_and(|at| at <= now) {
            let stays = self.is_in_use();
            self.windows.goes_at = stays.then(|| now + STAYS);
            self.windows.is_revealed = stays;
        }
        if !self.can_hide() {
            (self.windows.is_revealed, self.windows.goes_at) = (false, None);
        }
    }

    /// Put the bar where it should be now, and what makes it come back.
    pub fn place_bar(&mut self) {
        let can_hide = self.can_hide();
        let is_hidden = match &self.tray.area {
            Some(area) => area.is_hidden,
            None => can_hide && !self.windows.is_revealed,
        };
        // Windows in the full screen are above 600000. The bar is always above those, so that one sees how it
        // goes away.
        let is_full = self.is_full();
        let is_over = is_full && !is_hidden && can_hide;
        let above = if is_full && !is_hidden { 100_000 } else { 0 };
        let bar = if is_full { 650_000 } else { 550_000 };
        let up = if is_hidden { -(HEIGHT as i32) - 4 } else { 0 };
        self.windows.is_hasty &= !is_hidden;
        let moves = match self.windows.is_hasty {
            true => "none",
            false => "translate-y 220ms ease-out",
        };
        let own = match self.tray.area {
            Some(_) => String::new(),
            None => format!("@view bar order={bar} translate-y={up} transition=\"{moves}\""),
        };
        let mut commands = format!(
            "{own}
             @view under order={} @view notes order={} @view rest order={}\n",
            549_000 + above,
            549_500 + above,
            549_600 + above
        );
        if can_hide {
            let _ = writeln!(
                commands,
                "+view edge order=700000 events=\"pointerenter, pointerleave, pointerdown\" {}
                class=\"absolute left-0 top-[-2px] w-full h-[5px]\"",
                self.on_screen()
            );
        }
        if self.windows.is_over != is_over {
            self.windows.is_over = is_over;
            let over = match is_over {
                true => Prop::val("over", HEIGHT.to_string()),
                false => Prop::remove("over"),
            };
            match self.is_elsewhere() {
                true => self.place_screens(),
                false => self.batch(|em| em.patch("reserve", "space", &[over])),
            }
        }
        if self.windows.placed == commands {
            return;
        }
        let had_edge = self.windows.placed.contains("+view edge");
        let gone = if had_edge && !can_hide {
            "-view edge\n"
        } else {
            ""
        };
        let all = format!("{gone}{commands}");
        self.windows.placed = commands;
        self.batch(|em| em.raw(all.as_bytes()));
    }

    /// There is no bar any more. Returns how to get rid of what else belongs to it.
    pub fn leave_bar(&mut self) -> &'static str {
        self.close_windows_menu();
        let had_edge = self.windows.placed.contains("+view edge");
        self.windows = Windows {
            hide: self.windows.hide,
            ..Windows::default()
        };
        if had_edge { "-view edge\n" } else { "" }
    }

    fn close_windows_menu(&mut self) {
        if std::mem::take(&mut self.windows.is_open) {
            self.batch(|em| em.destroy("popup", MENU));
        }
    }

    fn open_windows_menu(&mut self, seat: Option<&str>) {
        let mut items = String::new();
        let mut item = |name: &str, label: &str, more: &str| {
            let _ = writeln!(
                items,
                "+menu-item {ITEM}{name} label={} {more}",
                quote(label)
            );
        };
        let checked = |is_checked: bool| if is_checked { "checked" } else { "" };
        let is_shown = |what| checked(self.manager_says(what));
        item("show-windows", tr!("Show All Windows"), "");
        item("show-app-windows", tr!("Show Windows of This App"), "");
        let shown = is_shown("desktop-shown");
        item(
            "show-desktop",
            tr!("Show Desktop"),
            &format!("type=checkbox {shown}"),
        );
        item("line-1", "", "type=separator");
        for space in self.spaces_here() {
            let is_current = checked(is(space, "current"));
            let name = format!("space-{}", text(space, "number"));
            let label = text(space, "name");
            item(&name, label, &format!("type=radio {is_current}"));
        }
        item("new-space", tr!("New Space"), "");
        if let Some(window) = self.active_window() {
            let is_full = checked(text(window, "mode") == "fullscreen");
            item("line-2", "", "type=separator");
            item(
                "fullscreen",
                tr!("Full Screen"),
                &format!("type=checkbox {is_full}"),
            );
        }
        let mut props = vec![Prop::val("at", "windows")];
        props.extend(seat.map(|s| Prop::val("seat", s)));
        self.windows.is_open = true;
        self.batch(|em| em.upsert_with("popup", MENU, &props, |em| em.raw(items.as_bytes())));
    }

    /// Ask the window daemon for something.
    fn ask_windows(&mut self, message: &str, target: Option<String>, seat: Option<&str>) {
        let Some(target) = target else {
            return;
        };
        let seat = seat.map(|s| Prop::val("seat", s));
        self.batch(|em| em.message(message, &target, seat.as_slice()));
    }

    fn choose_in_windows(&mut self, name: &str, seat: Option<&str>) {
        if let Some(number) = name.strip_prefix("space-") {
            let spaces = self.spaces();
            let space = spaces.iter().find(|s| text(s, "number") == number);
            let space = space.map(|s| s.id.clone());
            return self.ask_windows("activate", space, seat);
        }
        if name == "fullscreen" {
            let Some(window) = self.active_window() else {
                return;
            };
            let message = match text(window, "mode") {
                "fullscreen" => "unfullscreen",
                _ => "fullscreen",
            };
            let window = text(window, "window").to_owned();
            return self.ask_windows(message, Some(window), seat);
        }
        let known = [
            "show-windows",
            "show-app-windows",
            "show-desktop",
            "new-space",
        ];
        if known.contains(&name) {
            let manager = self.manager().map(|m| m.id.clone());
            self.ask_windows(name, manager, seat);
        }
    }

    /// Returns whether it was about windows, or where the bar is.
    pub fn windows_event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) -> bool {
        let seat = prop(props, "seat");
        match (kind, view) {
            ("change", "hide") => self.set_hide(prop(props, "value").unwrap_or_default()),
            ("pointerenter", "edge") => {
                self.windows.comes_at = Some(now + COMES);
                self.windows.goes_at = None;
            }
            ("pointerleave", "edge") => {
                // One that has left the window of the desktop at the top, such as on a Mac, would have stopped
                // at the edge of a screen.
                let y = prop(props, "client-y").and_then(|y| y.parse::<f64>().ok());
                let top = self.tray.corner.1;
                let is_out = self.windows.comes_at.is_some() && y.is_some_and(|y| y <= top);
                self.windows.comes_at = is_out.then_some(now);
                // The pointer may go on to the bar.
                let stays = if is_out { 4 * STAYS } else { STAYS };
                self.windows.goes_at = Some(now + stays);
            }
            // A finger doesn't wait there.
            ("pointerdown", "edge") => {
                self.windows.comes_at = Some(now);
                self.windows.goes_at = Some(now + 6 * STAYS);
            }
            ("pointerenter", "bar") => self.windows.goes_at = None,
            ("pointerleave", "bar") => self.windows.goes_at = Some(now + STAYS),
            ("click", "windows") => match self.windows.is_open {
                true => self.close_windows_menu(),
                false => {
                    if !self.is_in_rest(view) {
                        self.close_cards();
                    }
                    self.open_windows_menu(seat);
                }
            },
            ("close", MENU) => self.close_windows_menu(),
            ("scroll", "windows" | "spaces") => self.scroll_spaces(props, seat, now),
            ("activate", _) if view.starts_with(ITEM) => {
                self.tray.is_open = false;
                self.choose_in_windows(&view[ITEM.len()..], seat);
            }
            ("click", _) if view.starts_with("space-") => {
                let space = self.object_of(view);
                self.ask_windows("activate", space, seat);
            }
            _ => {
                return view.starts_with("space-") || matches!(view, "windows" | "spaces" | "edge");
            }
        }
        true
    }

    /// One space further for each time that someone scrolls, however far it goes on by itself
    fn scroll_spaces(&mut self, props: &[Prop], seat: Option<&str>, now: Instant) {
        let delta = |name| {
            let delta = prop(props, name).and_then(|d| d.parse::<f64>().ok());
            delta.unwrap_or(0.0)
        };
        // Only fingers choose another one.
        if prop(props, "phase") == Some("momentum") {
            return;
        }
        let (x, y) = (delta("delta-x"), delta("delta-y"));
        let last = self.windows.scrolled_at.replace(now);
        if last.is_none_or(|last| now.saturating_duration_since(last) > PAUSE) {
            self.windows.scrolled = 0.0;
        }
        let was_far = self.windows.scrolled.abs() >= STEP;
        self.windows.scrolled += if x.abs() > y.abs() { x } else { y };
        if was_far || self.windows.scrolled.abs() < STEP {
            return;
        }
        let message = match self.windows.scrolled > 0.0 {
            true => "next-space",
            false => "previous-space",
        };
        let manager = self.manager().map(|m| m.id.clone());
        self.ask_windows(message, manager, seat);
    }
}

/// A mark for each space, and the button with the menu
pub fn buttons<W: Write>(panel: &Panel<W>, look: &Look) -> Option<(Part, Part)> {
    panel.manager()?;
    let mut marks = String::new();
    for space in panel.spaces_here() {
        let number = panel.numbers.get(&space.id).copied().unwrap_or_default();
        let mark = match is(space, "current") {
            true => "w-4 bg-fg",
            false => "w-1.5 bg-fg-muted/60",
        };
        let _ = writeln!(
            marks,
            "+view space-{number} events=click class=\"flex items-center px-[3px] h-6\" {{
                +view space-{number}-mark
                    class=\"h-1.5 rounded-full transition-all duration-200 ease-out {mark}\" }}"
        );
    }
    let spaces = format!(
        "+view spaces events=scroll class=\"flex flex-row items-center flex-none h-6 px-1\"
            {{ {marks} }}"
    );
    let back = if panel.windows.is_open { look.open } else { "" };
    let commands = format!(
        "+view windows events=\"click, scroll\"
            class=\"flex items-center justify-center flex-none w-7 h-6 skin-menu-bar-item {back}\" {{
            +icon windows-i name=\"sf:rectangle.3.group\" size=18 }}"
    );
    Some((Part::new("spaces", spaces), Part::new("windows", commands)))
}
