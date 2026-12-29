//! Which of several screens the dock is on: the main one, until someone pushes the pointer against
//! the same edge of another one for a moment.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;

use crate::place::Side;
use crate::{Launcher, apart, draw, is, text};

/// The start of the IDs of the edges of other screens
const EDGE: &str = "edge-on-";
/// How long the pointer has to be there
const COMES: Duration = Duration::from_millis(400);
/// How long the dock can be seen then if it hides
const STAYS: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, PartialEq)]
struct Screen {
    id: String,
    at: (f64, f64),
    size: (f64, f64),
}

impl Screen {
    /// The ID without whose it is, which can be a part of one of ours
    fn key(&self) -> &str {
        self.id.rsplit(':').next().unwrap_or_default()
    }
}

/// The screen that the dock is on
#[derive(Debug, Default)]
pub struct On {
    /// Nothing if there is only one
    id: String,
    /// Where it begins
    pub corner: (f64, f64),
    /// The main one when that was looked at last
    main: String,
    /// The pointer is at the edge of this one, and the dock comes then.
    pushed: Option<(String, Instant)>,
    /// The edges of the others, and at which side
    edges: Vec<String>,
    side: Side,
}

impl On {
    pub fn is_one_of_several(&self) -> bool {
        !self.id.is_empty()
    }

    /// Whether something with this `screen` is there, too
    pub fn has(&self, screen: &str) -> bool {
        self.id == screen
    }

    /// Nothing if there is only one
    pub fn id(&self) -> Option<&str> {
        Some(self.id.as_str()).filter(|id| !id.is_empty())
    }

    pub fn prop(&self) -> Option<Prop> {
        self.is_one_of_several()
            .then(|| val("screen", self.id.clone()))
    }

    /// The dock isn't on any of them now.
    pub fn forget(&mut self, page: &mut Page) {
        for id in &self.edges {
            let key = id.rsplit(':').next().unwrap_or_default();
            page.remove("view", &format!("{EDGE}{key}"));
        }
        *self = Self::default();
    }

    pub fn comes_at(&self) -> Option<Instant> {
        self.pushed.as_ref().map(|(_, at)| *at)
    }
}

impl Launcher {
    /// All monitors if there are several screens, the main one first
    fn several(&self) -> Vec<Screen> {
        let mut all = self.tree.objects_of_type("screen");
        if all.len() < 2 {
            return Vec::new();
        }
        all.retain(|s| !apart::is_single(text(s, "device")));
        all.sort_by(|a, b| (!is(a, "main"), &a.id).cmp(&(!is(b, "main"), &b.id)));
        let number = |s: &crate::Object, name| text(s, name).parse().unwrap_or(0.0);
        let screen = |s: &crate::Object| Screen {
            id: s.id.clone(),
            at: (number(s, "x"), number(s, "y")),
            size: (number(s, "width"), number(s, "height")),
        };
        all.into_iter().map(screen).collect()
    }

    /// Whether the main screen is one of ours. What doesn't say which one it is about is about that.
    pub fn has_main(&self) -> bool {
        let screens = self.tree.objects_of_type("screen");
        let main = screens.into_iter().find(|s| is(s, "main"));
        main.is_none_or(|s| self.role.has(&self.tree, &s.id))
    }

    /// The home screen is always on that of its phone, wherever that is.
    pub fn place_home(&mut self, page: &mut Page) {
        let id = self.role.screen.clone();
        let screen = self.tree.get(&id);
        let number = |name| screen.map_or(0.0, |s| text(s, name).parse().unwrap_or(0.0));
        self.place.on.corner = (number("x"), number("y"));
        if self.place.on.id == id {
            return;
        }
        self.place.on.id = id;
        let on = self.place.on.prop();
        page.patch(
            "view",
            crate::home::VIEW,
            &[on.unwrap_or_else(|| Prop::remove("screen"))],
        );
        self.open(false, None);
    }

    /// Find out which screens there are, and be on one of them.
    pub fn notice_screens(&mut self, now: Instant, page: &mut Page) {
        let all = self.several();
        let on = &mut self.place.on;
        let main = all.first().map(|s| s.id.clone()).unwrap_or_default();
        let is_there = |id: &str| all.iter().any(|s| s.id == id);
        let mut to = on.id.clone();
        if let Some((pushed, _)) = on.pushed.take_if(|(_, at)| *at <= now) {
            to = pushed;
            if self.place.hides {
                self.place.reveal(now + STAYS);
            }
        }
        let on = &mut self.place.on;
        if on.main != main || !is_there(&to) {
            to.clone_from(&main);
        }
        on.main = main;
        if on.id != to {
            on.id.clone_from(&to);
            self.close_stack();
            self.open(false, None);
            self.reserve();
        }
        if let Some(screen) = all.iter().find(|s| s.id == to) {
            self.place.on.corner = screen.at;
            (self.width, self.height) = screen.size;
        } else {
            self.place.on.corner = (0.0, 0.0);
        }

        let side = self.place.side;
        let others = all.iter().filter(|s| s.id != to);
        let edges: Vec<String> = others.map(|s| s.id.clone()).collect();
        let on = &mut self.place.on;
        if on.edges == edges && on.side == side {
            return;
        }
        for old in on.edges.iter().filter(|id| !edges.contains(id)) {
            let key = old.rsplit(':').next().unwrap_or_default();
            page.remove("view", &format!("{EDGE}{key}"));
        }
        for screen in all.iter().filter(|s| s.id != to) {
            let id = format!("{EDGE}{}", screen.key());
            draw::edge(&id, side, Some(val("screen", screen.id.clone())), page);
        }
        (on.edges, on.side) = (edges, side);
    }

    /// The pointer is at the edge of another screen, or has left it. Returns whether it was that.
    pub fn push_event(&mut self, kind: &str, view: &str, now: Instant) -> bool {
        let Some(key) = view.strip_prefix(EDGE) else {
            return false;
        };
        let wait = match kind {
            "pointerenter" => COMES,
            // A finger doesn't wait there.
            "pointerdown" => Duration::ZERO,
            _ => {
                self.place.on.pushed = None;
                return true;
            }
        };
        // Whoever drags something there wants something else.
        let screen = self.several().into_iter().find(|s| s.key() == key);
        let screen = screen.filter(|_| !self.is_carrying());
        self.place.on.pushed = screen.map(|s| (s.id, now + wait));
        true
    }
}
