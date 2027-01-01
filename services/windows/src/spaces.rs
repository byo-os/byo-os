//! Desktops next to each other, each with its own windows. A window that fills the whole screen
//! gets a space of its own, next to the desktop that it is from.
//!
//! With several screens, each has its own. With `spaces=together`, the first desktops of all screens are one set, and so
//! are the second ones, and so on. All screens show the same set, and have as many desktops.

use std::collections::{BTreeMap, HashMap};
use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::out::{flag, val};
use byo_kit::tr;

use crate::Daemon;
use crate::window::{Mode, Point};

#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    pub id: u64,
    /// The window that has it for itself. All others are desktops.
    pub full: Option<String>,
    /// The key of the screen that it is on
    pub screen: String,
    /// The one that it goes back to, as that has vanished
    pub from: Option<String>,
}

impl Space {
    fn new(id: u64, screen: &str) -> Self {
        Self {
            id,
            full: None,
            screen: screen.to_owned(),
            from: None,
        }
    }
}

#[derive(Debug)]
pub struct Spaces {
    /// From left to right. There is at least one desktop on each screen.
    pub list: Vec<Space>,
    /// On the screen that someone uses
    pub current: u64,
    /// The one that each screen shows
    shown: BTreeMap<String, u64>,
    /// All screens go from one to the next at the same time.
    pub is_together: bool,
    /// The screens of phones, which have nothing to do with that
    pub apart: Vec<String>,
    /// What one saw last of each desktop: itself, or a window that has filled the screen from there
    seen: HashMap<u64, u64>,
    next: u64,
    /// What others know about them
    told: HashMap<u64, Vec<Prop>>,
    saved: Vec<Prop>,
}

impl Default for Spaces {
    fn default() -> Self {
        Self {
            list: vec![Space::new(1, "")],
            current: 1,
            shown: [(String::new(), 1)].into(),
            is_together: false,
            apart: Vec::new(),
            seen: HashMap::new(),
            next: 2,
            told: HashMap::new(),
            saved: Vec::new(),
        }
    }
}

impl Spaces {
    pub fn index(&self, id: u64) -> usize {
        self.list.iter().position(|s| s.id == id).unwrap_or(0)
    }

    pub fn is_full(&self, id: u64) -> bool {
        self.list.iter().any(|s| s.id == id && s.full.is_some())
    }

    /// The key of the screen that a space is on
    pub fn screen(&self, id: u64) -> &str {
        &self.list[self.index(id)].screen
    }

    /// All screens that have spaces
    pub fn screens(&self) -> Vec<String> {
        let mut all: Vec<_> = self.list.iter().map(|s| s.screen.clone()).collect();
        all.sort();
        all.dedup();
        all
    }

    /// Those on the screen that someone uses
    pub fn here(&self) -> Vec<Space> {
        let screen = self.screen(self.current);
        let its = self.list.iter().filter(|s| s.screen == screen);
        its.cloned().collect()
    }

    /// The desktops on the same screen as a space
    pub fn desktops(&self, id: u64) -> Vec<u64> {
        let screen = self.screen(id);
        let its = self.list.iter();
        its.filter(|s| s.full.is_none() && s.screen == screen)
            .map(|s| s.id)
            .collect()
    }

    pub fn is_shown(&self, id: u64) -> bool {
        id == self.current || self.shown.values().any(|s| *s == id)
    }

    /// What one sees on a screen
    pub fn shown_on(&self, screen: &str) -> u64 {
        self.shown.get(screen).copied().unwrap_or(self.current)
    }

    /// Someone uses this one now, on its screen.
    pub fn show(&mut self, id: u64) {
        let screen = self.screen(id).to_owned();
        self.shown.insert(screen, id);
        self.current = id;
        self.seen.insert(self.desktop_near(id), id);
        self.align();
    }

    /// Which of the sets a space belongs to: how many desktops are before its own on its screen
    fn set(&self, id: u64) -> usize {
        let near = self.desktop_near(id);
        let desktops = self.desktops(id);
        desktops.iter().position(|d| *d == near).unwrap_or(0)
    }

    /// The desktop of a set on a screen
    fn desktop_in(&self, screen: &str, set: usize) -> Option<u64> {
        let its = self.list.iter();
        let mut its = its.filter(|s| s.full.is_none() && s.screen == screen);
        its.nth(set).map(|s| s.id)
    }

