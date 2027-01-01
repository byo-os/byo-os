//! Safe areas: how much at the edges of a view is covered by something else, such as the buttons
//! of its window. See `SAFE_AREAS.md`.
//!
//! Whoever covers it says so with `safe-area` and `safe-corners`. All that is inside inherits it,
//! until something makes space for it with a class like `pt-safe`. That only depends on props, not
//! on where things end up, so it is known before the layout.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::RequestRedraw;

use crate::props::types::{ByoRect, ByoVal, parse_f32};
use crate::props::view::{ViewFields, ViewProps};
use crate::transition::config::{
    SAFE_AREA_PROPS, TransitionConfig, TransitionProperty, parse_transition_prop,
};
use crate::transition::state::{ActiveTransitions, AnimatableValue};
use crate::transition::systems::MAX_TICK_DELTA;

/// How much is covered, in logical pixels
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct SafeArea {
    /// At the top, right, bottom and left
    pub edges: [f32; 4],
    /// How wide what covers the corners is: top left, top right, bottom right, bottom left. It is
    /// as high as that edge.
    pub corners: [f32; 4],
    /// Whether this belongs to the frame of an app instead of its content, for `chrome:`
    pub is_chrome: bool,
}

impl SafeArea {
    /// How much is covered at the top
    pub fn top(&self) -> f32 {
        self.edges[TOP]
    }

    /// How much is covered at the bottom, such as by a keyboard on the screen
    pub fn bottom(&self) -> f32 {
        self.edges[BOTTOM]
    }
}

const TOP: usize = 0;
const RIGHT: usize = 1;
const BOTTOM: usize = 2;
const LEFT: usize = 3;

/// Change `values` to what a prop says: 1, 2, 3 or 4 of them, as for `padding`. Those that are
/// `inherit` stay.
fn set(values: &mut [f32; 4], prop: &str) {
    let words: Vec<_> = prop.split_whitespace().collect();
    let which = match words.len() {
        1 => [0; 4],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return,
    };
    for (value, i) in values.iter_mut().zip(which) {
        let word = words[i].strip_suffix("px").unwrap_or(words[i]);
        if let Some(new) = parse_f32(word) {
            *value = new.max(0.0);
        }
    }
}

/// What a class like `pt-safe`, `px-safe-top-or-2` or `h-safe-top` changes
struct Class<'a> {
    /// `pt`, `mx`, `bottom`, `min-h` …
    name: &'a str,
    /// Next to what is in the corners of this edge, instead of the edge itself
    beside: Option<usize>,
    /// `-offset-4`: that much more
    offset: f32,
    /// `-or-4`: at least that
    least: f32,
}

impl<'a> Class<'a> {
    fn parse(class: &'a str) -> Option<Self> {
        let (name, rest) = class.split_once("-safe")?;
        let (beside, rest) = if let Some(rest) = rest.strip_prefix("-top") {
            (Some(TOP), rest)
        } else if let Some(rest) = rest.strip_prefix("-bottom") {
            (Some(BOTTOM), rest)
        } else {
            (None, rest)
        };
        let is_height = matches!(name, "h" | "min-h" | "max-h");
        let spacing = |text| {
            let size = is_height.then(|| super::theme::current().size(text));
            let value = match super::tailwind::spacing_scale(text) {
                Some(Val::Px(value)) => Some(value),
                _ => None,
            };
            size.flatten().or(value)
        };
        let (mut offset, mut least) = (0.0, 0.0);
        if let Some(value) = rest.strip_prefix("-offset-") {
            offset = spacing(value)?;
        } else if let Some(value) = rest.strip_prefix("-or-") {
            least = spacing(value)?;
        } else if !rest.is_empty() {
            return None;
        }
        Some(Self {
            name,
            beside,
            offset,
            least,
        })
    }

    /// Which edges it is about, if it is about any
    fn edges(&self) -> Option<[bool; 4]> {
        let name = match self.name.strip_prefix(['p', 'm']) {
            Some(rest) if rest.len() <= 1 => rest,
            _ => self.name,
        };
        let edges = match name {
            "" | "inset" => [true; 4],
            "x" | "inset-x" => [false, true, false, true],
            "y" | "inset-y" => [true, false, true, false],
            "t" | "top" => [true, false, false, false],
            "r" | "right" => [false, true, false, false],
            "b" | "bottom" => [false, false, true, false],
            "l" | "left" => [false, false, false, true],
            _ => return None,
        };
        // Only the sides are beside something.
        let is_known = self.beside.is_none() || !(edges[TOP] || edges[BOTTOM]);
        is_known.then_some(edges)
    }

