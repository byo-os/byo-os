//! What is in a window, as elements of XAML: a canvas for each frame of the plan, with native ones and what we draw in it

use std::collections::{HashMap, HashSet};

use byo_compositor::engine::NodeId;
use byo_host_win32::geometry::{Affine, Rounded};
use byo_host_win32::scene::Scene;
use byo_winui_bindings::*;
use windows_core::{Error, Interface, Result};
use windows_numerics::Vector2;

use crate::ink::{Ink, Subject, is_lost};
use crate::look::Changed;
use crate::order::{Step, leaving, steps};
use crate::plan::{Frame, Part, Plan, Run};
use crate::sheet::Sheet;
use crate::widgets::{Boxes, Env, Native};
use crate::xaml::{OrSay, Xaml, canvas, nothing};

/// A child of one of our canvases
#[derive(Clone, Copy, Debug, PartialEq)]
enum Child {
    Sheet(u64),
    Frame(NodeId),
    Native(u64),
    /// What the children of the frame are in
    Inner,
}

struct Shown {
    outer: Canvas,
    inner: Canvas,
    place: MatrixTransform,
    to: Option<Affine>,
    size: Option<[f64; 2]>,
    opacity: f32,
    is_inert: bool,
    clip: Option<Rounded>,
    is_round: bool,
    native: Option<(u64, Native)>,
    below: Option<(u64, Sheet)>,
    runs: Vec<(u64, Sheet)>,
    above: Option<(u64, Sheet)>,
    /// What is in both canvases now
    outside: Vec<Child>,
    inside: Vec<Child>,
}

pub struct View {
    /// It has the focus if nothing in it has, and gets all pointers and keys.
    pub root: Canvas,
    frames: HashMap<NodeId, Shown>,
    /// The frame that is in the root
    top: Option<NodeId>,
    /// The next number for a child
    next: u64,
}

/// What it takes to show a plan
pub struct Around<'a> {
    pub ink: &'a mut Ink,
    pub subject: Subject<'a>,
    pub changed: &'a Changed,
    /// Widgets with other props
    pub natives: &'a HashSet<NodeId>,
    pub env: &'a Env,
}

impl Shown {
    fn new() -> Result<Self> {
        let (outer, inner) = (canvas()?, canvas()?);
        let place = MatrixTransform::new()?;
        outer
            .ui()?
            .SetRenderTransform(&place.cast::<Transform>()?)?;
        Ok(Self {
            outer,
            inner,
            place,
            to: None,
            size: None,
            opacity: 1.0,
            is_inert: false,
            clip: None,
            is_round: false,
            native: None,
            below: None,
            runs: Vec::new(),
            above: None,
            outside: Vec::new(),
            inside: Vec::new(),
        })
    }

    /// Put it where it belongs.
    fn place(&mut self, frame: &Frame, ink: &Ink, scale: f32) -> Result<()> {
        let mut to = frame.to;
        let mut size = frame.size;
        if frame.is_native && frame.to_window.is_plain() {
            // Letters are only sharp on whole pixels.
            let at = [frame.to_window.x, frame.to_window.y];
            let round = |v: f32| (v * scale).round() / scale;
            size = [0, 1].map(|i| (round(at[i] + size[i]) - round(at[i])).max(0.0));
            to.x += round(at[0]) - at[0];
            to.y += round(at[1]) - at[1];
        }
        if self.to != Some(to) {
            let [a, b, c, d] = to.m.map(f64::from);
            self.place.SetMatrix(Matrix {
                m11: a,
                m12: b,
                m21: c,
                m22: d,
                offset_x: f64::from(to.x),
                offset_y: f64::from(to.y),
            })?;
            self.to = Some(to);
        }
        if self.opacity != frame.opacity {
            self.outer
                .ui()?
                .SetOpacity(f64::from(frame.opacity.clamp(0.0, 1.0)))?;
            self.opacity = frame.opacity;
        }
        if let Some((_, native)) = &self.native {
            let size = size.map(f64::from);
            let element = native.element()?;
            if self.size != Some(size) {
                let framework = element.framework()?;
                framework.SetWidth(size[0])?;
                framework.SetHeight(size[1])?;
                self.size = Some(size);
            }
            if self.is_inert != frame.is_inert && native.takes_pointers() {
                element.ui()?.SetIsHitTestVisible(!frame.is_inert)?;
                self.is_inert = frame.is_inert;
            }
        }
        if self.clip != frame.clip {
            self.cut(frame.clip, ink)?;
            self.clip = frame.clip;
        }
        Ok(())
    }