    /// The desktop on another screen that one sees together with this space
    pub fn counterpart(&self, id: u64, screen: &str) -> u64 {
        let is_alone = self.is_apart(screen) || self.is_apart(self.screen(id));
        let found = self.desktop_in(screen, self.set(id));
        let found = found.filter(|_| !is_alone);
        found.unwrap_or_else(|| self.desktop_near(self.shown_on(screen)))
    }

    fn is_apart(&self, screen: &str) -> bool {
        self.apart.iter().any(|s| s == screen)
    }

    /// All screens that have their desktops together
    fn together(&self) -> Vec<String> {
        let screens = self.shown.keys();
        screens.filter(|s| !self.is_apart(s)).cloned().collect()
    }

    /// Whether there is another screen that has to do the same
    fn has_sets(&self) -> bool {
        self.is_together && self.together().len() > 1
    }

    /// Give all screens as many desktops as the one with the most.
    fn fill(&mut self) {
        let screens = self.together();
        let count = |spaces: &Self, screen: &String| {
            let its = spaces.list.iter();
            its.filter(|s| s.full.is_none() && s.screen == *screen)
                .count()
        };
        let most = screens.iter().map(|s| count(self, s)).max().unwrap_or(0);
        for screen in &screens {
            for _ in count(self, screen)..most {
                self.add(self.list.len(), None, screen);
            }
        }
    }

    /// Have all screens show the set of the one that someone uses.
    pub fn align(&mut self) {
        if !self.has_sets() {
            return;
        }
        self.fill();
        if self.is_apart(self.screen(self.current)) {
            return;
        }
        let set = self.set(self.current);
        let here = self.screen(self.current).to_owned();
        let shown = self.shown.clone().into_iter();
        for (screen, shown) in shown
            .filter(|(screen, _)| !self.is_apart(screen))
            .collect::<Vec<_>>()
        {
            let is_its = self
                .list
                .iter()
                .any(|s| s.id == shown && s.screen == screen);
            if screen == here || is_its && self.set(shown) == set {
                continue;
            }
            let Some(desktop) = self.desktop_in(&screen, set) else {
                continue;
            };
            // A window that has filled the screen there may be gone, or somewhere else.
            let is_near = |id: &u64| {
                let is_there = |s: &Space| s.id == *id && s.screen == screen;
                self.list.iter().any(is_there) && self.desktop_near(*id) == desktop
            };
            let last = self.seen.get(&desktop).copied().filter(is_near);
            self.shown.insert(screen, last.unwrap_or(desktop));
        }
    }

    /// Put a space right after another one.
    fn put_after(&mut self, id: u64, other: u64) {
        let space = self.list.remove(self.index(id));
        self.list.insert(self.index(other) + 1, space);
    }

    /// A screen is gone whose desktops belong to those of the others. Returns which of them have the windows
    /// from there now, or nothing if they don't.
    pub fn merge(&mut self, screen: &str, to: &str) -> Option<Vec<(u64, u64)>> {
        if !self.is_together || self.is_apart(screen) || self.is_apart(to) {
            return None;
        }
        self.shown.entry(to.to_owned()).or_insert(self.current);
        self.fill();
        let its = self.list.iter().filter(|s| s.screen == screen);
        let (desktops, full): (Vec<&Space>, Vec<&Space>) = its.partition(|s| s.full.is_none());
        let other = |s: &Space| Some((s.id, self.desktop_in(to, self.set(s.id))?));
        let desktops: Vec<(u64, u64)> = desktops.into_iter().filter_map(other).collect();
        let full: Vec<(u64, u64)> = full.into_iter().filter_map(other).collect();
        let had_current = self.screen(self.current) == screen;
        self.shown.remove(screen);
        let is_gone = |s: &Space| s.screen == screen && s.full.is_none();
        self.list.retain(|s| !is_gone(s));
        for (id, desktop) in full {
            let at = self.index(id);
            to.clone_into(&mut self.list[at].screen);
            self.list[at].from.get_or_insert(screen.to_owned());
            self.put_after(id, desktop);
        }
        if had_current {
            self.current = self.shown_on(to);
        }
        Some(desktops)
    }

    /// One sees `new` instead of `old`, if one saw that.
    pub fn replace(&mut self, old: u64, new: u64) {
        if self.is_shown(old) {
            let screen = self.screen(new).to_owned();
            self.shown.retain(|_, s| *s != old);
            self.shown.insert(screen, new);
        }
        if self.current == old {
            self.current = new;
        }
        self.seen.insert(self.desktop_near(new), new);
    }

