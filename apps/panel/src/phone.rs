//! The status bar of a phone instead of the menu bar, and what one can pull down from it: the menus of the app from its left
//! third, notifications from the middle, and controls from the right. All follow the finger. See `PHONE.md`.

mod draw;

use std::fmt::Write as _;
use std::io::Write;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::bar;
use byo_kit::motion::{Point, SOFT, STARTS, Track, is_far, lands};
use byo_kit::props::number;

use crate::draw::{BAR, FRAME, LOOK, Places, difference, quote};
use crate::{Object, Panel, is, prop, text};

/// How high it is if the screen has nothing at its edge itself
const HEIGHT: f64 = 44.0;

/// How wide the middle of it is that stays empty, as many phones have a camera there. A `screen` will say this later, as it
/// does with its `safe-area`.
const CUTOUT: f64 = 130.0;
/// Between the edges of the screen and what is in the bar
const MARGIN: f64 = 24.0;

/// What nobody needs elsewhere
const OBSERVED: [&str; 3] = ["audio-stream", "capture-tool", "desktop-picture"];

/// The views that get all that a finger does once it has pressed them
const BAR_VIEW: &str = "phone-bar";
const GRIP: &str = "phone-grip";
const SHEET: &str = "phone-sheet";
/// What one presses in the bar for the menus of the app
const APP: &str = "phone-app";
/// What its menus are called, with a number
const MENUS: &str = "phone-menus-";

/// How far one has to pull to open something, or to close it, unless it is lower than that
const OPENS: f64 = 140.0;
const CLOSES: f64 = 90.0;
/// How long it takes until something has gone
const GOES: Duration = Duration::from_millis(450);

/// What can be pulled down
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Notes,
    Controls,
}

