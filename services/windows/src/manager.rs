//! What people do with all windows at once, however they get to it: the dock, the menu bar and apps
//! of others send messages to the `window-manager` object, and there are keys and corners of the
//! screen. Also the menu of a window.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::tr;

use crate::cards::{Stage, View};
use crate::overview::overview_focus;
use crate::tiles::Tile;
use crate::window::{Mode, Point};
use crate::zoom::Zoom;
use crate::{Daemon, number, prop};

/// What the object is called that takes the messages
const MANAGER: &str = "manager";

/// The start of the IDs of the items in the menu of a window, and the menu itself
const MENU: &str = "window-menu";

/// How long the pointer has to stay on the button for the size until its menu opens, and how long if
/// it is pressed
const HOVERS: Duration = Duration::from_millis(1000);
const PRESSES: Duration = Duration::from_millis(450);

/// How long the second press of a double click on the button for the menu can take, and how far away it can be
const DOUBLE: Duration = Duration::from_millis(500);
const NEAR: f64 = 6.0;

/// What a menu belongs to
#[derive(Debug, Clone, Copy, PartialEq)]
enum At {
    Point(Point),
    /// The button for the size
    Size,
    /// The button that is only there for the menu
    Menu,
}

/// How long the buttons of a window stay after their menu is closed, as the pointer may still be there
const STAYS: Duration = Duration::from_millis(150);

/// What `byo-screensaver` does for a corner
const SCREENSAVER: &str = "start-screensaver";
const DISPLAY_OFF: &str = "turn-display-off";

/// The corners of the screen, as in the names of their settings, and where they are. They begin outside of it,
/// as the pointer can be at exactly 0, and a view doesn't get what is right on its own edge.
const CORNERS: [(&str, &str); 4] = [
    ("top-left", "left-[-2px] top-[-2px]"),
    ("top-right", "right-[-2px] top-[-2px]"),
    ("bottom-left", "left-[-2px] bottom-[-2px]"),
    ("bottom-right", "right-[-2px] bottom-[-2px]"),
];

/// All windows are out of the way, so that one sees the desktop.
#[derive(Debug, Clone, Copy)]
pub struct Peek {
    /// The space that one was in
    pub from: u64,
}

#[derive(Default)]
pub struct Manager {
    /// What others know
    told: Option<Vec<Prop>>,
    /// No window is active, as someone uses what is behind all of them.
    is_desktop_used: bool,
    /// The window that a menu is open for
    menu: Option<String>,
    /// The window whose buttons stay as they are while their menu is open, and whether the pointer isn't at
    /// them any more
    shown: Option<(String, bool)>,
    /// The window whose button for the menu was pressed, when, and where. A second press closes it.
    pressed: Option<(String, Instant, Point)>,
    /// The menu is that of the button for the size.
    is_at_size: bool,
    /// When and where someone has pressed next to that menu. If it was at the button, that is pressed.
    dismissed: Option<(Instant, Point)>,
    /// When they become dots again
    hides: Option<(String, Instant)>,
    /// The window in the full screen whose title bar the pointer is at
    full_bar: Option<String>,
    /// The window whose menu opens soon, who it is for, and when
    opens: Option<(String, String, Instant)>,
    /// What the corners do, in the order of [`CORNERS`]
    corners: [String; 4],
    /// The screen that they are in, or `None` if there is no desktop. Without a prop, it is the main one.
    corners_in: Option<Option<Prop>>,
    /// That is known.
    has_corners: bool,
}

pub fn seat_prop(seat: &str) -> Vec<Prop> {
    let seat = (!seat.is_empty()).then(|| val("seat", seat));
    seat.into_iter().collect()
}

impl Daemon {
    /// The same as [`Self::act`] on a screen, for messages that say which one they mean.
    pub fn act_on(&mut self, action: &str, screen: &str, seat: &str) -> io::Result<bool> {
        let mut displays = self.displays.iter();
        let display = displays.find(|d| d.id == screen || d.key == screen);
        let Some(display) = display.filter(|_| !screen.is_empty()) else {
            return self.act(action, seat);
        };
        if let Some(s) = self.stage_at(&display.key) {
            return self.act_on_phone(s, action, seat);
        }
        let shown = self.spaces.shown_on(&display.key);
        if self.overview.is_none() && self.peek.is_none() {
            self.spaces.show(shown);
        }
        self.act(action, seat)
    }

