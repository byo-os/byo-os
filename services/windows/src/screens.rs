//! Several screens, each with its own spaces. A window is on the screen that its space is on. If a
//! screen vanishes, what is on it goes to the main one, and back once it is there again. What is special about phones is
//! in `devices.rs`.

use byo_kit::tr;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo::screens::Screens;

use crate::views::Shift;
use crate::window::{Area, Mode, Point, Size};
use crate::{Daemon, prop};

/// Windows in spaces that one doesn't see are this far away, so that they come from the side.
const FADES_FROM: f64 = 60.0;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Display {
    /// What a restarted compositor calls it, too. Empty if there is only one, and nobody has said
    /// what it is.
    pub key: String,
    /// The object of it
    pub id: String,
    pub name: String,
    pub area: Area,
    scale: f64,
    /// How much of it a keyboard has that is always there, below `area`
    pub inset: f64,
    /// What it is on, such as `phone`. Empty for a desktop.
    pub device: String,
}

/// Where a window was on a screen that has vanished
#[derive(Debug, Clone, PartialEq)]
pub struct Return {
    screen: String,
    /// From the corner of it
    at: Point,
}

impl Return {
    /// `dp-1 100 200`
    pub fn parse(text: &str) -> Option<Self> {
        let mut words = text.split(' ');
        Some(Self {
            screen: words.next()?.to_owned(),
            at: Point {
                x: words.next()?.parse().ok()?,
                y: words.next()?.parse().ok()?,
            },
        })
    }

    pub fn text(&self) -> String {
        format!("{} {} {}", self.screen, self.at.x, self.at.y)
    }
}

/// All screens, the main one first. With a single one, its size comes from what fills it.
fn displays(known: &Screens, size: Size) -> Vec<Display> {
    let several = known.len() > 1;
    let main = known.main().map(|s| s.id.as_str());
    let display = |s: &byo::screens::Screen| Display {
        key: s.key().to_owned(),
        id: s.id.clone(),
        name: s.name.clone(),
        area: match several {
            true => Area {
                at: Point {
                    x: s.place.x,
                    y: s.place.y,
                },
                size: Size {
                    w: s.place.width,
                    h: s.place.height,
                },
            },
            false => Area {
                at: Point::default(),
                size,
            },
        },
        scale: if several { s.scale } else { 0.0 },
        inset: s.inset,
        device: s.device.clone().unwrap_or_default(),
    };
    let mut all: Vec<_> = known.iter().map(display).collect();
    all.sort_by_key(|d| Some(d.id.as_str()) != main);
    if all.is_empty() {
        all.push(Display {
            area: Area {
                at: Point::default(),
                size,
            },
            ..Display::default()
        });
    }
    all
}

/// The same if each window is a real one, which its screen names. Until it is known where that is, only its size is.
fn screens_of(known: &Screens, windows: Vec<(String, Size)>) -> Vec<Display> {
    let main = known.main().map(|s| s.id.as_str());
    let display = |(key, size): (String, Size)| {
        let is_its = |s: &&byo::screens::Screen| {
            let of = s.of.as_deref().unwrap_or_default();
            of.rsplit(':').next() == Some(key.as_str())
        };
        let Some(screen) = known.iter().find(is_its) else {
            let at = Point::default();
            return Display {
                key,
                area: Area { at, size },
                ..Display::default()
            };
        };
        let place = screen.place;
        Display {
            key,
            id: screen.id.clone(),
            name: screen.name.clone(),
            area: Area {
                at: Point {
                    x: place.x,
                    y: place.y,
                },
                size: Size {
                    w: place.width,
                    h: place.height,
                },
            },
            scale: screen.scale,
            inset: screen.inset,
            device: String::new(),
        }
    };
    let mut all: Vec<_> = windows.into_iter().map(display).collect();
    all.sort_by_key(|d| Some(d.id.as_str()) != main);
    if all.is_empty() {
        all.push(Display::default());
    }
    all
}

fn minus(a: Point, b: Point) -> Point {
    Point {
        x: a.x - b.x,
        y: a.y - b.y,
    }
}

impl Daemon {
    /// There is a screen, and one knows how large it is.
    pub fn knows_screen(&self) -> bool {
        self.size.w > 0.0
    }

