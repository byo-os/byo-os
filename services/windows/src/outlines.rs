//! Moving and resizing with only an outline, as some themes want it: the window stays as it is until the button of the
//! pointer is released, so nothing has to be drawn again on the way but thin lines. See “Moving and resizing” in
//! `WINDOWS.md`.

use std::collections::BTreeMap;

use byo_kit::out::val;

use super::*;
use crate::controls::Moving;

/// In front of all windows, and of what flies
const IN_FRONT: i64 = 695_000;

/// Each line is made of dots with the opposite color of what is behind them, so one can see it everywhere.
pub const LINE: &str = "dotted inverted";

/// What follows the pointer of a seat instead of a window
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Outline {
    /// Where the window goes, or the size that its content gets
    pub to: To,
    /// All that one would see of it
    pub area: Area,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum To {
    Place(Point),
    Size(Size),
}

/// Those that are drawn now: the seat of each, its view and where it is
#[derive(Default)]
pub struct Outlines {
    next: u64,
    shown: BTreeMap<String, (String, Area)>,
}

impl Daemon {
    /// Whether only an outline follows the pointer of a seat
    pub fn has_outline(&self, seat: &str) -> bool {
        let Some(drag) = self.drags.get(seat) else {
            return false;
        };
        let Some(window) = self.windows.get(&drag.window) else {
            return false;
        };
        // Something that gets smaller below the pointer goes on with that.
        self.look.moving != Moving::Live
            && drag.was_floating
            && window.mode == Mode::Floating
            && !window.is_torn
            && window.phone.is_none()
            && window.native.is_none()
    }

    /// The outline of a seat is there now, and the window goes to it later.
    pub fn show_outline(&mut self, seat: &str, outline: Outline) -> io::Result<()> {
        if let Some(drag) = self.drags.get_mut(seat) {
            drag.outline = Some(outline);
        }
        let area = outline.area;
        let device = self.desk_device();
        let old = self.outlines.shown.get_mut(seat);
        if let Some((view, old)) = old {
            if std::mem::replace(old, area) == area {
                return Ok(());
            }
            return Emitter::new(&mut self.out).frame(|em| em.patch("view", view, &area.props()));
        }
        self.outlines.next += 1;
        let view = format!("outline{}", self.outlines.next);
        let lines = match self.look.moving {
            Moving::Frame => self.look.frame().0.clamp(1.0, 8.0) as usize,
            _ => 1,
        };
        let mut props = vec![
            val("class", "absolute pointer-events-none"),
            val("edges", vec![LINE; lines].join(", ")),
            val("order", IN_FRONT.to_string()),
        ];
        props.extend(area.props());
        props.extend(device);
        Emitter::new(&mut self.out).frame(|em| em.upsert("view", &view, &props))?;
        self.outlines.shown.insert(seat.to_owned(), (view, area));
        Ok(())
    }

    /// Nobody drags these any more, for whatever reason.
    pub fn end_outlines(&mut self) -> io::Result<()> {
        let drags = &self.drags;
        let is_gone = |seat: &str| drags.get(seat).is_none_or(|d| d.outline.is_none());
        let gone = self.outlines.shown.extract_if(.., |seat, _| is_gone(seat));
        let gone: Vec<String> = gone.map(|(_, (view, _))| view).collect();
        if gone.is_empty() {
            return Ok(());
        }
        Emitter::new(&mut self.out)
            .frame(|em| gone.iter().try_for_each(|view| em.destroy("view", view)))
    }

    /// Someone has released the button, so a window gets where its outline is.
    pub fn follow_outline(&mut self, seat: &str) -> io::Result<()> {
        let Some(drag) = self.drags.get_mut(seat) else {
            return Ok(());
        };
        let (id, outline) = (drag.window.clone(), drag.outline.take());
        self.end_outlines()?;
        match outline.map(|o| o.to) {
            Some(To::Place(at)) => {
                if let Some(window) = self.windows.get_mut(&id) {
                    window.drag_to(at);
                }
                Ok(())
            }
            Some(To::Size(size)) if self.windows.contains_key(&id) => {
                self.configure(&id, Some(size))
            }
            _ => Ok(()),
        }
    }
}