    fn cut(&mut self, clip: Option<Rounded>, ink: &Ink) -> Result<()> {
        let inner = self.inner.ui()?;
        let Some(clip) = clip else {
            inner.SetClip(None::<&RectangleGeometry>)?;
            return self.round(None, ink);
        };
        let [x, y, width, height] = clip.rect();
        let shape = RectangleGeometry::new()?;
        // Less than nothing would be an error.
        shape.SetRect(Rect {
            x,
            y,
            width: width.max(0.0),
            height: height.max(0.0),
        })?;
        // That also counts for pointers.
        inner.SetClip(&shape)?;
        self.round((clip.radius() != Some(0.0)).then_some(clip), ink)
    }

    /// Only the compositor can cut round corners.
    fn round(&mut self, clip: Option<Rounded>, ink: &Ink) -> Result<()> {
        if clip.is_none() && !self.is_round {
            return Ok(());
        }
        let visual = ElementCompositionPreview::GetElementVisual(&self.inner.element()?)?;
        match clip {
            Some(clip) => {
                let [left, top, right, bottom] = clip.edges;
                let [tl, tr, br, bl] = clip.radii.map(|[x, y]| Vector2 { x, y });
                let shape = ink
                    .compositor
                    .cast::<ICompositor7>()?
                    .CreateRectangleClipWithSidesAndRadius(
                        left, top, right, bottom, tl, tr, br, bl,
                    )?;
                visual.SetClip(&shape.cast::<CompositionClip>()?)?;
            }
            None => visual.SetClip(None::<&CompositionClip>)?,
        }
        self.is_round = clip.is_some();
        Ok(())
    }

    fn child(&self, child: Child) -> Option<Result<UIElement>> {
        let sheets = self.below.iter().chain(&self.runs).chain(&self.above);
        match child {
            Child::Sheet(key) => {
                let mut all = sheets.filter(|(other, _)| *other == key);
                all.next().map(|(_, sheet)| sheet.host.element())
            }
            Child::Native(key) => {
                let native = self.native.as_ref().filter(|(other, _)| *other == key);
                native.map(|(_, native)| native.element())
            }
            Child::Inner => Some(self.inner.element()),
            Child::Frame(_) => None,
        }
    }
}

impl View {
    pub fn new() -> Result<Self> {
        let root = canvas()?;
        root.cast::<IPanel>()?.SetBackground(&nothing()?)?;
        let ui = root.ui()?;
        ui.SetIsTabStop(true)?;
        // Without a name, it has no peer that could point to ours, see `access.rs`. Nobody hears this one.
        AutomationProperties::SetName(&root.element()?, "content")?;
        ui.SetUseSystemFocusVisuals(false)?;
        // Fingers are for the engine, which scrolls by itself.
        ui.SetManipulationMode(ManipulationModes::None)?;
        Ok(Self {
            root,
            frames: HashMap::new(),
            top: None,
            next: 0,
        })
    }

    /// The control that stands for a widget
    pub fn native(&self, id: NodeId) -> Option<&Native> {
        self.frames.get(&id)?.native.as_ref().map(|(_, n)| n)
    }

    /// All that have a control
    pub fn natives(&self) -> impl Iterator<Item = NodeId> {
        let all = self.frames.iter();
        all.filter(|(_, shown)| shown.native.is_some())
            .map(|(id, _)| *id)
    }

    /// The graphics card is gone.
    pub fn lose(&mut self) {
        for shown in self.frames.values_mut() {
            let sheets = shown.below.iter_mut().chain(&mut shown.runs);
            for (_, sheet) in sheets.chain(&mut shown.above) {
                sheet.lose().or_say("empty a picture");
            }
        }
    }

