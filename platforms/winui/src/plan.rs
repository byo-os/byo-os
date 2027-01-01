//! What is drawn together, and what XAML has to know about.
//!
//! An element with a native one in it, or in which something scrolls, is a [`Frame`]: XAML moves, cuts off and fades it. Everything
//! else is drawn as a whole. What lies between two frames is a [`Run`], which shares one picture. See [`crate::tiles`] for that.

use std::collections::{HashMap, HashSet};

use byo_host_win32::geometry::{Affine, Rounded};

pub type Id = u64;
/// `x y width height`
pub type Rect = [f32; 4];

/// More than any window. What isn't cut off goes that far.
pub const FAR: f32 = 1.0e6;

/// Something in which the content is larger than this moves without being drawn again. Smaller ones aren't worth a picture of their own.
const LEAST_SCROLLER: f32 = 48.0;

/// What counts about an element
#[derive(Clone, Debug, PartialEq)]
pub struct Node {
    pub children: Vec<Id>,
    pub rect: Rect,
    pub transform: Option<[f32; 4]>,
    pub opacity: f32,
    pub clips: [bool; 2],
    /// What is in it is cut off there, in its own place.
    pub inner: Rounded,
    /// Where it draws something behind its children, in its own place
    pub below: Option<Rect>,
    /// And above them
    pub above: Option<Rect>,
    /// Its background is only the color of the window. This is where it draws something apart from that.
    pub base: Option<Option<Rect>>,
    pub is_native: bool,
    /// Pointers over it are for XAML.
    pub takes_pointers: bool,
    pub is_inert: bool,
}

/// What of an element is drawn
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Portion {
    Whole,
    Below,
    Above,
}

/// Something that is drawn into a picture, with its place in the frame
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub id: Id,
    pub portion: Portion,
    pub to: Affine,
    pub extent: Rect,
}

/// Things next to each other that share a picture
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Run {
    pub items: Vec<Item>,
    /// Where pointers must not get to the native ones below
    pub plates: Vec<Rect>,
}

impl Run {
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.plates.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Run(Run),
    Frame(Id),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub id: Id,
    /// From it to the frame around it
    pub to: Affine,
    pub to_window: Affine,
    pub size: [f32; 2],
    pub opacity: f32,
    pub is_native: bool,
    pub is_inert: bool,
    /// Where what is in it is cut off
    pub clip: Option<Rounded>,
    pub below: Run,
    pub parts: Vec<Part>,
    pub above: Run,
    /// What one can see of it, and of what is in it, in its own place
    pub visible: Rect,
    pub visible_inside: Rect,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    /// That of the window comes first, and each before those in it.
    pub frames: Vec<Frame>,
    /// Those whose background is left out, so that one sees what is behind the window
    pub clear: HashSet<Id>,
}

pub fn is_empty(rect: Rect) -> bool {
    rect[2] <= 0.0 || rect[3] <= 0.0
}

pub fn union(a: Option<Rect>, b: Option<Rect>) -> Option<Rect> {
    let (Some(a), Some(b)) = (a, b) else {
        return a.or(b);
    };
    let (x, y) = (a[0].min(b[0]), a[1].min(b[1]));
    let right = (a[0] + a[2]).max(b[0] + b[2]);
    let bottom = (a[1] + a[3]).max(b[1] + b[3]);
    Some([x, y, right - x, bottom - y])
}

/// What is in both. It can be empty.
pub fn common(a: Rect, b: Rect) -> Rect {
    let (x, y) = (a[0].max(b[0]), a[1].max(b[1]));
    let right = (a[0] + a[2]).min(b[0] + b[2]);
    let bottom = (a[1] + a[3]).min(b[1] + b[3]);
    [x, y, (right - x).max(0.0), (bottom - y).max(0.0)]
}

fn touches(a: Rect, b: Rect) -> bool {
    !is_empty(common(a, b))
}

impl Node {
    fn place(&self) -> Affine {
        Affine::of(self.rect, self.transform)
    }

