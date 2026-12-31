//! Which windows are on a phone, and which on a desktop, as there can be both at the same time: that is up to the screen that
//! they are on. Nothing is dragged from one to the other, as they work so differently, but `.to-screen` hands a window over.
//! See “Handing over” in `WINDOWS.md`, and `services/DEVICES.md`.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::objects::text;
use byo_kit::out::val;

use crate::Daemon;
use crate::cards::View;
use crate::origin::Origin;
use crate::phone::OnPhone;
use crate::screens::Display;
use crate::views::{FRAME, Shift};
use crate::window::{Decorations, Mode, Point, Window};

/// How long a window fades where it was, before it comes up on the other device
const FADES: Duration = Duration::from_millis(160);
/// How large it is then
const FADED: f64 = 0.97;

/// A window that is about to be on another device, with all that belongs to it
#[derive(Debug)]
pub struct Handing {
    /// The one that the others belong to
    window: String,
    all: Vec<String>,
    /// The key of the screen that it goes to
    to: String,
    seat: String,
    until: Instant,
}

impl Display {
    /// It shows one window at a time, for fingers. The names that aren't done yet are what comes closest to them.
    pub fn is_phone(&self) -> bool {
        byo_kit::device::is_small(&self.device)
    }
}

/// How far a point is from the corner of a screen, on another one
fn between(from: Point, to: Point) -> Point {
    Point {
        x: to.x - from.x,
        y: to.y - from.y,
    }
}

impl Daemon {
    pub fn has_phone(&self) -> bool {
        self.displays.iter().any(Display::is_phone)
    }

    pub fn has_desk(&self) -> bool {
        self.displays.iter().any(|d| !d.is_phone())
    }

    /// A phone is next to a desktop.
    pub fn is_mixed(&self) -> bool {
        self.has_phone() && self.has_desk()
    }

    /// Whether what is on a desktop has to say so, as what is at the top level belongs to the main screen otherwise
    pub fn desk_says_device(&self) -> bool {
        self.has_desk() && self.displays[0].is_phone()
    }

    pub fn desk_device(&self) -> Option<Prop> {
        self.desk_says_device().then(|| val("device", "desktop"))
    }

    /// The object of the desktop that is for something there is only one of, unless that is the main screen
    pub fn desk_screen(&self) -> Option<Prop> {
        let desk = self.displays.iter().find(|d| !d.is_phone());
        let desk = desk.filter(|_| self.desk_says_device())?;
        Some(val("screen", desk.id.clone()))
    }

    /// Which device each screen is. As long as nobody has ever said that about a screen, the `appearance` says it for the
    /// only one.
    pub fn read_devices(&mut self, displays: &mut [Display]) {
        if self.alone.is_some() {
            return self.read_own_device(displays);
        }
        self.has_devices |= self.known.iter().any(|s| s.device.is_some());
        for display in displays.iter_mut() {
            let known = match display.id.is_empty() {
                // They aren't told apart before one knows how large they are.
                true => self.known.main(),
                false => self.known.iter().find(|s| s.id == display.id),
            };
            let device = known.and_then(|s| s.device.clone());
            display.device = device.unwrap_or_default();
        }
        if let ([only], false) = (displays, self.has_devices) {
            let looks = self.others.objects_of_type("appearance").into_iter();
            let look = looks.min_by(|a, b| a.id.cmp(&b.id));
            only.device = look.map_or("", |l| text(l, "device")).to_owned();
        }
    }

    /// Have the spaces of phones be on their own, also of those in `old`.
    pub fn set_apart(&mut self, old: &[Display]) {
        let all = self.displays.iter().chain(old).filter(|d| d.is_phone());
        self.spaces.apart = all.map(|d| d.key.clone()).collect();
    }

    /// Put up what each phone has besides its windows, and have each window be what fits the screen that it is on now.
    pub fn update_devices(&mut self) -> io::Result<()> {
        self.follow_own_device()?;
        self.convert(None)
    }

