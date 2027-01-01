//! The panel with colors that an app has, whichever of its colors it is about. It stays open while people work in the
//! app, and always is where they have put it.

use std::any::Any;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::props::{get, has, number};

use crate::chooser::{Chooser, WIDTH};
use crate::cx::{Answer, Cx, Frame, Item, Owner, Step, Told};
use crate::windows;

/// Space around the chooser
pub const AROUND: f64 = 12.0;

/// The tabs are between the button to close it and its corner.
const BAR: f64 = 36.0;

/// How close to the window of the app and to the edges of the screen
const GAP: f64 = 10.0;

pub struct Panel {
    number: u64,
    /// The app that it is for
    client: String,
    owner: Option<Owner>,
    chooser: Chooser,
    frame: Frame,
    /// Its left and top, once it is open
    at: Option<(f64, f64)>,
    /// Where people have moved it to
    moved: Option<(f64, f64)>,
    height: Option<f64>,
    is_over: bool,
}

/// To the right of a window, or else to its left, or at the edge of the screen
fn beside([x, y, w, _]: [f64; 4], size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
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

impl Panel {
    pub fn new(number: u64, client: String) -> Self {
        Self {
            number,
            client,
            owner: None,
            // Another one is made with what people had last, as soon as it is needed.
            chooser: Chooser::new(number),
            frame: Frame::new("app-window", format!("p{number}{}", windows::PANEL)),
            at: None,
            moved: None,
            height: None,
            is_over: false,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    fn size(&self) -> (f64, f64) {
        let height = self.height.unwrap_or(self.chooser.height() + AROUND);
        (WIDTH + 2.0 * AROUND, BAR + height)
    }

    fn draw(&mut self, owner: &Owner, (x, y): (f64, f64), cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        let (width, height) = self.size();
        let mut props = vec![
            val("title", &*owner.title),
            val("app-id", "org.byo.ColorPicker"),
            val("width", format!("{width}")),
            val("height", format!("{height}")),
            val("x", format!("{x:.0}")),
            val("y", format!("{y:.0}")),
            val("decorations", "overlay"),
            val("bar-height", format!("{BAR}")),
            val("buttons", "close"),
            flag("fixed"),
            flag("fit-height"),
            flag("unlisted"),
        ];
        props.extend(owner.window.as_deref().map(|w| val("parent", w)));
        let tabs = self.chooser.tabs();
        let parts = self.chooser.body(cx);
        let body = Part::new("view", self.id("body"), |id, page| {
            let class =
                "w-full h-full flex-col rounded-concentric overflow-clip skin-window-content";
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                // Without tabs, it is only there for the buttons of the window, if those are on top of it.
                let height = match tabs {
                    Some(_) => format!("h-[{BAR}px]"),
                    None => "h-safe-top".to_owned(),
                };
                let class = format!(
                    "w-full {height} shrink-0 flex-row items-center justify-end px-safe-top-or-2"
                );
                page.view(&format!("{id}-bar"), &class, |page| {
                    tabs.into_iter().for_each(|tabs| tabs.draw(page));
                });
                column(page, &self.id("column"), "", parts);
            });
        });
        (props, vec![body])
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (Some(owner), Some(at)) = (self.owner.clone(), self.at) else {
            return;
        };
        let (props, parts) = self.draw(&owner, at, cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.chooser.sent(cx);
    }

    /// Come up where it was the last time, or next to the window.
    fn open(&mut self, cx: &mut Cx) {
        let (width, height) = self.size();
        let is_seen = |(x, y): &(f64, f64)| {
            *x > 40.0 - width && *x < cx.screen.0 - 40.0 && *y >= 0.0 && *y < cx.screen.1 - 40.0
        };
        if let Some(at) = cx.saved.place.filter(is_seen) {
            return self.open_at(at, cx);
        }
        let window = self.owner.as_ref().and_then(|o| o.window.as_deref());
        match window.and_then(|w| cx.windows.view(w)) {
            Some(view) => cx.ask("measure", &view, &[], (self.number, "window")),
            None => {
                let edge = [cx.screen.0, 48.0, 0.0, 0.0];
                self.open_at(beside(edge, (width, height), cx.screen), cx);
            }
        }
    }

    fn open_at(&mut self, at: (f64, f64), cx: &mut Cx) {
        self.at = Some(at);
        self.redraw(cx);
    }

    /// Remember where it was moved to.
    fn save(&mut self, cx: &mut Cx) {
        if let Some(moved) = self.moved.take().filter(|m| cx.saved.place != Some(*m)) {
            cx.saved.place = Some(moved);
            cx.saved.store();
        }
    }

    fn close(&mut self, cx: &mut Cx) {
        self.save(cx);
        self.chooser.end(cx);
        if self.at.take().is_some() {
            let id = self.id(&windows::PANEL[1..]);
            cx.page(|page| page.remove("app-window", &id));
        }
        cx.have_panels.remove(&self.client);
        self.owner = None;
        self.is_over = true;
    }

    /// Someone has closed it, not the app.
    fn dismiss(&self, cx: &mut Cx) {
        if let Some(owner) = &self.owner {
            cx.disown(owner.number);
            if owner.is_dialog {
                cx.emit("close", &owner.object, &[]);
            }
        }
    }

    fn tell(&self, told: Told, cx: &mut Cx) {
        let Some(owner) = self.owner.as_ref().filter(|_| told != Told::Nothing) else {
            return;
        };
        let tone = self.chooser.tone;
        cx.groups.insert(owner.group.clone(), tone);
        cx.steps.push(Step {
            from: self.number,
            group: owner.group.clone(),
            tone,
            told,
            owner: Some(owner.number),
        });
    }
}

/// What is below the bar or the tabs. It says how high it really is, as texts can be larger.
pub fn column(page: &mut Page, id: &str, class: &str, parts: Vec<Part>) {
    let class = format!("w-full flex-col shrink-0 gap-2 px-[{AROUND}px] pb-[{AROUND}px] {class}");
    let props = [val("class", class), val("events", "resize")];
    page.put_with("view", id, &props, |page| {
        parts.into_iter().for_each(|part| part.draw(page));
    });
}

impl Item for Panel {
    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    /// No app makes it, so nobody asks.
    fn expand(&mut self, _: &[Prop], _: &mut Cx) -> Vec<u8> {
        Vec::new()
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.chooser.begin(cx);
    }

    fn owner_changed(&mut self, cx: &mut Cx) {
        if self.is_over {
            return;
        }
        let Some(owner) = cx.panels.get(&self.client).cloned() else {
            return self.close(cx);
        };
        if self.owner.as_ref() == Some(&owner) {
            return;
        }
        let is_first = self.owner.is_none();
        self.chooser.has_alpha = owner.has_alpha;
        if self.owner.as_ref().is_none_or(|o| o.number != owner.number)
            && let Some(tone) = cx.groups.get(&owner.group)
        {
            self.chooser.start_with(*tone);
        }
        self.owner = Some(owner);
        match is_first {
            true => self.open(cx),
            false => self.redraw(cx),
        }
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        match (part, kind) {
            ("board", "close") => self.dismiss(cx),
            ("body", "keydown") if key == "Escape" => self.dismiss(cx),
            ("board", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("body"), seat));
            }
            ("board", "configure") => {
                let place = number(props, "x").zip(number(props, "y"));
                if let Some((x, y)) = place.filter(|p| Some(*p) != self.at) {
                    self.moved = Some((x.round(), y.round()));
                }
                if !has(props, "active") {
                    self.save(cx);
                }
            }
            ("column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if height.is_some() && height != self.height {
                    self.height = height;
                    self.redraw(cx);
                }
            }
            ("board" | "body", _) => return Answer::No,
            _ => {
                let (answer, told) = self.chooser.event(kind, part, props, cx);
                if answer != Answer::No {
                    self.redraw(cx);
                }
                self.tell(told, cx);
                return answer;
            }
        }
        Answer::Yes
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if self.owner.as_ref().is_some_and(|o| o.group == step.group) {
            self.chooser.set(step.tone);
            self.redraw(cx);
        }
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        if tag == "window" {
            let of = |name| number(props, name);
            let place = of("x").zip(of("y")).zip(of("width").zip(of("height")));
            let window = match place {
                Some(((x, y), (w, h))) => [x, y, w, h],
                None => [cx.screen.0, 48.0, 0.0, 0.0],
            };
            if !self.is_over && self.at.is_none() {
                self.open_at(beside(window, self.size(), cx.screen), cx);
            }
            return;
        }
        let told = self.chooser.answered(tag, props, cx);
        self.redraw(cx);
        self.tell(told, cx);
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        self.chooser.done(done, cx);
        self.redraw(cx);
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn is_over(&self) -> bool {
        self.is_over
    }

    fn end(&mut self, _: &mut Cx) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_to_the_window() {
        let (size, screen) = ((256.0, 360.0), (1000.0, 800.0));
        let beside = |window| beside(window, size, screen);
        assert_eq!(beside([100.0, 50.0, 400.0, 300.0]), (510.0, 50.0));
        assert_eq!(beside([500.0, 700.0, 400.0, 90.0]), (234.0, 430.0));
        assert_eq!(beside([0.0, 0.0, 1000.0, 800.0]), (734.0, 10.0));
    }
}