    pub fn rename(&mut self, old: &str, new: &str) {
        for space in self.list.iter_mut().filter(|s| s.screen == old) {
            new.clone_into(&mut space.screen);
        }
        if let Some(shown) = self.shown.remove(old) {
            self.shown.insert(new.to_owned(), shown);
        }
    }

    /// Put a space on another screen, which shows it from now on.
    pub fn move_to(&mut self, id: u64, screen: &str) {
        let near = self.desktop_near(id);
        let is_alone = self.is_apart(screen) || self.is_apart(self.screen(id));
        let other = (self.is_together && !is_alone).then(|| self.counterpart(id, screen));
        let old = self.screen(id).to_owned();
        let at = self.index(id);
        screen.clone_into(&mut self.list[at].screen);
        self.list[at].from = None;
        if let Some(other) = other.filter(|other| *other != id) {
            self.put_after(id, other);
        }
        if self.shown.get(&old) == Some(&id) {
            self.shown.insert(old, near);
        }
        self.shown.insert(screen.to_owned(), id);
    }

    /// A screen is gone, so its spaces are on another one. The desktop that one saw is no longer
    /// there. Returns that one.
    pub fn take_from(&mut self, screen: &str, to: &str) -> Option<u64> {
        let shown = self.shown.remove(screen);
        let is_gone = |s: &Space| Some(s.id) == shown && s.full.is_none() && s.screen == screen;
        let gone = self.list.iter().find(|s| is_gone(s)).map(|s| s.id);
        self.list.retain(|s| Some(s.id) != gone);
        for space in self.list.iter_mut().filter(|s| s.screen == screen) {
            to.clone_into(&mut space.screen);
            space.from.get_or_insert(screen.to_owned());
        }
        if shown == Some(self.current) {
            self.current = self.shown_on(to);
        }
        gone
    }

    /// A screen is there again, or for the first time. It has at least one desktop.
    pub fn give_back(&mut self, screen: &str) {
        let is_full = |s: &&Space| s.full.is_some() && s.from.as_deref() == Some(screen);
        let full = self.list.iter().filter(is_full);
        let full: Vec<(u64, usize)> = full.map(|s| (s.id, self.set(s.id))).collect();
        let is_its = |s: &&mut Space| s.from.as_deref() == Some(screen);
        for space in self.list.iter_mut().filter(is_its) {
            screen.clone_into(&mut space.screen);
            space.from = None;
        }
        let is_desktop = |s: &Space| s.screen == screen && s.full.is_none();
        let desktop = self.list.iter().find(|s| is_desktop(s)).map(|s| s.id);
        let desktop = desktop.unwrap_or_else(|| self.add(self.list.len(), None, screen));
        let is_there = |id: &u64| self.list.iter().any(|s| s.id == *id && s.screen == screen);
        if !self.shown.get(screen).is_some_and(is_there) {
            self.shown.insert(screen.to_owned(), desktop);
        }
        if self.has_sets() && !self.is_apart(screen) {
            self.fill();
            for (id, set) in full {
                if let Some(desktop) = self.desktop_in(screen, set) {
                    self.put_after(id, desktop);
                }
            }
        }
    }

    /// Have every screen show something that is there. The first one is the main one.
    pub fn mend<'a>(&mut self, screens: impl Iterator<Item = &'a str>) {
        let screens: Vec<&str> = screens.collect();
        self.shown
            .retain(|screen, _| screens.contains(&screen.as_str()));
        for screen in &screens {
            self.give_back(screen);
        }
        if !self.shown.values().any(|s| *s == self.current)
            && let Some(first) = screens.first()
        {
            self.current = self.shown_on(first);
        }
        self.align();
    }

    /// The space itself if it is a desktop, or else the closest one before it, or after it, on its
    /// screen
    pub fn desktop_near(&self, id: u64) -> u64 {
        let at = self.index(id);
        let screen = &self.list[at].screen;
        let mut near = self.list[..=at].iter().rev().chain(&self.list[at..]);
        near.find(|s| s.full.is_none() && s.screen == *screen)
            .map_or(1, |s| s.id)
    }

    /// Those that were there before a crash. The ones of windows come back with them.
    pub fn restore(&mut self, props: &[Prop]) {
        let ids = crate::prop(props, "desktops").unwrap_or_default();
        let ids: Vec<u64> = ids.split(' ').filter_map(|id| id.parse().ok()).collect();
        let Some(last) = ids.iter().max() else {
            return;
        };
        self.next = last + 1;
        // Only if there were several
        let screens = crate::prop(props, "screens").unwrap_or_default();
        let screens = screens.split(' ').chain(std::iter::repeat(""));
        let spaces = ids.iter().zip(screens);
        self.list = spaces.map(|(&id, screen)| Space::new(id, screen)).collect();
        self.shown.clear();
        for space in &self.list {
            self.shown.entry(space.screen.clone()).or_insert(space.id);
        }
        let shown = crate::prop(props, "shown").unwrap_or_default();
        let shown = shown.split(' ').filter_map(|id| id.parse().ok());
        let current = crate::number(props, "current").unwrap_or(0.0) as u64;
        for id in shown.chain([current]) {
            self.show(self.desktop_near(id));
        }
    }

    fn add(&mut self, at: usize, full: Option<String>, screen: &str) -> u64 {
        let id = self.next;
        self.next += 1;
        let space = Space {
            full,
            ..Space::new(id, screen)
        };
        self.list.insert(at, space);
        id
    }
}