    /// `handed` is a window that someone has moved to another device, which comes up there.
    fn convert(&mut self, handed: Option<&str>) -> io::Result<()> {
        let mut displays = self.displays.clone();
        self.read_devices(&mut displays);
        self.displays = displays;
        self.set_apart(&[]);
        let on_phone = |w: &str| self.display(self.windows[w].space).is_phone();
        let is_other = |w: &&String| on_phone(w.as_str()) != self.windows[*w].phone.is_some();
        let others = self.stack.iter().filter(is_other).cloned();
        let (come, leave): (Vec<String>, Vec<String>) = others.partition(|w| on_phone(w.as_str()));
        let is_phone = |key: &str| self.displays.iter().any(|d| d.key == key && d.is_phone());
        let stages = 0..self.stages.len();
        let gone: Vec<usize> = stages
            .filter(|s| !is_phone(&self.stages[*s].screen))
            .collect();
        let phones = self.displays.iter().filter(|d| d.is_phone());
        let new: Vec<Display> = phones
            .filter(|d| self.stage_at(&d.key).is_none())
            .cloned()
            .collect();
        if come.is_empty() && leave.is_empty() && gone.is_empty() && new.is_empty() {
            self.place_corners()?;
            return self.place_stages();
        }
        if !come.is_empty() || !self.has_desk() {
            self.leave_desktop()?;
        }
        self.close_app_menu()?;
        let mut was_home = false;
        for s in gone.into_iter().rev() {
            was_home |= self.stages[s].view != View::Page;
            self.end_stage(s)?;
        }
        for id in &leave {
            for s in 0..self.stages.len() {
                self.close_page(s, id);
            }
        }
        self.follow_menus()?;
        self.place_corners()?;
        let first = self.stages.len();
        for display in &new {
            self.add_stage(&display.key, &display.device);
        }
        for id in &come {
            self.take_frame(id)?;
        }
        // Which of them are pages decides where questions belong, so that comes first.
        for id in &come {
            self.find_place(id);
        }
        self.sync_pages();
        for s in first..self.stages.len() {
            self.begin_stage(s)?;
        }
        let page = handed.filter(|id| come.iter().any(|w| w == id));
        if let Some(page) = page.map(|id| self.page_of(id)) {
            self.show_page(&page, Some(Origin::Hidden), Instant::now());
        }
        for id in &come {
            self.find_place(id);
            let shift = self.shift_on_phone(id).0;
            if let Some(window) = self.windows.get_mut(id).filter(|_| handed.is_some()) {
                window.shift = shift;
            }
            self.draw_instead(id, &[])?;
            self.configure_on_phone(id)?;
            self.save(id)?;
        }
        // Others may have been sheets of those.
        self.lay_out_all()?;
        self.give_frames(&leave, handed.is_some())?;
        self.restack()?;
        self.read_density()?;
        self.place_stages()?;
        let has_active = self.windows.values().any(|w| w.active);
        match was_home && !has_active {
            true => self.activate_next(""),
            false => Ok(()),
        }
    }

    /// A window is on a phone now, so it has none of the frame that it had.
    fn take_frame(&mut self, id: &str) -> io::Result<()> {
        let density = self.density;
        let window = self.windows.get_mut(id).expect("it is there");
        let old = window.desk_parts();
        window.settle();
        let usual = window.wanted.take().unwrap_or(window.size);
        let desk = window.desk.take().unwrap_or(usual);
        let mut on = OnPhone::new(desk, false, density);
        on.is_full = window.fills_phone;
        window.phone = Some(on);
        let prefix = &window.prefix;
        Emitter::new(&mut self.out).frame(|em| {
            let mut old = old.iter();
            old.try_for_each(|name| em.destroy("view", &format!("{prefix}-{name}")))
        })
    }

    /// These windows are on a desktop now, where they are as they were there last.
    fn give_frames(&mut self, all: &[String], comes_up: bool) -> io::Result<()> {
        let mut found = Vec::new();
        for id in all {
            let window = self.windows.get_mut(id).expect("it is there");
            let old = window.phone_parts();
            let Some(on) = window.phone.take() else {
                continue;
            };
            window.settle();
            window.is_gone = window.minimized;
            window.wanted = None;
            window.fills_phone = on.is_full;
            if window.resizable {
                window.size = on.desk;
            }
            // The theme may be another one than before.
            let bar = window.usual_bar();
            window.look = window.own_look(self.look);
            window.chosen_menu_bar = self.bars.choice(&window.app);
            window.use_sheet_look();
            window.move_frame(bar - window.usual_bar());
            if on.is_new {
                window.begin_to_follow();
            }
            if comes_up {
                window.arrival = Some((Origin::Hidden, Instant::now() + FRAME));
            }
            found.push((id.clone(), old, on.density));
        }
        // Sheets hang below their windows, so those have to be there first.
        found.sort_by_key(|(id, ..)| self.windows[id].is_sheet());
        for (id, old, density) in found {
            let window = &self.windows[&id];
            if window.mode == Mode::Fullscreen && !self.spaces.is_full(window.space) {
                self.enter_full(&id);
            }
            if comes_up {
                let shift = self.wanted_shift(&id);
                self.windows.get_mut(&id).expect("it is there").shift = shift;
            }
            self.put_back(&id, &old)?;
            if density != self.density {
                self.follow_theme(&id)?;
            }
        }
        Ok(())
    }

