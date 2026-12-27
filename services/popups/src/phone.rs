//! Menus on a phone. There is no space for a submenu next to its menu, so it takes the place of it, and a row at
//! its top goes back. Large menus come from below, as wide as the screen. See “On phones” in `POPUPS.md`.

use std::time::Instant;

use byo::Prop;
use byo_kit::motion::{self, Point, Track};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use crate::place::{self, Rect};
use crate::{Object, Popup, Popups, text};

/// A finger moves this far without anyone wanting that.
pub const STILL: f64 = 10.0;

/// A menu that is higher than this part of the screen is one from below.
const LARGE: f64 = 0.5;

/// How far a finger covers what is around it
const COVERED: f64 = 12.0;

/// Someone pulls a menu down that is at the bottom.
#[derive(Default)]
pub struct Pull {
    from: f64,
    /// How far it is from where it belongs
    pub by: f64,
    track: Track,
}

/// Where a menu is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: (f64, f64),
    pub is_sheet: bool,
}

/// Next to `anchor`, or at the bottom if it is large
pub fn spot(anchor: Rect, size: (f64, f64), screen: Rect) -> Spot {
    if size.1 > screen.h * LARGE {
        return Spot {
            at: (screen.x, screen.y + screen.h - size.1),
            is_sheet: true,
        };
    }
    // Only the menus of a finger have no size there, and that is on top of the first item.
    let anchor = match anchor.h > 0.0 {
        true => anchor,
        false => Rect {
            y: anchor.y - COVERED,
            h: 2.0 * COVERED,
            ..anchor
        },
    };
    Spot {
        at: place::below(anchor, size, screen),
        is_sheet: false,
    }
}

pub fn back_id(popup: u32, level: usize) -> String {
    format!("p{popup}-l{level}-back")
}

fn grip_id(popup: u32, level: usize) -> String {
    format!("p{popup}-l{level}-grip")
}

/// The bar at the top that one can pull a menu down with
pub fn draw_grip(page: &mut Page, popup: u32, level: usize) {
    let id = grip_id(popup, level);
    let props = [
        val(
            "class",
            "w-full h-6 shrink-0 flex-row items-center justify-center",
        ),
        val(
            "events",
            "pointerdown, pointermove, pointerup, pointercancel, lostpointercapture",
        ),
        // Pulling it doesn't scroll the menu.
        val("touch-action", "none"),
    ];
    page.put_with("view", &id, &props, |page| {
        let class = "w-9 h-1 rounded-full bg-fg-faint pointer-events-none";
        page.view(&format!("{id}-bar"), class, |_| ());
    });
}

/// The row that goes back to the menu that a submenu is from
pub fn draw_back(page: &mut Page, popup: u32, level: usize, menu: Option<&Object>) {
    let id = back_id(popup, level);
    let props = [
        val(
            "class",
            "flex-row items-center h-item px-item gap-group shrink-0 skin-menu-item",
        ),
        val("events", "click, pointerdown"),
        val("aria-label", "Back"),
    ];
    page.put_with("view", &id, &props, |page| {
        let props = [
            val("name", "sf:chevron.left fd:go-previous"),
            val("size", "16"),
            val("class", "w-4 h-4 shrink-0"),
        ];
        page.put("icon", &format!("{id}-i"), &props);
        let label = menu.map_or("", |m| text(m, "label"));
        let class = "text-sm font-semibold truncate skin-menu-item-label";
        page.text(&format!("{id}-t"), label, class);
    });
    page.view(
        &format!("{id}-line"),
        "shrink-0 skin-menu-separator",
        |_| (),
    );
}

impl Popups {
    pub fn is_phone(&self) -> bool {
        let all = self.tree.objects_of_type("appearance");
        all.iter().any(|a| text(a, "device") == "phone")
    }

    /// Whether only its last menu is seen. Those that stay are for desktops.
    pub fn is_stacked(&self, popup: &Popup) -> bool {
        !popup.stays && self.is_phone()
    }

    /// Where one of its menus is on a phone, once that is known
    pub fn spot_of(&self, popup: &Popup, level: usize) -> Option<Spot> {
        // They take the place of each other.
        let anchor = popup.levels.first()?.anchor?;
        let size = popup.levels.get(level)?.size?;
        let mut spot = spot(anchor, size, self.screen_of(anchor));
        spot.at.1 += popup.pull.as_ref().map_or(0.0, |p| p.by);
        Some(spot)
    }

    /// Something that only phones have was used. Returns `false` if this isn't about one.
    pub fn phone_event(
        &mut self,
        (number_of, view): (u32, &str),
        kind: &str,
        props: &[Prop],
        now: Instant,
    ) -> bool {
        let part = view.rsplit('-').next();
        let Some(popup) = self.popup(number_of) else {
            return false;
        };
        match (part, kind) {
            (Some("back"), "click") if popup.levels.len() > 1 => {
                popup.levels.pop();
                if let Some(last) = popup.levels.last_mut() {
                    last.current = None;
                }
            }
            (Some("grip"), "pointerdown") => {
                let mut pull = Pull {
                    from: number(props, "client-y").unwrap_or(0.0),
                    ..Pull::default()
                };
                pull.track.add(now, Point::default());
                popup.pull = Some(pull);
                let id = get(props, "pointer-id").map(|id| val("pointer-id", id));
                self.out
                    .batch(|em| em.message("capture", view, id.as_slice()));
            }
            (Some("grip"), "pointermove") => {
                if let (Some(pull), Some(y)) = (&mut popup.pull, number(props, "client-y")) {
                    let by = y - pull.from;
                    pull.track.add(now, Point { x: 0.0, y: by });
                    // It is as far up as it can be.
                    pull.by = by.max(0.0);
                }
            }
            (Some("grip"), "pointerup") => {
                let height = popup.levels.last().and_then(|l| l.size);
                let height = height.map_or(0.0, |s| s.1);
                let Some(pull) = popup.pull.take() else {
                    return true;
                };
                let lands = motion::lands(pull.by, pull.track.speed(now).y);
                if lands > 0.0 && motion::is_far(lands, height) {
                    self.close(number_of, "dismissed");
                }
            }
            (Some("grip"), _) => popup.pull = None,
            (Some("back"), _) => {}
            _ => return false,
        }
        true
    }
}
