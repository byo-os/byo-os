//! What a phone shows: the home screen, one window that fills the screen, or all of them as cards next to each other, and
//! the bar at the bottom, with which one gets from one to the other. All windows are in a row, the one that was used last
//! at its end. A finger moves and shrinks the whole row, so where everything is only depends on one [`Pose`]. If it lets
//! go, springs take over, and it can catch them again at any time.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::motion::{SOFT, STARTS, Track, is_far, lands, rubber};
use byo_kit::objects::text;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::scrolls::{Scroll, Wheel};

use crate::drag_sheet::Pull;
use crate::origin::Origin;
use crate::phone::{ALONE, HOME};
use crate::views::{FRAME, Shift, Speed, area_of};
use crate::window::{Area, Point, Size, Window};
use crate::{Daemon, point, prop};

/// How large a card is, compared to the screen, how much lower than its middle, and the space between two
const CARD: f64 = 0.72;
const LOWER: f64 = 8.0;
const GAP: f64 = 16.0;
/// How high the title above a card is, with the space below it
const TITLE: f64 = 40.0;
/// How much smaller a window gets when a finger has moved up by the height of the screen, and how small at most
const SHRINKS: f64 = 0.9;
const LEAST: f64 = 0.3;
/// How far up a finger has to go so that it isn't taken for an accident
const UP: f64 = 60.0;
/// Below this speed, in pixels per second, a finger has stopped, so one wants to see all windows.
const SLOW: f64 = 160.0;
/// How far one can pull to the side where there is no other window
const SIDEWAYS: f64 = 120.0;
/// How large a window gets on its way home if nobody says where its icon is
const FADED: f64 = 0.5;
/// How much smaller a window is behind a sheet, and how much darker
const BEHIND: f64 = 0.06;
const DIM: f64 = 0.35;
/// How long it takes until everything is where it belongs, and until what one doesn't see any more is hidden
const SETTLES: Duration = Duration::from_millis(600);
const LEAVES: Duration = Duration::from_millis(500);
/// How long an app has to close a window whose card was pushed away
const WAITS: Duration = Duration::from_millis(1500);

/// The views: the bar at the bottom, which is above a keyboard, what is behind the windows, and what is in front of the
/// cards, with their titles
const BAR: &str = "phone-home";
const BACK: &str = "phone-back";
const FRONT: &str = "phone-cards";
/// The window that is in front on the desktop next to the phone, with which one takes it over
const OTHER: &str = "phone-other";
/// Says how the window that one sees wants the screen to be turned
const ORIENTATION: &str = "phone-orientation";
const BAR_ORDER: &str = "896000";
const BACK_ORDER: &str = "990";
const FRONT_ORDER: &str = "490000";
/// What makes everything darker behind a question about no window, and keeps fingers away from it
const SHADE: &str = "phone-shade";

/// How large what stands for that is at most, and the space around it
const OTHER_SIZE: Size = Size { w: 300.0, h: 64.0 };
const OTHER_GAP: f64 = 8.0;

/// What is behind the cards is out of focus, and that dark.
const BLUR: f64 = 14.0;
const DARK: f64 = 0.4;
const BACK_MOVES: &str = "backdrop-blur 300ms ease-out, background-color 300ms ease-out";

/// What one sees
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// The home screen, behind all windows
    #[default]
    Home,
    /// One window
    Page,
    /// All windows next to each other
    Cards,
}

/// Where the current window is drawn: how far its middle is from that of the screen, and how large it is. The others
/// are next to it, with the same scale. It is also how fast all of that changes, per second.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pose {
    x: f64,
    y: f64,
    scale: f64,
}

impl Pose {
    /// It fills the screen.
    const REST: Self = Self {
        x: 0.0,
        y: 0.0,
        scale: 1.0,
    };
    const CARDS: Self = Self {
        x: 0.0,
        y: LOWER,
        scale: CARD,
    };
    const STILL: Self = Self {
        x: 0.0,
        y: 0.0,
        scale: 0.0,
    };

    /// The same with another window as the current one, `steps` further to the right, on a screen of this width
    fn seen_from(self, steps: f64, width: f64) -> Self {
        Self {
            x: self.x + steps * distance(self.scale, width),
            ..self
        }
    }

    /// The same for a speed
    fn speed_from(self, steps: f64, width: f64) -> Self {
        Self {
            x: self.x + steps * width * self.scale,
            ..self
        }
    }
}

/// How far two windows next to each other are apart, from middle to middle
fn distance(scale: f64, width: f64) -> f64 {
    width * scale + GAP
}

/// Where a finger that moves up has got a window that was at `start`. Its lower edge follows the finger.
fn lifted(start: Pose, moved: Point, height: f64) -> Pose {
    let scale = start.scale + moved.y * SHRINKS / height.max(1.0);
    let scale = scale.clamp(LEAST, 1.0);
    Pose {
        x: start.x + moved.x,
        y: start.y + moved.y.min(0.0) + height * (start.scale - scale) / 2.0,
        scale,
    }
}

/// Everything gets where it belongs since someone has let go of it.
#[derive(Debug, Clone, Copy)]
struct Glide {
    from: Pose,
    speed: Pose,
    /// Until then, all of it is where it starts, so that something is drawn there.
    since: Instant,
}

impl Glide {
    fn until(&self) -> Instant {
        self.since + SETTLES
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Up,
    Sideways,
}

#[derive(Debug, Clone, PartialEq)]
enum On {
    Bar,
    /// In front of the cards: the one that is below the finger, if there is one
    Cards(Option<String>),
}

#[derive(Debug)]
struct Finger {
    seat: String,
    on: On,
    from: Point,
    at: Point,
    track: Track,
    way: Option<Way>,
    /// Where everything was when it started to move, and where it is now
    start: Pose,
    pose: Pose,
    /// How far up a card is moved, to close it
    lift: f64,
    /// There is nothing on the screen that it could move.
    is_idle: bool,
    /// Two on a touchpad that scroll. They do the same, but press nothing.
    is_touchpad: bool,
}

impl Finger {
    fn moved(&self) -> Point {
        Point {
            x: self.at.x - self.from.x,
            y: self.at.y - self.from.y,
        }
    }

    fn moves(&self) -> bool {
        self.way.is_some() && !self.is_idle
    }
}

/// What is behind the windows: how much out of focus, and how dark
#[derive(Debug, Clone, Copy, PartialEq)]
struct Back {
    blur: f64,
    dark: f64,
    is_direct: bool,
}

impl Back {
    const NONE: Self = Self {
        blur: 0.0,
        dark: 0.0,
        is_direct: false,
    };
    /// Nothing can be seen between windows, or around one that is behind a sheet.
    const BLACK: Self = Self {
        blur: 0.0,
        dark: 1.0,
        is_direct: true,
    };

    /// `part` of what is behind the cards
    fn part(part: f64, is_direct: bool) -> Self {
        Self {
            blur: BLUR * part,
            dark: DARK * part,
            is_direct,
        }
    }

