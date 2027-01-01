//! What is different with little space, as on a phone: the places at the side are a page of their own, and a finger from
//! the left edge goes back to the folder before.

use byo::Prop;
use byo_kit::device;
use byo_kit::mirror;
use byo_kit::out::{flag, val};
use byo_kit::props::get;

use crate::folder::Folders;
use crate::page::Page;
use crate::view::{Told, View};

/// There isn't space for the places next to the files if all is narrower than this.
const NARROW: f64 = 480.0;
/// Where a finger has to start on a phone to go back, as in a `navigation-view`
const EDGE: f64 = 24.0;
/// How far it has to go before this isn't something else
const CLEAR: f64 = 12.0;
/// How far it has to go to go back
const FAR: f64 = 72.0;

/// How much space a view has, and what one sees of it if that isn't enough for everything
#[derive(Default)]
pub struct Space {
    width: f64,
    /// It is on a phone, as the orchestrator says with `?expand`, or the window that a dialog has.
    is_phone: bool,
    /// The places are there instead of the files.
    has_places: bool,
    swipe: Option<Swipe>,
}

struct Swipe {
    pointer: String,
    from: (f64, f64),
    at: (f64, f64),
    /// It is one, and nobody else gets the finger any more.
    is_held: bool,
}

impl Swipe {
    fn moved(&self) -> (f64, f64) {
        (self.at.0 - self.from.0, self.at.1 - self.from.1)
    }
}

impl View {
    pub(crate) fn is_phone(&self) -> bool {
        self.space.is_phone
    }

    /// `props` say where it is now. Returns whether that is something new. All of it has to be drawn again then, or
    /// [`Self::fit`] does what is needed.
    pub(crate) fn place(&mut self, props: &[Prop]) -> bool {
        let is_phone = device::says_phone(props);
        if std::mem::replace(&mut self.space.is_phone, is_phone) == is_phone {
            return false;
        }
        self.space.has_places = false;
        self.space.swipe = None;
        if is_phone {
            // How wide it was on a monitor says nothing here.
            self.space.width = 0.0;
        }
        true
    }

    pub(crate) fn is_narrow(&self) -> bool {
        match self.space.width > 0.0 {
            true => self.space.width < NARROW,
            false => self.is_phone(),
        }
    }

    /// What there is to see: `panes` of the `navigation-view`, and whether one gets from the files to the places with a
    /// finger. With a folder before this one, a finger goes there.
    pub(crate) fn pane_props(&self) -> Vec<Prop> {
        if !self.is_narrow() {
            return vec![val("panes", "both")];
        }
        let panes = match self.space.has_places {
            true => "sidebar",
            false => "content",
        };
        let can_go = self.past.is_empty().to_string();
        vec![val("panes", panes), val("can-go-back", can_go)]
    }

    /// What the files are in hears of fingers before the lists in it do.
    pub(crate) fn main_events(&self) -> Option<Prop> {
        let is_on = self.is_phone() && self.is_narrow() && !self.past.is_empty();
        let events =
            "pointerdown capture, pointermove capture, pointerup capture, pointercancel capture";
        is_on.then(|| val("events", events))
    }

    /// Say what there is to see now.
    pub(crate) fn show_panes(&self, page: &mut Page) {
        let mut props = self.pane_props();
        if !self.is_narrow() {
            props.push(Prop::remove("can-go-back"));
        }
        page.patch("navigation-view", &format!("{}-nav", self.prefix), &props);
        let main = format!("{}-main", self.prefix);
        let events = self.main_events();
        page.patch("view", &main, &[events.unwrap_or(Prop::remove("events"))]);
    }

    /// The button at the start of the bar. With enough space, it works without us.
    pub(crate) fn side_props(&self) -> Vec<Prop> {
        let name = val("name", "sidebar");
        match self.is_narrow() {
            true => vec![name, flag("always")],
            false => vec![name, val("toggles", format!("{}-nav", self.prefix))],
        }
    }

