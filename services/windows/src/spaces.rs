//! Desktops next to each other, each with its own windows. A window that fills the whole screen
//! gets a space of its own, next to the desktop that it is from.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::out::{flag, val};

use crate::Daemon;
use crate::window::Mode;

#[derive(Debug, Clone, PartialEq)]
pub struct Space {
    pub id: u64,
    /// The window that has it for itself. All others are desktops.
    pub full: Option<String>,
}

#[derive(Debug)]
pub struct Spaces {
    /// From left to right. There is at least one desktop.
    pub list: Vec<Space>,
    pub current: u64,
    next: u64,
    /// What others know about them
    told: HashMap<u64, Vec<Prop>>,
    saved: Vec<Prop>,
}

impl Default for Spaces {
    fn default() -> Self {
        Self {
            list: vec![Space { id: 1, full: None }],
            current: 1,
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

    pub fn desktops(&self) -> usize {
        self.list.iter().filter(|s| s.full.is_none()).count()
    }

    /// The space itself if it is a desktop, or else the closest one before it, or after it
    pub fn desktop_near(&self, id: u64) -> u64 {
        let at = self.index(id);
        let mut near = self.list[..=at].iter().rev().chain(&self.list[at..]);
        near.find(|s| s.full.is_none()).map_or(1, |s| s.id)
    }

    /// Those that were there before a crash. The ones of windows come back with them.
    pub fn restore(&mut self, props: &[Prop]) {
        let ids = crate::prop(props, "desktops").unwrap_or_default();
        let ids: Vec<u64> = ids.split(' ').filter_map(|id| id.parse().ok()).collect();
        let Some(last) = ids.iter().max() else {
            return;
        };
        self.next = last + 1;
        self.list = ids.iter().map(|&id| Space { id, full: None }).collect();
        let current = crate::number(props, "current").unwrap_or(0.0) as u64;
        self.current = self.desktop_near(current);
    }

    fn add(&mut self, at: usize, full: Option<String>) -> u64 {
        let id = self.next;
        self.next += 1;
        self.list.insert(at, Space { id, full });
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
    pub fn space_for(&self, id: &str) -> u64 {
        let parent = self.windows.get(id).and_then(|w| w.parent.as_ref());
        match parent.and_then(|p| self.windows.get(p)) {
            Some(parent) => parent.space,
            None => self.spaces.desktop_near(self.spaces.current),
        }
    }

    /// Give a window, with its dialogs, a space of its own.
    pub fn enter_full(&mut self, id: &str) {
        let from = self.windows[id].space;
        if self.spaces.is_full(from) {
            return;
        }
        let at = self.spaces.index(from) + 1;
        let space = self.spaces.add(at, Some(id.to_owned()));
        for w in self.stack.clone() {
            if self.is_in(&w, id) {
                let window = self.windows.get_mut(&w).expect("it is there");
                (window.home, window.space) = (window.space, space);
            }
        }
        if self.spaces.current == from {
            self.spaces.current = space;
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
        let space = spaces.list.remove(at).id;
        let is_desktop = |id: u64| spaces.list.iter().any(|s| s.id == id && s.full.is_none());
        let mut home = near;
        for window in self.windows.values_mut().filter(|w| w.space == space) {
            window.space = match is_desktop(window.home) {
                true => window.home,
                false => near,
            };
            home = window.space;
        }
        if spaces.current == space {
            spaces.current = home;
        }
    }

    /// Show another space, with the window that was in front there.
    pub fn show_space(&mut self, space: u64, seat: &str) -> io::Result<()> {
        self.spaces.current = space;
        self.peek = None;
        self.end_swipe()?;
        self.activate_next(seat)
    }

    /// Give the focus to the window in front in this space, or to nobody.
    pub fn activate_next(&mut self, seat: &str) -> io::Result<()> {
        let top = self.shown_in(self.spaces.current).next_back().cloned();
        if let Some(top) = top {
            return self.activate(&top, seat);
        }
        let active = self.stack.iter().filter(|w| self.windows[*w].active);
        for w in active.cloned().collect::<Vec<_>>() {
            self.windows.get_mut(&w).expect("it is there").active = false;
            self.write_position(&w)?;
            self.configure(&w, None)?;
        }
        if seat.is_empty() {
            return Ok(());
        }
        // Or else someone would go on typing into what they don't see any more.
        Emitter::new(&mut self.out).frame(|em| em.message("focus", "screen", &[val("seat", seat)]))
    }

    /// Go to the space before or after this one.
    pub fn step_space(&mut self, by: isize, seat: &str) -> io::Result<()> {
        let mut at = self.spaces.index(self.spaces.current);
        while let Some(space) = at
            .checked_add_signed(by)
            .and_then(|i| self.spaces.list.get(i))
        {
            let is_away = |w: &String| self.windows.get(w).is_none_or(|w| w.minimized);
            if !space.full.as_ref().is_some_and(is_away) {
                return self.look_at_space(space.id, seat);
            }
            at = at.saturating_add_signed(by);
        }
        Ok(())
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

    pub fn add_desktop(&mut self) -> u64 {
        self.spaces.add(self.spaces.list.len(), None)
    }

    /// Its windows go to the desktop next to it.
    pub fn remove_desktop(&mut self, space: u64, seat: &str) -> io::Result<()> {
        if self.spaces.desktops() < 2 || self.spaces.is_full(space) {
            return Ok(());
        }
        let at = self.spaces.index(space);
        self.spaces.list.remove(at);
        let at = at.saturating_sub(1);
        let near = self.spaces.desktop_near(self.spaces.list[at].id);
        for window in self.windows.values_mut() {
            for place in [&mut window.space, &mut window.home] {
                if *place == space {
                    *place = near;
                }
            }
        }
        match self.spaces.current == space {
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
        for w in self.stack.clone() {
            if self.is_in(&w, &group) {
                self.windows.get_mut(&w).expect("it is there").space = space;
                self.save(&w)?;
            }
        }
        Ok(())
    }

    /// What `.to-space` says: the number of a space, or `next`, `previous` or `new`
    pub fn space_named(&mut self, name: &str) -> Option<u64> {
        let desktops: Vec<u64> = (self.spaces.list.iter())
            .filter(|s| s.full.is_none())
            .map(|s| s.id)
            .collect();
        let near = self.spaces.desktop_near(self.spaces.current);
        let at = desktops.iter().position(|&id| id == near)?;
        match name {
            "next" => desktops.get(at + 1).copied(),
            "previous" => desktops.get(at.checked_sub(1)?).copied(),
            "new" => Some(self.add_desktop()),
            id => desktops.into_iter().find(|d| Ok(*d) == id.parse()),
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
        let desktops = self.spaces.list.iter().filter(|s| s.full.is_none());
        let number = desktops.take_while(|s| s.id != space.id).count() + 1;
        format!("Desktop {number}")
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
            all.push((space.id, props));
        }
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
        let desktops: Vec<String> = desktops.map(|s| s.id.to_string()).collect();
        let saved = vec![
            val("desktops", desktops.join(" ")),
            val("current", spaces.current.to_string()),
        ];
        if saved != spaces.saved {
            em.upsert("state", "spaces", &saved)?;
            spaces.saved = saved;
        }
        Ok(())
    }

    /// Whether a window is in front of the panels, as it has the whole screen
    pub fn covers_panels(&self, id: &str) -> bool {
        let window = &self.windows[id];
        let is_full = window.mode == Mode::Fullscreen || self.spaces.is_full(window.space);
        is_full && !window.minimized && self.overview.is_none()
    }
}