    fn props(self) -> Vec<Prop> {
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        let dark = format!("rgba(0,0,0,{:.3})", self.dark);
        let moves = if self.is_direct { "none" } else { BACK_MOVES };
        vec![
            val("class", class),
            val("order", BACK_ORDER),
            val("backdrop-blur", format!("{:.2}", self.blur)),
            val("background-color", dark),
            val("transition", moves),
        ]
    }
}

/// What the screen of a phone shows
#[derive(Default)]
pub struct Stage {
    /// The key of that screen, and what it is, such as `phone`
    pub screen: String,
    pub device: String,
    /// At the end of the IDs of its views, if there is another one already
    tag: String,
    /// The object of the screen, unless it is the main one, where everything is that doesn't say where
    place: Option<String>,
    pub view: View,
    /// All windows that fill the screen, the one that was used last at the end. The order stays while people go from
    /// one to the next.
    pub pages: Vec<String>,
    /// The one in the middle
    pub current: Option<String>,
    /// Where that belongs
    to: Pose,
    finger: Option<Finger>,
    wheel: Wheel,
    glide: Option<Glide>,
    /// A window whose card was pushed away, and when it comes back if its app hasn't closed it
    away: Option<(String, Instant)>,
    /// A finger on a sheet
    pub pull: Option<Pull>,
    /// What there is behind the windows, and when it can go
    back: Option<Back>,
    back_ends: Option<Instant>,
    /// The titles of the cards
    titles: Parts,
    has_front: bool,
    has_shade: bool,
    /// How the screen should be turned, if a window wants that, and which one that is
    turned: Option<(&'static str, Option<String>)>,
    /// What is remembered in case the daemon ends
    saved: Option<View>,
}

impl Stage {
    pub fn new(screen: &str, device: &str, tag: String, is_home: bool) -> Self {
        Self {
            screen: screen.to_owned(),
            device: device.to_owned(),
            tag,
            view: if is_home { View::Home } else { View::Page },
            to: Pose::REST,
            ..Self::default()
        }
    }

    /// The ID of one of its views
    fn name(&self, part: &str) -> String {
        format!("{part}{}", self.tag)
    }

    /// What its views have to say so that they are on its screen
    fn place(&self) -> Vec<Prop> {
        let mut props = vec![val("device", self.device.clone())];
        props.extend(self.place.clone().map(|id| val("screen", id)));
        props
    }

    fn index(&self, id: &str) -> Option<usize> {
        self.pages.iter().position(|p| p == id)
    }

    fn current_index(&self) -> Option<usize> {
        self.index(self.current.as_deref()?)
    }

    /// How everything is drawn now, as far as one has to know that to catch it
    fn pose_now(&self, now: Instant) -> Pose {
        if let Some(finger) = self.finger.as_ref().filter(|f| f.moves()) {
            return finger.pose;
        }
        let Some(glide) = self.glide else {
            return self.to;
        };
        let time = now.saturating_duration_since(glide.since);
        let part = |from: f64, to: f64, speed: f64| to + SOFT.after(from - to, speed, time);
        let (from, to, speed) = (glide.from, self.to, glide.speed);
        Pose {
            x: part(from.x, to.x, speed.x),
            y: part(from.y, to.y, speed.y),
            scale: part(from.scale, to.scale, speed.scale),
        }
    }

    /// Have a window be the current one, wherever everything is now. `from` and `speed` are for the one until now.
    fn go(&mut self, view: View, to: usize, width: f64, (from, speed): (Pose, Pose), at: Instant) {
        let before = self.current_index().unwrap_or(to);
        let steps = to as f64 - before as f64;
        self.glide = Some(Glide {
            from: from.seen_from(steps, width),
            speed: speed.speed_from(steps, width),
            since: at,
        });
        (self.view, self.current) = (view, self.pages.get(to).cloned());
        self.finger = None;
    }

    /// Put a window at the end of the row, behind the one that is used now, as only windows that one doesn't see get
    /// somewhere else by that.
    fn use_last(&mut self, id: &str) {
        for last in [self.current.clone(), Some(id.to_owned())] {
            if let Some(at) = last.and_then(|last| self.index(&last)) {
                let page = self.pages.remove(at);
                self.pages.push(page);
            }
        }
    }
}

fn way(moved: Point) -> Option<Way> {
    let (side, up) = (moved.x.abs(), moved.y.abs());
    match side.max(up) < STARTS {
        true => None,
        false if side > up => Some(Way::Sideways),
        false => Some(Way::Up),
    }
}

/// What a finger wants that has moved up from the bar
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wish {
    Back,
    Home,
    Cards,
    /// To the window before or after this one
    Step(isize),
}

fn wish(moved: Point, speed: Point) -> Wish {
    if speed.x.abs() > speed.y.abs() && speed.x.abs() > 4.0 * SLOW {
        return Wish::Step(if speed.x > 0.0 { -1 } else { 1 });
    }
    match lands(-moved.y, -speed.y) {
        up if up < UP => Wish::Back,
        _ if speed.x.hypot(speed.y) < SLOW => Wish::Cards,
        _ if speed.y > 0.0 => Wish::Back,
        _ => Wish::Home,
    }
}

impl Daemon {
    /// The screen of one of the phones
    fn phone_screen(&self, s: usize) -> Area {
        let screen = &self.stages[s].screen;
        let display = self.displays.iter().find(|d| d.key == *screen);
        display.unwrap_or(&self.displays[0]).area
    }

    /// What the phone with this screen shows
    pub fn stage_at(&self, screen: &str) -> Option<usize> {
        self.stages.iter().position(|stage| stage.screen == screen)
    }

    /// The same for the one that a space is on
    pub fn stage_on(&self, space: u64) -> Option<usize> {
        self.stage_at(&self.display(space).key)
    }

    /// The same for the one that a window is on
    pub fn stage_of(&self, id: &str) -> Option<usize> {
        let window = self.windows.get(id).filter(|w| w.phone.is_some())?;
        self.stage_on(window.space)
    }

    /// Whether this window is what one sees on its phone
    pub fn shows_page(&self, id: &str) -> bool {
        let stage = self.stage_of(id).map(|s| &self.stages[s]);
        stage.is_some_and(|s| s.view == View::Page && s.current.as_deref() == Some(id))
    }

    /// Where the icon of the app of a window is on the home screen, if one can see it there
    fn icon_at_home(&self, id: &str) -> Option<Area> {
        let app = self.app_of(id).map(|app| app.id.as_str());
        let screen = self.stage_of(id).map(|s| self.phone_screen(s));
        // There may be a dock on another screen, too.
        let is_here = |area: Area| match self.has_several() {
            true => screen.is_some_and(|screen| screen.contains(area.center())),
            false => true,
        };
        let places = || {
            let all = self.others.objects_of_type("dock-place").into_iter();
            all.filter(|p| area_of(p).is_some_and(is_here))
        };
        let its = places().find(|p| text(p, "window") == id);
        let of_app = || {
            let app = app?;
            places().find(|p| text(p, "window").is_empty() && text(p, "app") == app)
        };
        area_of(its.or_else(of_app)?)
    }

    fn origin_at_home(&self, id: &str) -> Origin {
        self.icon_at_home(id).map_or(Origin::Hidden, Origin::Icon)
    }

    /// Where a window is once one is home
    fn at_home(&self, id: &str) -> Pose {
        let frame = self.windows.get(id).map(|w| w.frame());
        let Some((icon, frame)) = self.icon_at_home(id).zip(frame) else {
            return Pose {
                x: 0.0,
                y: 0.0,
                scale: FADED,
            };
        };
        let shift = Origin::Icon(icon).shift(frame);
        Pose {
            x: shift.x,
            y: shift.y,
            scale: shift.scale,
        }
    }

    /// Find out where the current windows belong.
    pub fn aim(&mut self) {
        (0..self.stages.len()).for_each(|s| self.aim_on(s));
    }

