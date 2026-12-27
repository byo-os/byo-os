//! What is different on a phone: the address and the buttons are at the bottom, where a thumb is, there is no bar with
//! tabs, and a finger from the left edge goes back in the history.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::share;

use crate::address;
use crate::browser::Window;
use crate::tab::Tab;

/// How far someone scrolls until the bar gets smaller, or is back
const FAR: f64 = 32.0;
/// How far a finger has to come from the edge to go back
const BACK: f64 = 72.0;
/// How far a finger moves by accident
const STILL: f64 = 8.0;

/// A finger that came from the left edge
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Swipe {
    from: (f64, f64),
    pub to: (f64, f64),
}

impl Swipe {
    pub fn new(at: (f64, f64)) -> Self {
        Self { from: at, to: at }
    }

    fn moved(&self) -> (f64, f64) {
        (self.to.0 - self.from.0, self.to.1 - self.from.1)
    }

    pub fn goes_back(&self) -> bool {
        let (x, y) = self.moved();
        x >= BACK && x > y.abs()
    }

    pub fn is_press(&self) -> bool {
        let (x, y) = self.moved();
        x.abs() <= STILL && y.abs() <= STILL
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

/// What a finger from the left edge is put on, and an arrow that follows it. It is in front of the page, which would
/// scroll otherwise.
pub fn edge(n: u64, window: &Window) -> Vec<Part> {
    let mut parts = vec![Part::new("view", format!("edge-{n}"), |id, page| {
        let props: [Prop; 3] = [
            val(
                "class",
                "absolute left-0 top-0 w-6 h-full pointer-events-auto",
            ),
            val("events", "pointerdown,pointermove,pointerup,pointercancel"),
            val("touch-action", "none"),
        ];
        page.put("view", id, &props);
    })];
    let swipe = window.swipe.filter(|s| s.moved().0 > STILL);
    parts.extend(swipe.map(|swipe| {
        Part::new("view", format!("edge-sign-{n}"), |id, page| {
            let look = match swipe.goes_back() {
                true => "opacity-100",
                false => "opacity-50",
            };
            let class = format!(
                "absolute w-11 h-11 rounded-full bg-raised border border-line shadow-md \
                 flex-row items-center justify-center pointer-events-none {look}"
            );
            // It comes out of the edge, and stays below the finger.
            let props = [
                val("class", class),
                val("left", format!("{:.0}", swipe.moved().0.min(BACK) - 52.0)),
                val("top", format!("{:.0}", (swipe.to.1 - 22.0).max(0.0))),
            ];
            page.put_with("view", id, &props, |page| {
                let icon = [
                    val("name", "sf:chevron.left fd:go-previous"),
                    val("size", "20"),
                ];
                page.put("icon", &format!("edge-icon-{n}"), &icon);
            });
        })
    }));
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut swipe = Swipe::new((5.0, 100.0));
        assert!(swipe.is_press() && !swipe.goes_back());
        swipe.to = (90.0, 120.0);
        assert!(swipe.goes_back() && !swipe.is_press());
        swipe.to = (90.0, 300.0);
        assert!(!swipe.goes_back());
    }
}