    /// Do something with all windows on the screen that someone uses. Doing it again goes back. Returns whether there is
    /// such a thing.
    pub fn act(&mut self, action: &str, seat: &str) -> io::Result<bool> {
        // As with the keys for it, but whoever asks says when it is done.
        if let "switch-next" | "switch-previous" | "switch-done" | "switch-cancel" = action {
            let (kind, id) = match action {
                "switch-done" => ("release", "switch-next"),
                _ => ("activate", action),
            };
            return self.shortcut(kind, id, &[val("seat", seat)]);
        }
        let current = self.stage_on(self.spaces.current);
        // Only phones have a home screen.
        let first = || (action == "go-home" && self.has_phone()).then_some(0);
        // While all windows of a desktop are shown, it is about those.
        let current = current.filter(|_| self.overview.is_none() && self.peek.is_none());
        if let Some(s) = current.or_else(first).filter(|s| *s < self.stages.len()) {
            return self.act_on_phone(s, action, seat);
        }
        match action {
            SCREENSAVER | DISPLAY_OFF => {
                let props = (action == DISPLAY_OFF).then(|| Prop::flag("dark"));
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("start", "screensaver:all", props.as_slice()))?;
            }
            "show-windows" => self.toggle_overview(false, seat)?,
            "show-app-windows" => self.toggle_overview(true, seat)?,
            "show-desktop" => self.toggle_desktop(seat)?,
            "next-space" => self.step_space(1, seat)?,
            "previous-space" => self.step_space(-1, seat)?,
            "deactivate" => self.deactivate()?,
            "identify" => self.identify()?,
            "new-space" => {
                let space = self.add_desktop(self.spaces.current);
                self.look_at_space(space, seat)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Show another space. If all windows are shown, those of that one are.
    pub fn look_at_space(&mut self, space: u64, seat: &str) -> io::Result<()> {
        if self.overview.is_none() {
            return self.show_space(space, seat);
        }
        self.spaces.show(space);
        overview_focus(self, seat)
    }

    fn active(&self) -> Option<String> {
        let mut all = self.stack.iter().rev();
        all.find(|w| self.windows[*w].active).cloned()
    }

    /// Someone uses what is behind all windows.
    pub fn deactivate(&mut self) -> io::Result<()> {
        self.manager.is_desktop_used = true;
        let active = self.stack.iter().filter(|w| self.windows[*w].active);
        for w in active.cloned().collect::<Vec<_>>() {
            self.windows.get_mut(&w).expect("it is there").active = false;
            self.write_position(&w)?;
            self.configure(&w, None)?;
        }
        Ok(())
    }

    /// Show all windows, or those of the active app, or go back if they are shown.
    fn toggle_overview(&mut self, of_app: bool, seat: &str) -> io::Result<()> {
        let is_shown = self.overview.as_ref().map(|o| o.app.is_some());
        let app = self.active().filter(|_| of_app);
        match is_shown == Some(app.is_some()) {
            true => self.cancel_overview(seat),
            false => self.open_overview(app, seat),
        }
    }

    /// Move all windows out of the way, or back to exactly where they were. The active one stays that.
    fn toggle_desktop(&mut self, seat: &str) -> io::Result<()> {
        if let Some(peek) = self.peek.take() {
            if self.spaces.list.iter().any(|s| s.id == peek.from) {
                self.spaces.show(peek.from);
            }
            // Someone has used the desktop in between.
            if self.active().is_none() {
                self.activate_next(seat)?;
            }
            return Ok(());
        }
        if self.overview.is_some() {
            self.close_overview()?;
            // It had the focus.
            if let Some(active) = self.active() {
                self.emit("activate", &active, &seat_prop(seat))?;
            }
        }
        self.end_swipe();
        let from = self.spaces.current;
        self.spaces.show(self.spaces.desktop_near(from));
        self.peek = Some(Peek { from });
        Ok(())
    }

    /// Have an object that takes messages for all windows, and says what is shown.
    pub fn tell_manager(&mut self, em: &mut Emitter<&mut Vec<u8>>) -> io::Result<()> {
        let mut props = Vec::new();
        let is_home = |s: &Stage| match s.view {
            View::Home => true,
            View::Page => s.pages.is_empty(),
            View::Cards => false,
        };
        flag_if(&mut props, "home", self.stages.iter().any(is_home));
        let has_cards = self.stages.iter().any(|s| s.view == View::Cards);
        flag_if(&mut props, "cards", has_cards && self.has_desk());
        // Next to a desktop, it is about that.
        let is_open = self.is_overview_open() || (has_cards && !self.has_desk());
        flag_if(&mut props, "overview", is_open);
        flag_if(&mut props, "desktop-shown", self.peek.is_some());
        flag_if(&mut props, "title-bar-used", self.uses_full_bar());
        // The one that someone uses
        props.extend(self.screen_prop(self.spaces.current));
        self.manager.is_desktop_used &= self.active().is_none();
        flag_if(&mut props, "desktop-used", self.manager.is_desktop_used);
        if self.manager.told.as_ref() != Some(&props) {
            em.upsert("window-manager", MANAGER, &props)?;
            self.manager.told = Some(props);
        }
        Ok(())
    }

    pub fn is_manager(id: &str) -> bool {
        id.rsplit(':').next() == Some(MANAGER)
    }

    /// Someone wants something else to happen in a corner of the screen.
    pub fn set_corner(&mut self, corner: &str, action: &str) -> io::Result<()> {
        let Some(at) = CORNERS.iter().position(|(name, _)| *name == corner) else {
            return Ok(());
        };
        let action = match action {
            "windows" => "show-windows",
            "app-windows" => "show-app-windows",
            "desktop" => "show-desktop",
            "screensaver" => SCREENSAVER,
            "display-off" => DISPLAY_OFF,
            _ => "",
        };
        if self.manager.corners[at] == action {
            return Ok(());
        }
        action.clone_into(&mut self.manager.corners[at]);
        match self.has_desk() {
            true => self.draw_corner(at),
            false => Ok(()),
        }
    }

    /// Have the corners where they do something: on the main screen, or a desktop next to it if that is a phone, or
    /// nowhere.
    pub fn place_corners(&mut self) -> io::Result<()> {
        let new = self.has_desk().then(|| self.desk_screen());
        let had = std::mem::replace(&mut self.manager.has_corners, true);
        let old = std::mem::replace(&mut self.manager.corners_in, new);
        // They are on the main screen as long as nobody knows anything.
        let old = if had { old } else { Some(None) };
        if old == self.manager.corners_in {
            return Ok(());
        }
        for at in 0..CORNERS.len() {
            if self.manager.corners[at].is_empty() {
                continue;
            }
            match self.manager.corners_in.is_some() {
                true => self.draw_corner(at)?,
                false => {
                    let id = format!("hot-{}", CORNERS[at].0);
                    Emitter::new(&mut self.out).frame(|em| em.destroy("view", &id))?;
                }
            }
        }
        Ok(())
    }

    fn draw_corner(&mut self, at: usize) -> io::Result<()> {
        let (corner, place) = CORNERS[at];
        let action = self.manager.corners[at].as_str();
        let id = format!("hot-{corner}");
        let class = format!("absolute w-[4px] h-[4px] {place}");
        let screen = self.desk_screen();
        Emitter::new(&mut self.out).frame(|em| match action {
            "" => em.destroy("view", &id),
            _ => {
                // In front of everything that is there most of the time
                let mut props = vec![
                    val("class", class),
                    val("order", "800000"),
                    val("events", "pointerenter"),
                ];
                props.extend(screen);
                em.upsert("view", &id, &props)
            }
        })
    }

    /// The pointer will be on the button for the size for a while, or not any more.
    pub fn expect_menu(&mut self, id: Option<&str>, seat: &str, is_pressed: bool) {
        let wait = if is_pressed { PRESSES } else { HOVERS };
        let opens = |id: &str| (id.to_owned(), seat.to_owned(), Instant::now() + wait);
        self.manager.opens = id.map(opens);
    }

    pub fn menu_opens(&self) -> Option<Instant> {
        self.manager.opens.as_ref().map(|(.., at)| *at)
    }

    /// The pointer is at the buttons of a window, or not any more. Returns whether they stay as they are.
    pub fn keeps_buttons(&mut self, id: &str, is_at: bool) -> bool {
        if is_at {
            self.manager.hides = None;
        }
        match &mut self.manager.shown {
            Some((window, is_away)) if window == id => {
                *is_away = !is_at;
                true
            }
            _ => false,
        }
    }

    pub fn buttons_hide(&self) -> Option<Instant> {
        self.manager.hides.as_ref().map(|(_, at)| *at)
    }

    /// The pointer is at the title bar that is shown in the full screen, or at the toolbar if the window has that
    /// instead, or not any more.
    pub fn use_full_bar(&mut self, id: Option<&str>) {
        self.manager.full_bar = id.map(str::to_owned);
    }

    /// The menu bar has to stay as long as this is so.
    pub fn uses_full_bar(&self) -> bool {
        let mut used = [&self.manager.full_bar, &self.manager.menu]
            .into_iter()
            .flatten();
        used.any(|id| {
            self.windows
                .get(id)
                .is_some_and(|w| w.has_full_bar() || w.is_pushed())
        })
    }

    pub fn wake_menu(&mut self, now: Instant) -> io::Result<()> {
        if let Some((id, _)) = self.manager.hides.take_if(|(_, at)| *at <= now) {
            self.use_controls(&id, |u| {
                if !u.by_touch {
                    (u.is_open, u.at, u.is_down) = (false, None, false);
                }
            })?;
        }
        if self.menu_opens().is_none_or(|at| at > now) {
            return Ok(());
        }
        let Some((id, seat, _)) = self.manager.opens.take() else {
            return Ok(());
        };
        let Some(window) = self.windows.get_mut(&id) else {
            return Ok(());
        };
        // Letting go of it does nothing then.
        window.usage.skips_click |= window.usage.is_down;
        self.open_window_menu(&id, &seat, None)
    }

    /// What one can do with a window: names of [`Self::choose_in_menu`], what they are called, and
    /// whether they are checked. Those without a name are lines. The menu of the button for the size, with
    /// `at_button`, doesn't have what this one and those next to it do already, except for the full screen, which one
    /// would look for there.
    fn window_menu(&self, id: &str, at_button: bool) -> Vec<(&'static str, &'static str, bool)> {
        let window = &self.windows[id];
        let is = |mode| window.mode == mode;
        let line = ("", "", false);
        let mut all = vec![("fullscreen", tr!("Full Screen"), is(Mode::Fullscreen))];
        if window.resizable {
            if !at_button || window.size_button() != Zoom::Fill {
                // Translators: The state of a window, with a check mark
                all.push(("maximize", tr!("Maximized"), is(Mode::Maximized)));
            }
            all.push(line);
            let tiles = [
                ("left", tr!("Left Half")),
                ("right", tr!("Right Half")),
                ("top", tr!("Top Half")),
                ("bottom", tr!("Bottom Half")),
            ];
            let is_there = |name| Tile::parse(name).is_some_and(|t| is(Mode::Tile(t)));
            all.extend(tiles.map(|(name, label)| (name, label, is_there(name))));
        }
        if !self.spaces.is_full(window.space) {
            all.push(line);
            let desktops = self.spaces.desktops(window.space);
            if desktops.first() != Some(&window.space) {
                all.push(("space-previous", tr!("Move to Previous Space"), false));
            }
            if desktops.last() != Some(&window.space) {
                all.push(("space-next", tr!("Move to Next Space"), false));
            }
            all.push(("space-new", tr!("Move to New Space"), false));
        }
        all.extend([line, ("windows", tr!("Show All Windows"), false)]);
        if !at_button {
            all.extend([
                line,
                ("minimize", tr!("Minimize"), false),
                ("close", tr!("Close"), false),
            ]);
        }
        all
    }

    /// Whether the pointer is over the button for the size because a press there has closed its menu, which was above
    /// everything.
    pub fn has_pressed_through(&mut self, at: Point) -> bool {
        self.manager.dismissed.take().is_some_and(|(since, point)| {
            since.elapsed() < DOUBLE && (point.x - at.x).hypot(point.y - at.y) <= NEAR
        })
    }

    /// Open the menu of a window: at a point, or else at the button for its size.
    pub fn open_window_menu(&mut self, id: &str, seat: &str, at: Option<Point>) -> io::Result<()> {
        self.open_menu_at(id, seat, at.map_or(At::Size, At::Point))
    }

    /// Open it at the button that some themes have for that. `at` is where that was pressed, if a second press there
    /// can follow.
    pub fn open_button_menu(&mut self, id: &str, seat: &str, at: Option<Point>) -> io::Result<()> {
        self.manager.pressed = at.map(|at| (id.to_owned(), Instant::now(), at));
        self.open_menu_at(id, seat, At::Menu)
    }

    fn open_menu_at(&mut self, id: &str, seat: &str, at: At) -> io::Result<()> {
        self.manager.opens = None;
        self.manager.is_at_size = at == At::Size;
        let id = self.owner(id);
        let part = |name: &str| format!("{}-{name}", self.windows[&id].prefix);
        let mut props = match at {
            At::Point(at) => vec![
                val("x", format!("{:.0}", at.x)),
                val("y", format!("{:.0}", at.y)),
            ],
            At::Size => vec![val("at", part("maximize"))],
            At::Menu => vec![val("at", part("menu"))],
        };
        props.extend(seat_prop(seat));
        let mut page = Page::new(());
        page.put_with("popup", MENU, &props, |page| {
            let items = self.window_menu(&id, at == At::Size);
            let mut items: Vec<_> = (items.into_iter())
                .map(|(name, label, is_checked)| (name.to_owned(), label.to_owned(), is_checked))
                .collect();
            let others = self.other_screens(&id);
            if !others.is_empty() {
                // Before the line above all windows
                let all = items.iter().position(|(name, ..)| name == "windows");
                let at = all.map_or(items.len(), |i| i.saturating_sub(1));
                let others = others.into_iter().map(|(name, label)| (name, label, false));
                let line = (String::new(), String::new(), false);
                items.splice(at..at, std::iter::once(line).chain(others));
            }
            for (i, (name, label, is_checked)) in items.into_iter().enumerate() {
                if name.is_empty() {
                    let props = [val("type", "separator")];
                    page.put("menu-item", &format!("{MENU}-line-{i}"), &props);
                    continue;
                }
                let mut props = vec![val("label", label)];
                if is_checked {
                    props.extend([val("type", "checkbox"), flag("checked")]);
                }
                page.put("menu-item", &format!("{MENU}-{name}"), &props);
            }
        });
        self.manager.menu = Some(id.clone());
        self.manager.shown = (at == At::Size).then(|| (id.clone(), false));
        if at == At::Size {
            self.use_controls(&id, |u| u.is_open = true)?;
        }
        Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands))
    }

