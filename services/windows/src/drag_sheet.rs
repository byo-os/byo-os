//! Pulling a sheet down on a phone, to close it, or up to its full height: by the grip at its top, by whatever in it does
//! nothing else with a finger, or by a list that is at its top and is pulled further. Where the finger would have come
//! to rest says what becomes of it. If the app doesn't close it then, it comes back.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::motion::{SOFT, Track, is_far, lands, rubber};
use byo_kit::out::val;

use crate::phone::OnPhone;
use crate::window::{Point, Window};
use crate::{Daemon, number, point, prop};

/// How far a finger moves in what is in a sheet until it pulls that. A list that scrolls decides a bit earlier.
const STARTS: f64 = 12.0;
/// How far a sheet gives way that is as high as it can be, or that can't be closed
const GIVES: f64 = 40.0;
/// How long an app has to close it before it comes back
const WAITS: Duration = Duration::from_millis(700);
/// How long it takes to get where it belongs
const SETTLES: Duration = Duration::from_millis(600);
/// A list that says nothing for this long isn't touched any more.
const QUIET: Duration = Duration::from_millis(1000);

/// It has been let go, and is on its way.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glide {
    from: f64,
    pub speed: f64,
    since: Instant,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// The finger may still press something.
    Pending,
    Pulls,
    /// A list in it is pulled, and says how far.
    Scrolls,
}

/// Someone has a finger on a sheet.
#[derive(Debug)]
pub struct Pull {
    window: String,
    seat: String,
    state: State,
    /// Where the finger was, and where the sheet was
    from: Point,
    start: f64,
    /// Where the finger wants it
    to: f64,
    track: Track,
    heard: Instant,
}

impl OnPhone {
    /// How much lower a sheet is than if all of it could be seen, or will be soon
    pub fn y(&self) -> f64 {
        match self.held {
            Some(held) => held,
            None if self.closing.is_some() => self.place.height(),
            None => self.place.lower,
        }
    }

    /// The same as one sees it now
    fn y_now(&self, now: Instant) -> f64 {
        let to = self.y();
        let glide = self.glide.filter(|_| self.held.is_none());
        glide.map_or(to, |Glide { from, speed, since }| {
            to + SOFT.after(from - to, speed, now.saturating_duration_since(since))
        })
    }

    /// It is let go here, with this speed.
    fn let_go(&mut self, from: f64, speed: f64, now: Instant) {
        self.held = None;
        self.glide = Some(Glide {
            from,
            speed,
            since: now,
        });
    }
}

impl Window {
    /// Where a sheet is if a finger wants it to be at `to`
    fn gives(&self, on: &OnPhone, to: f64) -> f64 {
        let lowest = on.place.half;
        match to {
            _ if to < 0.0 => rubber(to, GIVES),
            _ if to > lowest && !self.can_be_left() => lowest + rubber(to - lowest, GIVES),
            _ => to,
        }
    }
}

/// What becomes of a sheet that would come to rest at `end`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Closes,
    Half,
    Full,
}

/// `half` is how much lower it is if it is only half as high, and `height` how high all of it is.
fn end_of(end: f64, half: f64, height: f64, can_close: bool) -> End {
    let beyond = end - half;
    if can_close && beyond > 0.0 && is_far(beyond, height - half) {
        return End::Closes;
    }
    match half > 0.0 && end > half / 2.0 {
        true => End::Half,
        false => End::Full,
    }
}

impl Daemon {
    /// The finger on a sheet, if there is one
    fn sheet_pull(&mut self) -> Option<&mut Pull> {
        self.stages.iter_mut().find_map(|stage| stage.pull.as_mut())
    }

