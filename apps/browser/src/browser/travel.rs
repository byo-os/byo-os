//! Scrolling, and going back and forward with fingers.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::motion::{Point, Track};
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use super::Browser;
use crate::swipe::{Begun, Feel, Next, Side, Style, Swipe};
use crate::wire::Value;
use crate::{keys, phone, record};

impl Browser {
    /// A finger at an edge of a page on a phone, which goes back or forward in the history. One that is only pressed there
    /// is for the page.
    pub(super) fn edge_event(
        &mut self,
        n: u64,
        side: Side,
        kind: &str,
        props: &[Prop],
    ) -> Vec<Prop> {
        let now = Instant::now();
        let seat = get(props, "seat").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let at = Point {
            x: at("x"),
            y: at("y"),
        };
        let mut answer = vec![val("handled", "true")];
        let Some(window) = self.window(n) else {
            return answer;
        };
        let (t, width) = (window.active, window.space.0);
        if kind == "pointerdown" {
            window.edge = Some(phone::Finger::new(at));
            answer.push(flag("capture"));
            return answer;
        }
        let Some(finger) = &mut window.edge else {
            return answer;
        };
        let by = match kind {
            "pointercancel" => Point::default(),
            _ => finger.go(at, now),
        };
        if finger.is_swiping {
            self.swipe_by(t, by, now);
        } else if kind != "pointercancel" && side.is_way(finger.moved) {
            finger.is_swiping = true;
            let (moved, track) = (finger.moved, std::mem::take(&mut finger.track));
            self.begin_swipe(t, side, at.y, moved, track);
        }
        if kind == "pointermove" {
            return answer;
        }
        let Some(finger) = self.window(n).and_then(|w| w.edge.take()) else {
            return answer;
        };
        if finger.is_swiping {
            self.let_go(t, now, kind == "pointerup", seat);
        } else if kind == "pointerup" && finger.is_press() {
            // Where that is on the page
            let start = match side {
                Side::Back => 0.0,
                Side::Forward => width - phone::EDGE,
            };
            let others = props.iter().filter(|p| p.key() != "x").cloned();
            let mut props: Vec<Prop> = others.collect();
            props.push(val("x", (at.x + start).to_string()));
            for kind in ["pointerdown", "pointerup"] {
                self.page_event(t, kind, &props);
            }
        }
        answer
    }

    /// The engine hears of something that scrolls. Returns what it will call its answer.
    pub(super) fn turn_wheel(&mut self, t: u64, props: &[Prop], is_elastic: bool) -> u64 {
        let ratio = self.ratio(t);
        let id = self.id();
        self.view(
            t,
            "view_enqueue_mouse_event",
            record! { input_id: id, event: keys::wheel(props, ratio, is_elastic) },
        );
        id
    }