    // -- Handing over ---------------------------------------------------------

    /// Give a window to another device, with its sheets, dialogs and panels. It fades out first.
    pub fn hand_over(&mut self, id: &str, to: &str, seat: &str) -> io::Result<()> {
        // One after the other
        self.finish_handing()?;
        // A question may belong to a page of its app on a phone only.
        let id = self.group(&self.page_of(id));
        if !self.windows.contains_key(&id) {
            return Ok(());
        }
        let space = self.windows[&id].space;
        let is_full = self.spaces.is_full(space);
        let belongs = |w: &&String| {
            let window = &self.windows[*w];
            self.is_in(w, &id) || self.page_of(w) == id || (is_full && window.space == space)
        };
        let all: Vec<String> = self.stack.iter().filter(belongs).cloned().collect();
        let stage = self.stage_of(&id);
        let is_seen = match stage {
            Some(_) => self.shows_page(&id),
            None => !self.windows[&id].minimized && self.spaces.is_shown(space),
        };
        let waits = is_seen && self.knows_screen() && !self.look.opening.is_still();
        self.handing = Some(Handing {
            window: id.clone(),
            all,
            to: to.to_owned(),
            seat: seat.to_owned(),
            until: Instant::now() + FADES,
        });
        if let Some(s) = stage {
            self.close_page(s, &id);
        }
        match waits {
            true => Ok(()),
            false => self.finish_handing(),
        }
    }

    /// Whether a window is about to be somewhere else
    pub fn is_leaving(&self, id: &str) -> bool {
        let handing = self.handing.as_ref();
        handing.is_some_and(|h| h.all.iter().any(|w| w == id))
    }

    /// How it is drawn on a desktop then
    pub fn leaving_shift(&self, id: &str) -> Option<Shift> {
        self.is_leaving(id).then(|| Shift {
            scale: FADED,
            opacity: 0.0,
            ..Shift::default()
        })
    }

    pub fn handing_ends(&self) -> Option<Instant> {
        self.handing.as_ref().map(|h| h.until)
    }

    pub fn wake_handing(&mut self, now: Instant) -> io::Result<()> {
        match self.handing_ends().is_some_and(|at| at <= now) {
            true => self.finish_handing(),
            false => Ok(()),
        }
    }

    /// It is on the other device now.
    fn finish_handing(&mut self) -> io::Result<()> {
        let Some(handing) = self.handing.take() else {
            return Ok(());
        };
        let Handing {
            window: id,
            mut all,
            to,
            seat,
            ..
        } = handing;
        all.retain(|w| self.windows.contains_key(w));
        let Some(space) = self.windows.get(&id).map(|w| w.space) else {
            // The app has closed it meanwhile.
            return Ok(());
        };
        let from = self.display(space).clone();
        let to = self.displays.iter().find(|d| d.key == to).cloned();
        let Some(to) = to.filter(|to| to.key != from.key) else {
            // That screen is gone.
            return self.activate(&id, &seat);
        };
        let active = all.iter().find(|w| self.windows[*w].active).cloned();
        self.drags.retain(|_, drag| !all.contains(&drag.window));
        for w in &all {
            self.land(w)?;
            self.forget_zoom(w);
            self.forget_drag(w);
        }
        let desktop = self.spaces.desktop_near(self.spaces.shown_on(&to.key));
        if self.spaces.is_full(space) {
            // Its space comes along, and goes back with it.
            self.spaces.move_to(space, &to.key);
        }
        let is_full = self.spaces.is_full(space);
        let by = between(from.area.at, to.area.at);
        for w in &all {
            // It is as far from the corner as before, and so it is when it comes back.
            self.move_by(w, by);
            let window = self.windows.get_mut(w).expect("it is there");
            window.home = desktop;
            if !is_full {
                window.space = desktop;
            }
            // An icon would be on the other screen.
            (window.returns, window.origin) = (None, None);
        }
        if !to.is_phone() || !from.is_phone() {
            self.convert(Some(&id))?;
        } else {
            // From one phone to another
            self.sync_pages();
            self.lay_out_all()?;
        }
        self.activate(active.as_deref().unwrap_or(&id), &seat)
    }