    /// The corner that is covered at this end of the edge that this is beside
    fn corner(&self, side: usize) -> Option<usize> {
        Some(match (self.beside?, side) {
            (TOP, LEFT) => 0,
            (TOP, _) => 1,
            (_, LEFT) => 3,
            _ => 2,
        })
    }

    fn value(&self, area: &SafeArea, side: usize) -> Val {
        let covered = match self.corner(side) {
            Some(corner) => area.corners[corner],
            None => area.edges[side],
        };
        Val::Px((covered + self.offset).max(self.least))
    }
}

/// Apply a class about safe areas. Returns whether it is one.
pub fn apply_class(props: &mut ViewFields, class: &str) -> bool {
    let Some(class) = Class::parse(class) else {
        return false;
    };
    let area = props.safe;
    if let (Some(edge), "h" | "min-h" | "max-h") = (class.beside, class.name) {
        let mut height = Some(ByoVal(class.value_of_edge(&area, edge)));
        if let Some(covered) = class.is_below(&area) {
            height = Some(ByoVal(Val::Px(covered + class.least)));
            let padding = props.padding.get_or_insert(ByoRect(UiRect::ZERO));
            padding.0.top = Val::Px(covered);
        }
        match class.name {
            "h" => props.height = height,
            "min-h" => props.min_height = height,
            _ => props.max_height = height,
        }
        return true;
    }
    let Some(edges) = class.edges() else {
        return false;
    };
    let is_padding = class.name.starts_with('p');
    for side in (0..4).filter(|side| edges[*side]) {
        let value = class.value(&area, side);
        if !is_padding && !class.name.starts_with('m') {
            let offset = match side {
                TOP => &mut props.top,
                RIGHT => &mut props.right,
                BOTTOM => &mut props.bottom,
                _ => &mut props.left,
            };
            *offset = Some(ByoVal(value));
            continue;
        }
        let rect = match is_padding {
            true => &mut props.padding,
            false => &mut props.margin,
        };
        let rect = &mut rect.get_or_insert(ByoRect(UiRect::ZERO)).0;
        *match side {
            TOP => &mut rect.top,
            RIGHT => &mut rect.right,
            BOTTOM => &mut rect.bottom,
            _ => &mut rect.left,
        } = value;
    }
    true
}

impl Class<'_> {
    /// On a computer, a toolbar is around the buttons of its window, and at least as high as these. The status bar of a
    /// phone goes across the whole screen, so nothing can be next to it: the toolbar is as high as
    /// always below it, and has its background behind it. Returns how much is covered then.
    fn is_below(&self, area: &SafeArea) -> Option<f32> {
        let covered = area.edges[TOP];
        let is_toolbar =
            self.beside == Some(TOP) && matches!(self.name, "h" | "min-h") && self.least > 0.0;
        (is_toolbar && covered > 0.0 && super::theme::current().is_phone).then_some(covered)
    }

    fn value_of_edge(&self, area: &SafeArea, edge: usize) -> Val {
        Val::Px((area.edges[edge] + self.offset).max(self.least))
    }
}