impl Daemon {
    /// What one sees in a space, those in front last
    pub fn shown_in(&self, space: u64) -> impl DoubleEndedIterator<Item = &String> {
        let is_there = move |w: &&String| {
            let window = &self.windows[*w];
            window.space == space && !window.minimized
        };
        self.stack.iter().filter(is_there)
    }

    /// Where a new window goes
    pub fn space_for(&mut self, id: &str) -> u64 {
        let parent = self.windows.get(id).and_then(|w| w.parent.as_ref());
        if let Some(parent) = parent.and_then(|p| self.windows.get(p)) {
            return parent.space;
        }
        // It matters more with a phone, as people can't just drag it over.
        let asked = match self.is_mixed() {
            true => self.asked_space(id),
            false => None,
        };
        let space = asked.unwrap_or_else(|| self.spaces.desktop_near(self.spaces.current));
        let is_placed = self.has_several() && self.windows.get(id).is_some_and(|w| w.is_placed);
        if !is_placed || self.display(space).is_phone() {
            return space;
        }
        // The app says where, which may be on another screen.
        let (at, size) = (self.windows[id].at, self.windows[id].size);
        self.desktop_at(Point {
            x: at.x + size.w / 2.0,
            y: at.y,
        })
    }

    /// Give a window, with its dialogs, a space of its own.
    pub fn enter_full(&mut self, id: &str) {
        let from = self.windows[id].space;
        if self.spaces.is_full(from) {
            return;
        }
        let at = self.spaces.index(from) + 1;
        let screen = self.spaces.screen(from).to_owned();
        let space = self.spaces.add(at, Some(id.to_owned()), &screen);
        for w in self.stack.clone() {
            if self.is_in(&w, id) {
                let window = self.windows.get_mut(&w).expect("it is there");
                (window.home, window.space) = (window.space, space);
            }
        }
        // Otherwise, there is nothing to see in it until it comes back.
        if !self.windows[id].minimized {
            self.spaces.replace(from, space);
        }
    }

    /// Whatever is in the space of a window that filled the screen goes back to its desktop.
    pub fn leave_full(&mut self, id: &str) {
        let spaces = &mut self.spaces;
        let is_its = |s: &Space| s.full.as_deref() == Some(id);
        let Some(at) = spaces.list.iter().position(is_its) else {
            return;
        };
        let near = spaces.desktop_near(spaces.list[at].id);
        let gone = spaces.list[at].clone();
        let (space, screen) = (gone.id, gone.screen);
        let is_desktop = |id: u64| {
            let is_it = |s: &Space| s.id == id && s.full.is_none() && s.screen == screen;
            spaces.list.iter().any(is_it)
        };
        let mut home = near;
        for window in self.windows.values_mut().filter(|w| w.space == space) {
            window.space = match is_desktop(window.home) {
                true => window.home,
                false => near,
            };
            home = window.space;
        }
        spaces.replace(space, home);
        spaces.list.retain(|s| s.id != space);
        spaces.align();
    }

    /// Show another space, with the window that was in front there.
    pub fn show_space(&mut self, space: u64, seat: &str) -> io::Result<()> {
        if self.display(space).is_phone() {
            // There is only one thing at a time.
            return Ok(());
        }
        self.spaces.show(space);
        self.peek = None;
        self.end_swipe();
        self.activate_next(seat)
    }