    /// Something scrolls in a page, unless fingers go to another one. The page gets the first step to the side, and says
    /// whether it can do anything with it. Returns whether the content may move.
    pub(super) fn scroll(&mut self, t: u64, props: &[Prop]) -> bool {
        let now = Instant::now();
        let seat = get(props, "seat").unwrap_or_default();
        let is_elastic = !self.look.theme.has_hard_ends();
        let by = |name| number(props, name).unwrap_or(0.0);
        let by = Point {
            x: by("delta-x"),
            y: by("delta-y"),
        };
        let Some(tab) = self.tabs.get(&t) else {
            return false;
        };
        // On a phone, a finger has to come from the edge, as pages there have a lot that moves to the side.
        let is_phone = self.at(tab.window).is_some_and(|w| w.is_phone);
        let may = tab.view.is_some()
            && tab.asks.is_empty()
            && !(is_phone && get(props, "pointer-type") == Some("touch"));
        let Some(tab) = self.tabs.get_mut(&t) else {
            return false;
        };
        let feel = std::mem::take(&mut tab.feel);
        match (get(props, "phase"), feel) {
            (Some("move"), Feel::Swipe) => {
                tab.feel = Feel::Swipe;
                self.swipe_by(t, by, now);
                return false;
            }
            (Some("end" | "momentum"), Feel::Swipe) => {
                tab.feel = Feel::Over;
                self.let_go(t, now, true, seat);
                return false;
            }
            (Some("end" | "momentum"), Feel::Over) => {
                tab.feel = Feel::Over;
                return false;
            }
            (Some("move"), Feel::Page) => tab.feel = Feel::Page,
            // They are only put there.
            (Some("move"), feel) if by == Point::default() => tab.feel = feel,
            (Some(phase), Feel::Asked(mut begun)) if begun.over.is_none() || phase != "move" => {
                match phase {
                    "move" => begun.add(by, now),
                    _ => begun.over = begun.over.or(Some(now)),
                }
                tab.feel = Feel::Asked(begun);
            }
            (Some("move"), feel) if may => {
                let mut begun = match feel {
                    Feel::Unsure(begun) => begun,
                    _ => Begun::new(props),
                };
                begun.add(by, now);
                match begun.is_sideways() {
                    None => tab.feel = Feel::Unsure(begun),
                    Some(false) => {
                        tab.feel = Feel::Page;
                        self.pass_on(t, &begun.step(), is_elastic);
                    }
                    Some(true) => {
                        tab.fingers.is_news(props, true);
                        // It only answers to fingers, even if nothing goes further than its ends.
                        begun.input = self.turn_wheel(t, &begun.step(), true);
                        if !is_elastic {
                            self.turn_wheel(t, &begun.end(), true);
                        }
                        if let Some(tab) = self.tabs.get_mut(&t) {
                            tab.feel = Feel::Asked(begun);
                        }
                    }
                }
                return true;
            }
            // That was all.
            (Some("end" | "momentum"), Feel::Unsure(begun)) => {
                self.pass_on(t, &begun.step(), is_elastic)
            }
            _ => {}
        }
        self.pass_on(t, props, is_elastic);
        true
    }

    pub(super) fn pass_on(&mut self, t: u64, props: &[Prop], is_elastic: bool) {
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        if tab.fingers.is_news(props, is_elastic) {
            self.turn_wheel(t, props, is_elastic);
        }
    }

    /// The answer to a step. If the page `is_free`, nothing in it could go to that side, and it doesn't want it for
    /// itself either.
    pub(super) fn page_has_scrolled(&mut self, t: u64, input: u64, is_free: bool) {
        let is_elastic = !self.look.theme.has_hard_ends();
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let begun = match std::mem::take(&mut tab.feel) {
            Feel::Asked(begun) if begun.input == input => begun,
            other => {
                tab.feel = other;
                return;
            }
        };
        tab.feel = match (is_free, begun.over) {
            (true, None) => Feel::Swipe,
            (true, Some(_)) => Feel::Over,
            (false, None) => Feel::Page,
            (false, Some(_)) => Feel::Nothing,
        };
        if !is_free {
            return;
        }
        if is_elastic && begun.over.is_none() {
            self.turn_wheel(t, &begun.end(), true);
        }
        let (side, y, seat) = (begun.side(), begun.y(), begun.seat());
        self.begin_swipe(t, side, y, begun.moved, begun.track);
        if let Some(over) = begun.over {
            self.let_go(t, over, true, &seat);
        }
    }

    pub(super) fn begin_swipe(&mut self, t: u64, side: Side, y: f64, moved: Point, track: Track) {
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        match tab.swipe.as_ref().map(Swipe::is_going) {
            // The last one isn't done yet.
            Some(true) => return,
            Some(false) => self.end_swipe(t),
            None => {}
        }
        let Some(tab) = self.tabs.get(&t) else {
            return;
        };
        let can = match side {
            Side::Back => tab.can_back,
            Side::Forward => tab.can_forward,
        };
        let can = can && tab.asks.is_empty();
        let space = tab.space.or_else(|| {
            let window = self.at(tab.window)?;
            Some((window.space, window.ratio))
        });
        let width = space.map_or(0.0, |(space, _)| space.0);
        // Nothing can move that isn't there.
        let style = match tab.has_picture {
            true => self.swipes,
            false => Style::Arrow,
        };
        let step = match can && style == Style::Page {
            true => self.step_at(t, side.delta()),
            false => None,
        };
        let Some(tab) = self.tabs.get_mut(&t) else {
            return;
        };
        let (shot, icon) = step.map_or((None, None), |step| tab.past.find(step));
        let mut swipe = Swipe::new(side, style, can, (width, y)).with(moved, track);
        if let Some(icon) = icon.filter(|_| shot.is_none()) {
            swipe.icon = Some(self.out.lock().upload(&icon));
        }
        let mut page = Page::new(());
        swipe.begin(t, shot.as_deref(), &mut page);
        page.send(&self.out);
        tab.swipe = Some(swipe);
    }