    fn aim_on(&mut self, s: usize) {
        let stage = &self.stages[s];
        let to = match (stage.view, &stage.current) {
            (View::Page, _) => Pose::REST,
            (View::Cards, _) => Pose::CARDS,
            (View::Home, Some(id)) => self.at_home(id),
            (View::Home, None) => Pose::REST,
        };
        self.stages[s].to = to;
    }

    /// Each row has the windows that there are on its phone.
    pub fn sync_pages(&mut self) {
        (0..self.stages.len()).for_each(|s| self.sync_on(s));
    }

    fn sync_on(&mut self, s: usize) {
        let is_page = |id: &&String| {
            let on = self.windows.get(*id).and_then(|w| w.phone.as_ref());
            on.is_some_and(|on| !on.is_sheet()) && self.stage_of(id) == Some(s)
        };
        let pages: Vec<String> = self.stack.iter().filter(is_page).cloned().collect();
        let has_other = self.other_front(true).is_some();
        let stage = &mut self.stages[s];
        let was_at = stage.current_index();
        stage.pages.retain(|p| pages.contains(p));
        for page in pages {
            if !stage.pages.contains(&page) {
                stage.pages.push(page);
            }
        }
        if stage.current_index().is_some() {
            return;
        }
        // The one that has moved up, or the last one
        let last = stage.pages.len().saturating_sub(1);
        let next = was_at.map_or(last, |at| at.min(last));
        stage.current = match stage.view {
            View::Home => None,
            _ => stage.pages.get(next).cloned(),
        };
        // After a crash, windows may only be about to come back.
        let awaits = stage.view == View::Page && !self.saved.is_empty();
        // The cards can also be there for the one on the desktop.
        let has_cards = stage.view == View::Cards && has_other;
        if stage.pages.is_empty() && !awaits && !has_cards && self.alone.is_none() {
            stage.view = View::Home;
        }
        self.aim_on(s);
    }

    /// The phone with this screen is there from now on.
    pub fn add_stage(&mut self, screen: &str, device: &str) {
        let is_free = |tag: &String| self.stages.iter().all(|s| s.tag != *tag);
        let mut tags = std::iter::once(String::new()).chain((2..).map(|n| format!("-{n}")));
        let tag = tags.find(is_free).unwrap_or_default();
        // Without a screen, it is about the only one.
        let is_home =
            (self.were_home.iter()).any(|key| key.is_empty() || key == screen || screen.is_empty());
        self.stages.push(Stage::new(screen, device, tag, is_home));
    }

    /// Put up what a phone has besides its windows, and show the one that was used last, if any was.
    pub fn begin_stage(&mut self, s: usize) -> io::Result<()> {
        self.sync_on(s);
        let active = self.stack.iter().rev().find(|w| self.windows[*w].active);
        let active = active.filter(|w| self.stage_of(w) == Some(s));
        let page = active.map(|w| self.page_of(w));
        let stage = &mut self.stages[s];
        if let Some(page) = page {
            (stage.view, stage.current) = (View::Page, Some(page));
        } else if !stage.pages.is_empty() && self.alone.is_none() {
            // Someone uses the desktop.
            (stage.view, stage.current) = (View::Home, None);
        }
        self.aim_on(s);
        self.stages[s].place = self.place_of_stage(s);
        self.draw_home_bar(s)
    }

    /// The object of its screen, if that isn't the main one
    fn place_of_stage(&self, s: usize) -> Option<String> {
        let mut others = self.displays.iter().skip(1);
        let own = others.find(|d| d.key == self.stages[s].screen);
        own.map(|d| d.id.clone())
    }

    /// Another screen may be the main one now, or a phone another kind of one.
    pub fn place_stages(&mut self) -> io::Result<()> {
        for s in 0..self.stages.len() {
            let place = self.place_of_stage(s);
            let screen = &self.stages[s].screen;
            let display = self.displays.iter().find(|d| d.key == *screen);
            let device = display.map_or_else(String::new, |d| d.device.clone());
            let stage = &mut self.stages[s];
            if (&stage.place, &stage.device) == (&place, &device) {
                continue;
            }
            (stage.place, stage.device) = (place, device);
            self.draw_home_bar(s)?;
            let stage = &self.stages[s];
            let mut front = stage.place();
            if stage.place.is_none() {
                front.push(Prop::remove("screen"));
            }
            Emitter::new(&mut self.out).frame(|em| {
                if let Some(back) = stage.back {
                    let mut props = back.props();
                    props.extend(stage.place());
                    em.upsert("view", &stage.name(BACK), &props)?;
                }
                match stage.has_front {
                    true => em.patch("view", &stage.name(FRONT), &front),
                    false => Ok(()),
                }
            })?;
        }
        Ok(())
    }

    fn draw_home_bar(&mut self, s: usize) -> io::Result<()> {
        if self.alone.is_some() {
            // There is nothing else to go to.
            return Ok(());
        }
        let stage = &self.stages[s];
        let class = "absolute left-0 bottom-0 w-full flex-row items-end justify-center pb-[7px]";
        let mut bar = vec![
            val("class", class),
            val("height", HOME.to_string()),
            val("order", BAR_ORDER),
            val(
                "events",
                "pointerdown,pointermove,pointerup,lostpointercapture",
            ),
            val("touch-action", "none"),
        ];
        bar.extend(stage.place());
        let class = "w-32 h-[5px] rounded-full pointer-events-none skin-window-handle";
        let pill = [
            val("class", class),
            val("outline", "hairline rgba(0,0,0,0.4)"),
        ];
        Emitter::new(&mut self.out).frame(|em| {
            em.upsert_with("view", &stage.name(BAR), &bar, |em| {
                em.upsert("view", &stage.name("phone-home-pill"), &pill)
            })
        })
    }

    pub fn end_stage(&mut self, s: usize) -> io::Result<()> {
        let stage = self.stages.remove(s);
        self.were_home.clear();
        Emitter::new(&mut self.out).frame(|em| {
            em.destroy("view", &stage.name(BAR))?;
            if stage.back.is_some() {
                em.destroy("view", &stage.name(BACK))?;
            }
            if stage.has_front {
                em.destroy("view", &stage.name(FRONT))?;
            }
            if stage.has_shade {
                em.destroy("view", &stage.name(SHADE))?;
            }
            if stage.turned.is_some() {
                em.destroy("screen-orientation", &stage.name(ORIENTATION))?;
            }
            em.destroy("state", &stage.name("phone"))
        })
    }

    /// A window is about to be drawn for the first time, so it starts where it comes from.
    pub fn open_page(&mut self, id: &str, now: Instant) {
        let is_sheet = self.page_of(id) != id || self.windows[id].is_alone();
        if !is_sheet {
            let origin = self.windows[id].origin;
            let origin = origin.or_else(|| self.origin_of(id, now));
            self.show_page(id, origin, now);
        }
        let shift = self.shift_on_phone(id).0;
        if let Some(window) = self.windows.get_mut(id) {
            window.shift = shift;
        }
    }

    pub fn go_to_page(&mut self, id: &str, now: Instant) {
        if !self.shows_page(id) {
            self.show_page(id, None, now);
        }
    }

