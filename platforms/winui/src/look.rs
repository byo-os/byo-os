//! What the engine has said, as the plan needs it, and what of it is new

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use byo_compositor::engine::{BoxLook, Element, Look, NodeId, Rgba, Text};
use byo_host_win32::geometry::Rounded;
use byo_host_win32::scene::Scene;
use byo_host_win32::widgets::Props;

use crate::plan::{Item, Node, Portion, Rect, union};
use crate::widgets;

/// The color of windows, light and dark. Mica has it, too, with a bit of the picture of the desktop.
pub const WINDOW: [[u8; 3]; 2] = [[0xf3, 0xf3, 0xf3], [0x20, 0x20, 0x20]];

fn is_window_color([r, g, b, a]: Rgba) -> bool {
    let is = |c: f32, known: u8| (c * 255.0 - f32::from(known)).abs() < 0.6;
    let all = |known: &[u8; 3]| is(r, known[0]) && is(g, known[1]) && is(b, known[2]);
    a > 0.999 && WINDOW.iter().any(all)
}

fn is_seen(color: Rgba) -> bool {
    color[3] > 0.0
}

fn larger([x, y, w, h]: Rect, by: f32) -> Rect {
    [x - by, y - by, w + 2.0 * by, h + 2.0 * by]
}

/// Where a box draws something behind its children, apart from its background
fn around(look: &BoxLook, own: Rect) -> Option<Rect> {
    let has_lines = (0..4).any(|i| look.border[i] > 0.0 && is_seen(look.border_colors[i]));
    let has_own = has_lines
        || !look.rings.is_empty()
        || !look.gradients.is_empty()
        || look.image.as_ref().is_some_and(|i| is_seen(i.tint));
    let shadows = look.shadows.iter().filter(|s| is_seen(s.color)).map(|s| {
        // It ends after three standard deviations, and is moved by a bit of a pixel.
        let [x, y, w, h] = larger(own, s.spread + s.blur * 1.5 + 2.0);
        [x + s.x, y + s.y, w, h]
    });
    shadows.fold(has_own.then_some(own), |all, s| union(all, Some(s)))
}

/// Where the letters of a text are. They can reach beyond its box.
fn letters(text: &Text) -> Option<Rect> {
    let mut all = None;
    for run in &text.runs {
        let size = run.size;
        for (_, x, y) in &run.glyphs {
            let letter = [x - size * 0.5, y - size * 1.3, size * 2.0, size * 1.9];
            all = union(all, Some(letter));
        }
    }
    if let (Some(letters), Some(([x, y], _))) = (all, text.shadow) {
        let [left, top, w, h] = letters;
        all = union(all, Some([left + x, top + y, w, h]));
    }
    let marks = text.below.iter().chain(&text.above).map(|m| m.rect);
    let all = marks.fold(all, |all, mark| union(all, Some(mark)));
    let pictures = text.pictures.iter().map(|(_, _, at)| *at);
    pictures.fold(all, |all, at| union(all, Some(at)))
}

/// What the plan has to know about an element
pub fn node(element: &Element) -> Node {
    let [_, _, w, h] = element.rect;
    let own = [0.0, 0.0, w, h];
    let mut node = Node {
        children: element.children.clone(),
        rect: element.rect,
        transform: element.transform,
        opacity: element.opacity,
        clips: element.clips,
        inner: Rounded::new(own, [0.0; 4]),
        below: None,
        above: None,
        base: None,
        is_native: false,
        takes_pointers: false,
        is_inert: element.is_inert,
    };
    match &element.look {
        Look::Nothing => {}
        Look::Box(look) => {
            let round = Rounded::new(own, element.radii).inset(look.border);
            // Without round corners, it is only cut off at its edges.
            node.inner = match element.clips_corners {
                true => round,
                false => Rounded {
                    radii: [[0.0; 2]; 4],
                    ..round
                },
            };
            let rest = around(look, own);
            let background = is_seen(look.background).then_some(own);
            node.below = union(rest, background);
            node.base = is_window_color(look.background).then_some(rest);
            let outlines = look.outlines.iter().filter(|line| is_seen(line.color));
            let reach = |line: &byo_compositor::engine::OutlineLook| match line.is_inside {
                true => own,
                false => larger(own, line.width),
            };
            node.above = outlines.fold(None, |all, line| union(all, Some(reach(line))));
        }
        Look::Text(text) => node.below = letters(text),
        Look::Widget(widget) => {
            node.is_native = widgets::is_native(&widget.name, Props(&widget.props));
            node.takes_pointers = widgets::takes_pointers(&widget.name);
        }
    }
    if matches!(element.look, Look::Nothing) && element.clips_corners {
        node.inner = Rounded::new(own, element.radii);
    }
    node
}

/// What is different from what was drawn last
#[derive(Debug, Default)]
pub struct Changed {
    /// Those that look different
    own: HashSet<NodeId>,
    /// Those that are only more or less there
    faded: HashSet<NodeId>,
    /// Those with something in them that is different
    inside: HashSet<NodeId>,
}

impl Changed {
    /// Whether what was drawn of something isn't right any more, apart from its place
    pub fn has(&self, item: &Item) -> bool {
        let is_own = self.own.contains(&item.id);
        match item.portion {
            Portion::Whole => {
                is_own || self.faded.contains(&item.id) || self.inside.contains(&item.id)
            }
            Portion::Below | Portion::Above => is_own,
        }
    }

    /// All that is around something
    fn around(&mut self, scene: &Scene, mut next: Option<NodeId>) {
        while let Some(id) = next {
            if !self.inside.insert(id) {
                break;
            }
            next = scene.get(id).and_then(|e| e.parent);
        }
    }

    /// Something looks different, although the engine hasn't said so.
    pub fn turned(&mut self, scene: &Scene, id: NodeId) {
        self.own.insert(id);
        self.around(scene, scene.get(id).and_then(|e| e.parent));
    }

    /// Take in an element that is new or different.
    pub fn put(&mut self, scene: &mut Scene, nodes: &mut HashMap<NodeId, Node>, new: Element) {
        let id = new.id;
        let parent = new.parent;
        if let Some(old) = scene.get(id) {
            let has_same_size = old.rect[2..] == new.rect[2..];
            if !has_same_size
                || old.radii != new.radii
                || old.clips_corners != new.clips_corners
                || !is_same_look(&old.look, &new.look)
            {
                self.own.insert(id);
            }
            if old.opacity != new.opacity {
                self.faded.insert(id);
            }
            if old.children != new.children || old.clips != new.clips {
                self.inside.insert(id);
            }
            if old.parent != parent {
                let before = old.parent;
                self.around(scene, before);
            }
        } else {
            self.own.insert(id);
        }
        nodes.insert(id, node(&new));
        scene.put(new);
        self.around(scene, parent);
    }

    pub fn remove(&mut self, scene: &mut Scene, nodes: &mut HashMap<NodeId, Node>, id: NodeId) {
        let parent = scene.get(id).and_then(|e| e.parent);
        self.around(scene, parent);
        scene.remove(id);
        nodes.remove(&id);
    }
}

fn is_same_look(a: &Look, b: &Look) -> bool {
    match (a, b) {
        (Look::Text(a), Look::Text(b)) => Arc::ptr_eq(a, b) || a == b,
        // XAML draws these.
        (Look::Widget(a), Look::Widget(b)) => a.name == b.name,
        _ => a == b,
    }
}