    /// Give the focus to the window in front in this space, or to nobody.
    pub fn activate_next(&mut self, seat: &str) -> io::Result<()> {
        if let Some(s) = self.stage_on(self.spaces.current) {
            return self.activate_shown(s, seat);
        }
        let top = self.shown_in(self.spaces.current).next_back().cloned();
        if let Some(top) = top {
            return self.activate(&top, seat);
        }
        self.deactivate()?;
        if seat.is_empty() || self.alone.is_some() {
            return Ok(());
        }
        // Or else someone would go on typing into what they don't see any more.
        Emitter::new(&mut self.out).frame(|em| em.message("focus", "screen", &[val("seat", seat)]))
    }

    /// Go to the space before or after this one.
    pub fn step_space(&mut self, by: isize, seat: &str) -> io::Result<()> {
        match self.space_beside(by) {
            Some(space) => self.look_at_space(space, seat),
            None => Ok(()),
        }
    }

    /// The one before this one if `by` is -1, or after it if it is 1
    pub fn space_beside(&self, by: isize) -> Option<u64> {
        let here = self.spaces.here();
        let mut at = here.iter().position(|s| s.id == self.spaces.current)?;
        while let Some(space) = at.checked_add_signed(by).and_then(|i| here.get(i)) {
            let is_away = |w: &String| self.windows.get(w).is_none_or(|w| w.minimized);
            if !space.full.as_ref().is_some_and(is_away) {
                return Some(space.id);
            }
            at = at.saturating_add_signed(by);
        }
        None
    }

    /// `.activate` for a `space`
    pub fn activate_space(&mut self, id: &str, props: &[Prop]) -> io::Result<()> {
        let number = id
            .rsplit(':')
            .next()
            .and_then(|id| id.strip_prefix("space-"));
        let number = number.and_then(|n| n.parse().ok());
        let mut spaces = self.spaces.list.iter();
        match spaces.find(|s| Some(s.id) == number).map(|s| s.id) {
            Some(space) => {
                let seat = crate::prop(props, "seat").unwrap_or_default();
                self.show_space(space, seat)
            }
            None => Ok(()),
        }
    }

    /// Add one to the screen that `space` is on.
    pub fn add_desktop(&mut self, space: u64) -> u64 {
        let screen = self.spaces.screen(space).to_owned();
        let new = self.spaces.add(self.spaces.list.len(), None, &screen);
        self.spaces.align();
        new
    }

    /// Its windows go to the desktop next to it. If all screens have the same ones, the others lose theirs, too.
    pub fn remove_desktop(&mut self, space: u64, seat: &str) -> io::Result<()> {
        let mut all = vec![space];
        let own = self.spaces.screen(space);
        if self.spaces.has_sets() && !self.spaces.is_full(space) && !self.spaces.is_apart(own) {
            let others = self.spaces.together().into_iter();
            let others = others.filter(|screen| screen != own);
            all.extend(others.map(|screen| self.spaces.counterpart(space, &screen)));
        }
        // Those on the other screens first, as what one sees there depends on this one.
        for space in all.into_iter().rev() {
            self.remove_one(space, seat)?;
        }
        self.spaces.align();
        Ok(())
    }

    fn remove_one(&mut self, space: u64, seat: &str) -> io::Result<()> {
        let desktops = self.spaces.desktops(space);
        let Some(at) = desktops.iter().position(|d| *d == space) else {
            return Ok(());
        };
        if desktops.len() < 2 {
            return Ok(());
        }
        let near = desktops[if at == 0 { 1 } else { at - 1 }];
        let was_current = self.spaces.current == space;
        self.spaces.replace(space, near);
        self.spaces.list.retain(|s| s.id != space);
        for window in self.windows.values_mut() {
            for place in [&mut window.space, &mut window.home] {
                if *place == space {
                    *place = near;
                }
            }
        }
        match was_current {
            true => self.show_space(near, seat),
            false => Ok(()),
        }
    }

    /// Put a window, with all that belongs to it, into another space.
    pub fn move_to_space(&mut self, id: &str, space: u64) -> io::Result<()> {
        let group = self.group(id);
        if self.spaces.is_full(space) || self.spaces.is_full(self.windows[&group].space) {
            return Ok(());
        }
        let old = self.windows[&group].space;
        if self.display(old).is_phone() != self.display(space).is_phone() {
            // That is what `.to-screen` is for.
            return Ok(());
        }
        let space = match self.spaces.is_together {
            // It stays on its screen.
            true => {
                let screen = self.spaces.screen(old).to_owned();
                self.spaces.counterpart(space, &screen)
            }
            false => space,
        };
        for w in self.stack.clone() {
            if self.is_in(&w, &group) {
                let window = self.windows.get_mut(&w).expect("it is there");
                (window.space, window.home) = (space, space);
                self.save(&w)?;
            }
        }
        match self.spaces.screen(old) == self.spaces.screen(space) {
            true => Ok(()),
            false => self.moved_across(&group, self.screen(old), self.screen(space)),
        }
    }