    /// Have this be the window that one sees. From the home screen, it comes out of its icon, or `origin`.
    pub fn show_page(&mut self, id: &str, origin: Option<Origin>, now: Instant) {
        let Some(s) = self.stage_of(id) else {
            return;
        };
        let width = self.phone_screen(s).size.w;
        let at_home = self.origin_at_home(id);
        let stage = &mut self.stages[s];
        let Some(at) = stage.index(id) else {
            return;
        };
        let from = stage.pose_now(now);
        match stage.view {
            View::Home => {
                let is_leaving = stage.current.as_deref() == Some(id) && stage.glide.is_some();
                stage.use_last(id);
                (stage.view, stage.current) = (View::Page, Some(id.to_owned()));
                stage.finger = None;
                // It turns around if it hasn't got there yet.
                stage.glide = is_leaving.then_some(Glide {
                    from,
                    speed: Pose::STILL,
                    since: now,
                });
                if !is_leaving && let Some(window) = self.windows.get_mut(id) {
                    window.arrival = Some((origin.unwrap_or(at_home), now + FRAME));
                    (window.is_gone, window.gone_at) = (false, None);
                }
            }
            View::Cards => stage.go(View::Page, at, width, (from, Pose::STILL), now),
            // It comes from the right, as it is the last one now.
            View::Page => {
                stage.use_last(id);
                let last = stage.pages.len().saturating_sub(1);
                let at = now + FRAME;
                stage.go(View::Page, last, width, (from, Pose::STILL), at);
                stage.back = stage.back.map(|_| Back::BLACK);
            }
        }
        self.aim_on(s);
    }

    /// Someone uses a window, so the row begins anew with it as the last one.
    pub fn use_page(&mut self, id: &str) {
        let page = self.page_of(id);
        let is_shown = self.shows_page(&page);
        let stage = self.stage_of(&page).map(|s| &mut self.stages[s]);
        if let Some(stage) = stage.filter(|s| is_shown && s.glide.is_none() && s.finger.is_none()) {
            stage.use_last(&page);
        }
    }

    /// The window is gone. Behind it is the home screen.
    pub fn close_page(&mut self, s: usize, id: &str) {
        let stage = &mut self.stages[s];
        stage.away.take_if(|(window, _)| window == id);
        if stage.current.as_deref() == Some(id) && stage.view != View::Cards {
            if self.alone.is_none() {
                (stage.view, stage.current) = (View::Home, None);
            }
            // With only one app, the window before it comes up.
            (stage.finger, stage.glide) = (None, None);
        }
    }

    /// `.go-home`: the window goes back into its icon.
    pub fn go_home(&mut self, s: usize, seat: &str) -> io::Result<()> {
        if self.alone.is_some() {
            return Ok(());
        }
        let now = Instant::now();
        let from = self.stages[s].pose_now(now);
        self.fly_home_from(s, from, Pose::STILL, now);
        self.activate_shown(s, seat)
    }

    fn fly_home_from(&mut self, s: usize, from: Pose, speed: Pose, now: Instant) {
        let stage = &mut self.stages[s];
        stage.finger = None;
        if stage.view == View::Home {
            return;
        }
        stage.view = View::Home;
        stage.glide = Some(Glide {
            from,
            speed,
            since: now,
        });
        self.aim_on(s);
    }

    /// Show all windows next to each other.
    fn show_cards(&mut self, s: usize, from: Option<(Pose, Pose)>, now: Instant) {
        let width = self.phone_screen(s).size.w;
        let has_other = self.other_front(true).is_some();
        let stage = &mut self.stages[s];
        let last = stage.pages.len().saturating_sub(1);
        if stage.pages.is_empty() && !has_other {
            return;
        }
        let was_home = stage.view == View::Home && from.is_none();
        let at = stage.current_index().filter(|_| !was_home).unwrap_or(last);
        let (from, since) = match from {
            Some(from) => (from, now),
            // They are hidden until now, so they need to be drawn once before they move.
            None if was_home => {
                let aside = Pose {
                    x: -width,
                    ..Pose::CARDS
                };
                stage.current = None;
                ((aside, Pose::STILL), now + FRAME)
            }
            None => ((stage.pose_now(now), Pose::STILL), now + FRAME),
        };
        stage.go(View::Cards, at, width, from, since);
        self.aim_on(s);
    }

