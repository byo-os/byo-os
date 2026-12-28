//! What is different on a phone: the address and the buttons are at the bottom, where a thumb is, there is no bar with
//! tabs, and a finger from an edge goes back or forward in the history, see `swipe.rs`.

use std::time::Instant;

use byo::Prop;
use byo_kit::motion::{Point, Track};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;

use crate::address;
use crate::browser::Window;
use crate::tab::Tab;

/// How far someone scrolls until the bar gets smaller, or is back
const FAR: f64 = 32.0;
/// How far a finger moves by accident
const STILL: f64 = 8.0;
/// How wide what is at the edges is, on which a finger has to begin
pub const EDGE: f64 = 24.0;

/// A finger that began at an edge of the page
#[derive(Debug)]
pub struct Finger {
    /// Where it is now
    pub at: Point,
    pub moved: Point,
    pub track: Track,
    /// It has swiped, and doesn't press anything any more.
    pub is_swiping: bool,
}

impl Finger {
    pub fn new(at: Point) -> Self {
        Self {
            at,
            moved: Point::default(),
            track: Track::default(),
            is_swiping: false,
        }
    }

    /// Returns by how much it has moved.
    pub fn go(&mut self, to: Point, now: Instant) -> Point {
        let by = Point {
            x: to.x - self.at.x,
            y: to.y - self.at.y,
        };
        self.at = to;
        self.moved.x += by.x;
        self.moved.y += by.y;
        self.track.add(now, self.moved);
        by
    }

    pub fn is_press(&self) -> bool {
        !self.is_swiping && self.moved.x.abs() <= STILL && self.moved.y.abs() <= STILL
    }
}

impl Window {
    /// Show all of the bar at the bottom again.
    pub fn expand(&mut self) {
        (self.is_compact, self.scrolled) = (false, 0.0);
    }

    /// The content of the page has moved by `by`. Returns whether the bar is another one now.
    pub fn has_scrolled(&mut self, by: f64) -> bool {
        if !self.is_phone || self.is_addressing || self.finding.is_some() {
            return false;
        }
        if by * self.scrolled < 0.0 {
            self.scrolled = 0.0;
        }
        self.scrolled += by;
        let is_compact = match self.scrolled {
            far if far < -FAR => true,
            far if far > FAR => false,
            _ => self.is_compact,
        };
        std::mem::replace(&mut self.is_compact, is_compact) != is_compact
    }
}

const FOOT: &str =
    "relative w-full shrink-0 flex-col pb-safe px-safe border-t border-line-faint bg-surface";
const TOP: &str = "w-full shrink-0 flex-row items-center gap-tool px-3 pt-2";
/// The menus of the app go into a toolbar at the top of a window, which is one that has `safe-top`.
const BAR: &str = "w-full h-toolbar-sm px-safe-top-or-3";
const SMALL: &str = "w-full h-9 shrink-0 flex-row items-center justify-center px-6";

/// The bar at the bottom, which is only there on a phone. What is in it comes with `address` and `buttons`.
pub fn foot(n: u64, page: &mut Page) {
    // Nothing of it is next to the status bar, and nothing in it is above another bar.
    let props = [
        val("class", FOOT),
        val("safe-area", "0"),
        val("safe-corners", "0"),
    ];
    page.patch_with("view", &format!("body-{n}"), |page| {
        page.put_with("view", &format!("foot-{n}"), &props, |page| {
            page.view(&format!("foot-top-{n}"), TOP, |_| ());
            let bar = [val("class", BAR), val("window", format!("w-{n}"))];
            page.put("toolbar", &format!("foot-bar-{n}"), &bar);
            let small = [val("class", "hidden"), val("events", "pointerdown")];
            page.put("view", &format!("foot-small-{n}"), &small);
            let over = "absolute left-0 bottom-full w-full pointer-events-none";
            page.view(&format!("foot-over-{n}"), over, |_| ());
        });
        page.patch("view", &format!("over-{n}"), &[]);
    });
}

/// Which of the bars there is
pub fn look(n: u64, window: &Window, page: &mut Page) {
    let shown =
        |is_shown: bool, class: &'static str| val("class", if is_shown { class } else { "hidden" });
    let is_compact = window.is_compact;
    let all = [
        ("view", "foot", shown(!window.is_full, FOOT)),
        ("view", "foot-top", shown(!is_compact, TOP)),
        ("toolbar", "foot-bar", shown(!is_compact, BAR)),
        ("view", "foot-small", shown(is_compact, SMALL)),
    ];
    for (kind, name, class) in all {
        page.patch(kind, &format!("{name}-{n}"), &[class]);
    }
}