    /// Show the places, or the files again.
    pub(crate) fn show_places(&mut self, is_on: bool, page: &mut Page) {
        if std::mem::replace(&mut self.space.has_places, is_on) != is_on && self.is_narrow() {
            self.show_panes(page);
        }
    }

    /// The files are what people want to see next.
    pub(crate) fn leave_places(&mut self) {
        self.space.has_places = false;
    }

    pub(crate) fn toggle_places(&mut self, page: &mut Page) {
        self.show_places(!self.space.has_places, page);
    }

    pub(crate) fn resized(&mut self, props: &[Prop], page: &mut Page) {
        let was_narrow = self.is_narrow();
        let width = get(props, "width").and_then(|w| w.parse().ok());
        self.space.width = width.unwrap_or(0.0);
        if was_narrow != self.is_narrow() {
            self.fit(page);
        }
    }

    /// There is another amount of space, or it is on another device.
    pub(crate) fn fit(&mut self, page: &mut Page) {
        self.space.has_places = false;
        if !self.settings.is_browser {
            return;
        }
        self.show_panes(page);
        self.redraw_bar(page);
        if self.panel.is_some() {
            self.redraw_panel(page);
        }
    }

    /// A finger on the files. Returns whether nobody else should hear of it.
    pub(crate) fn finger(
        &mut self,
        kind: &str,
        props: &[Prop],
        seat: &str,
        folders: &mut Folders,
        page: &mut Page,
        told: &mut Vec<Told>,
    ) -> bool {
        let number = |name| get(props, name)?.parse::<f64>().ok();
        let at = (
            mirror::across(props).unwrap_or(0.0),
            number("client-y").unwrap_or(0.0),
        );
        let pointer = get(props, "pointer-id").unwrap_or_default();
        if kind == "pointerdown" {
            let is_first = matches!(get(props, "button"), None | Some("0"));
            let is_at_edge = is_first && device::from_edge(props).unwrap_or(0.0) < EDGE;
            self.space.swipe = is_at_edge.then(|| Swipe {
                pointer: pointer.to_owned(),
                from: at,
                at,
                is_held: false,
            });
            return false;
        }
        let swipe = self.space.swipe.as_mut();
        let Some(swipe) = swipe.filter(|s| s.pointer == pointer) else {
            return false;
        };
        let main = format!("{}-main", self.prefix);
        if kind == "pointermove" {
            swipe.at = at;
            let (x, y) = swipe.moved();
            if !swipe.is_held {
                if y.abs() > CLEAR && y.abs() > x {
                    // It is about what is in the list.
                    self.space.swipe = None;
                    return false;
                }
                if x < CLEAR {
                    return false;
                }
                swipe.is_held = true;
                let pointer = [val("pointer-id", pointer)];
                page.message("capture", &main, &pointer);
            }
            self.draw_sign(page);
            return true;
        }
        let is_held = swipe.is_held;
        let is_enough = swipe.moved().0 >= FAR && kind == "pointerup";
        self.space.swipe = None;
        if is_held {
            page.remove("view", &format!("{main}-back"));
        }
        if is_held && is_enough {
            told.extend(self.change(seat, folders, page, Self::back));
        }
        is_held
    }

    /// An arrow that comes out of the edge
    fn draw_sign(&self, page: &mut Page) {
        let Some(swipe) = &self.space.swipe else {
            return;
        };
        let x = swipe.moved().0;
        let look = if x >= FAR {
            "opacity-100"
        } else {
            "opacity-50"
        };
        let class = format!(
            "absolute top-1/2 w-11 h-11 rounded-full bg-raised border border-line shadow-md flex-row \
             items-center justify-center pointer-events-none {look}"
        );
        let main = format!("{}-main", self.prefix);
        let start = x.clamp(0.0, FAR) - 52.0;
        let props = [val("class", class), val("start", format!("{start:.0}"))];
        page.patch_with("view", &main, |page| {
            page.put_with("view", &format!("{main}-back"), &props, |page| {
                let icon = [
                    val("name", "sf:chevron.left fd:go-previous"),
                    val("size", "20"),
                ];
                page.put("icon", &format!("{main}-back-icon"), &icon);
            });
        });
    }
}
