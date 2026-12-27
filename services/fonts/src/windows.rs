//! Which windows there are, so that the panel can be next to the right one.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::props::{get, has};

/// How the window of our panel is called at the end. It isn't what people work in, and neither is the one with colors.
pub const PANEL: &str = "-board";

/// How close to the window of the app and to the edges of the screen
const GAP: f64 = 10.0;

#[derive(Default)]
pub struct Windows {
    /// By the ID of their `window-info`
    all: HashMap<String, String>,
    /// The `window-info` that was active last, by app. The one for an empty name is the last one of all.
    active: HashMap<String, String>,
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