/// Where the page is, while the bar is small
pub fn small(n: u64, tab: &Tab) -> Vec<Part> {
    let site = address::site(&tab.url).to_owned();
    let class = "text-xs text-fg-muted truncate pointer-events-none";
    vec![Part::new("text", format!("foot-site-{n}"), |id, page| {
        page.text(id, &site, class);
    })]
}

/// What is below the address
pub fn buttons(n: u64, window: &Window, tab: &Tab) -> Vec<Part> {
    let button = |name: &'static str, icon: &'static str, label: &'static str, is_off: bool| {
        Part::new("button", format!("do-{name}-{n}"), move |id, page| {
            let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
            props.push(flag("always"));
            flag_if(&mut props, "disabled", is_off);
            page.put("button", id, &props);
        })
    };
    let space = |i: usize| {
        Part::new(
            "toolbar-space",
            format!("foot-space-{i}-{n}"),
            |id, page| {
                page.put("toolbar-space", id, &[flag("flexible")]);
            },
        )
    };
    let count = window.tabs.len();
    let tabs = Part::new("button", format!("do-all-tabs-{n}"), |id, page| {
        let props = [
            val("name", "tabs"),
            val("label", count.to_string()),
            val("aria-label", "Show All Tabs"),
            val("class", "min-w-11"),
            flag("always"),
        ];
        page.put("button", id, &props);
    });
    let can_share = !tab.is_ours() && !address::is_blank(&tab.url);
    let back = "sf:chevron.left fd:go-previous";
    let forward = "sf:chevron.right fd:go-next";
    vec![
        button("back", back, "Back", !tab.can_back),
        space(0),
        button("forward", forward, "Forward", !tab.can_forward),
        space(1),
        share::button(&format!("do-share-{n}"), can_share),
        space(2),
        tabs,
        space(3),
    ]
}

/// What a finger from an edge is put on, where there is something to go to. It is in front of the page, which would
/// scroll otherwise.
pub fn edges(n: u64, tab: &Tab) -> Vec<Part> {
    let edge = |name: &str, side: &str| {
        let class = format!("absolute {side} top-0 w-6 h-full pointer-events-auto");
        Part::new("view", format!("{name}-{n}"), |id, page| {
            let props: [Prop; 3] = [
                val("class", class),
                val("events", "pointerdown,pointermove,pointerup,pointercancel"),
                val("touch-action", "none"),
            ];
            page.put("view", id, &props);
        })
    };
    let back = tab.can_back.then(|| edge("edge", "left-0"));
    let forward = tab.can_forward.then(|| edge("edge-end", "right-0"));
    back.into_iter().chain(forward).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::swipe::Side;

    #[test]
    fn the_bar_gets_smaller() {
        let mut window = Window {
            is_phone: true,
            ..Window::default()
        };
        assert!(!window.has_scrolled(-20.0));
        assert!(window.has_scrolled(-20.0) && window.is_compact);
        // Only once it is clear that someone goes up again
        assert!(!window.has_scrolled(10.0));
        assert!(window.has_scrolled(30.0) && !window.is_compact);
        window.is_phone = false;
        assert!(!window.has_scrolled(-500.0));
    }

    #[test]
    fn what_a_finger_at_the_edge_does() {
        let now = Instant::now();
        let to = |x, y| Point { x, y };
        let mut finger = Finger::new(to(5.0, 100.0));
        assert!(finger.is_press() && !Side::Back.is_way(finger.moved));
        assert_eq!(finger.go(to(90.0, 120.0), now), to(85.0, 20.0));
        assert!(Side::Back.is_way(finger.moved) && !finger.is_press());
        finger.go(to(90.0, 300.0), now);
        assert!(!Side::Back.is_way(finger.moved));
    }

    #[test]
    fn edges_are_only_where_one_can_go() {
        let mut tab = Tab::new(1);
        assert!(edges(1, &tab).is_empty());
        tab.can_forward = true;
        let ids = |tab: &Tab| -> Vec<String> {
            edges(1, tab).iter().map(|p| p.id().to_owned()).collect()
        };
        assert_eq!(ids(&tab), ["edge-end-1"]);
        tab.can_back = true;
        assert_eq!(ids(&tab), ["edge-1", "edge-end-1"]);
    }
}