/// What is still covered for those inside of a view: what it says itself, without what it has
/// made space for
fn inside(props: &ViewFields, around: SafeArea) -> SafeArea {
    let mut area = around;
    if area != SafeArea::default() {
        let classes = props.class.as_deref().unwrap_or_default();
        super::tailwind::applicable(classes, props.around, |class| {
            let Some(class) = Class::parse(class) else {
                return;
            };
            if class.is_below(&area).is_some() {
                area.edges[TOP] = 0.0;
            }
            for side in 0..4 {
                if !class.edges().is_some_and(|e| e[side]) {
                    continue;
                }
                if let Some(corner) = class.corner(side) {
                    area.corners[corner] = 0.0;
                    continue;
                }
                area.edges[side] = 0.0;
                // Next to or below something, one isn't in its corner any more.
                let corners = match side {
                    TOP => [0, 1],
                    RIGHT => [1, 2],
                    BOTTOM => [2, 3],
                    _ => [3, 0],
                };
                for corner in corners {
                    area.corners[corner] = 0.0;
                }
            }
        });
    }
    match props.surface.as_deref() {
        Some("chrome") => area.is_chrome = true,
        Some("content") => area.is_chrome = false,
        _ => {}
    }
    if let Some(edges) = &props.safe_area {
        from_start(&mut area.edges, edges, props, [(RIGHT, LEFT), (TOP, TOP)]);
    }
    if let Some(corners) = &props.safe_corners {
        from_start(&mut area.corners, corners, props, [(0, 1), (2, 3)]);
    }
    area
}

/// If `start` is before the values, those for the left are about where lines begin. These pairs are next to each other.
fn from_start(values: &mut [f32; 4], prop: &str, props: &ViewFields, pairs: [(usize, usize); 2]) {
    let Some(prop) = prop.trim_start().strip_prefix("start ") else {
        return set(values, prop);
    };
    let turn = |values: &mut [f32; 4]| {
        for (a, b) in pairs.iter().filter(|_| props.around.is_rtl()) {
            values.swap(*a, *b);
        }
    };
    turn(values);
    set(values, prop);
    turn(values);
}

#[derive(Default)]
pub struct Insides {
    /// What is covered in those that are inside of each view, unless that is nothing
    areas: HashMap<Entity, SafeArea>,
    /// The `safe-area` of views that say one, on its way to what they say
    moving: HashMap<Entity, ActiveTransitions>,
}

/// Where the edges of `area` are now, if the view has a transition for its `safe-area`. All that is inside moves together
/// then, such as what a keyboard pushes up.
fn on_its_way(active: &mut ActiveTransitions, props: &ViewProps, mut area: SafeArea) -> SafeArea {
    let mut rules = parse_transition_prop(props.transition.as_deref().unwrap_or_default());
    // `all` is about the view itself.
    rules.retain(|r| r.property != TransitionProperty::All);
    let targets = SAFE_AREA_PROPS.into_iter().zip(area.edges);
    let targets = targets.map(|(prop, edge)| (prop, AnimatableValue::F32(edge)));
    let config = TransitionConfig { rules };
    active.set_targets(&config, targets.collect(), |_, value, _| value.clone());
    area.edges = SAFE_AREA_PROPS.map(|prop| active.f32(prop).max(0.0));
    area
}

/// Tell each view what is covered around it, before the classes are looked at.
#[allow(clippy::type_complexity)]
pub fn inherit_safe_areas(
    mut queries: ParamSet<(
        Query<Entity, (With<ViewProps>, Or<(Changed<ViewProps>, Changed<ChildOf>)>)>,
        Query<&mut ViewProps>,
    )>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    mut insides: Local<Insides>,
    time: Res<Time>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let Insides {
        areas: insides,
        moving,
    } = &mut *insides;
    let mut stack: Vec<_> = queries.p0().iter().map(|entity| (entity, None)).collect();
    let mut views = queries.p1();
    insides.retain(|entity, _| views.contains(*entity));
    moving.retain(|entity, _| views.contains(*entity));
    let delta = time.delta_secs().min(MAX_TICK_DELTA);
    for (entity, active) in moving.iter_mut().filter(|(_, a)| a.is_running()) {
        active.tick(delta);
        stack.push((*entity, None));
    }
    while let Some((entity, around)) = stack.pop() {
        if !views.contains(entity) {
            // There can still be some in it.
            stack.extend(children.of(entity).map(|c| (c, around)));
            continue;
        }
        let around = around.unwrap_or_else(|| {
            let mut ancestors = parents.iter_ancestors(entity);
            let parent = ancestors.find(|a| views.contains(*a));
            let found = parent.and_then(|p| insides.get(&p));
            found.copied().unwrap_or_default()
        });
        let mut props = views.get_mut(entity).expect("just checked");
        // It may have been replaced, and not know it any more.
        if props.safe != around {
            props.safe = around;
        }
        let mut new = inside(&props, around);
        if props.safe_area.is_some() {
            new = on_its_way(moving.entry(entity).or_default(), &props, new);
        } else {
            moving.remove(&entity);
        }
        let old = match new == SafeArea::default() {
            true => insides.remove(&entity),
            false => insides.insert(entity, new),
        };
        if old.unwrap_or_default() != new {
            stack.extend(children.of(entity).map(|c| (c, Some(new))));
        }
    }
    if moving.values().any(ActiveTransitions::is_running) {
        redraw.write(RequestRedraw);
    }
}