    /// What `.to-space` says: the number of a space, or `next`, `previous` or `new`
    pub fn space_named(&mut self, window: &str, name: &str) -> Option<u64> {
        let here = match self.display(self.spaces.current).is_phone() {
            // Someone uses the phone next to it.
            true => self.windows[window].space,
            false => self.spaces.current,
        };
        let desktops = self.spaces.desktops(here);
        let near = self.spaces.desktop_near(here);
        let at = desktops.iter().position(|&id| id == near)?;
        match name {
            "next" => desktops.get(at + 1).copied(),
            "previous" => desktops.get(at.checked_sub(1)?).copied(),
            "new" => Some(self.add_desktop(here)),
            id => {
                let mut all = self.spaces.list.iter().filter(|s| s.full.is_none());
                all.find(|s| Ok(s.id) == id.parse()).map(|s| s.id)
            }
        }
    }

    pub fn space_name(&self, space: &Space) -> String {
        if let Some(window) = &space.full {
            return self
                .windows
                .get(window)
                .map(|w| w.title.clone())
                .unwrap_or_default();
        }
        if self.spaces.has_sets() && !self.spaces.is_apart(&space.screen) {
            return tr!("Desktop {number}", number = self.spaces.set(space.id) + 1);
        }
        // One doesn't see any on a phone.
        let is_apart = |s: &&Space| self.has_desk() && self.spaces.is_apart(&s.screen);
        let desktops = self.spaces.list.iter().filter(|s| s.full.is_none());
        let desktops = desktops.filter(|s| !is_apart(s));
        let number = desktops.take_while(|s| s.id != space.id).count() + 1;
        tr!("Desktop {number}", number)
    }

    /// Have an object for each space, and keep them for the next one of us.
    pub fn tell_spaces(&mut self, em: &mut Emitter<&mut Vec<u8>>) -> io::Result<()> {
        let mut all = Vec::new();
        for (i, space) in self.spaces.list.iter().enumerate() {
            let mut props = vec![
                val("number", space.id.to_string()),
                val("name", self.space_name(space)),
                val("order", i.to_string()),
            ];
            props.extend((space.id == self.spaces.current).then(|| flag("current")));
            props.extend(space.full.iter().map(|w| val("window", w.as_str())));
            props.extend(self.screen_prop(space.id));
            if self.has_several() {
                props.extend(self.spaces.is_shown(space.id).then(|| flag("shown")));
            }
            all.push((space.id, props));
        }
        let several = self.has_several();
        let spaces = &mut self.spaces;
        let ids: Vec<u64> = spaces.told.keys().copied().collect();
        for id in ids {
            if !all.iter().any(|(i, _)| *i == id) {
                spaces.told.remove(&id);
                em.destroy("space", &format!("space-{id}"))?;
            }
        }
        for (id, props) in all {
            if spaces.told.get(&id) != Some(&props) {
                em.upsert("space", &format!("space-{id}"), &props)?;
                spaces.told.insert(id, props);
            }
        }
        let desktops = spaces.list.iter().filter(|s| s.full.is_none());
        let screens: Vec<&str> = desktops.clone().map(|s| s.screen.as_str()).collect();
        let desktops: Vec<String> = desktops.map(|s| s.id.to_string()).collect();
        let mut saved = vec![
            val("desktops", desktops.join(" ")),
            val("current", spaces.current.to_string()),
        ];
        if several {
            let shown: Vec<String> = spaces.shown.values().map(u64::to_string).collect();
            saved.extend([
                val("screens", screens.join(" ")),
                val("shown", shown.join(" ")),
            ]);
        }
        if saved != spaces.saved {
            em.upsert("state", "spaces", &saved)?;
            spaces.saved = saved;
        }
        Ok(())
    }

    /// Whether a window is in front of the panels, as it has the whole screen
    pub fn covers_panels(&self, id: &str) -> bool {
        let window = &self.windows[id];
        if window.phone.is_some() {
            // See `move_phone`.
            return false;
        }
        let is_full = window.mode == Mode::Fullscreen || self.spaces.is_full(window.space);
        is_full && !window.minimized && !self.is_overview_open()
    }
}