    fn own(&self) -> Rect {
        [0.0, 0.0, self.rect[2], self.rect[3]]
    }

    fn clip(&self) -> Option<Rounded> {
        let [across, down] = self.clips;
        if !across && !down {
            return None;
        }
        let mut clip = self.inner;
        if !across {
            (clip.edges[0], clip.edges[2]) = (-FAR, FAR);
        }
        if !down {
            (clip.edges[1], clip.edges[3]) = (-FAR, FAR);
        }
        if !across || !down {
            clip.radii = [[0.0; 2]; 4];
        }
        Some(clip)
    }

    fn cut(&self, rect: Rect) -> Rect {
        self.clip().map_or(rect, |clip| common(rect, clip.rect()))
    }
}

/// What is known about an element with all that is in it
#[derive(Clone, Copy, Default)]
struct Known {
    is_open: bool,
    has_base: bool,
    /// Where anything is drawn, in its own place
    extent: Option<Rect>,
}

struct Planner<'a> {
    nodes: &'a HashMap<Id, Node>,
    known: HashMap<Id, Known>,
    plan: Plan,
    /// Where native ones are in the window that are behind what comes next
    natives: Vec<Rect>,
    /// Those of them that are around what comes next
    around: Vec<usize>,
}

/// Split a window. `size` is that of its content.
pub fn plan(nodes: &HashMap<Id, Node>, window: Id, size: [f32; 2]) -> Plan {
    let mut planner = Planner {
        nodes,
        known: HashMap::new(),
        plan: Plan::default(),
        natives: Vec::new(),
        around: Vec::new(),
    };
    let Some(root) = nodes.get(&window) else {
        return planner.plan;
    };
    let all = [0.0, 0.0, size[0], size[1]];
    planner.look(window);
    if planner.known[&window].has_base {
        planner.look_through(window, &Affine::IDENTITY, all, &mut Vec::new());
        // Without these backgrounds, less is drawn.
        planner.known.clear();
        planner.look(window);
    }
    // The place of the window on the screen doesn't count.
    let to = Affine {
        x: 0.0,
        y: 0.0,
        ..root.place()
    };
    planner.frame(window, &to, &Affine::IDENTITY, all);
    planner.plan
}