    pub fn has_several(&self) -> bool {
        self.displays.len() > 1
    }

    /// The one that a space is on
    pub fn display(&self, space: u64) -> &Display {
        let key = self.spaces.screen(space);
        let mut all = self.displays.iter();
        all.find(|d| d.key == key).unwrap_or(&self.displays[0])
    }

    pub fn screen(&self, space: u64) -> Area {
        self.display(space).area
    }

    /// The one that shows a point, or the closest one
    pub fn display_at(&self, at: Point) -> &Display {
        self.closest(at, |_| true).unwrap_or(&self.displays[0])
    }

    /// The same among desktops, as nothing gets from there to a phone by dragging it
    pub fn desk_at(&self, at: Point) -> &Display {
        let desk = self.closest(at, |d| !d.is_phone());
        desk.unwrap_or_else(|| self.display_at(at))
    }

    fn closest(&self, at: Point, counts: impl Fn(&Display) -> bool) -> Option<&Display> {
        let far = |d: &&Display| {
            let Area { at: from, size } = d.area;
            let away = |v: f64, start: f64, all: f64| (start - v).max(v - start - all).max(0.0);
            let (x, y) = (away(at.x, from.x, size.w), away(at.y, from.y, size.h));
            x * x + y * y
        };
        let all = || self.displays.iter().filter(|d| counts(d));
        let inside = all().find(|d| d.area.contains(at));
        inside.or_else(|| all().min_by(|a, b| far(a).total_cmp(&far(b))))
    }

    /// The desktop that one sees on the screen at this point, or would see without a window in the
    /// full screen
    pub fn desktop_at(&self, at: Point) -> u64 {
        let key = &self.desk_at(at).key;
        self.spaces.desktop_near(self.spaces.shown_on(key))
    }

    /// Someone has pressed something on a screen, so that is the one where new windows go.
    pub fn use_screen(&mut self, at: Point) {
        if self.has_several() && self.overview.is_none() && self.peek.is_none() {
            let space = self.spaces.shown_on(&self.display_at(at).key);
            self.spaces.show(space);
        }
    }

    /// `screen` for others, if it is known
    pub fn screen_prop(&self, space: u64) -> Option<Prop> {
        let id = &self.display(space).id;
        (!id.is_empty()).then(|| Prop::val("screen", id.clone()))
    }

    /// The screens are others now, or somewhere else. Windows stay where they are on theirs.
    /// Returns whether that is so.
    pub fn read_screens(&mut self) -> io::Result<bool> {
        let windows = self.native_windows();
        let is_alone = windows.is_some();
        let mut new = match windows {
            Some(windows) => screens_of(&self.known, windows),
            None => displays(&self.known, self.size),
        };
        self.read_devices(&mut new);
        if is_alone {
            self.size = new[0].area.size;
        }
        if new == self.displays {
            return Ok(false);
        }
        // Their numbers may be others now.
        self.stop_identifying()?;
        let had_several = self.has_several();
        let old = std::mem::replace(&mut self.displays, new);
        // Those that are gone still count, as what is there goes somewhere else.
        self.set_apart(&old);
        // The system fits real windows to their screens.
        self.has_other_scale |= !is_alone
            && self.has_several()
            && had_several
            && self.displays.iter().any(|d| {
                let was = old.iter().find(|o| o.key == d.key);
                was.is_some_and(|o| o.scale != d.scale)
            });
        if self.displays[0].key.is_empty() {
            return Ok(true);
        }
        // Until now, nobody had said what the only one is called.
        self.spaces.rename("", &self.displays[0].key);
        for stage in self.stages.iter_mut().filter(|s| s.screen.is_empty()) {
            stage.screen.clone_from(&self.displays[0].key);
        }
        for display in &self.displays {
            self.spaces.give_back(&display.key);
        }
        self.spaces.align();
        let is_there = |key: &str| self.displays.iter().any(|d| d.key == key);
        let gone = self.spaces.screens();
        let gone: Vec<String> = gone.into_iter().filter(|key| !is_there(key)).collect();
        for display in self.displays.clone() {
            if let Some(was) = old.iter().find(|o| o.key == display.key) {
                let by = minus(display.area.at, was.area.at);
                self.move_all(&display.key, by);
            }
        }
        for key in gone {
            let was = old.iter().find(|o| o.key == key);
            self.take_from(&key, &was.cloned().unwrap_or_default());
        }
        self.set_apart(&[]);
        self.follow_asked();
        for display in self.displays.clone() {
            self.give_back(&display);
        }
        self.spaces
            .mend(self.displays.iter().map(|d| d.key.as_str()));
        if is_alone {
            // Whoever calls this puts the rest where it belongs.
            self.pin();
            return Ok(true);
        }
        if had_several || self.has_several() {
            for id in self.stack.clone() {
                self.write_position(&id)?;
                self.save(&id)?;
            }
        }
        if self.has_several() != had_several {
            // Where someone presses something. With one screen, it doesn't matter.
            let is_needed = self.has_several();
            Emitter::new(&mut self.out).frame(|em| match is_needed {
                true => em.tap("view!pointerdown"),
                false => em.untap("view!pointerdown"),
            })?;
        }
        // Its background is where the screen was.
        if let Some(seat) = self.overview.as_ref().map(|o| o.seat.clone()) {
            self.cancel_overview(&seat)?;
        }
        Ok(true)
    }