    pub(super) fn swipe_by(&mut self, t: u64, by: Point, now: Instant) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        let Some(swipe) = swipe.filter(|swipe| swipe.is_held()) else {
            return;
        };
        swipe.add(by, now);
        self.draw_swipe(t);
    }

    pub(super) fn draw_swipe(&self, t: u64) {
        if let Some(swipe) = self.tabs.get(&t).and_then(|tab| tab.swipe.as_ref()) {
            let is_calm = self.look.theme.is_calm();
            self.page(|page| swipe.draw(t, is_calm, page));
        }
    }

    /// The fingers are gone.
    pub(super) fn let_go(&mut self, t: u64, now: Instant, is_meant: bool, seat: &str) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        let Some(swipe) = swipe.filter(|swipe| swipe.is_held()) else {
            return;
        };
        let action = swipe.side.action();
        let goes = swipe.let_go(now, is_meant);
        self.draw_swipe(t);
        if goes {
            self.act_on(t, action, seat);
        }
    }

    /// The page stays, after all.
    pub(super) fn swipe_back(&mut self, t: u64) {
        let swipe = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.as_mut());
        if let Some(swipe) = swipe.filter(|swipe| swipe.is_going()) {
            swipe.come_back(Instant::now());
            self.draw_swipe(t);
        }
    }

    pub(super) fn end_swipe(&mut self, t: u64) {
        let Some(mut swipe) = self.tabs.get_mut(&t).and_then(|tab| tab.swipe.take()) else {
            return;
        };
        if swipe.has_frame {
            self.show_frame(t, None);
        }
        self.page(|page| swipe.end(t, page));
        if let Some(icon) = swipe.icon.take() {
            self.out.lock().forget(icon);
        }
    }

    /// Returns when there is something to do again.
    pub fn go_on_swiping(&mut self, now: Instant) -> Option<Duration> {
        let swiped = self.tabs.iter().filter(|(_, tab)| tab.swipe.is_some());
        for t in swiped.map(|(t, _)| *t).collect::<Vec<_>>() {
            let Some(tab) = self.tabs.get_mut(&t) else {
                continue;
            };
            let is_loading = tab.is_loading;
            match tab.swipe.as_mut().map(|swipe| swipe.next(now, is_loading)) {
                Some(Next::End) => self.end_swipe(t),
                Some(Next::ComeBack) => self.swipe_back(t),
                _ => {}
            }
        }
        let swipes = self.tabs.values().filter_map(|tab| tab.swipe.as_ref());
        swipes.filter_map(|swipe| swipe.wait(now)).min()
    }

    /// Which page of the history is that far from the one that is shown, as the engine counts
    pub(super) fn step_at(&self, t: u64, delta: i32) -> Option<i32> {
        let view = self.tabs.get(&t)?.view?;
        let engine = self.engine.as_ref()?;
        let answer = engine.ask(
            "view_history_step_at_delta",
            record! { view_id: view, delta: delta },
        )?;
        match answer.get("step") {
            Value::Optional(Some(step)) => Some(step.number() as i32),
            _ => None,
        }
    }

    pub(super) fn learn_step(&mut self, t: u64) {
        let step = self.step_at(t, 0);
        if let Some(tab) = self.tabs.get_mut(&t) {
            tab.past.is_at(step);
        }
    }
}