    /// Show a plan. It only fails if the graphics card is gone.
    pub fn show(&mut self, plan: &Plan, around: &mut Around) -> Result<()> {
        let wanted: HashSet<NodeId> = plan.frames.iter().map(|f| f.id).collect();
        let gone: Vec<NodeId> = self
            .frames
            .keys()
            .filter(|id| !wanted.contains(id))
            .copied()
            .collect();
        for id in gone {
            if let Some(shown) = self.frames.remove(&id) {
                // Something in it may be somewhere else now.
                let emptied = shown.inner.children().and_then(|all| all.Clear());
                emptied.or_say("empty an element");
            }
        }
        let mut lists = Vec::new();
        for (i, frame) in plan.frames.iter().enumerate() {
            match self.frame(frame, around) {
                Ok(list) => lists.push((frame.id, list)),
                Err(e) if is_lost(&e) => return Err(e),
                Err(e) => eprintln!("can’t show an element: {e}"),
            }
            if i == 0 && self.top != Some(frame.id) {
                self.top = self.put_top(frame.id).or_say("fill a window");
            }
        }
        // All go out first, as nothing can be in two places.
        for (id, [outside, inside]) in &lists {
            if let Some(shown) = self.frames.get_mut(id) {
                let out = take_out(&shown.outer, &mut shown.outside, outside);
                out.or_say("take an element out");
                let out = take_out(&shown.inner, &mut shown.inside, inside);
                out.or_say("take an element out");
            }
        }
        for (id, [outside, inside]) in lists {
            self.put(id, outside, false).or_say("put an element in");
            self.put(id, inside, true).or_say("put an element in");
        }
        Ok(())
    }

    fn put_top(&self, id: NodeId) -> Result<NodeId> {
        let shown = self.frames.get(&id).ok_or_else(Error::empty)?;
        self.root.children()?.Append(&shown.outer.element()?)?;
        Ok(id)
    }

