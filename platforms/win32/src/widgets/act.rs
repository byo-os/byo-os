//! What a pointer or a screen reader does with widgets, and what the engine hears about it

use super::*;
use crate::scene::Scene;

/// What is around a widget
pub struct Around<'a> {
    pub scene: &'a Scene,
    pub theme: &'a Theme,
    /// How many pixels there are for a logical one in this window
    pub scale: f32,
}

/// One that a button of the mouse, or a finger, holds down
pub struct Held {
    pub id: NodeId,
    pub part: usize,
    /// The pointer is still on it. If it isn't when it is released, nothing happens.
    pub is_inside: bool,
    /// Its value follows the pointer.
    pub is_dragging: bool,
    /// How, if it is the thumb of a scroll bar
    grip: Option<scroll_bar::Grip>,
    /// Where the pointer is, in the window
    at: (f32, f32),
    /// It has done what it does already.
    is_done: bool,
    /// When it does that again
    again: Option<Instant>,
}

/// What comes of it
#[derive(Debug, PartialEq)]
pub enum Said {
    Event {
        node: NodeId,
        event: &'static str,
        props: Vec<(String, String)>,
    },
    /// The menu of a `select` has to open.
    Menu(NodeId),
}

const FIRST: Duration = Duration::from_millis(400);
const NEXT: Duration = Duration::from_millis(60);

impl Widgets {
    /// `then` gets the widget as it is now, and where a point of the window is in it, in pixels.
    fn with<T>(
        &self,
        around: &Around,
        id: NodeId,
        (x, y): (f32, f32),
        then: impl FnOnce(&Drawing, f32, f32) -> T,
    ) -> Option<T> {
        let widget = around.scene.widget(id)?;
        let place = around.scene.place(id)?;
        let (x, y) = place.to_window.inverse()?.apply(x, y);
        let scale = around.scale;
        let size = place.size.map(|v| (v * scale).round() as i32);
        let d = self.drawing(id, widget, size, scale, around.theme);
        let x = match d.is_rtl {
            true => size[0] as f32 - x * scale,
            false => x * scale,
        };
        Some(then(&d, x, y * scale))
    }

    /// The part at a point that can be used
    fn part_at(&self, around: &Around, id: NodeId, at: (f32, f32)) -> Option<usize> {
        let widget = around.scene.widget(id)?;
        let kind = kind(&widget.name)?;
        if Props(&widget.props).has("disabled") {
            return None;
        }
        self.with(around, id, at, |d, x, y| {
            (kind.hit)(d, x.floor() as i32, y.floor() as i32)
        })?
    }

    /// Whether a press there gives it the focus. In toolbars, nothing does, nor do arrows without a field.
    pub fn takes_focus(&self, around: &Around, id: NodeId, at: (f32, f32)) -> bool {
        let Some(widget) = around.scene.widget(id) else {
            return false;
        };
        let props = Props(&widget.props);
        let is_one = match widget.name.as_str() {
            "button" => props.get("variant") != Some("plain") && !is_tool(props),
            "checkbox" | "radio-group" | "select" | "slider" => true,
            "stepper" => props.get("text").is_some(),
            _ => false,
        };
        is_one && props.has("focusable") && self.part_at(around, id, at).is_some()
    }

    /// The pointer is there now, over this one or none.
    pub fn moved(&mut self, around: &Around, over: Option<NodeId>, at: (f32, f32)) -> Vec<Said> {
        if let Some(held) = &mut self.held {
            held.at = at;
            let (id, part, is_dragging) = (held.id, held.part, held.is_dragging);
            if is_dragging {
                return self.drag(around, id, at);
            }
            let is_inside = over == Some(id) && self.part_at(around, id, at) == Some(part);
            if let Some(held) = &mut self.held
                && held.is_inside != is_inside
            {
                held.is_inside = is_inside;
                self.dirty.push(id);
            }
            return Vec::new();
        }
        let hover = over.map(|id| (id, self.part_at(around, id, at)));
        if hover != self.hover {
            self.dirty.extend(self.hover.map(|(id, _)| id));
            self.dirty.extend(hover.map(|(id, _)| id));
            self.hover = hover;
        }
        Vec::new()
    }

