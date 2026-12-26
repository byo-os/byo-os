//! What someone is about to choose: the screen, a window or a part of it.

use crate::geometry::{Drawing, Grab, Held, Point, Rect, suggested};
use crate::settings::Mode;

/// What was chosen
#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Screen,
    Area(Rect),
    /// The ID of its `window-info`
    Window(String),
}

#[derive(Debug, Clone, Copy)]
enum Drag {
    Draw(Drawing),
    Change { grab: Grab, from: Point, rect: Rect },
}

pub struct Tool {
    pub seat: String,
    pub mode: Mode,
    /// With all modes in a bar. Without it, it is over with the first thing that is chosen.
    pub has_bar: bool,
    /// Whether the picture only goes to the clipboard
    pub is_copy: bool,
    /// Our menu is open.
    pub has_menu: bool,
    /// For the bar, which keeps it until it is used
    pub area: Option<Rect>,
    pub pointer: Point,
    held: Held,
    drag: Option<Drag>,
    /// Where the window below the pointer is, and its title
    pub window: Option<(Rect, String)>,
}

impl Tool {
    pub fn new(seat: &str, mode: Mode, has_bar: bool, is_copy: bool, area: Option<Rect>) -> Self {
        Self {
            seat: seat.to_owned(),
            mode,
            has_bar,
            is_copy,
            has_menu: false,
            area: area.filter(|_| has_bar),
            pointer: Point::default(),
            held: Held::default(),
            drag: None,
            window: None,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Choose another mode.
    pub fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.drag = None;
        self.window = None;
    }

    /// The area as it is now
    pub fn shown_area(&self, screen: &Rect) -> Option<Rect> {
        match self.drag {
            Some(Drag::Draw(drawing)) => {
                let rect = drawing.rect(self.held, screen);
                rect.is_large_enough().then_some(rect)
            }
            Some(Drag::Change { grab, from, rect }) => {
                Some(grab.drag(&rect, from, self.pointer, screen).round())
            }
            None if self.has_bar => {
                let area = self.area.unwrap_or_else(|| suggested(screen));
                // The screen may be smaller now.
                Some(area.moved_into(screen))
            }
            None => None,
        }
    }

    pub fn cursor(&self) -> &'static str {
        match self.mode {
            Mode::Screen | Mode::RecordScreen | Mode::Window => "default",
            _ if !self.has_bar => "crosshair",
            _ => {
                let grab = match self.drag {
                    Some(Drag::Change { grab, .. }) => Some(grab),
                    Some(Drag::Draw(_)) => None,
                    None => self.area.and_then(|a| Grab::at(&a, self.pointer)),
                };
                grab.map_or("crosshair", Grab::cursor)
            }
        }
    }

    pub fn hold_space(&mut self, is_held: bool) {
        self.held.space = is_held;
    }

    pub fn press(&mut self, at: Point, screen: &Rect) {
        self.pointer = at;
        if !self.mode.has_area() {
            return;
        }
        let area = self.shown_area(screen);
        let grab = area.and_then(|rect| Some((rect, Grab::at(&rect, at)?)));
        self.drag = Some(match grab {
            Some((rect, grab)) => Drag::Change {
                grab,
                from: at,
                rect,
            },
            None => Drag::Draw(Drawing::new(at)),
        });
    }

    pub fn moved(&mut self, to: Point, alt: bool, shift: bool) {
        self.pointer = to;
        self.held = Held {
            alt,
            shift,
            ..self.held
        };
        if let Some(Drag::Draw(drawing)) = &mut self.drag {
            drawing.moved(to, self.held);
        }
    }

    /// The pointer isn't pressed any more. Returns what is chosen with that.
    pub fn release(&mut self, screen: &Rect) -> Option<What> {
        match self.mode {
            Mode::Screen | Mode::RecordScreen => return Some(What::Screen),
            Mode::Window => return None,
            Mode::Area | Mode::RecordArea => {}
        }
        let drawn = self.shown_area(screen);
        self.drag.take()?;
        let area = drawn?;
        if self.has_bar {
            self.area = Some(area);
            return None;
        }
        Some(What::Area(area))
    }

    /// What Enter and the button in the bar stand for
    pub fn chosen(&self, screen: &Rect) -> Option<What> {
        match self.mode {
            Mode::Screen | Mode::RecordScreen => Some(What::Screen),
            Mode::Window => None,
            Mode::Area | Mode::RecordArea => self.shown_area(screen).map(What::Area),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect {
        x: 0.0,
        y: 0.0,
        width: 1000.0,
        height: 800.0,
    };

    fn p(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn one_drag_is_enough_without_the_bar() {
        let mut tool = Tool::new("", Mode::Area, false, false, Some(SCREEN));
        assert_eq!(tool.shown_area(&SCREEN), None);
        tool.press(p(10.0, 10.0), &SCREEN);
        assert_eq!(tool.release(&SCREEN), None, "only a click");
        tool.press(p(10.0, 10.0), &SCREEN);
        tool.moved(p(110.0, 60.0), false, false);
        let area = Rect {
            x: 10.0,
            y: 10.0,
            width: 100.0,
            height: 50.0,
        };
        assert_eq!(tool.release(&SCREEN), Some(What::Area(area)));
    }

    #[test]
    fn the_bar_keeps_the_area() {
        let mut tool = Tool::new("", Mode::RecordArea, true, false, None);
        let area = suggested(&SCREEN);
        assert_eq!(tool.chosen(&SCREEN), Some(What::Area(area)));
        tool.press(p(500.0, 400.0), &SCREEN);
        tool.moved(p(510.0, 420.0), false, false);
        assert_eq!(tool.release(&SCREEN), None);
        let moved = Rect {
            x: area.x + 10.0,
            y: area.y + 20.0,
            ..area
        };
        assert_eq!(tool.area, Some(moved));
        // A new one outside of it
        tool.press(p(10.0, 10.0), &SCREEN);
        assert_eq!(tool.cursor(), "crosshair");
        tool.moved(p(60.0, 60.0), false, false);
        tool.release(&SCREEN);
        assert_eq!(tool.area.unwrap().write(), "10 10 50 50");
        tool.moved(p(60.0, 60.0), false, false);
        assert_eq!(tool.cursor(), "nwse-resize");
        // A click elsewhere doesn't lose it.
        tool.press(p(500.0, 500.0), &SCREEN);
        tool.release(&SCREEN);
        assert_eq!(tool.area.unwrap().write(), "10 10 50 50");
    }

    #[test]
    fn a_click_takes_the_screen() {
        let mut tool = Tool::new("", Mode::Screen, true, false, None);
        tool.press(p(1.0, 1.0), &SCREEN);
        assert_eq!(tool.release(&SCREEN), Some(What::Screen));
        tool.set_mode(Mode::Window);
        assert_eq!(tool.release(&SCREEN), None);
        assert_eq!(tool.chosen(&SCREEN), None);
    }
}