    /// What people do with all windows at once. Most of it makes no sense on a phone.
    pub fn act_on_phone(&mut self, s: usize, action: &str, seat: &str) -> io::Result<bool> {
        let view = self.stages[s].view;
        match action {
            "go-home" | "show-desktop" => self.go_home(s, seat)?,
            "show-windows" | "show-app-windows" if view == View::Cards => {
                self.leave_cards(s, seat)?;
            }
            "show-windows" | "show-app-windows" => {
                self.show_cards(s, None, Instant::now());
                self.activate_shown(s, seat)?;
            }
            "deactivate" => self.deactivate()?,
            "identify" => self.identify()?,
            "next-space" | "previous-space" | "new-space" => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Go back to the window in the middle.
    fn leave_cards(&mut self, s: usize, seat: &str) -> io::Result<()> {
        match self.stages[s].current.clone() {
            Some(current) => self.activate(&current, seat),
            None => self.go_home(s, seat),
        }
    }

    // -- Fingers --------------------------------------------------------------

    /// What fingers do with the bar and the cards. `None` if it is about something else.
    pub fn stage_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let names = [BAR, FRONT, OTHER];
        let found = self.stages.iter().enumerate().find_map(|(s, stage)| {
            let is_it = |name: &&str| stage.name(name) == part;
            Some((s, names.into_iter().find(is_it)?))
        });
        let Some((s, name)) = found else {
            return Ok(None);
        };
        let seat = prop(props, "seat").unwrap_or_default();
        if name == OTHER {
            if *kind == EventKind::Click {
                self.take_over(s, seat)?;
            }
            return Ok(Some(true));
        }
        let is_primary = prop(props, "button").is_none_or(|b| b == "0");
        let finger = self.stages[s].finger.as_ref();
        // Losing the capture isn't about any seat.
        let is_its = |finger: &Finger| {
            !finger.is_touchpad && prop(props, "seat").is_none_or(|s| s == finger.seat)
        };
        let has_finger = finger.is_some_and(is_its);
        let is_free = finger.is_none_or(|f| f.is_touchpad);
        match kind {
            EventKind::PointerDown if is_primary && is_free => {
                if finger.is_some() {
                    self.lift_finger(s, false)?;
                }
                self.touch(s, name, seat, point(props), false);
                let none: &[Prop] = &[];
                Emitter::new(&mut self.out).frame(|em| em.message("capture", part, none))?;
            }
            EventKind::Scroll if name == FRONT => self.scroll_cards(s, seat, props)?,
            EventKind::PointerMove if has_finger => self.move_finger(s, point(props)),
            EventKind::PointerUp if has_finger => self.lift_finger(s, true)?,
            EventKind::LostPointerCapture if has_finger => self.lift_finger(s, false)?,
            EventKind::KeyDown if prop(props, "key") == Some("Escape") => {
                self.leave_cards(s, seat)?;
            }
            EventKind::PointerDown
            | EventKind::PointerMove
            | EventKind::PointerUp
            | EventKind::LostPointerCapture => {}
            _ => return Ok(Some(false)),
        }
        Ok(Some(true))
    }

    /// The window whose card is at a point
    fn card_at(&self, s: usize, at: Point) -> Option<String> {
        let pages = self.stages[s].pages.iter();
        let mut pages = pages.filter(|p| {
            let window = &self.windows[*p];
            window.shift.of(window.frame()).contains(at)
        });
        pages.next().cloned()
    }

    /// Two fingers on a touchpad move the cards, or push the one up that the pointer is on. A wheel goes from one to the
    /// next.
    fn scroll_cards(&mut self, s: usize, seat: &str, props: &[Prop]) -> io::Result<()> {
        let now = Instant::now();
        let finger = self.stages[s].finger.as_ref();
        if finger.is_some_and(|f| !f.is_touchpad || f.seat != seat) {
            return Ok(());
        }
        match Scroll::of(props) {
            Scroll::Move(by) => {
                let at = finger.map(|f| f.at);
                if at.is_none() {
                    self.touch(s, FRONT, seat, point(props), true);
                }
                let at = at.unwrap_or_else(|| point(props));
                let to = Point {
                    x: at.x + by.x,
                    y: at.y + by.y,
                };
                self.move_finger(s, to);
            }
            Scroll::End if finger.is_some() => self.lift_finger(s, true)?,
            Scroll::End | Scroll::Momentum => {}
            Scroll::Turn(by) => {
                let width = self.phone_screen(s).size.w;
                let stage = &mut self.stages[s];
                if stage.view != View::Cards {
                    return Ok(());
                }
                let step = stage.wheel.turn(by, now);
                let last = stage.pages.len().saturating_sub(1);
                let at = stage.current_index().unwrap_or(last);
                let to = at.saturating_add_signed(step).min(last);
                if to != at {
                    let from = (stage.pose_now(now), Pose::STILL);
                    stage.go(View::Cards, to, width, from, now);
                    self.aim_on(s);
                }
            }
        }
        Ok(())
    }

    fn touch(&mut self, s: usize, part: &str, seat: &str, at: Point, is_touchpad: bool) {
        let on = match part == BAR {
            true => On::Bar,
            false => On::Cards(self.card_at(s, at)),
        };
        let mut track = Track::default();
        track.add(Instant::now(), at);
        self.stages[s].finger = Some(Finger {
            seat: seat.to_owned(),
            on,
            from: at,
            at,
            track,
            way: None,
            start: Pose::REST,
            pose: Pose::REST,
            lift: 0.0,
            is_idle: false,
            is_touchpad,
        });
    }

    fn move_finger(&mut self, s: usize, to: Point) {
        let (now, screen) = (Instant::now(), self.phone_screen(s).size);
        let stage = &mut self.stages[s];
        let before = stage.pose_now(now);
        let (at, count) = (stage.current_index().unwrap_or(0), stage.pages.len());
        // On the way home, it can still be caught.
        let is_home = stage.view == View::Home && stage.glide.is_none();
        let Some(finger) = &mut stage.finger else {
            return;
        };
        finger.at = to;
        finger.track.add(now, to);
        if finger.way.is_none() {
            finger.way = way(finger.moved());
            if finger.way.is_none() {
                return;
            }
            // It goes on from where everything is, so nothing jumps.
            (finger.from, finger.start, finger.pose) = (to, before, before);
            finger.is_idle = is_home || count == 0;
            if finger.is_idle {
                return;
            }
            stage.glide = None;
        }
        if finger.is_idle {
            return;
        }
        let (moved, start) = (finger.moved(), finger.start);
        match (&finger.on, finger.way) {
            (On::Bar, Some(Way::Up)) => finger.pose = lifted(start, moved, screen.h),
            (On::Cards(card), Some(Way::Up)) => {
                let lift = moved.y.min(0.0) + rubber(moved.y.max(0.0), SIDEWAYS / 4.0);
                finger.lift = if card.is_some() { lift } else { 0.0 };
            }
            (_, _) => {
                let step = distance(start.scale, screen.w);
                let (left, right) = (at as f64, count.saturating_sub(at + 1) as f64);
                let x = start.x + moved.x;
                let within = x.clamp(-right * step, left * step);
                finger.pose.x = within + rubber(x - within, SIDEWAYS);
            }
        }
    }

    /// The finger is gone. If `is_done` is false, something else has taken it away.
    fn lift_finger(&mut self, s: usize, is_done: bool) -> io::Result<()> {
        let now = Instant::now();
        let screen = self.phone_screen(s).size;
        let stage = &mut self.stages[s];
        let Some(finger) = stage.finger.take() else {
            return Ok(());
        };
        let speed = match is_done {
            true => finger.track.speed(now),
            false => Point::default(),
        };
        let (moved, pose, view) = (finger.moved(), finger.pose, stage.view);
        let sideways = Pose {
            x: speed.x,
            ..Pose::STILL
        };
        // As in `lifted`
        let scale = speed.y * SHRINKS / screen.h.max(1.0);
        let both = Pose {
            x: speed.x,
            y: speed.y - screen.h * scale / 2.0,
            scale,
        };
        let seat = finger.seat.as_str();
        match (finger.on, finger.way) {
            (On::Bar, None) => Ok(()),
            _ if finger.is_touchpad && finger.way.is_none() => Ok(()),
            (On::Cards(card), None) => match card.filter(|_| is_done) {
                Some(card) => self.activate(&card, seat),
                None if is_done => self.go_home(s, seat),
                None => Ok(()),
            },
            (On::Bar, _) if finger.is_idle => match lands(-moved.y, -speed.y) >= UP && is_done {
                // There are only the cards without any card.
                true if view == View::Cards => self.go_home(s, seat),
                true => {
                    self.show_cards(s, None, now);
                    self.activate_shown(s, seat)
                }
                false => Ok(()),
            },
            (On::Bar, Some(Way::Up)) => match wish(moved, speed) {
                _ if !is_done && view != View::Cards => {
                    self.step_page(s, 0, (pose, Pose::STILL), seat, now)
                }
                Wish::Home => {
                    self.fly_home_from(s, pose, both, now);
                    self.activate_shown(s, seat)
                }
                Wish::Cards => {
                    self.show_cards(s, Some((pose, both)), now);
                    self.activate_shown(s, seat)
                }
                Wish::Step(by) => self.step_page(s, by, (pose, both), seat, now),
                Wish::Back if view == View::Cards => {
                    self.show_cards(s, Some((pose, both)), now);
                    Ok(())
                }
                Wish::Back => self.step_page(s, 0, (pose, both), seat, now),
            },
            (On::Cards(card), Some(Way::Up)) => {
                let is_far = is_far(lands(-moved.y, -speed.y), screen.h);
                match card.filter(|_| is_done && is_far && moved.y < 0.0) {
                    Some(card) => self.push_away(s, card, seat, now),
                    None => Ok(()),
                }
            }
            (On::Bar, Some(Way::Sideways)) if view != View::Cards => {
                let x = lands(pose.x, speed.x);
                let by = match is_far(x, screen.w) && is_done {
                    true if x > 0.0 => -1,
                    true => 1,
                    false => 0,
                };
                self.step_page(s, by, (pose, sideways), seat, now)
            }
            (_, Some(Way::Sideways)) => {
                self.throw_cards(s, pose, sideways, now);
                Ok(())
            }
        }
    }

    /// Go to the window `by` further to the right, or stay if there is none.
    fn step_page(
        &mut self,
        s: usize,
        by: isize,
        from: (Pose, Pose),
        seat: &str,
        now: Instant,
    ) -> io::Result<()> {
        let width = self.phone_screen(s).size.w;
        let stage = &mut self.stages[s];
        let Some(at) = stage.current_index() else {
            return Ok(());
        };
        let was_shown = stage.view == View::Page;
        let to = at.saturating_add_signed(by).min(stage.pages.len() - 1);
        stage.go(View::Page, to, width, from, now);
        self.aim_on(s);
        match to == at && was_shown {
            // It still has the focus.
            true => Ok(()),
            false => self.activate_shown(s, seat),
        }
    }

    /// The cards go on with the speed of the finger, until one of them is in the middle.
    fn throw_cards(&mut self, s: usize, from: Pose, speed: Pose, now: Instant) {
        let width = self.phone_screen(s).size.w;
        let stage = &mut self.stages[s];
        let Some(at) = stage.current_index() else {
            return;
        };
        // A card is as far as it gets with a little more than the usual push.
        let steps = -lands(from.x, 1.5 * speed.x) / distance(CARD, width);
        let last = stage.pages.len().saturating_sub(1);
        let to = (at as f64 + steps).round().clamp(0.0, last as f64) as usize;
        stage.go(View::Cards, to, width, (from, speed), now);
        self.aim_on(s);
    }

    /// Someone has pushed a card up, to close its window.
    fn push_away(&mut self, s: usize, id: String, seat: &str, now: Instant) -> io::Result<()> {
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        let props: Vec<Prop> = seat.into_iter().collect();
        self.emit("close", &id, &props)?;
        self.stages[s].away = Some((id, now + WAITS));
        Ok(())
    }

    // -- Where everything is --------------------------------------------------

    /// Where a window that fills the screen is drawn, and whether one sees it. If one doesn't, and nothing says where it
    /// would be, it fades where it was drawn last, which is an error here.
    fn shift_of_page(&self, id: &str, now: Instant) -> Result<(Shift, bool), Shift> {
        let window = &self.windows[id];
        if let Some((origin, _)) = window.arrival {
            let shift = Shift {
                is_direct: true,
                is_lifted: true,
                ..origin.shift(window.frame())
            };
            return Ok((shift, true));
        }
        let gone = Shift {
            opacity: 0.0,
            is_direct: false,
            takes: None,
            speed: None,
            ..window.shift
        };
        let stage = self.stage_of(id).map(|s| &self.stages[s]);
        let Some(stage) = stage.filter(|_| !self.is_leaving(id)) else {
            return Err(gone);
        };
        let Some((at, current)) = stage.index(id).zip(stage.current_index()) else {
            return Err(gone);
        };
        let Area { size, .. } = window.frame();
        let steps = at as f64 - current as f64;
        let finger = stage.finger.as_ref().filter(|f| f.moves());
        let waits = stage.glide.filter(|glide| now < glide.since);
        let (pose, is_direct) = match (finger, waits) {
            (Some(finger), _) => (finger.pose, true),
            (None, Some(glide)) => (glide.from, true),
            (None, None) => (stage.to, false),
        };
        let speed = stage.glide.filter(|_| !is_direct).map(|glide| {
            let speed = glide.speed.speed_from(steps, size.w);
            Speed {
                x: speed.x,
                y: speed.y,
                scale: speed.scale,
            }
        });
        let is_home = stage.view == View::Home && finger.is_none();
        if is_home && steps != 0.0 {
            return Err(gone);
        }
        let mut shift = Shift {
            x: pose.seen_from(steps, size.w).x,
            y: pose.y,
            scale: pose.scale,
            opacity: if is_home { 0.0 } else { 1.0 },
            fades_late: is_home,
            is_direct,
            speed,
            ..Shift::default()
        };
        if stage.away.as_ref().is_some_and(|(away, _)| away == id) {
            shift.y -= size.h;
        } else if let Some(finger) = finger
            && finger.on == On::Cards(Some(id.to_owned()))
        {
            shift.y += finger.lift;
        }
        let is_moved = shift.x.abs().max(shift.y.abs()) > 0.5 || (shift.scale - 1.0).abs() > 0.001;
        shift.is_lifted = is_moved || stage.glide.is_some();
        let is_busy = finger.is_some() || stage.glide.is_some();
        let is_seen = !is_home && (steps == 0.0 || is_busy || stage.view == View::Cards);
        Ok((shift, is_seen))
    }

    /// The same for any window. A sheet goes where the window does that it belongs to.
    pub fn shift_on_phone(&self, id: &str) -> (Shift, bool) {
        self.shift_at(id, Instant::now())
    }

    fn shift_at(&self, id: &str, now: Instant) -> (Shift, bool) {
        let window = &self.windows[id];
        if window.is_alone() {
            // It isn't seen before it is known how high it is.
            let waits = window.settles.is_some();
            let (opacity, scale) = if waits { (0.0, 0.95) } else { (1.0, 1.0) };
            let shift = Shift {
                opacity,
                scale,
                is_direct: waits,
                ..Shift::default()
            };
            return (shift, true);
        }
        let page = self.page_of(id);
        let (base, is_seen) = match self.shift_of_page(&page, now) {
            Ok(found) => found,
            Err(gone) if page == id => return (gone, false),
            Err(gone) => (gone, false),
        };
        let window = &self.windows[id];
        let Some(on) = window.phone.as_ref().filter(|_| page != id) else {
            // It gets out of the way of a sheet.
            let (part, is_held) = match window.look.stays_behind_sheets || self.waits_behind(id) {
                true => (0.0, false),
                false => self.covered_part(id),
            };
            let shift = Shift {
                scale: base.scale * (1.0 - BEHIND * part),
                is_lifted: base.is_lifted || part > 0.0,
                is_direct: base.is_direct || is_held,
                ..base
            };
            return (shift, is_seen);
        };
        let (from, frame) = (self.windows[&page].frame(), window.frame());
        let mut shift = base.follow(from, frame);
        shift.y += on.y() * base.scale;
        shift.is_direct |= on.held.is_some();
        if window.settles.is_some() {
            // It isn't seen before it is known how high it is.
            shift.is_direct = true;
            match on.place.is_middle {
                true => (shift.opacity, shift.scale) = (0.0, 0.95 * shift.scale),
                false => shift.y += on.place.height() * base.scale,
            }
        }
        shift.is_lifted = false;
        let (a, b) = (from.center(), frame.center());
        let speed = base.speed.map(|speed| Speed {
            x: speed.x + (b.x - a.x) * speed.scale,
            y: speed.y + (b.y - a.y) * speed.scale,
            scale: speed.scale,
        });
        let own = on.glide.map(|glide| Speed {
            y: glide.speed,
            ..Speed::default()
        });
        shift.speed = speed.or(own);
        (shift, is_seen)
    }

    /// Where a window goes when it is closed
    fn exit_on_phone(&self, id: &str, shift: Shift) -> Option<Shift> {
        let view = self.stages[self.stage_of(id)?].view;
        let frame = self.windows[id].frame();
        match view {
            _ if self.page_of(id) != id => None,
            View::Cards => Some(Shift {
                y: LOWER - frame.size.h,
                ..shift
            }),
            View::Page if self.shows_page(id) => Some(self.origin_at_home(id).shift(frame)),
            _ => None,
        }
    }

    /// Have all windows that are on a phone drawn where they should be now.
    pub fn move_phone(&mut self, now: Instant) -> io::Result<()> {
        if self.stages.is_empty() {
            return Ok(());
        }
        self.sync_pages();
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_none() {
                continue;
            }
            let (shift, is_seen) = self.shift_at(&id, now);
            let dim = DIM * self.covered_part(&id).0;
            let exit = self.exit_on_phone(&id, shift);
            let is_other = self.shift_window(&id, shift, exit, dim);
            let window = self.windows.get_mut(&id).expect("it is there");
            let was_gone = window.is_gone;
            if is_seen {
                (window.is_gone, window.gone_at) = (false, None);
            } else if !window.is_gone && window.gone_at.is_none() {
                window.gone_at = Some(now + LEAVES);
            }
            if is_other || was_gone != window.is_gone {
                self.write_position(&id)?;
            }
        }
        for s in 0..self.stages.len() {
            self.draw_back_of_phone(s, now)?;
            self.draw_titles(s)?;
            self.draw_shade(s)?;
            self.turn_phone(s)?;
            self.save_view(s)?;
        }
        Ok(())
    }