    fn key(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Bring a frame up to date. Returns what has to be in both of its canvases.
    fn frame(&mut self, frame: &Frame, around: &mut Around) -> Result<[Vec<Child>; 2]> {
        let mut shown = match self.frames.remove(&frame.id) {
            Some(shown) => shown,
            None => Shown::new()?,
        };
        let done = self.fill(&mut shown, frame, around);
        self.frames.insert(frame.id, shown);
        done
    }

    fn fill(
        &mut self,
        shown: &mut Shown,
        frame: &Frame,
        around: &mut Around,
    ) -> Result<[Vec<Child>; 2]> {
        self.set_native(shown, frame, around);
        shown.place(frame, around.ink, around.subject.scale)?;
        let mut outside = Vec::new();
        let mut inside = Vec::new();
        let (below, above) = (shown.below.take(), shown.above.take());
        shown.below = self.sheet(below, &frame.below, frame, false, around)?;
        outside.extend(shown.below.iter().map(|(key, _)| Child::Sheet(*key)));
        outside.extend(shown.native.iter().map(|(key, _)| Child::Native(*key)));
        outside.push(Child::Inner);
        let mut before = std::mem::take(&mut shown.runs);
        for part in &frame.parts {
            match part {
                Part::Frame(id) => inside.push(Child::Frame(*id)),
                Part::Run(run) => {
                    let known = before.iter().position(|(_, sheet)| sheet.is_of(run));
                    let known = known.map(|at| before.remove(at));
                    if let Some(sheet) = self.sheet(known, run, frame, true, around)? {
                        inside.push(Child::Sheet(sheet.0));
                        shown.runs.push(sheet);
                    }
                }
            }
        }
        shown.above = self.sheet(above, &frame.above, frame, false, around)?;
        outside.extend(shown.above.iter().map(|(key, _)| Child::Sheet(*key)));
        Ok([outside, inside])
    }

    fn set_native(&mut self, shown: &mut Shown, frame: &Frame, around: &mut Around) {
        let widget = around.subject.scene.widget(frame.id);
        let Some(widget) = widget.filter(|_| frame.is_native) else {
            shown.native = None;
            return;
        };
        let is_known = match &shown.native {
            Some((_, native)) if native.fits(widget, around.env) => true,
            _ => {
                let new = Native::new(widget, frame.id, around.env);
                shown.native = new
                    .or_say("make a control")
                    .map(|native| (self.key(), native));
                shown.size = None;
                shown.is_inert = false;
                false
            }
        };
        if let Some((_, native)) = &shown.native
            && (!is_known || around.natives.contains(&frame.id))
        {
            let boxes = boxes(around.subject.scene, frame.id);
            native
                .set(widget, &boxes, around.env)
                .or_say("change a control");
        }
    }

    fn sheet(
        &mut self,
        known: Option<(u64, Sheet)>,
        run: &Run,
        frame: &Frame,
        is_inside: bool,
        around: &mut Around,
    ) -> Result<Option<(u64, Sheet)>> {
        if run.is_empty() {
            return Ok(None);
        }
        let (key, mut sheet) = match known {
            Some(known) => known,
            None => (self.key(), Sheet::new(around.ink)?),
        };
        let visible = match is_inside {
            true => frame.visible_inside,
            false => frame.visible,
        };
        let (ink, subject) = (&mut *around.ink, &around.subject);
        match sheet.show(run, frame, visible, ink, subject, around.changed) {
            Err(e) if is_lost(&e) => return Err(e),
            Err(e) => eprintln!("can’t draw a picture: {e}"),
            Ok(()) => {}
        }
        Ok(Some((key, sheet)))
    }

    /// Put in what is missing, in the right order.
    fn put(&mut self, id: NodeId, wanted: Vec<Child>, is_inside: bool) -> Result<()> {
        let Some(shown) = self.frames.get(&id) else {
            return Ok(());
        };
        let (canvas, now) = match is_inside {
            true => (&shown.inner, &shown.inside),
            false => (&shown.outer, &shown.outside),
        };
        // One that couldn't be made has no element.
        let wanted: Vec<Child> = wanted
            .into_iter()
            .filter(|child| match child {
                Child::Frame(id) => self.frames.contains_key(id),
                _ => true,
            })
            .collect();
        let steps = steps(now, &wanted);
        let mut done = Ok(());
        if !steps.is_empty() {
            let children = canvas.children()?;
            for step in steps {
                done = match step {
                    Step::Remove(at) => children.RemoveAt(at as u32),
                    Step::Move(from, to) => children
                        .cast::<IUIElementCollection>()
                        .and_then(|all| all.Move(from as u32, to as u32)),
                    Step::Insert(at, child) => {
                        let element = match child {
                            Child::Frame(id) => self.frames.get(&id).map(|s| s.outer.element()),
                            child => shown.child(child),
                        };
                        let element = element.unwrap_or_else(|| Err(Error::empty()));
                        element.and_then(|element| children.InsertAt(at as u32, &element))
                    }
                };
                if done.is_err() {
                    // So that the list isn't about something else than what is there
                    let _ = children.Clear();
                    break;
                }
            }
        }
        let now = match done {
            Ok(()) => wanted,
            Err(_) => Vec::new(),
        };
        if let Some(shown) = self.frames.get_mut(&id) {
            match is_inside {
                true => shown.inside = now,
                false => shown.outside = now,
            }
        }
        done
    }
}

/// Where our layout has space in a widget for what it shows
fn boxes(scene: &Scene, id: NodeId) -> Boxes {
    let around = scene.get(id);
    let is_rtl = scene
        .widget(id)
        .is_some_and(|w| w.props.contains_key("rtl"));
    let width = around.filter(|_| is_rtl).map(|e| e.rect[2]);
    // The app can have something of its own there instead.
    let free = |name: &str| {
        let slot = scene.slot(id, name);
        let [x, y, w, h] = slot.filter(|e| e.children.is_empty())?.rect;
        // Our layout has turned them around already, and XAML does that as well.
        Some([width.map_or(x, |width| width - x - w), y, w, h])
    };
    Boxes {
        start: free("start"),
        label: free("label"),
    }
}

fn take_out(canvas: &Canvas, now: &mut Vec<Child>, wanted: &[Child]) -> Result<()> {
    let gone = leaving(now, wanted);
    if !gone.is_empty() {
        let children = canvas.children()?;
        for at in gone {
            children.RemoveAt(at as u32)?;
        }
    }
    Ok(())
}