/// The direct children, if there are any
trait DirectChildren {
    fn of(&self, entity: Entity) -> impl Iterator<Item = Entity>;
}

impl DirectChildren for Query<'_, '_, &Children> {
    fn of(&self, entity: Entity) -> impl Iterator<Item = Entity> {
        self.get(entity).into_iter().flat_map(|c| c.iter())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: SafeArea = SafeArea {
        edges: [36.0, 0.0, 20.0, 0.0],
        corners: [0.0, 90.0, 0.0, 0.0],
        is_chrome: false,
    };

    fn with(class: &str) -> ViewFields {
        let props = ViewFields {
            safe: AREA,
            class: Some(class.into()),
            ..default()
        };
        super::super::resolve_view_props(&props)
    }

    #[test]
    fn classes() {
        let padding = |class: &str| with(class).padding.unwrap().0;
        assert_eq!(
            padding("p-2 pt-safe pb-safe-offset-4"),
            UiRect::new(Val::Px(8.0), Val::Px(8.0), Val::Px(36.0), Val::Px(36.0))
        );
        assert_eq!(
            padding("px-safe-top-or-2"),
            UiRect::horizontal(Val::Px(8.0)).with_right(Val::Px(90.0))
        );
        assert_eq!(padding("p-safe").bottom, Val::Px(20.0));
        // A background that leaves out what the buttons of a window are in
        let props = with("bg-red-500 bg-below-bar");
        assert!(props.background_color.is_none());
        let gradient = props.background_gradient.unwrap();
        assert!(gradient.contains(" 36px, #"), "{gradient}");
        assert_eq!(super::super::gradient::parse(&gradient).len(), 1);
        assert!(with("bg-red-500").background_gradient.is_none());
        assert_eq!(with("h-safe-top-or-11").height.unwrap().0, Val::Px(44.0));
        assert_eq!(with("h-safe-top").height.unwrap().0, Val::Px(36.0));
        // These are also names of paddings.
        let toolbar = with("h-safe-top-or-toolbar");
        assert_eq!(toolbar.height.unwrap().0, Val::Px(52.0));
        assert_eq!(
            with("bottom-safe-offset-2").bottom.unwrap().0,
            Val::Px(28.0)
        );
        assert_eq!(with("mb-safe").margin.unwrap().0.bottom, Val::Px(20.0));
        assert!(with("pt-safe-top pt-safety w-safe").padding.is_none());
    }

    #[test]
    fn only_once() {
        let mut props = ViewFields {
            class: Some("pt-safe".into()),
            ..default()
        };
        let below = super::inside(&props, AREA);
        assert_eq!(
            (below.edges, below.corners),
            ([0.0, 0.0, 20.0, 0.0], [0.0; 4])
        );
        // What it says itself is about what is in it.
        props.safe_area = Some("4 inherit 0 inherit".into());
        assert_eq!(super::inside(&props, AREA).edges, [4.0, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn toolbars_are_below_the_status_bar_of_a_phone() {
        use super::super::theme;
        let mut phone = theme::current();
        phone.is_phone = true;
        theme::set(phone);
        let bar = with("h-safe-top-or-11 px-safe-top-or-2");
        assert_eq!(bar.height.as_ref().unwrap().0, Val::Px(80.0));
        assert_eq!(bar.padding.as_ref().unwrap().0.top, Val::Px(36.0));
        let props = ViewFields {
            class: Some("h-safe-top-or-11".into()),
            ..default()
        };
        assert_eq!(super::inside(&props, AREA).edges, [0.0, 0.0, 20.0, 0.0]);
        // Without a height of its own, it is only what is covered.
        assert_eq!(with("h-safe-top").height.unwrap().0, Val::Px(36.0));
    }
}