    /// What someone does with a sheet. `None` if it is about something else.
    pub fn sheet_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let on = self.windows.get(id).and_then(|w| w.phone.as_ref());
        if !on.is_some_and(OnPhone::is_pulled) {
            return Ok(None);
        }
        let is_primary = prop(props, "button").is_none_or(|b| b == "0");
        let has_pull = self.sheet_pull().is_some_and(|p| p.window == id);
        match (kind, part) {
            (EventKind::PointerDown, "grip") if is_primary => {
                self.begin_pull(id, State::Pulls, props)?;
                Ok(Some(true))
            }
            (EventKind::PointerDown, "content" | "row") if is_primary => {
                // Nothing in it wanted that.
                self.begin_pull(id, State::Pending, props)?;
                Ok(Some(part == "row"))
            }
            (EventKind::PointerMove, "root") if has_pull => {
                self.follow_finger(point(props))?;
                Ok(Some(true))
            }
            (EventKind::PointerUp, "root") if has_pull => {
                self.release_pull(true)?;
                Ok(Some(true))
            }
            (EventKind::LostPointerCapture, "root") if has_pull => {
                self.release_pull(false)?;
                Ok(Some(true))
            }
            (EventKind::Scroll, "root" | "content") => self.scroll_sheet(id, props).map(Some),
            _ => Ok(None),
        }
    }

    fn begin_pull(&mut self, id: &str, state: State, props: &[Prop]) -> io::Result<()> {
        let now = Instant::now();
        // Such as with another finger
        self.release_pull(false)?;
        let on = self.windows.get(id).and_then(|w| w.phone.as_ref());
        let start = on.map_or(0.0, |on| on.y_now(now));
        let from = point(props);
        let Some(stage) = self.stage_of(id).map(|s| &mut self.stages[s]) else {
            return Ok(());
        };
        let mut track = Track::default();
        track.add(now, Point { x: 0.0, y: start });
        stage.pull = Some(Pull {
            window: id.to_owned(),
            seat: prop(props, "seat").unwrap_or_default().to_owned(),
            state,
            from,
            start,
            to: start,
            track,
            heard: now,
        });
        match state {
            State::Pending => Ok(()),
            State::Pulls => {
                self.hold_sheet(id, start);
                self.capture_sheet(id)
            }
            State::Scrolls => {
                self.hold_sheet(id, start);
                self.hear_scrolling(id, true)
            }
        }
    }

    fn capture_sheet(&mut self, id: &str) -> io::Result<()> {
        let root = format!("{}-root", self.windows[id].prefix);
        Emitter::new(&mut self.out).frame(|em| em.message("capture", &root, &[] as &[Prop]))
    }

    /// Have it be where a finger wants it.
    fn hold_sheet(&mut self, id: &str, to: f64) {
        let Some(window) = self.windows.get_mut(id) else {
            return;
        };
        let at = window.phone.as_ref().map(|on| window.gives(on, to));
        if let Some(on) = window.phone.as_mut() {
            (on.held, on.glide, on.closing) = (at, None, None);
        }
    }

    /// While a list pulls the sheet, we hear of what it scrolls first, also if it goes back up.
    fn hear_scrolling(&mut self, id: &str, hears: bool) -> io::Result<()> {
        let window = self.windows.get_mut(id);
        let Some(on) = window.and_then(|w| w.phone.as_mut()) else {
            return Ok(());
        };
        if std::mem::replace(&mut on.hears_scroll, hears) == hears {
            return Ok(());
        }
        self.write_position(id)
    }

    fn follow_finger(&mut self, at: Point) -> io::Result<()> {
        let now = Instant::now();
        let Some(pull) = self.sheet_pull() else {
            return Ok(());
        };
        let id = pull.window.clone();
        let (dx, dy) = (at.x - pull.from.x, at.y - pull.from.y);
        let mut begins = false;
        if pull.state == State::Pending {
            if dx.abs().max(dy.abs()) < STARTS {
                return Ok(());
            }
            if dx.abs() > dy.abs() {
                // That is about something else.
                self.forget_drag(&id);
                return Ok(());
            }
            // It goes on from where the finger is now.
            (pull.state, pull.from) = (State::Pulls, at);
            begins = true;
        }
        pull.to = pull.start + at.y - pull.from.y;
        pull.heard = now;
        let to = pull.to;
        pull.track.add(now, Point { x: 0.0, y: to });
        self.hold_sheet(&id, to);
        match begins {
            true => self.capture_sheet(&id),
            false => Ok(()),
        }
    }

    /// Something in a sheet was scrolled as far as it goes, or the sheet follows that already. Returns whether that was
    /// for the sheet.
    fn scroll_sheet(&mut self, id: &str, props: &[Prop]) -> io::Result<bool> {
        let now = Instant::now();
        let scrolls = |p: &&mut Pull| p.window == id && p.state == State::Scrolls;
        let is_pulled = self.sheet_pull().filter(scrolls).is_some();
        let by = number(props, "delta-y").unwrap_or(0.0);
        match prop(props, "phase") {
            Some("move") if !is_pulled => {
                // Only further down than it goes, and not if another finger has the sheet
                if by <= 0.0 || self.sheet_pull().is_some_and(|p| p.state == State::Pulls) {
                    return Ok(false);
                }
                self.begin_pull(id, State::Scrolls, props)?;
            }
            Some("move") => {}
            _ if !is_pulled => return Ok(false),
            _ => {
                self.release_pull(true)?;
                return Ok(true);
            }
        }
        let Some(pull) = self.sheet_pull() else {
            return Ok(false);
        };
        pull.to += by;
        pull.heard = now;
        let (to, start) = (pull.to, pull.start);
        pull.track.add(now, Point { x: 0.0, y: to });
        if by < 0.0 && to <= start {
            // It is back, so the list goes on.
            self.hold_sheet(id, start);
            self.release_pull(false)?;
            return Ok(false);
        }
        self.hold_sheet(id, to);
        Ok(true)
    }

    /// The finger is gone. If `is_done` is false, something else has taken it away.
    fn release_pull(&mut self, is_done: bool) -> io::Result<()> {
        let now = Instant::now();
        let mut stages = self.stages.iter_mut();
        let Some(pull) = stages.find_map(|stage| stage.pull.take()) else {
            return Ok(());
        };
        let id = pull.window;
        if pull.state == State::Pending || !self.windows.contains_key(&id) {
            return Ok(());
        }
        let speed = if is_done {
            pull.track.speed(now).y
        } else {
            0.0
        };
        let window = self.windows.get_mut(&id).expect("checked before");
        let can_close = window.can_be_left();
        let Some(on) = window.phone.as_mut() else {
            return Ok(());
        };
        let place = on.place;
        let from = on.y_now(now);
        let has_half = place.half > 0.0;
        on.let_go(from, speed, now);
        let end = end_of(
            lands(pull.to, speed),
            place.half,
            place.height(),
            can_close && is_done,
        );
        match end {
            End::Closes => on.closing = Some(now + WAITS),
            End::Half | End::Full if has_half && is_done => {
                // One that is as high as it can be gets to its half by pulling it down, before it closes.
                on.is_large = end == End::Full;
            }
            _ => {}
        }
        self.hear_scrolling(&id, false)?;
        self.lay_out(&id)?;
        match end {
            End::Closes => {
                let seat = (!pull.seat.is_empty()).then(|| val("seat", pull.seat));
                self.emit("close", &id, &seat.into_iter().collect::<Vec<_>>())
            }
            _ => Ok(()),
        }
    }

    /// A window is gone, or a finger does something else in it.
    pub fn forget_drag(&mut self, id: &str) {
        for stage in &mut self.stages {
            stage.pull.take_if(|pull| pull.window == id);
        }
    }

    pub fn sheets_wake(&self) -> Option<Instant> {
        let windows = self.windows.values().filter_map(|w| w.phone.as_ref());
        let windows = windows.flat_map(|on| [on.closing, on.glide.map(|g| g.since + SETTLES)]);
        let pull = self.stages.iter().find_map(|stage| stage.pull.as_ref());
        let pull = pull.filter(|pull| pull.state == State::Scrolls);
        windows
            .chain([pull.map(|pull| pull.heard + QUIET)])
            .flatten()
            .min()
    }

    pub fn wake_sheets(&mut self, now: Instant) -> io::Result<()> {
        for on in self.windows.values_mut().filter_map(|w| w.phone.as_mut()) {
            on.glide = on.glide.filter(|glide| glide.since + SETTLES > now);
            if on.closing.is_some_and(|until| until <= now) {
                // The app doesn't close it, so it has a reason.
                let from = on.y_now(now);
                on.closing = None;
                on.let_go(from, 0.0, now);
            }
        }
        let is_quiet = |pull: &mut Pull| pull.state == State::Scrolls && pull.heard + QUIET <= now;
        match self.sheet_pull().is_some_and(is_quiet) {
            true => self.release_pull(true),
            false => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_sheets_come_to_rest() {
        let end = |at: f64| end_of(at, 0.0, 600.0, true);
        assert_eq!(end(100.0), End::Full);
        assert_eq!(end(-50.0), End::Full);
        assert_eq!(end(250.0), End::Closes);
        assert_eq!(end_of(250.0, 0.0, 600.0, false), End::Full);
        // One that can be half as high
        let end = |at: f64| end_of(at, 300.0, 700.0, true);
        assert_eq!(end(320.0), End::Half);
        assert_eq!(end(200.0), End::Half);
        assert_eq!(end(100.0), End::Full);
        assert_eq!(end(500.0), End::Closes);
    }
}