    pub fn move_by(&mut self, id: &str, by: Point) {
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        for at in [&mut window.at, &mut window.shown_at, &mut window.floating.0] {
            (at.x, at.y) = (at.x + by.x, at.y + by.y);
        }
    }

    /// Move all windows of a screen.
    fn move_all(&mut self, key: &str, by: Point) {
        if by == Point::default() {
            return;
        }
        for id in self.stack.clone() {
            if self.spaces.screen(self.windows[&id].space) == key {
                self.move_by(&id, by);
            }
        }
    }

    /// A screen is gone. What one has seen on it goes to the desktop that one sees on the main one,
    /// and its other spaces are next to those of that. If the main one is a phone, and there is still another desktop,
    /// what was on a desktop goes there.
    fn take_from(&mut self, key: &str, was: &Display) {
        let corner = was.area.at;
        let mut others = self.displays.iter();
        let main = others.find(|d| d.is_phone() == was.is_phone());
        let main = main.unwrap_or(&self.displays[0]).clone();
        let to = self.spaces.desktop_near(self.spaces.shown_on(&main.key));
        let by = minus(main.area.at, corner);
        let its = |daemon: &Self, w: &String| daemon.spaces.screen(daemon.windows[w].space) == key;
        let windows = self.stack.iter().filter(|w| its(self, w));
        for id in windows.cloned().collect::<Vec<_>>() {
            let window = self.windows.get_mut(&id).expect("it is there");
            if !window.is_placed && window.phone.is_some() {
                // It has never been on a desktop.
                window.at = corner;
            }
            let at = match window.mode {
                Mode::Floating => window.at,
                _ => window.floating.0,
            };
            let place = Return {
                screen: key.to_owned(),
                at: minus(at, corner),
            };
            window.returns.get_or_insert(place);
            self.move_by(&id, by);
        }
        if let Some(others) = self.spaces.merge(key, &main.key) {
            for window in self.windows.values_mut() {
                for space in [&mut window.space, &mut window.home] {
                    if let Some((_, other)) = others.iter().find(|(gone, _)| gone == space) {
                        *space = *other;
                    }
                }
            }
        } else if let Some(gone) = self.spaces.take_from(key, &main.key) {
            for window in self.windows.values_mut() {
                for space in [&mut window.space, &mut window.home] {
                    if *space == gone {
                        *space = to;
                    }
                }
            }
        }
    }