    // -- Who is in front ------------------------------------------------------

    /// The window that one sees in front on a screen, or that its dialogs belong to
    pub fn front_on(&self, display: &Display) -> Option<String> {
        if display.is_phone() {
            let stage = &self.stages[self.stage_at(&display.key)?];
            let current = stage.current.as_ref();
            let current = current.filter(|w| stage.view != View::Home && !self.is_leaving(w));
            return current.filter(|w| self.windows.contains_key(*w)).cloned();
        }
        let shown = self.shown_in(self.spaces.shown_on(&display.key)).rev();
        let mut listed = shown.map(|w| self.group(w));
        listed.find(|w| {
            let window = &self.windows[w];
            !window.is_unlisted && !window.minimized && !self.is_leaving(w)
        })
    }

    /// The one in front on the phone, or on the desktop, that people can take over from there
    pub fn other_front(&self, on_desk: bool) -> Option<String> {
        if !self.is_mixed() {
            return None;
        }
        // The screen that someone uses comes first.
        let current = &self.display(self.spaces.current).key;
        let mut displays: Vec<&Display> = self.displays.iter().collect();
        displays.sort_by_key(|d| d.key != *current);
        let displays = displays.into_iter().filter(|d| d.is_phone() != on_desk);
        let fronts = displays.filter_map(|d| self.front_on(d));
        let mut fronts = fronts.filter(|w| self.windows[w].can_be_handed());
        fronts.next()
    }

    /// Someone chooses the one from the desktop on a phone.
    pub fn take_over(&mut self, s: usize, seat: &str) -> io::Result<()> {
        let to = self.stages[s].screen.clone();
        match self.other_front(true) {
            Some(id) => self.hand_over(&id, &to, seat),
            None => Ok(()),
        }
    }

    /// Someone chooses the one from the phone on a desktop.
    pub fn bring_over(&mut self, id: &str, seat: &str) -> io::Result<()> {
        let to = match self.desk_in_use() {
            Some(desk) => desk.key.clone(),
            None => return self.activate(id, seat),
        };
        self.hand_over(id, &to, seat)
    }

    /// The desktop that someone uses, or the first one
    pub fn desk_in_use(&self) -> Option<&Display> {
        let current = self.display(self.spaces.current);
        let mut desks = self.displays.iter().filter(|d| !d.is_phone());
        match current.is_phone() {
            true => desks.next(),
            false => Some(current),
        }
    }

    /// What others hear about where a window is
    pub fn where_it_is(&self) -> impl Fn(&str, &Window) -> Vec<Prop> + use<> {
        let fronts: Vec<String> = (self.displays.iter())
            .filter_map(|d| self.front_on(d))
            .collect();
        let screens: Vec<(u64, Option<Prop>)> = (self.windows.values())
            .map(|w| (w.space, self.screen_prop(w.space)))
            .collect();
        move |id: &str, window: &Window| {
            let screen = screens.iter().find(|(space, _)| *space == window.space);
            let mut props: Vec<Prop> = screen.and_then(|(_, s)| s.clone()).into_iter().collect();
            let on = window.phone.as_ref();
            props.extend(on.map(|on| val("device", on.place.device)));
            let is_front = fronts.iter().any(|w| w == id);
            props.extend(is_front.then(|| Prop::flag("front")));
            props
        }
    }

    // -- New windows ----------------------------------------------------------

    /// Where a new window belongs if there is a phone next to a desktop: where someone has asked for it, or where the
    /// window of its app is that people use
    pub fn asked_space(&mut self, id: &str) -> Option<u64> {
        let asked = self.asked_screen(id);
        let asked = asked.and_then(|name| {
            let mut all = self.displays.iter();
            all.find(|d| d.id == name || d.key == name)
        });
        if let Some(display) = asked {
            let shown = self.spaces.shown_on(&display.key);
            return Some(self.spaces.desktop_near(shown));
        }
        let client = id.split(':').next();
        let mut its = self.stack.iter().filter(|w| *w != id);
        let its = its.rfind(|w| self.windows[*w].active && w.split(':').next() == client)?;
        Some(self.spaces.desktop_near(self.windows[its].space))
    }
}

impl Window {
    /// People can choose it on the other device. One that draws its own frame, or that isn't in any list, stays where it
    /// is.
    fn can_be_handed(&self) -> bool {
        self.own != Decorations::None && !self.is_unlisted
    }
}