    /// Have the screen turned the way that the window wants which one sees.
    fn turn_phone(&mut self, s: usize) -> io::Result<()> {
        let stage = &mut self.stages[s];
        let page = stage.current.as_ref().filter(|_| stage.view == View::Page);
        let wanted = page.and_then(|id| self.windows.get(id)?.orientation);
        let wanted = wanted.map(|to| (to, stage.place.clone()));
        if stage.turned == wanted {
            return Ok(());
        }
        let id = stage.name(ORIENTATION);
        stage.turned.clone_from(&wanted);
        Emitter::new(&mut self.out).frame(|em| match &wanted {
            Some((to, place)) => {
                let mut props = vec![val("to", *to)];
                props.extend(place.clone().map(|id| val("screen", id)));
                em.upsert("screen-orientation", &id, &props)
            }
            None => em.destroy("screen-orientation", &id),
        })
    }

    /// What is behind the windows now, or nothing
    fn back_of_phone(&self, s: usize) -> Option<Back> {
        let stage = &self.stages[s];
        let current = stage.current.as_deref();
        let finger = stage.finger.as_ref().filter(|f| f.moves());
        let part = |pose: Pose| ((1.0 - pose.scale) / (1.0 - CARD)).clamp(0.0, 1.0);
        match (stage.view, finger) {
            (View::Cards, None) => Some(Back::part(1.0, false)),
            (_, Some(finger)) if finger.way == Some(Way::Up) => {
                Some(Back::part(part(finger.pose), true))
            }
            (View::Cards, Some(_)) => Some(Back::part(1.0, true)),
            (_, Some(_)) => Some(Back::BLACK),
            (View::Home, None) => None,
            (View::Page, None) => {
                let is_arriving = current.is_some_and(|id| self.windows[id].arrival.is_some());
                let is_covered = current.is_some_and(|id| self.sheet_on(id).is_some());
                match stage.glide {
                    // It stays as it was until the window covers it.
                    Some(_) => Some(stage.back.unwrap_or(Back::BLACK)),
                    None if is_covered && !is_arriving => Some(Back::BLACK),
                    None => None,
                }
            }
        }
    }

