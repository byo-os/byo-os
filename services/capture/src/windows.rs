//! Which windows there are, to choose one of them.

use std::collections::HashMap;

use byo::{Command, Prop};
use byo_kit::props::{get, has, number};

use crate::geometry::{Point, Rect};

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Window {
    pub title: String,
    order: f64,
    space: Option<String>,
    is_minimized: bool,
    /// Where it is, once the compositor has said it
    pub rect: Option<Rect>,
}

/// By the ID of the `window-info`
#[derive(Default)]
pub struct Windows {
    all: HashMap<String, Window>,
    /// The number of each space, by its object, and whether it is shown. Some have a window that
    /// fills the screen.
    spaces: HashMap<String, Space>,
}

#[derive(Debug, Clone, Default)]
struct Space {
    number: String,
    is_current: bool,
    /// With several screens, each shows one.
    is_shown: bool,
    is_full: bool,
    /// The one that shows it, if there are several
    screen: Option<String>,
}

/// The view that has all of a window, from the ID of its `window-info`
pub fn view_of(info: &str) -> Option<String> {
    info.strip_suffix("-info")
        .map(|start| format!("{start}-root"))
}

impl Windows {
    /// What an observer hears about them
    pub fn command(&mut self, command: &Command) {
        match command {
            Command::Upsert { kind, id, props } if kind == "window-info" => {
                let old = self.all.remove(&**id);
                let mut window = Window {
                    rect: old.and_then(|w| w.rect),
                    ..Window::default()
                };
                window.update(props);
                self.all.insert(id.to_string(), window);
            }
            Command::Patch { kind, id, props } if kind == "window-info" => {
                if let Some(window) = self.all.get_mut(&**id) {
                    window.update(props);
                }
            }
            Command::Upsert { kind, id, props } if kind == "space" => {
                let mut space = Space::default();
                space.update(props);
                self.spaces.insert(id.to_string(), space);
            }
            Command::Patch { kind, id, props } if kind == "space" => {
                if let Some(space) = self.spaces.get_mut(&**id) {
                    space.update(props);
                }
            }
            Command::Destroy { kind, id } if kind == "window-info" => {
                self.all.remove(&**id);
            }
            Command::Destroy { kind, id } if kind == "space" => {
                self.spaces.remove(&**id);
            }
            _ => {}
        }
    }

    fn is_shown(&self, window: &Window) -> bool {
        let spaces = self.spaces.values();
        let mut spaces = spaces.filter(|s| s.is_current || s.is_shown).peekable();
        let is_here = match &window.space {
            Some(space) if spaces.peek().is_some() => spaces.any(|s| s.number == *space),
            _ => true,
        };
        !window.is_minimized && is_here
    }

    /// Those that can be seen
    pub fn shown(&self) -> impl Iterator<Item = &String> {
        let shown = self.all.iter().filter(|(_, w)| self.is_shown(w));
        shown.map(|(id, _)| id)
    }

    pub fn place(&mut self, id: &str, rect: Option<Rect>) {
        if let Some(window) = self.all.get_mut(id) {
            window.rect = rect;
        }
    }

    pub fn get(&self, id: &str) -> Option<&Window> {
        self.all.get(id)
    }

    /// The one that is in front at a point
    pub fn at(&self, p: Point) -> Option<&String> {
        let there = |w: &Window| self.is_shown(w) && w.rect.is_some_and(|r| r.contains(p));
        let there = self.all.iter().filter(|(_, w)| there(w));
        let front = there.max_by(|a, b| a.1.order.total_cmp(&b.1.order));
        front.map(|(id, _)| id)
    }

    /// The screen that someone uses, if there are several
    pub fn screen(&self) -> Option<&str> {
        let current = self.spaces.values().find(|s| s.is_current)?;
        current.screen.as_deref()
    }

    /// A window fills the screen, so the menu bar isn't there.
    pub fn is_full(&self) -> bool {
        self.spaces.values().any(|s| s.is_current && s.is_full)
    }
}

/// Whether a flag is there after some props have changed
fn flag_after(props: &[Prop], name: &str, before: bool) -> bool {
    let prop = props.iter().find(|p| p.key() == name);
    prop.map_or(before, |p| !matches!(p, Prop::Remove { .. }))
}

impl Window {
    fn update(&mut self, props: &[Prop]) {
        if let Some(title) = get(props, "title") {
            title.clone_into(&mut self.title);
        }
        self.order = number(props, "order").unwrap_or(self.order);
        if has(props, "space") {
            self.space = get(props, "space").map(str::to_owned);
        }
        self.is_minimized = flag_after(props, "minimized", self.is_minimized);
    }
}

impl Space {
    fn update(&mut self, props: &[Prop]) {
        if let Some(number) = get(props, "number") {
            number.clone_into(&mut self.number);
        }
        self.is_current = flag_after(props, "current", self.is_current);
        self.is_shown = flag_after(props, "shown", self.is_shown);
        self.is_full = flag_after(props, "window", self.is_full);
        if has(props, "screen") {
            self.screen = get(props, "screen").map(str::to_owned);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn windows(text: &str) -> Windows {
        let mut windows = Windows::default();
        change(&mut windows, text);
        windows
    }

    fn change(windows: &mut Windows, text: &str) {
        let commands = byo::parser::parse(text).unwrap();
        commands.iter().for_each(|c| windows.command(c));
    }

    fn at(windows: &Windows, x: f64, y: f64) -> Option<&str> {
        windows.at(Point { x, y }).map(String::as_str)
    }

    #[test]
    fn the_one_in_front() {
        let mut w = windows(
            "+space w:s1 number=1 current +space w:s2 number=2 window=c
             +window-info w:a-info title=A order=10 space=1
             +window-info w:b-info title=B order=20 space=1
             +window-info w:c-info title=C order=30 space=2",
        );
        let place = Rect {
            x: 0.0,
            y: 0.0,
            width: 100.0,
            height: 100.0,
        };
        assert_eq!(at(&w, 5.0, 5.0), None, "nobody knows where they are");
        w.place("w:a-info", Some(place));
        w.place("w:b-info", Some(Rect { x: 50.0, ..place }));
        w.place("w:c-info", Some(place));
        assert_eq!(at(&w, 5.0, 5.0), Some("w:a-info"));
        assert_eq!(at(&w, 60.0, 5.0), Some("w:b-info"));
        assert_eq!(at(&w, 200.0, 5.0), None);
        change(&mut w, "@window-info w:b-info minimized");
        assert_eq!(at(&w, 60.0, 5.0), Some("w:a-info"));
        change(&mut w, "@window-info w:b-info ~minimized");
        assert_eq!(at(&w, 60.0, 5.0), Some("w:b-info"));
        change(&mut w, "-window-info w:b-info");
        assert_eq!(at(&w, 60.0, 5.0), Some("w:a-info"));
        assert!(!w.is_full());
        change(&mut w, "@space w:s1 ~current @space w:s2 current");
        assert_eq!(at(&w, 60.0, 5.0), Some("w:c-info"));
        assert!(w.is_full());
        assert_eq!(w.shown().count(), 1);
    }

    #[test]
    fn views_of_windows() {
        assert_eq!(
            view_of("windows:notes-app_-notes-info").as_deref(),
            Some("windows:notes-app_-notes-root")
        );
        assert_eq!(view_of("windows:other"), None);
    }
}
