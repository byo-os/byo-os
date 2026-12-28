//! The app that is in front on a phone, which the dock of a monitor next to it has at its end. Choosing it brings that window
//! over. See `services/DEVICES.md`.

use byo::Prop;
use byo_kit::bar;
use byo_kit::out::val;
use byo_kit::page::{Page, cut};
use byo_kit::props::get;

use crate::{Launcher, Object, draw, is, text};

/// Its view, also in the taskbar
pub const VIEW: &str = "handoff";

/// The small phone at the corner of its icon
const SIGN: &str = "sf:iphone fd:phone";

impl Launcher {
    /// The `window-info` of what is in front there, if this isn't the phone itself
    pub fn handoff(&self) -> Option<&Object> {
        if !self.role.is_apart || self.role.is_phone {
            return None;
        }
        let mut windows = self.tree.objects_of_type("window-info");
        windows.retain(|w| is(w, "front") && !is(w, "minimized") && !self.is_ours(w));
        let order = |w: &&Object| text(w, "order").parse::<i64>().unwrap_or(0);
        // Its dialogs come along.
        let front = bar::owner(&self.tree, windows.into_iter().max_by_key(order)?);
        (!is(front, "unlisted")).then_some(front)
    }

    pub fn handoff_name(&self) -> Option<String> {
        let window = self.handoff()?;
        let name = self.app_of(window).map_or("", |a| text(a, "name"));
        let all = [name, text(window, "title"), text(window, "app-id")];
        let name = cut(all.into_iter().find(|n| !n.is_empty())?, 22);
        Some(format!("{name} — From Phone"))
    }

    /// Its icon, with the sign. `size` is that of the icon in pixels.
    pub fn draw_handoff(&self, id: &str, size: f64, round: &str, page: &mut Page) {
        let window = self.handoff();
        let app = window.and_then(|w| self.app_of(w));
        let with_icon = |o: &&Object| !text(o, "icon").is_empty();
        let pictured = app.filter(with_icon).or(window.filter(with_icon));
        // Whole pixels, and large enough to see what it is
        let sign = if size > 32.0 { 24 } else { 15 };
        let class = format!("relative shrink-0 w-[{size}px] h-[{size}px]");
        page.view(&format!("{id}-box"), &class, |page| {
            let class = format!("w-[{size}px] h-[{size}px] {round}");
            draw::icon(&format!("{id}-icon"), pictured, &class, page);
            let class = format!("absolute right-[-7px] bottom-[-3px] w-[{sign}px] h-[{sign}px]");
            let props = [
                val("name", SIGN),
                val("size", sign.to_string()),
                val("class", class),
            ];
            page.put("icon", &format!("{id}-phone"), &props);
        });
    }

    /// Bring a window here from another device.
    pub fn bring_here(&self, window: &str, seat: Option<&str>) {
        let Some(to) = self.place.on.id() else {
            return;
        };
        let mut props: Vec<Prop> = vec![val("to", to)];
        props.extend(seat.map(|s| val("seat", s)));
        self.out.batch(|em| em.message("to-screen", window, &props));
    }

    pub fn use_handoff(&mut self, seat: Option<&str>) {
        self.open(false, seat);
        self.is_handoff_hovered = false;
        if let Some(window) = self.handoff().map(|w| text(w, "window").to_owned()) {
            self.bring_here(&window, seat);
        }
    }

    /// Returns whether it was about that.
    pub fn handoff_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        if view != VIEW {
            return false;
        }
        match kind {
            "click" if get(props, "button").unwrap_or("0") == "0" => {
                self.use_handoff(get(props, "seat"));
            }
            "pointerenter" | "pointerleave" => self.is_handoff_hovered = kind == "pointerenter",
            _ => {}
        }
        true
    }
}