    fn choose_in_menu(&mut self, id: &str, name: &str, seat: &str) -> io::Result<()> {
        let mode = self.windows[id].mode;
        match name {
            "fullscreen" if mode == Mode::Fullscreen => self.leave_full_screen(id),
            "fullscreen" => self.set_mode(id, Mode::Fullscreen),
            "maximize" => self.toggle_maximized(id),
            "windows" => self.act("show-windows", seat).map(|_| ()),
            "minimize" => self.minimize(id, seat),
            "close" => self.emit("close", id, &[]),
            _ if name.starts_with("screen-") => {
                self.move_to_screen(id, &name["screen-".len()..], seat)
            }
            _ => match (name.strip_prefix("space-"), Tile::parse(name)) {
                (Some(to), _) => self.message("to-space", id, &[val("to", to), val("seat", seat)]),
                (_, Some(tile)) if mode == Mode::Tile(tile) => self.set_mode(id, Mode::Floating),
                (_, Some(tile)) => self.set_mode(id, Mode::Tile(tile)),
                _ => Ok(()),
            },
        }
    }

    /// Something happens in the menu of a window, or in a corner. Returns whether it was that.
    pub fn manager_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> io::Result<bool> {
        let id = id.rsplit(':').next().unwrap_or(id);
        let seat = prop(props, "seat").unwrap_or_default();
        if let Some(corner) = id.strip_prefix("hot-").filter(|_| kind == "pointerenter") {
            let at = CORNERS.iter().position(|(name, _)| *name == corner);
            let action = at.map(|at| self.manager.corners[at].clone());
            // Whoever drags something there wants something else.
            if let Some(action) = action.filter(|_| self.drags.is_empty()) {
                let desk = self.desk_in_use().map_or("", |d| d.key.as_str()).to_owned();
                match self.is_mixed() {
                    true => self.act_on(&action, &desk, seat)?,
                    false => self.act(&action, seat)?,
                };
            }
            return Ok(true);
        }
        if self.full_edge_event(kind, id, Instant::now()) {
            return Ok(true);
        }
        let Some(rest) = id.strip_prefix(MENU) else {
            return Ok(false);
        };
        match (kind, rest.strip_prefix('-')) {
            ("close", None) => {
                self.manager.menu = None;
                if let Some((id, _)) = self.manager.shown.take().filter(|(_, is_away)| *is_away) {
                    self.manager.hides = Some((id, Instant::now() + STAYS));
                }
                Emitter::new(&mut self.out).frame(|em| em.destroy("popup", MENU))?;
                // Whoever presses the button again while its menu is open presses what is around that.
                let (x, y) = (number(props, "x"), number(props, "y"));
                self.manager.dismissed = x.zip(y).and_then(|(x, y)| {
                    let is_at_size = self.manager.is_at_size;
                    is_at_size.then(|| (Instant::now(), Point { x, y }))
                });
                if let Some((id, since, at)) = self.manager.pressed.take()
                    && let (Some(x), Some(y)) = (x, y)
                    && since.elapsed() < DOUBLE
                    && (x - at.x).hypot(y - at.y) <= NEAR
                    && self.windows.contains_key(&id)
                {
                    self.emit("close", &id, &[])?;
                }
            }
            ("activate", Some(name)) => {
                let window = self.manager.menu.clone();
                // It may have been closed meanwhile.
                if let Some(window) = window.filter(|w| self.windows.contains_key(w)) {
                    self.choose_in_menu(&window, name, seat)?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }
}