    fn draw_back_of_phone(&mut self, s: usize, now: Instant) -> io::Result<()> {
        let new = self.back_of_phone(s);
        let stage = &mut self.stages[s];
        let old = stage.back;
        let new = match (new, stage.back_ends) {
            (Some(new), _) => {
                stage.back_ends = None;
                Some(new)
            }
            (None, None) if old.is_some() => {
                stage.back_ends = Some(now + LEAVES);
                Some(Back::NONE)
            }
            (None, Some(ends)) if ends <= now => {
                stage.back_ends = None;
                None
            }
            (None, _) => old,
        };
        if new == old {
            return Ok(());
        }
        stage.back = new;
        let (name, place) = (stage.name(BACK), stage.place());
        Emitter::new(&mut self.out).frame(|em| match (old, new) {
            (None, Some(new)) => {
                let mut props = new.props();
                props.extend(place);
                em.upsert("view", &name, &props)
            }
            (Some(_), Some(new)) => em.patch("view", &name, &new.props()),
            (_, None) => em.destroy("view", &name),
        })
    }

    fn draw_shade(&mut self, s: usize) -> io::Result<()> {
        let is_question = |(id, w): (&String, &Window)| {
            w.is_alone() && w.settles.is_none() && self.stage_of(id) == Some(s)
        };
        let shows = self.windows.iter().any(is_question);
        let stage = &mut self.stages[s];
        if std::mem::replace(&mut stage.has_shade, shows) == shows {
            return Ok(());
        }
        let name = stage.name(SHADE);
        let class = "absolute left-0 top-0 w-full h-full bg-black/40 pointer-events-auto transition-opacity";
        let mut shade = vec![
            val("class", class),
            val("order", (ALONE - 1).to_string()),
            val("enter", "opacity-0"),
            val("exit", "opacity-0"),
        ];
        shade.extend(stage.place());
        Emitter::new(&mut self.out).frame(|em| match shows {
            true => em.upsert("view", &name, &shade),
            false => em.destroy("view", &name),
        })
    }

    /// The titles of the cards, in front of which fingers are for us
    fn draw_titles(&mut self, s: usize) -> io::Result<()> {
        let stage = &self.stages[s];
        let (shows, had) = (stage.view == View::Cards, stage.has_front);
        let mut parts = Vec::new();
        if shows {
            let pages = stage.pages.iter().filter(|p| self.windows.contains_key(*p));
            parts.extend(pages.map(|page| self.card_title(s, page)));
            parts.extend(self.other_card(s));
        }
        let stage = &mut self.stages[s];
        stage.has_front = shows;
        let name = stage.name(FRONT);
        let mut page = Page::new(());
        match (shows, had) {
            (true, false) => {
                stage.titles.clear();
                let class = "absolute left-0 top-0 w-full h-full overflow-clip";
                let mut front = vec![
                    val("class", class),
                    val("order", FRONT_ORDER),
                    val(
                        "events",
                        "pointerdown,pointermove,pointerup,lostpointercapture,scroll,keydown",
                    ),
                    val("touch-action", "none"),
                    flag("focusable"),
                ];
                front.extend(stage.place());
                page.put("view", &name, &front);
                // Without the focus, there is no keyboard on the screen either.
                page.message("focus", &name, &[]);
            }
            (false, true) => page.remove("view", &name),
            _ => {}
        }
        match shows {
            true => stage.titles.update(&name, parts, &mut page),
            false => stage.titles.clear(),
        }
        match page.commands.is_empty() {
            true => Ok(()),
            false => Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands)),
        }
    }

    /// What people call the app of a window
    pub fn app_name(&self, id: &str) -> String {
        let app = self.app_of(id).map(|app| text(app, "name"));
        let app = app.filter(|name| !name.is_empty());
        app.unwrap_or(&self.windows[id].title).to_owned()
    }