    /// If a screen is there again, it gets what was on it, unless someone has moved that.
    fn give_back(&mut self, display: &Display) {
        self.spaces.give_back(&display.key);
        let its = |w: &&String| {
            let returns = self.windows[*w].returns.as_ref();
            returns.is_some_and(|r| r.screen == display.key)
        };
        let windows: Vec<String> = self.stack.iter().filter(its).cloned().collect();
        for id in windows {
            let window = self.windows.get_mut(&id).expect("it is there");
            let Some(returns) = window.returns.take() else {
                continue;
            };
            let at = match window.mode {
                Mode::Floating => window.at,
                _ => window.floating.0,
            };
            let to = Point {
                x: display.area.at.x + returns.at.x,
                y: display.area.at.y + returns.at.y,
            };
            if self.spaces.screen(window.space) != display.key {
                if self.spaces.is_full(window.space) {
                    // It has got the full screen since then, where it is now.
                    continue;
                }
                let desktop = match self.spaces.is_together {
                    true => self.spaces.counterpart(window.space, &display.key),
                    false => self.spaces.desktop_near(self.spaces.shown_on(&display.key)),
                };
                (window.space, window.home) = (desktop, desktop);
            }
            self.move_by(&id, minus(to, at));
        }
    }

    /// Put windows where their modes want them to be, or where one can reach them, as there is more
    /// or less space now.
    pub fn arrange_all(&mut self) -> io::Result<()> {
        self.lay_out_all()?;
        for id in self.stack.clone() {
            if self.windows[&id].phone.is_none() {
                self.arrange_again(&id)?;
            }
        }
        Ok(())
    }

    pub fn arrange_again(&mut self, id: &str) -> io::Result<()> {
        if self.windows[id].native.is_some() {
            return self.tell_place(id);
        }
        let space = self.windows[id].space;
        let (whole, free) = (self.whole(space), self.free(space));
        let window = self.windows.get_mut(id).expect("it is there");
        let fits = window.own_height().is_some() && window.mode == Mode::Floating;
        if fits && window.is_placed {
            let old = window.at;
            if !window.is_sheet() && !window.is_box() {
                window.keep_reachable(free);
            }
            if window.at != old {
                self.write_position(id)?;
                self.save(id)?;
            }
            self.follow_fit(id, false)?;
        } else if window.is_box() {
            let size = self.center(id);
            self.write_position(id)?;
            self.configure(id, size)?;
        } else if window.is_sheet() && window.is_placed {
            // Nobody can move it, and its buttons are at the lower end.
            let size = self.hang(id);
            self.windows.get_mut(id).expect("it is there").limit = size;
            self.write_position(id)?;
            if size.is_some() {
                self.configure(id, size)?;
            }
        } else if window.mode != Mode::Floating {
            let size = window.arrange(whole, free);
            self.write_position(id)?;
            self.configure(id, size)?;
        } else if !window.is_placed {
            if window.size.w > 0.0 {
                let size = self.place(id);
                self.write_position(id)?;
                self.save(id)?;
                self.configure(id, size)?;
            }
        } else {
            let old = window.at;
            window.keep_reachable(free);
            if window.at != old {
                self.write_position(id)?;
                self.save(id)?;
            }
        }
        Ok(())
    }

    /// An app has put its window on another screen, so it belongs to a space there.
    pub fn follow_place(&mut self, id: &str) {
        let window = &self.windows[id];
        if !self.has_several() || window.mode != Mode::Floating || window.is_wrapped() {
            return;
        }
        let bar = Point {
            x: window.at.x + window.size.w / 2.0,
            y: window.at.y,
        };
        let space = self.desktop_at(bar);
        if self.spaces.screen(space) != self.spaces.screen(window.space) {
            self.belongs_to(id, space);
        }
    }

    /// Someone drags a window onto another screen. Returns whether it is there now.
    pub fn drag_across(&mut self, id: &str, pointer: Point) -> bool {
        if !self.has_several() || self.alone.is_some() {
            return false;
        }
        let to = self.desk_at(pointer).key.clone();
        let space = self.windows[id].space;
        if self.spaces.screen(space) == to {
            return false;
        }
        let desktop = self.spaces.desktop_near(self.spaces.shown_on(&to));
        self.belongs_to(id, desktop);
        // Or else it would be gone behind a window in the full screen there.
        self.spaces.show(desktop);
        true
    }

    /// A window and its dialogs are in this space now, and don't go back to where they were.
    pub fn belongs_to(&mut self, id: &str, space: u64) {
        let group = self.group(id);
        for w in self.stack.clone() {
            if self.is_in(&w, &group) {
                let window = self.windows.get_mut(&w).expect("it is there");
                (window.space, window.home) = (space, space);
                window.returns = None;
            }
        }
    }