impl Planner<'_> {
    fn below(&self, id: Id, node: &Node) -> Option<Rect> {
        match node.base {
            Some(rest) if self.plan.clear.contains(&id) => rest,
            _ => node.below,
        }
    }

    /// Look at an element and all that is in it.
    fn look(&mut self, id: Id) -> Known {
        let nodes = self.nodes;
        let Some(node) = nodes.get(&id) else {
            return Known::default();
        };
        let mut all = Known {
            is_open: node.is_native,
            has_base: node.base.is_some(),
            extent: union(self.below(id, node), node.above),
        };
        let inner = node.inner.rect();
        for child in &node.children {
            let known = self.look(*child);
            let Some(child) = nodes.get(child) else {
                continue;
            };
            let to = child.place();
            all.is_open |= known.is_open;
            all.has_base |= known.has_base;
            let place = to.bounds(child.own());
            for axis in 0..2 {
                let is_beyond = place[axis] < inner[axis] - 0.5
                    || place[axis] + place[axis + 2] > inner[axis] + inner[axis + 2] + 0.5;
                all.is_open |= node.clips[axis] && inner[axis + 2] >= LEAST_SCROLLER && is_beyond;
            }
            let extent = known.extent.map(|extent| node.cut(to.bounds(extent)));
            all.extent = union(all.extent, extent.filter(|e| !is_empty(*e)));
        }
        if node.opacity <= 0.0 {
            all.extent = None;
        }
        self.known.insert(id, all);
        all
    }

    /// Find the backgrounds in the color of the window that have nothing behind them. `painted` is what was drawn so far.
    fn look_through(&mut self, id: Id, to_window: &Affine, seen: Rect, painted: &mut Vec<Rect>) {
        let nodes = self.nodes;
        let (Some(node), Some(known)) = (nodes.get(&id), self.known.get(&id).copied()) else {
            return;
        };
        let to_window_of = |rect: Rect| common(to_window.bounds(rect), seen);
        if !known.has_base || node.opacity < 1.0 {
            painted.extend(known.extent.map(to_window_of).filter(|r| !is_empty(*r)));
            return;
        }
        let own = to_window_of(node.own());
        if node.base.is_some() && !painted.iter().any(|other| touches(*other, own)) {
            self.plan.clear.insert(id);
        }
        painted.extend(self.below(id, node).map(to_window_of));
        let seen = match node.clip() {
            Some(clip) => to_window_of(clip.rect()),
            None => seen,
        };
        for child in &node.children {
            if let Some(there) = nodes.get(child) {
                self.look_through(*child, &to_window.then_inner(&there.place()), seen, painted);
            }
        }
        painted.extend(node.above.map(to_window_of));
    }

    fn frame(&mut self, id: Id, to: &Affine, outer: &Affine, seen: Rect) {
        let nodes = self.nodes;
        let Some(node) = nodes.get(&id) else {
            return;
        };
        let to_window = outer.then_inner(to);
        let visible = to.inverse().map_or([0.0; 4], |back| back.bounds(seen));
        let own = |portion, extent: Option<Rect>| Run {
            items: extent
                .map(|extent| Item {
                    id,
                    portion,
                    to: Affine::IDENTITY,
                    extent,
                })
                .into_iter()
                .collect(),
            plates: Vec::new(),
        };
        let at = self.plan.frames.len();
        let mut below = own(
            Portion::Below,
            self.below(id, node).filter(|_| !node.is_native),
        );
        let place = to_window.bounds(node.own());
        if !node.is_inert && !node.takes_pointers && self.covers(place) {
            below.plates.push(node.own());
        }
        self.plan.frames.push(Frame {
            id,
            to: *to,
            to_window,
            size: [node.rect[2], node.rect[3]],
            opacity: node.opacity,
            is_native: node.is_native,
            is_inert: node.is_inert || node.opacity <= 0.0,
            clip: node.clip(),
            below,
            parts: Vec::new(),
            above: own(Portion::Above, node.above),
            visible,
            visible_inside: node.cut(visible),
        });
        if node.takes_pointers {
            self.around.push(self.natives.len());
            self.natives.push(place);
        }
        let inside = node.cut(visible);
        let mut parts = Vec::new();
        let mut run = Run::default();
        for child in &node.children {
            let (Some(there), Some(known)) = (nodes.get(child), self.known.get(child).copied())
            else {
                continue;
            };
            let to = there.place();
            if known.is_open {
                if !run.is_empty() {
                    parts.push(Part::Run(std::mem::take(&mut run)));
                }
                parts.push(Part::Frame(*child));
                self.frame(*child, &to, &to_window, inside);
                continue;
            }
            if let Some(extent) = known.extent {
                run.items.push(Item {
                    id: *child,
                    portion: Portion::Whole,
                    to,
                    extent: to.bounds(extent),
                });
            }
            if !self.natives.is_empty() {
                self.plates(*child, &to, &to_window, inside, &mut run.plates);
            }
        }
        if !run.is_empty() {
            parts.push(Part::Run(run));
        }
        if node.takes_pointers {
            self.around.pop();
        }
        self.plan.frames[at].parts = parts;
    }

    /// Whether a native one is behind that, which this isn't a part of
    fn covers(&self, place: Rect) -> bool {
        let mut all = self.natives.iter().enumerate();
        all.any(|(i, native)| !self.around.contains(&i) && touches(*native, place))
    }

    /// Where something that is drawn has to keep pointers from native ones. `to` goes to the frame.
    fn plates(&self, id: Id, to: &Affine, frame: &Affine, seen: Rect, all: &mut Vec<Rect>) {
        let Some(node) = self.nodes.get(&id) else {
            return;
        };
        let place = common(to.bounds(node.own()), seen);
        if !node.is_inert && !is_empty(place) && self.covers(frame.bounds(place)) {
            all.push(place);
        }
        let seen = match node.clip() {
            Some(clip) => common(to.bounds(clip.rect()), seen),
            None => seen,
        };
        for child in &node.children {
            if let Some(there) = self.nodes.get(child) {
                self.plates(*child, &to.then_inner(&there.place()), frame, seen, all);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(rect: Rect, children: &[Id]) -> Node {
        let own = [0.0, 0.0, rect[2], rect[3]];
        Node {
            children: children.to_vec(),
            rect,
            transform: None,
            opacity: 1.0,
            clips: [false; 2],
            inner: Rounded::new(own, [0.0; 4]),
            below: Some(own),
            above: None,
            base: None,
            is_native: false,
            takes_pointers: false,
            is_inert: false,
        }
    }

    fn native(rect: Rect) -> Node {
        Node {
            is_native: true,
            takes_pointers: true,
            ..node(rect, &[])
        }
    }

    fn split(nodes: impl IntoIterator<Item = (Id, Node)>) -> Plan {
        plan(&nodes.into_iter().collect(), 1, [400.0, 300.0])
    }

    /// The items of runs, and frames as negative numbers
    fn parts(frame: &Frame) -> Vec<Vec<i64>> {
        let part = |part: &Part| match part {
            Part::Run(run) => run.items.iter().map(|i| i.id as i64).collect(),
            Part::Frame(id) => vec![-(*id as i64)],
        };
        frame.parts.iter().map(part).collect()
    }

    #[test]
    fn without_native_ones_all_is_one_run() {
        let plan = split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3])),
            (2, node([10.0, 10.0, 50.0, 50.0], &[4])),
            (3, node([10.0, 80.0, 50.0, 50.0], &[])),
            (4, node([40.0, 0.0, 50.0, 10.0], &[])),
        ]);
        assert_eq!(plan.frames.len(), 1);
        let [frame] = &plan.frames[..] else { panic!() };
        assert_eq!(parts(frame), [vec![2, 3]]);
        assert_eq!(frame.below.items.len(), 1);
        let Part::Run(run) = &frame.parts[0] else {
            panic!()
        };
        // What is in it reaches beyond it.
        assert_eq!(run.items[0].extent, [10.0, 10.0, 90.0, 50.0]);
        assert!(run.plates.is_empty());
    }

    #[test]
    fn runs_keep_their_order_around_native_ones() {
        let plan = split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4, 5])),
            (2, node([0.0, 0.0, 50.0, 50.0], &[])),
            (3, node([100.0, 20.0, 100.0, 100.0], &[6])),
            (4, node([0.0, 200.0, 50.0, 50.0], &[])),
            (5, node([0.0, 250.0, 50.0, 50.0], &[])),
            (6, native([10.0, 10.0, 80.0, 32.0])),
        ]);
        let ids: Vec<Id> = plan.frames.iter().map(|f| f.id).collect();
        assert_eq!(ids, [1, 3, 6]);
        assert_eq!(parts(&plan.frames[0]), [vec![2], vec![-3], vec![4, 5]]);
        assert_eq!(parts(&plan.frames[1]), [vec![-6]]);
        let button = &plan.frames[2];
        assert!(button.is_native && button.below.is_empty());
        assert_eq!((button.to_window.x, button.to_window.y), (110.0, 30.0));
        assert_eq!(button.visible, [-110.0, -30.0, 400.0, 300.0]);
    }

    #[test]
    fn what_scrolls_is_a_frame() {
        let scroller = |height| {
            split([
                (1, node([0.0, 0.0, 400.0, 300.0], &[2])),
                (
                    2,
                    Node {
                        clips: [false, true],
                        ..node([0.0, 50.0, 400.0, 100.0], &[3])
                    },
                ),
                (3, node([0.0, -20.0, 400.0, height], &[])),
            ])
        };
        let plan = scroller(1000.0);
        assert_eq!(plan.frames.len(), 2);
        let frame = &plan.frames[1];
        assert_eq!(parts(frame), [vec![3]]);
        let clip = frame.clip.unwrap();
        assert_eq!(clip.edges, [-FAR, 0.0, FAR, 100.0]);
        assert_eq!(frame.visible_inside, [0.0, 0.0, 400.0, 100.0]);
        let fits = split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2])),
            (
                2,
                Node {
                    clips: [true; 2],
                    ..node([0.0, 50.0, 400.0, 100.0], &[3])
                },
            ),
            (3, node([0.0, 0.0, 400.0, 100.0], &[])),
        ]);
        assert_eq!(fits.frames.len(), 1);
    }

    #[test]
    fn rows_keep_pointers_from_what_is_behind_them() {
        let row = Node {
            takes_pointers: false,
            ..native([20.0, 0.0, 100.0, 32.0])
        };
        let plan = split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4])),
            (2, native([10.0, 10.0, 80.0, 32.0])),
            (3, row.clone()),
            (4, node([100.0, 0.0, 10.0, 10.0], &[])),
        ]);
        assert_eq!(plan.frames[2].below.plates, [row.own()]);
        // Nothing has to be kept from the row itself.
        let Part::Run(run) = &plan.frames[0].parts[2] else {
            panic!()
        };
        assert!(run.plates.is_empty());
    }

    #[test]
    fn what_is_above_a_native_one_keeps_pointers_from_it() {
        let inert = Node {
            is_inert: true,
            ..node([0.0, 0.0, 400.0, 300.0], &[5])
        };
        let plan = split([
            (1, node([0.0, 0.0, 400.0, 300.0], &[2, 3, 4])),
            (
                2,
                Node {
                    children: vec![6],
                    ..native([10.0, 10.0, 80.0, 32.0])
                },
            ),
            (3, node([200.0, 0.0, 50.0, 50.0], &[])),
            (4, inert),
            (5, node([20.0, 20.0, 50.0, 50.0], &[])),
            // A part of the button
            (6, node([0.0, 0.0, 16.0, 16.0], &[])),
        ]);
        let Part::Run(run) = &plan.frames[0].parts[1] else {
            panic!()
        };
        assert_eq!(run.plates, [[20.0, 20.0, 50.0, 50.0]]);
        let Part::Run(run) = &plan.frames[1].parts[0] else {
            panic!()
        };
        assert!(run.plates.is_empty());
    }

    #[test]
    fn the_color_of_the_window_is_left_out_where_nothing_is_behind_it() {
        let base = |rect: Rect, children: &[Id]| Node {
            base: Some(None),
            ..node(rect, children)
        };
        let plan = split([
            (1, base([0.0, 0.0, 400.0, 300.0], &[2, 3, 4, 5])),
            (2, base([0.0, 0.0, 100.0, 300.0], &[])),
            // A card, and something on it
            (3, node([120.0, 0.0, 100.0, 100.0], &[6])),
            // It lies on the card.
            (4, base([200.0, 50.0, 100.0, 100.0], &[])),
            (
                5,
                Node {
                    opacity: 0.5,
                    ..base([0.0, 200.0, 50.0, 50.0], &[])
                },
            ),
            (6, base([10.0, 10.0, 10.0, 10.0], &[])),
        ]);
        assert_eq!(plan.clear, HashSet::from([1, 2]));
        assert!(plan.frames[0].below.is_empty());
        assert_eq!(parts(&plan.frames[0]), [vec![3, 4, 5]]);
    }

    #[test]
    fn what_is_missing_is_left_out() {
        assert!(split([]).frames.is_empty());
        let plan = split([(1, node([0.0, 0.0, 400.0, 300.0], &[7]))]);
        assert!(plan.frames[0].parts.is_empty());
    }

    #[test]
    fn nothing_is_drawn_of_what_is_invisible() {
        let hidden = Node {
            opacity: 0.0,
            ..node([0.0, 0.0, 50.0, 50.0], &[])
        };
        let plan = split([(1, node([0.0, 0.0, 400.0, 300.0], &[2])), (2, hidden)]);
        assert!(plan.frames[0].parts.is_empty());
    }
}