    /// What is in front on the desktop next to the phone, small and below the cards: a live picture of the window, and
    /// its app
    fn other_card(&self, s: usize) -> Option<Part> {
        let id = self.other_front(true)?;
        let (screen, window) = (self.phone_screen(s).size, &self.windows[&id]);
        let below = screen.h * (1.0 - CARD) / 2.0 - LOWER - HOME - 2.0 * OTHER_GAP;
        let size = Size {
            w: OTHER_SIZE.w.min(screen.w - 32.0).max(1.0),
            h: OTHER_SIZE.h.min(below).max(44.0),
        };
        let place = Area {
            at: Point {
                x: (screen.w - size.w) / 2.0,
                y: screen.h - HOME - OTHER_GAP - size.h,
            },
            size,
        };
        let (icon, name) = (self.icon_of(&id), self.app_name(&id));
        let display = self.display(window.space).name.clone();
        let picture = format!("$view({}-root)", window.prefix);
        let part = Part::new("view", self.stages[s].name(OTHER), |id, page| {
            let class = "absolute dir-auto flex-row items-center gap-3 px-2 rounded-2xl overflow-hidden \
                         pointer-events-auto bg-surface text-fg border border-line";
            let mut props = place.props().to_vec();
            props.extend([
                val("class", class),
                val("events", "pointerdown,click"),
                val("enter", "opacity-0 translate-y-[20px]"),
                val(
                    "transition",
                    "opacity 200ms ease-out, translate-y 200ms ease-out",
                ),
            ]);
            page.put_with("view", id, &props, |page| {
                let high = size.h - 16.0;
                let props = [
                    val(
                        "class",
                        "shrink-0 rounded overflow-clip pointer-events-none",
                    ),
                    val("width", format!("{:.0}", high * 1.6)),
                    val("height", format!("{high:.0}")),
                    val("background-image", picture),
                ];
                page.put("view", &format!("{id}-picture"), &props);
                app_icon(&format!("{id}-icon"), icon, 32, DISPLAY_SIGN, page);
                let class = "flex-1 min-w-0 flex-col pointer-events-none";
                page.view(&format!("{id}-texts"), class, |page| {
                    let class = "w-full truncate text-sm font-medium text-fg";
                    page.text(&format!("{id}-name"), &name, class);
                    if !display.is_empty() {
                        let class = "w-full truncate text-xs text-fg-muted";
                        page.text(&format!("{id}-display"), &display, class);
                    }
                });
            });
        });
        Some(part)
    }

    fn card_title(&self, s: usize, id: &str) -> Part {
        let window = &self.windows[id];
        let (screen, icon) = (self.phone_screen(s), self.icon_of(id));
        let name = self.app_name(id);
        let shift = window.shift;
        let width = screen.size.w * CARD;
        let top = (screen.size.h * (1.0 - CARD)) / 2.0 + LOWER - TITLE;
        Part::new("view", format!("{}-card", window.prefix), |id, page| {
            let class = "absolute dir-auto flex-row items-center justify-center gap-2 px-2 pointer-events-none \
                         overflow-hidden";
            let props = [
                val("class", class),
                val("left", format!("{:.1}", (screen.size.w - width) / 2.0)),
                val("top", format!("{top:.1}")),
                val("width", format!("{width:.1}")),
                val("height", (TITLE - 8.0).to_string()),
                val("translate-x", format!("{:.1}", shift.x)),
                val("transition", shift.transition()),
                val("enter", "opacity-0"),
            ];
            page.put_with("view", id, &props, |page| {
                if let Some(icon) = icon {
                    page.any_icon(&format!("{id}-icon"), &icon, 24.0, "");
                }
                let class = "whitespace-nowrap font-medium skin-overview-title-text";
                page.text(&format!("{id}-t"), &name, class);
            });
        })
    }

    /// Whether one is home is the only thing that a daemon that starts again can't know otherwise.
    fn save_view(&mut self, s: usize) -> io::Result<()> {
        let has_several = self.has_several();
        let stage = &mut self.stages[s];
        let view = Some(stage.view);
        if std::mem::replace(&mut stage.saved, view) == view {
            return Ok(());
        }
        let is_home = stage.view == View::Home;
        let mut props: Vec<Prop> = is_home.then(|| flag("home")).into_iter().collect();
        props.extend(has_several.then(|| val("on", stage.screen.clone())));
        let name = stage.name("phone");
        Emitter::new(&mut self.out).frame(|em| em.upsert("state", &name, &props))
    }

    /// Whether a `state` is one of these
    pub fn is_view_state(id: &str) -> bool {
        let rest = id.strip_prefix("phone");
        rest.is_some_and(|rest| {
            let number = rest.strip_prefix('-').and_then(|n| n.parse::<u32>().ok());
            rest.is_empty() || number.is_some()
        })
    }

    pub fn phone_wakes(&self) -> Option<Instant> {
        let stages = self.stages.iter().filter_map(Stage::wakes);
        stages.chain(self.sheets_wake()).min()
    }

    pub fn wake_phone(&mut self, now: Instant) -> io::Result<()> {
        for stage in &mut self.stages {
            stage.glide = stage.glide.filter(|glide| glide.until() > now);
            stage.away.take_if(|(_, until)| *until <= now);
        }
        self.wake_sheets(now)
    }
}

/// What stands for a computer, or for a phone, on the icon of an app that is there
const DISPLAY_SIGN: &str = "sf:display fd:video-display";
pub const PHONE_SIGN: &str = "sf:iphone fd:phone";

/// The icon of an app, with a small sign at its corner that says where it is. `size` is that of the icon in
/// pixels.
pub fn app_icon(id: &str, icon: Option<String>, size: u32, sign: &str, page: &mut Page) {
    let small = if size > 32 { 28 } else { 18 };
    let look = if icon.is_some() {
        ""
    } else {
        "rounded-2xl bg-control"
    };
    let class = format!("relative shrink-0 pointer-events-none w-[{size}px] h-[{size}px] {look}");
    page.view(id, &class, |page| {
        if let Some(icon) = icon {
            page.any_icon(&format!("{id}-own"), &icon, f64::from(size), "");
        }
        let class = format!("absolute end-[-7px] bottom-[-3px] w-[{small}px] h-[{small}px]");
        let props = [
            val("name", sign),
            val("size", small.to_string()),
            val("class", class),
        ];
        page.put("icon", &format!("{id}-sign"), &props);
    });
}

impl Stage {
    /// When something has to happen by itself
    fn wakes(&self) -> Option<Instant> {
        let stage = self;
        let now = Instant::now();
        let glide = stage.glide.map(|glide| match now < glide.since {
            true => glide.since,
            false => glide.until(),
        });
        let away = stage.away.as_ref().map(|(_, until)| *until);
        [glide, away, stage.back_ends].into_iter().flatten().min()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_finger_wants() {
        let wish = |y: f64, speed_x: f64, speed_y: f64| {
            let speed = Point {
                x: speed_x,
                y: speed_y,
            };
            wish(Point { x: 0.0, y }, speed)
        };
        // A short and fast one is as good as a long one.
        assert_eq!(wish(-30.0, 0.0, -900.0), Wish::Home);
        assert_eq!(wish(-300.0, 0.0, -500.0), Wish::Home);
        assert_eq!(wish(-300.0, 0.0, 0.0), Wish::Cards);
        assert_eq!(wish(-20.0, 0.0, 0.0), Wish::Back);
        assert_eq!(wish(-300.0, 0.0, 600.0), Wish::Back);
        assert_eq!(wish(-100.0, 1500.0, -200.0), Wish::Step(-1));
    }

    #[test]
    fn the_lower_edge_follows_the_finger() {
        let height = 800.0;
        let pose = lifted(Pose::REST, Point { x: 30.0, y: -200.0 }, height);
        let edge = pose.y + height * pose.scale / 2.0;
        assert!((edge - (height / 2.0 - 200.0)).abs() < 0.001, "{pose:?}");
        assert_eq!(pose.x, 30.0);
        assert!(pose.scale < 1.0);
    }

    #[test]
    fn the_row_stays_if_another_one_is_the_current_one() {
        let pose = Pose {
            x: 20.0,
            y: 5.0,
            scale: 0.8,
        };
        let other = pose.seen_from(1.0, 400.0);
        // The one at the left of it was the current one.
        assert_eq!(other.seen_from(-1.0, 400.0).x, pose.x);
        assert_eq!(other.x, 20.0 + 400.0 * 0.8 + 16.0);
    }
}