    /// The pointer is in this row now, or in none.
    pub fn over_row(&mut self, row: Option<NodeId>) {
        // While something is held down, nothing else reacts.
        let row = row.filter(|_| self.held.is_none());
        if self.row != row {
            self.dirty.extend(self.row);
            self.dirty.extend(row);
            self.row = row;
        }
    }

    pub fn left(&mut self) {
        self.over_row(None);
        if self.held.is_none() {
            self.dirty.extend(self.hover.take().map(|(id, _)| id));
        }
    }

    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// Its value follows the pointer, or it does something as long as it is held.
    pub fn is_dragging(&self) -> bool {
        let held = self.held.as_ref();
        held.is_some_and(|held| held.is_dragging || held.again.is_some())
    }

    pub fn pressed(&mut self, around: &Around, id: NodeId, at: (f32, f32)) -> Vec<Said> {
        let Some(widget) = around.scene.widget(id) else {
            return Vec::new();
        };
        let Some(part) = self.part_at(around, id, at) else {
            return Vec::new();
        };
        self.dirty.push(id);
        if widget.name == "select" {
            return vec![Said::Menu(id)];
        }
        let is_thumb = widget.name == "scroll-bar" && part == scroll_bar::THUMB;
        let grip = self.with(around, id, at, scroll_bar::grip);
        let mut held = Held {
            id,
            part,
            is_inside: true,
            is_dragging: widget.name == "slider" || is_thumb,
            grip: grip.filter(|_| is_thumb),
            at,
            is_done: false,
            again: None,
        };
        let mut said = Vec::new();
        match widget.name.as_str() {
            "stepper" | "scroll-bar" if !is_thumb => {
                said = self.step(around, id, part);
                held.is_done = true;
                held.again = Some(Instant::now() + FIRST);
            }
            "button" if Props(&widget.props).has("opens-menu") => {
                said = press(around, id);
                held.is_done = true;
            }
            _ => {}
        }
        let is_dragging = held.is_dragging;
        self.held = Some(held);
        if is_dragging {
            said = self.drag(around, id, at);
        }
        said
    }

    pub fn released(&mut self, around: &Around, at: (f32, f32)) -> Vec<Said> {
        let Some(held) = self.held.take() else {
            return Vec::new();
        };
        self.dirty.push(held.id);
        if held.is_dragging {
            return self.dropped(held.id);
        }
        let is_inside = self.part_at(around, held.id, at) == Some(held.part);
        if held.is_done || !is_inside {
            return Vec::new();
        }
        self.used(around, held.id, held.part)
    }

    /// Something else has the pointer now.
    pub fn stopped(&mut self) -> Vec<Said> {
        let Some(held) = self.held.take() else {
            return Vec::new();
        };
        self.dirty.push(held.id);
        match held.is_dragging {
            true => self.dropped(held.id),
            false => Vec::new(),
        }
    }

    /// Do what a press on a part does.
    pub fn used(&mut self, around: &Around, id: NodeId, part: usize) -> Vec<Said> {
        let Some(widget) = around.scene.widget(id) else {
            return Vec::new();
        };
        let props = Props(&widget.props);
        if props.has("disabled") {
            return Vec::new();
        }
        match widget.name.as_str() {
            "button" => press(around, id),
            "checkbox" => {
                let is_on = self.value(id, widget) == Some("true");
                self.shown.insert(id, (!is_on).to_string());
                self.dirty.push(id);
                vec![change(id, "checked", (!is_on).to_string())]
            }
            "stepper" => self.step(around, id, part),
            "select" => vec![Said::Menu(id)],
            _ => match props.choices().get(part) {
                Some((value, _)) if self.value(id, widget) != Some(*value) => {
                    self.choose(id, (*value).to_owned())
                }
                _ => Vec::new(),
            },
        }
    }

