//! What the engine has said: all elements, and what is where

use std::collections::HashMap;

use byo_compositor::engine::{Element, ImageId, Look, NodeId, Picture, Rgba, Widget};

use crate::geometry::Affine;

#[derive(Default)]
pub struct Scene {
    elements: HashMap<NodeId, Element>,
    pub images: HashMap<ImageId, Picture>,
}

/// Something in its window
#[derive(Clone, Copy, Debug)]
pub struct Place {
    pub window: NodeId,
    pub to_window: Affine,
    pub size: [f32; 2],
}

impl Place {
    /// `x y width height` in the window
    pub fn rect(&self) -> [f32; 4] {
        let [w, h] = self.size;
        self.to_window.bounds([0.0, 0.0, w, h])
    }
}

/// How much of a color has to be there to say that something is of this color
const MOSTLY: f32 = 0.5;

impl Scene {
    pub fn get(&self, id: NodeId) -> Option<&Element> {
        self.elements.get(&id)
    }

    pub fn widget(&self, id: NodeId) -> Option<&Widget> {
        match &self.get(id)?.look {
            Look::Widget(widget) => Some(widget),
            _ => None,
        }
    }

    pub fn put(&mut self, element: Element) {
        self.elements.insert(element.id, element);
    }

    pub fn remove(&mut self, id: NodeId) {
        self.elements.remove(&id);
    }

    /// The window that something is in
    pub fn window_of(&self, id: NodeId) -> Option<NodeId> {
        let mut element = self.get(id)?;
        while let Some(parent) = element.parent {
            element = self.get(parent)?;
        }
        Some(element.id)
    }

    pub fn place(&self, id: NodeId) -> Option<Place> {
        let mut element = self.get(id)?;
        let size = [element.rect[2], element.rect[3]];
        let mut to_window = Affine::IDENTITY;
        while let Some(parent) = element.parent {
            to_window = Affine::of(element.rect, element.transform).then_inner(&to_window);
            element = self.get(parent)?;
        }
        Some(Place {
            window: element.id,
            to_window,
            size,
        })
    }

    /// The widget that has the focus
    pub fn focused(&self) -> Option<NodeId> {
        let mut all = self.elements.values();
        let has_focus = |e: &&Element| matches!(&e.look, Look::Widget(widget) if widget.has_focus);
        all.find(has_focus).map(|e| e.id)
    }

    /// Whether something is another one, or in it
    pub fn is_in(&self, id: NodeId, outer: NodeId) -> bool {
        let mut next = Some(id);
        while let Some(id) = next {
            if id == outer {
                return true;
            }
            next = self.get(id).and_then(|e| e.parent);
        }
        false
    }

    /// `x y width height` in the window of what isn't cut off, if anything
    pub fn visible(&self, id: NodeId) -> Option<[f32; 4]> {
        let mut element = self.get(id)?;
        let mut rect = [0.0, 0.0, element.rect[2], element.rect[3]];
        while let Some(parent) = element.parent {
            rect = Affine::of(element.rect, element.transform).bounds(rect);
            element = self.get(parent)?;
            for axis in 0..2 {
                if element.clips[axis] || element.parent.is_none() {
                    let end = (rect[axis] + rect[axis + 2]).min(element.rect[axis + 2]);
                    rect[axis] = rect[axis].max(0.0);
                    rect[axis + 2] = end - rect[axis];
                }
            }
        }
        (rect[2] > 0.0 && rect[3] > 0.0).then_some(rect)
    }

    /// Whatever is at the front there, as the engine sees it
    pub fn at(&self, window: NodeId, x: f32, y: f32) -> Option<NodeId> {
        self.front(self.get(window)?, x, y)
    }

    /// The row of a list that is there, or that what is there is in
    pub fn row_at(&self, window: NodeId, (x, y): (f32, f32)) -> Option<NodeId> {
        let mut id = self.at(window, x, y)?;
        while self
            .widget(id)
            .is_none_or(|w| !crate::widgets::is_row(&w.name))
        {
            id = self.get(id)?.parent?;
        }
        Some(id)
    }

    /// What our layout has for a part of a widget, such as its `label`
    pub fn slot(&self, widget: NodeId, name: &str) -> Option<&Element> {
        let children = self.get(widget)?.children.iter();
        let mut all = children.filter_map(|id| self.get(*id));
        all.find(|child| child.slot.as_deref() == Some(name))
    }

    /// `x` and `y` are those of the element itself.
    fn front(&self, element: &Element, x: f32, y: f32) -> Option<NodeId> {
        let [_, _, w, h] = element.rect;
        let (across, down) = (x >= 0.0 && x < w, y >= 0.0 && y < h);
        let is_cut_off = element.clips[0] && !across || element.clips[1] && !down;
        if !is_cut_off {
            for child in element.children.iter().rev() {
                let Some(child) = self.get(*child) else {
                    continue;
                };
                let Some(back) = Affine::of(child.rect, child.transform).inverse() else {
                    continue;
                };
                let (x, y) = back.apply(x, y);
                if let Some(found) = self.front(child, x, y) {
                    return Some(found);
                }
            }
        }
        (across && down && !element.is_inert).then_some(element.id)
    }

    /// The color of the largest area of a window, for its title bar
    pub fn color_of(&self, window: NodeId) -> Option<Rgba> {
        let root = self.get(window)?;
        let [_, _, w, h] = root.rect;
        let mut found = None;
        let mut element = root;
        // What fills all of it, one in the other
        for _ in 0..8 {
            if let Some(color) = background(&element.look) {
                found = Some(color);
            }
            let fills = |e: &&Element| e.rect[2] >= w * 0.9 && e.rect[3] >= h * 0.6;
            let mut children = element.children.iter().filter_map(|id| self.get(*id));
            let Some(next) = children.find(fills) else {
                break;
            };
            element = next;
        }
        found
    }
}

/// The color of a box, if one can't see much through it
pub fn background(look: &Look) -> Option<Rgba> {
    match look {
        Look::Box(look) if look.background[3] >= MOSTLY => Some(look.background),
        _ => None,
    }
}

/// Whether text on it has to be light
pub fn is_dark([r, g, b, _]: Rgba) -> bool {
    0.299 * r + 0.587 * g + 0.114 * b < 0.5
}