    /// The windows of a group have got from one screen to another. They are at the same place there.
    pub fn moved_across(&mut self, group: &str, from: Area, to: Area) -> io::Result<()> {
        let by = minus(to.at, from.at);
        let windows = self.stack.iter().filter(|w| self.is_in(w, group));
        for w in windows.cloned().collect::<Vec<_>>() {
            self.move_by(&w, by);
            self.windows.get_mut(&w).expect("it is there").returns = None;
            self.arrange_again(&w)?;
            if let Some(size) = self.fit(&w) {
                self.configure(&w, Some(size))?;
            }
            self.write_position(&w)?;
            self.save(&w)?;
        }
        Ok(())
    }

    /// `.to-screen`: the ID of a screen, or `next` or `previous`. The window goes on with what it
    /// does, such as filling the screen.
    pub fn move_to_screen(&mut self, id: &str, to: &str, seat: &str) -> io::Result<()> {
        let group = self.group(id);
        let space = self.windows[&group].space;
        let Some(to) = self.screen_named(space, to) else {
            return Ok(());
        };
        let (from, area) = (self.screen(space), to.area);
        if to.key == self.display(space).key {
            return Ok(());
        }
        if to.is_phone() || self.display(space).is_phone() {
            return self.hand_over(&group, &to.key, seat);
        }
        let desktop = match self.spaces.is_together {
            true => self.spaces.counterpart(space, &to.key),
            false => self.spaces.desktop_near(self.spaces.shown_on(&to.key)),
        };
        if self.spaces.is_full(space) {
            // Its space comes along.
            self.spaces.move_to(space, &to.key);
            for window in self.windows.values_mut().filter(|w| w.space == space) {
                window.home = desktop;
            }
        } else {
            self.belongs_to(&group, desktop);
        }
        self.moved_across(&group, from, area)?;
        if self.windows[&group].minimized {
            return Ok(());
        }
        self.activate(&group, seat)
    }

    fn screen_named(&self, space: u64, name: &str) -> Option<Display> {
        let here = self.display(space);
        // A phone isn't next to anything.
        let like_it = self.displays.iter();
        let like_it = like_it.filter(|d| d.is_phone() == here.is_phone());
        let like_it: Vec<&Display> = like_it.collect();
        let count = like_it.len();
        let at = like_it.iter().position(|d| d.key == here.key)?;
        let found = match name {
            "next" => like_it.get((at + 1) % count).copied(),
            "previous" => like_it.get((at + count - 1) % count).copied(),
            _ => self.displays.iter().find(|d| d.id == name || d.key == name),
        };
        found.cloned()
    }

    /// Where a window is that is in a space that one doesn't see now. There may be another screen
    /// next to its own, so it can't just be beside that.
    pub fn faded(&self, space: u64) -> Shift {
        let shown = self.spaces.shown_on(self.spaces.screen(space));
        let is_before = self.spaces.index(space) < self.spaces.index(shown);
        Shift {
            x: if is_before { -FADES_FROM } else { FADES_FROM },
            opacity: 0.0,
            ..Shift::default()
        }
    }

    /// One doesn't see a window, although it isn't minimized, and there is no place for it next to
    /// its screen.
    pub fn fades(&self, id: &str) -> bool {
        let root = &self.windows[&self.owner(id)];
        self.has_several()
            && !root.minimized
            && (self.peek.is_some() || !self.spaces.is_shown(root.space))
    }

    /// The menu of a window: what it can be moved to
    pub fn other_screens(&self, id: &str) -> Vec<(String, String)> {
        let here = &self.display(self.windows[id].space).key;
        let others = self.displays.iter().filter(|d| d.key != *here);
        others
            .map(|d| {
                // Translators: {screen} is the name of a screen that a window goes to
                let label = tr!("Move to {screen}", screen = d.name);
                (format!("screen-{}", d.key), label)
            })
            .collect()
    }

    /// What was pressed anywhere, which others tell us about
    pub fn tapped(&mut self, props: &[Prop]) {
        if prop(props, "client-x").is_some() {
            self.use_screen(crate::point(props));
        }
    }
}