    /// Show another value, and say so.
    pub fn choose(&mut self, id: NodeId, value: String) -> Vec<Said> {
        self.shown.insert(id, value.clone());
        self.dirty.push(id);
        vec![change(id, "value", value)]
    }

    fn drag(&mut self, around: &Around, id: NodeId, at: (f32, f32)) -> Vec<Said> {
        let grip = self.held.as_ref().and_then(|held| held.grip);
        let value = self.with(around, id, at, |d, x, y| match grip {
            Some(grip) => scroll_bar::value_at(d, grip, x, y),
            None => slider::value_at(d, x),
        });
        let Some(value) = value.map(|v| v.to_string()) else {
            return Vec::new();
        };
        if self.shown.get(&id) == Some(&value) {
            return Vec::new();
        }
        self.shown.insert(id, value.clone());
        self.dirty.push(id);
        vec![Said::Event {
            node: id,
            event: "input",
            props: vec![("value".to_owned(), value)],
        }]
    }

    /// It stays there until the engine says something else.
    fn dropped(&mut self, id: NodeId) -> Vec<Said> {
        let value = self.shown.get(&id).cloned();
        value.map(|v| change(id, "value", v)).into_iter().collect()
    }

    fn step(&mut self, around: &Around, id: NodeId, part: usize) -> Vec<Said> {
        let is_bar = around.scene.widget(id).map(|w| w.name.as_str()) == Some("scroll-bar");
        let next = self.with(around, id, (0.0, 0.0), |d, _, _| match is_bar {
            true => scroll_bar::next(d, part),
            false => stepper::next(d, part),
        });
        match next.flatten() {
            Some(value) => self.choose(id, value.to_string()),
            None => Vec::new(),
        }
    }

    /// When `repeat` has something to do
    pub fn next(&self) -> Option<Instant> {
        self.held.as_ref()?.again
    }

    /// One that is held down does it again.
    pub fn repeat(&mut self, around: &Around) -> Vec<Said> {
        let now = Instant::now();
        let Some(held) = &mut self.held else {
            return Vec::new();
        };
        if held.again.is_none_or(|again| again > now) {
            return Vec::new();
        }
        held.again = Some(now + NEXT);
        let (id, part, at, is_inside) = (held.id, held.part, held.at, held.is_inside);
        // The thumb of a scroll bar stops below the pointer.
        let is_inside = is_inside && self.part_at(around, id, at) == Some(part);
        match is_inside {
            true => self.step(around, id, part),
            false => Vec::new(),
        }
    }

    /// Where the options of one are in it, in pixels, if it shows all of them
    pub fn places(&self, around: &Around, id: NodeId) -> Vec<[i32; 4]> {
        let name = around.scene.widget(id).map(|w| w.name.as_str());
        let places = self.with(around, id, (0.0, 0.0), |d, _, _| match name {
            Some("radio-group") => radio::places(d),
            Some("segmented") => {
                let all = segmented::places(d).into_iter();
                all.map(|(x, width)| [x, 0, width, d.size[1]]).collect()
            }
            Some("tabs") => tabs::places(d),
            _ => Vec::new(),
        });
        places.unwrap_or_default()
    }

    /// The one that the pointer holds down
    pub fn held(&self) -> Option<NodeId> {
        self.held.as_ref().map(|held| held.id)
    }
}

fn change(node: NodeId, prop: &str, value: String) -> Said {
    Said::Event {
        node,
        event: "change",
        props: vec![(prop.to_owned(), value)],
    }
}

fn press(around: &Around, node: NodeId) -> Vec<Said> {
    let rect = around.scene.place(node).map(|place| place.rect());
    let from = rect.map(|[x, y, w, h]| ("from".to_owned(), format!("{x} {y} {w} {h}")));
    vec![Said::Event {
        node,
        event: "press",
        props: from.into_iter().collect(),
    }]
}