/// What the controls show
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Page {
    #[default]
    Tiles,
    /// The ways to end everything
    Ends,
    /// Whether to do one of them, by its name
    Sure(&'static str),
}

/// Their names, which are those in the menu of the system, what they say, and icons for them
const ENDS: [(&str, &str, &str); 4] = [
    ("sleep", "Sleep", "sf:moon.zzz.fill fd:system-suspend"),
    ("restart", "Restart…", "sf:arrow.clockwise fd:system-reboot"),
    ("off", "Shut Down…", "sf:power fd:system-shutdown"),
    (
        "logout",
        "Log Out…",
        "sf:rectangle.portrait.and.arrow.right fd:system-log-out",
    ),
];

/// How something goes on by itself: how far it was from its place then, and how fast
#[derive(Debug, Clone, Copy)]
struct Slide {
    since: Instant,
    offset: f64,
    speed: f64,
}

impl Slide {
    fn offset(self, now: Instant) -> f64 {
        let time = now.saturating_duration_since(self.since);
        SOFT.after(self.offset, self.speed, time)
    }
}

#[derive(Debug)]
struct Press {
    seat: Option<String>,
    from: Point,
    at: Point,
    track: Track,
    /// It is more than a tap.
    is_moving: bool,
    /// It pulls something down that wasn't there, so the end of that is where the finger is.
    pulls: bool,
    /// How far up the sheet was when it came
    up: f64,
}

/// A notification that someone moves to the side
#[derive(Debug)]
struct Swipe {
    view: String,
    seat: Option<String>,
    pointer: Option<String>,
    from: Point,
    at: Point,
    track: Track,
    is_moving: bool,
}

#[derive(Default)]
pub struct Phone {
    pub is_on: bool,
    /// The pictures for the bar are only needed here, but don't go away.
    has_signs: bool,
    /// Those of the bar, or of the screen
    width: f64,
    screen: f64,
    top: f64,
    kind: Kind,
    page: Page,
    /// The window that was active when someone tapped a tray icon. Once it is another one, that is what they want to see.
    before: Option<Option<String>>,
    /// One sees something of the sheet.
    pub is_open: bool,
    /// How high it is, once that is known
    height: f64,
    /// Until then, it is on its way out.
    pub closes_at: Option<Instant>,
    slide: Option<Slide>,
    press: Option<Press>,
    swipe: Option<Swipe>,
    /// The menus of an app that are open: which popup it is, and the window that they are about
    menus: Option<(u64, String)>,
    last_menus: u64,
    /// Those that were moved away to a side, until they are gone, or come back
    away: Vec<(String, f64, Instant)>,
}

fn point(props: &[Prop]) -> Point {
    Point {
        x: number(props, "client-x").unwrap_or(0.0),
        y: number(props, "client-y").unwrap_or(0.0),
    }
}

impl Phone {
    /// Whether a press on this view is about all that the finger does afterwards
    pub fn captures(&self, view: &str) -> bool {
        self.is_on && matches!(view, BAR_VIEW | GRIP)
    }

    /// How much space there is next to the cutout
    fn side(&self) -> f64 {
        (self.width - CUTOUT) / 2.0 - MARGIN
    }

    fn height(&self) -> f64 {
        if self.height > 0.0 {
            self.height
        } else {
            self.screen
        }
    }

    /// How far the sheet is above the place that it has when it is open
    fn up(&self, now: Instant) -> f64 {
        let up = match (&self.press, self.slide) {
            (Some(press), _) if press.is_moving && press.pulls => self.height() - press.at.y,
            (Some(press), _) if press.is_moving => press.up + press.from.y - press.at.y,
            _ if self.closes_at.is_some() => return self.height(),
            (_, Some(slide)) => return slide.offset(now),
            _ => return 0.0,
        };
        // There is nothing above it.
        up.max(0.0)
    }

    fn is_dragged(&self) -> bool {
        self.press.as_ref().is_some_and(|p| p.is_moving)
    }

    pub fn next_move(&self) -> Option<Instant> {
        let away = self.away.iter().map(|(.., until)| *until);
        away.chain(self.closes_at).min()
    }

    /// What was on its way out is gone, or comes back if its app wants that.
    pub fn settle(&mut self, now: Instant) {
        self.away.retain(|(.., until)| *until > now);
        if self.closes_at.take_if(|at| *at <= now).is_some() {
            (self.is_open, self.slide) = (false, None);
        }
    }

    fn close(&mut self, now: Instant) {
        if self.is_open && self.closes_at.is_none() {
            self.closes_at = Some(now + GOES);
            self.slide = None;
        }
    }
}

impl<W: Write> Panel<W> {
    /// It may have become a phone, or isn't one any more. This comes before anything is drawn.
    pub fn follow_phone(&mut self) {
        let is_phone = self.says("device") == "phone";
        if self.phone.is_on == is_phone {
            return;
        }
        match is_phone {
            true => self.become_phone(),
            false => self.leave_phone(),
        }
    }

    fn become_phone(&mut self) {
        if self.open.is_some() {
            self.open_title(None, None);
        }
        self.close_menu(None);
        self.show_menu();
        self.close_cards();
        self.put_icon_back(Instant::now());
        self.end_tray_drag();
        let mut out = difference(&std::mem::take(&mut self.drawn), &Places::new());
        out += "-view bar\n";
        out += self.leave_bar();
        out += &self.leave_screens();
        out += &self.leave_menus();
        out += draw::FRAME;
        self.tray.leave();
        let has_signs = std::mem::replace(&mut self.phone.has_signs, true);
        self.phone = Phone {
            is_on: true,
            has_signs: true,
            width: 390.0,
            screen: 844.0,
            ..Phone::default()
        };
        self.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.raw(b"\n")?;
            em.raw(out.as_bytes())
        });
        for (id, sign) in draw::signs().filter(|_| !has_signs) {
            let sign = format!("\x1b_Ga=t,f=100,i={id},q=2;{}\x1b\\", sign.trim());
            if let Err(e) = self.out.write_all(sign.as_bytes()) {
                tracing::error!("can't write to stdout: {e}");
            }
        }
        self.write_reserve();
        self.follow_weather();
    }

    fn leave_phone(&mut self) {
        self.close_cards();
        self.close_menus();
        let mut out = difference(&std::mem::take(&mut self.drawn), &Places::new());
        let _ = write!(out, "-view {BAR_VIEW} -view phone-over\n{BAR}\n{FRAME}");
        self.phone = Phone {
            has_signs: self.phone.has_signs,
            ..Phone::default()
        };
        self.batch(|em| {
            em.unobserve_many(&OBSERVED)?;
            em.raw(b"\n")?;
            em.raw(out.as_bytes())
        });
        self.floating.forget_places();
        self.screens.forget_places();
        self.forget_bar();
        self.write_reserve();
        self.follow_weather();
    }

    /// The screen may have something at its upper edge itself, such as a camera.
    fn phone_top(&self) -> f64 {
        let screens = self.tree.objects_of_type("screen");
        let main = screens.iter().find(|s| is(s, "main")).or(screens.first());
        let area = main.map_or("", |s| text(s, "safe-area"));
        let top = area.split_whitespace().next().and_then(|t| t.parse().ok());
        top.filter(|t: &f64| t.is_finite() && *t > 0.0)
            .unwrap_or(HEIGHT)
    }

    /// Windows go below the bar, and only what is in them doesn't.
    pub fn write_phone_reserve(&mut self) {
        self.phone.top = self.phone_top();
        let top = self.phone.top;
        let space = format!(
            "+reserve space top={top} safe
             @view {BAR_VIEW} class=\"absolute left-0 top-0 w-full h-[{top}px] flex flex-row
                items-center px-[{MARGIN}px]\"
             @view phone-gap class=\"w-[{CUTOUT}px] shrink-0\""
        );
        self.batch(|em| em.raw(space.as_bytes()));
    }

    pub fn draw_phone(&mut self) {
        if self.phone.top != self.phone_top() {
            self.write_reserve();
        }
        self.draw_programs(false);
        let active = || self.active_window().map(|w| w.id.clone());
        if self.phone.before.as_ref().is_some_and(|b| *b != active()) {
            self.close_sheet(Instant::now());
        }
        self.show_menu();
        if let Some((_, window)) = &self.phone.menus {
            let is_same = bar::window(&self.tree).is_some_and(|w| text(w, "window") == window);
            if !is_same || self.menus_name().is_none() {
                self.close_menus();
            }
        }
        let new = draw::all(self, &LOOK, Instant::now());
        let commands = difference(&self.drawn, &new);
        self.drawn = new;
        if !commands.is_empty() {
            self.batch(|em| em.raw(commands.as_bytes()));
        }
    }

    // -- Fingers --------------------------------------------------------------------------------

    /// Returns whether it was only about what there is on a phone.
    pub fn phone_event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) -> bool {
        if !self.phone.is_on {
            return false;
        }
        let seat = prop(props, "seat");
        let is_its = |of: &Option<String>| of.as_deref() == seat;
        if view.starts_with("swipe-") {
            self.swipe_event(kind, view, props, now);
            return true;
        }
        self.show_pressed(kind, view, props);
        match (kind, view) {
            // There is no menu bar.
            ("activate", "menu-key") => {}
            ("resize", BAR_VIEW) => {
                self.phone.width = number(props, "width").unwrap_or(self.phone.width);
            }
            ("resize", "phone-over") => {
                self.phone.screen = number(props, "height").unwrap_or(self.phone.screen);
            }
            ("resize", SHEET) => {
                self.phone.height = number(props, "height").unwrap_or(0.0);
            }
            ("pointerdown", BAR_VIEW | GRIP) => self.press_phone(props, now),
            ("pointermove" | "pointerup", BAR_VIEW | GRIP) => {
                if !self.phone.press.as_ref().is_some_and(|p| is_its(&p.seat)) {
                    return true;
                }
                self.move_press(point(props), now);
                if kind == "pointerup" {
                    self.release_press(view, now);
                }
            }
            ("pointerdown", APP) => self.pull_menus(props),
            (_, APP) => {}
            (_, view) if view.starts_with(MENUS) => {
                let number = view.strip_prefix(MENUS).and_then(|n| n.parse().ok());
                let open = self.phone.menus.as_ref().map(|(open, _)| *open);
                if kind == "close" && number.is_some() && number == open {
                    self.close_menus();
                }
            }
            // Something else has taken the finger, or it is up already.
            ("pointercancel" | "lostpointercapture", BAR_VIEW | GRIP) => {
                let was_moving = self.phone.is_dragged();
                self.phone.press = None;
                if was_moving {
                    self.close_sheet(now);
                }
            }
            (_, BAR_VIEW | GRIP | SHEET) => {}
            ("pointerdown", "phone-behind") => self.close_sheet(now),
            ("click", _) if view.starts_with("phone-") => self.use_tile(view, seat, now),
            ("click", _) => {
                self.make_way(view, now);
                return false;
            }
            (_, view) if view.starts_with("phone-") => {}
            // It can't be moved here.
            ("pointerup" | "pointerleave" | "pointercancel", view) if view.starts_with("tray-") => {
            }
            _ => return false,
        }
        true
    }

    /// Something in the controls looks pressed for as long as a finger is on it. That is only shown, so it isn't part of what
    /// is drawn.
    fn show_pressed(&mut self, kind: &str, view: &str, props: &[Prop]) {
        let share = match kind {
            "pointerdown" if prop(props, "button").unwrap_or("0") == "0" => "1",
            "pointerup" | "pointerleave" | "pointercancel" => "0",
            _ => return,
        };
        let back = draw::back_id(view);
        let start = format!("+view {back} ");
        let mut parts = self.drawn.iter().flat_map(|(_, parts)| parts);
        if parts.any(|p| p.commands.contains(&start)) {
            self.batch(|em| em.patch("view", &back, &[Prop::val("opacity", share)]));
        }
    }

    // -- The menus of the app -------------------------------------------------------------------

    /// The name of the app, if one can pull down its menus
    fn menus_name(&self) -> Option<&str> {
        let is_elsewhere = |m: &Object| is(m, "home") || is(m, "overview");
        if self.phone.is_open || self.manager().is_some_and(is_elsewhere) {
            return None;
        }
        self.active_window()?;
        let titles = bar::titles(&self.tree);
        let app = titles.iter().find(|t| t.is_app);
        let name = app.map(|t| t.label).filter(|l| !l.is_empty());
        titles.first().map(|_| name.unwrap_or("Menu"))
    }

    /// A finger is at the left of the bar. All that it does from now on is about the popup, which comes down with it.
    fn pull_menus(&mut self, props: &[Prop]) {
        if prop(props, "button").unwrap_or("0") != "0" {
            return;
        }
        let Some(window) = bar::window(&self.tree).map(|w| text(w, "window").to_owned()) else {
            return;
        };
        self.close_menus();
        self.phone.last_menus += 1;
        let number = self.phone.last_menus;
        let mut items = String::new();
        for (n, title) in bar::titles(&self.tree).iter().enumerate() {
            let strong = if title.is_app { " strong" } else { "" };
            let _ = writeln!(
                items,
                "+menu-item phone-title-{n} label={} type=menu from={}{strong}",
                quote(title.label),
                title.id
            );
        }
        let mut popup = vec![
            Prop::flag("titles"),
            Prop::val("y", self.phone.top.to_string()),
            Prop::val("from-y", point(props).y.to_string()),
            Prop::val("window", window.clone()),
        ];
        popup.extend(prop(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
        self.batch(|em| {
            em.upsert_with("popup", &format!("{MENUS}{number}"), &popup, |em| {
                em.raw(items.as_bytes())
            })
        });
        self.phone.menus = Some((number, window));
    }

    fn close_menus(&mut self) {
        if let Some((number, _)) = self.phone.menus.take() {
            self.batch(|em| em.destroy("popup", &format!("{MENUS}{number}")));
        }
    }

    /// Some things that one can press go to an app, so one wants to see that.
    fn make_way(&mut self, view: &str, now: Instant) {
        let id = self.object_of(view);
        let object = id.as_ref().and_then(|id| self.tree.get(id));
        if view.starts_with("tray-") {
            // It opens a menu, a window, or nothing that one can see.
            let active = self.active_window().map(|w| w.id.clone());
            self.phone.before = Some(active);
            return;
        }
        let goes = match view.split('-').next() {
            Some("note" | "task") => object.is_some_and(|o| is(o, "default")),
            Some("action" | "raise") => true,
            _ => view.starts_with("cal-row-"),
        };
        if goes {
            self.close_sheet(now);
            self.popups.clear();
        }
    }

    fn press_phone(&mut self, props: &[Prop], now: Instant) {
        if self.phone.press.is_some() || prop(props, "button").unwrap_or("0") != "0" {
            return;
        }
        let at = point(props);
        let up = self.phone.up(now);
        let mut track = Track::default();
        track.add(now, at);
        self.phone.press = Some(Press {
            seat: prop(props, "seat").map(str::to_owned),
            from: at,
            at,
            track,
            is_moving: false,
            pulls: !self.phone.is_open,
            up,
        });
    }

    fn move_press(&mut self, at: Point, now: Instant) {
        // While there are menus, what is at the left of that is for them.
        let right = self.phone.width * 2.0 / 3.0;
        let Some(press) = &mut self.phone.press else {
            return;
        };
        press.at = at;
        press.track.add(now, at);
        let far = at.y - press.from.y;
        if press.is_moving || far.abs() < STARTS || press.pulls && far < 0.0 {
            return;
        }
        press.is_moving = true;
        let kind = if press.from.x < right {
            Kind::Notes
        } else {
            Kind::Controls
        };
        (self.phone.closes_at, self.phone.slide) = (None, None);
        if press.pulls {
            if kind != self.phone.kind {
                self.phone.height = 0.0;
            }
            (self.phone.kind, self.phone.is_open) = (kind, true);
            self.phone.page = Page::Tiles;
            self.fill_sheet();
        }
    }

    /// Get what is in the sheet that opens.
    fn fill_sheet(&mut self) {
        if self.phone.kind == Kind::Notes {
            // They are seen now.
            self.popups.clear();
            self.are_tasks_open = true;
            self.calendar.open();
            self.ask_events();
        }
    }

    fn release_press(&mut self, view: &str, now: Instant) {
        let up = self.phone.up(now);
        let Some(press) = self.phone.press.take() else {
            return;
        };
        if !press.is_moving {
            // A tap
            if self.phone.is_open && view == BAR_VIEW {
                self.close_sheet(now);
            }
            return;
        }
        let height = self.phone.height();
        let speed = press.track.speed(now).y;
        let is_open = match press.pulls {
            true => lands(press.at.y, speed) >= OPENS.min(height / 2.0),
            false => lands(press.from.y - press.at.y, -speed) < CLOSES.min(height / 3.0),
        };
        if !is_open {
            return self.close_sheet(now);
        }
        self.phone.slide = Some(Slide {
            since: now,
            offset: up,
            speed: -speed,
        });
    }

    fn close_sheet(&mut self, now: Instant) {
        self.phone.close(now);
        self.phone.before = None;
        // It would stay without what it belongs to.
        self.close_menu(None);
        self.are_tasks_open = false;
        self.calendar.is_open = false;
    }

    // -- Notifications --------------------------------------------------------------------------

    /// They can be moved to the side to have them closed. As they are in something that scrolls, that begins only once it is
    /// clear that this is what a finger does.
    fn swipe_event(&mut self, kind: &str, view: &str, props: &[Prop], now: Instant) {
        let at = point(props);
        if kind == "pointerdown" {
            let mut track = Track::default();
            track.add(now, at);
            self.phone.swipe = Some(Swipe {
                view: view.to_owned(),
                seat: prop(props, "seat").map(str::to_owned),
                pointer: prop(props, "pointer-id").map(str::to_owned),
                from: at,
                at,
                track,
                is_moving: false,
            });
            return;
        }
        let is_sheet = self.phone.is_open;
        let Some(swipe) = self.phone.swipe.as_mut().filter(|s| s.view == view) else {
            return;
        };
        match kind {
            "pointermove" | "pointerup" if swipe.seat.as_deref() == prop(props, "seat") => {
                swipe.at = at;
                swipe.track.add(now, at);
            }
            "pointercancel" | "lostpointercapture" => {
                self.phone.swipe = None;
                return;
            }
            _ => return,
        }
        let (x, y) = (at.x - swipe.from.x, at.y - swipe.from.y);
        if kind == "pointermove" {
            if !swipe.is_moving && x.abs() >= STARTS && x.abs() > y.abs() {
                swipe.is_moving = true;
                let pointer = swipe.pointer.clone();
                let pointer = pointer.map(|p| Prop::val("pointer-id", p));
                self.batch(|em| em.message("capture", view, pointer.as_slice()));
            }
            return;
        }
        let speed = swipe.track.speed(now);
        let (is_moving, seat) = (swipe.is_moving, swipe.seat.clone());
        self.phone.swipe = None;
        let Some(id) = self.object_of(view) else {
            return;
        };
        let far = lands(x, speed.x);
        if is_moving && is_far(far, self.phone.width) {
            let to = self.phone.width.copysign(far);
            self.phone.away.push((view.to_owned(), to, now + 2 * GOES));
            let reason = [Prop::val("reason", "dismissed")];
            self.tell("close", &id, seat.as_deref(), &reason);
        } else if !is_moving && !is_sheet && y <= -STARTS {
            // One that has just come is pushed back up. It is still in the list.
            self.popups.remove(&id);
        }
    }

    /// How far a notification is from its place, and whether a finger holds it there
    fn swiped(&self, view: &str) -> (f64, bool) {
        let phone = &self.phone;
        let swipe = phone.swipe.as_ref();
        if let Some(swipe) = swipe.filter(|s| s.view == view && s.is_moving) {
            return (swipe.at.x - swipe.from.x, true);
        }
        let mut away = phone.away.iter();
        let to = away.find(|(v, ..)| v == view).map_or(0.0, |(_, to, _)| *to);
        (to, false)
    }

    // -- Controls -------------------------------------------------------------------------------

    /// Whoever records the screen has a sign for that, which stops it.
    fn recording(&self) -> Option<&Object> {
        let items = self.tree.objects_of_type("tray-item").into_iter();
        items.filter(|i| i.id.starts_with("capture:")).next_back()
    }

    /// The same if it is us, as nobody can stop others
    fn own_recording(&self) -> Option<&Object> {
        self.recording().filter(|r| r.id == "capture:sign")
    }

    fn is_microphone_used(&self) -> bool {
        let streams = self.tree.objects_of_type("audio-stream");
        streams.iter().any(|s| text(s, "direction") == "input")
    }

    fn use_tile(&mut self, view: &str, seat: Option<&str>, now: Instant) {
        let radio = |kind| crate::controls::radio(&self.tree, kind).is_some_and(|r| is(r, "on"));
        let switch = match view {
            "phone-wifi" => Some(("ctl-wifi", radio("wifi"))),
            "phone-bluetooth" => Some(("ctl-bluetooth", radio("bluetooth"))),
            "phone-quiet" => Some(("ctl-quiet", self.controls.is_quiet)),
            _ => None,
        };
        if let Some((control, is_on)) = switch {
            let checked = [Prop::val("checked", (!is_on).to_string())];
            self.control_event("change", control, &checked, now);
            return;
        }
        match view {
            "phone-dark" => self.toggle_scheme(),
            "phone-end" => self.phone.page = Page::Ends,
            "phone-end-no" => {
                self.phone.page = match self.phone.page {
                    Page::Sure(_) => Page::Ends,
                    _ => Page::Tiles,
                };
            }
            "phone-end-yes" => {
                if let Page::Sure(name) = self.phone.page {
                    self.close_sheet(now);
                    self.end(name);
                }
            }
            "phone-lock" => {
                self.close_sheet(now);
                self.choose_system("lock", seat);
            }
            "phone-settings" => {
                self.close_sheet(now);
                self.choose_system("settings", seat);
            }
            "phone-stop" => {
                let recording = self.own_recording().map(|r| r.id.clone());
                if let Some(id) = recording {
                    self.tell("activate", &id, seat, &[]);
                }
            }
            "phone-picture" | "phone-video" => {
                let mode = match view {
                    "phone-picture" => "screen",
                    _ => "record-screen",
                };
                let tools = self.tree.objects_of_type("capture-tool");
                let Some(tool) = tools.first().map(|t| t.id.clone()) else {
                    return;
                };
                self.close_sheet(now);
                let mut props = vec![Prop::val("mode", mode)];
                props.extend(seat.map(|s| Prop::val("seat", s.to_owned())));
                self.batch(|em| em.message("show", &tool, &props));
            }
            _ => {
                let name = view.strip_prefix("phone-end-");
                let Some((name, ..)) = ENDS.iter().find(|e| Some(e.0) == name) else {
                    return;
                };
                match crate::system::question(name) {
                    Some(_) => self.phone.page = Page::Sure(*name),
                    None => {
                        self.close_sheet(now);
                        self.choose_system(name, seat);
                    }
                }
            }
        }
    }

    // -- Colors ---------------------------------------------------------------------------------

    /// Whether the clock and the signs have to be white. A window can say what fits it, as it is below them.
    pub fn is_status_white(&self) -> bool {
        if self.phone.is_open {
            return self.is_dark();
        }
        let is_home = self.manager().is_some_and(|m| is(m, "home"));
        match self.active_window().filter(|_| !is_home) {
            Some(window) => match text(window, "status-bar") {
                "light" => true,
                "dark" => false,
                _ => self.is_dark(),
            },
            None => {
                let pictures = self.tree.objects_of_type("desktop-picture");
                pictures.first().is_none_or(|p| text(p, "names") != "dark")
            }
        }
    }
}
