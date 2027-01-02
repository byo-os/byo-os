//! Panels of a service with which people choose something for the app that they use, such as a color, a font or a place. There is one
//! for each app, next to its window.

use std::collections::HashMap;

use crate::page::{Page, Part, Parts};
use crate::props::{get, has};
use byo::Prop;

/// How the window of such a panel is called at the end. It isn't what people work in.
pub const PANEL: &str = "-board";

/// How close to the window of the app and to the edges of the screen
const GAP: f64 = 10.0;

/// Which windows there are, so that a panel can be next to the right one
#[derive(Default)]
pub struct Windows {
    /// By the ID of their `window-info`
    all: HashMap<String, String>,
    /// The `window-info` that was active last, by app. The one for an empty name is the last one of all.
    active: HashMap<String, String>,
    /// The `app-id` of the windows of each client
    apps: HashMap<String, String>,
}

fn client(id: &str) -> &str {
    id.split_once(':').map_or("", |(client, _)| client)
}

impl Windows {
    /// A `window-info` is there, or has changed.
    pub fn heard(&mut self, info: &str, props: &[Prop]) {
        if let Some(window) = get(props, "window") {
            self.all.insert(info.to_owned(), window.to_owned());
        }
        let Some(window) = self.all.get(info) else {
            return;
        };
        if let Some(app) = get(props, "app-id") {
            self.apps.insert(client(window).to_owned(), app.to_owned());
        }
        // It is there as `~active` too, if that is over.
        let is_active = has(props, "active") && !props.contains(&Prop::remove("active"));
        if is_active && !window.ends_with(PANEL) {
            for name in [client(window), ""] {
                self.active.insert(name.to_owned(), info.to_owned());
            }
        }
    }

    /// Returns the window that is gone with it.
    pub fn removed(&mut self, info: &str) -> Option<String> {
        self.active.retain(|_, i| i != info);
        self.all.remove(info)
    }

    /// The one that someone has used last in the app that an object is from, or at all
    pub fn of(&self, object: &str) -> Option<&str> {
        let own = self.active.get(client(object));
        let info = own.or_else(|| self.active.get(""))?;
        self.all.get(info).map(String::as_str)
    }

    /// What the app that an object is from calls itself
    pub fn app(&self, object: &str) -> Option<&str> {
        self.apps.get(client(object)).map(String::as_str)
    }

    /// The view that has all of a window
    pub fn view(&self, window: &str) -> Option<String> {
        let (info, _) = self.all.iter().find(|(_, w)| *w == window)?;
        Some(format!("{}-root", info.strip_suffix("-info")?))
    }
}

/// To the right of a window, or else to its left, or at the edge of the screen
pub fn beside([x, y, w, _]: [f64; 4], size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let right = x + w + GAP;
    let left = x - GAP - size.0;
    let last = (screen.0 - GAP - size.0).max(0.0);
    let x = match (right <= last, left >= GAP) {
        (true, _) => right,
        (_, true) => left,
        _ => last,
    };
    (x, y.min(screen.1 - GAP - size.1).max(GAP))
}

/// An object with parts, of which only those are sent that have changed.
pub struct Frame {
    pub kind: &'static str,
    pub id: String,
    /// What was sent last
    pub props: Vec<Prop>,
    parts: Parts,
}

impl Frame {
    pub fn new(kind: &'static str, id: String) -> Self {
        Self {
            kind,
            id,
            props: Vec::new(),
            parts: Parts::default(),
        }
    }

    /// All of it, for those who haven't seen anything of it
    pub fn whole(&mut self, props: Vec<Prop>, parts: Vec<Part>) -> Vec<u8> {
        self.parts.clear();
        // Remember what was sent.
        self.parts
            .update_in(self.kind, &self.id, parts.clone(), &mut Page::new(()));
        let mut page = Page::new(());
        page.put_with(self.kind, &self.id, &props, |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
        self.props = props;
        page.commands
    }

    pub fn update(&mut self, props: Vec<Prop>, parts: Vec<Part>, page: &mut Page) {
        if props != self.props {
            page.put(self.kind, &self.id, &props);
            self.props = props;
        }
        self.parts.update_in(self.kind, &self.id, parts, page);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::{flag, val};

    #[test]
    fn the_last_one_of_an_app() {
        let mut windows = Windows::default();
        let info = |window: &str| [val("window", window), flag("active")];
        windows.heard("w:a_1-info", &info("a:one"));
        windows.heard("w:b_1-info", &info("b:one"));
        windows.heard("w:p-info", &info("pickers:p3-board"));
        assert_eq!(windows.of("a:well"), Some("a:one"));
        assert_eq!(windows.of("c:well"), Some("b:one"));
        let second = [val("window", "a:two"), val("app-id", "org.a")];
        windows.heard("w:a_2-info", &second);
        assert_eq!(windows.app("a:scanner"), Some("org.a"));
        assert_eq!(windows.app("b:scanner"), None);
        assert_eq!(windows.of("a:well"), Some("a:one"));
        windows.heard("w:a_2-info", &[flag("active")]);
        assert_eq!(windows.of("a:well"), Some("a:two"));
        assert_eq!(windows.view("a:two").as_deref(), Some("w:a_2-root"));
        assert_eq!(windows.removed("w:a_2-info").as_deref(), Some("a:two"));
        assert_eq!(windows.of("a:well"), None);
    }
}
