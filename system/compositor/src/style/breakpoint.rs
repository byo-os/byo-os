//! Classes that depend on how much space there is: `md:flex-row` if the window is at least
//! 768 px wide, and `@md:flex-row` for the closest view with `@container`. See `THEME.md`.
//!
//! How wide something is only turns out when it is laid out, so what depends on it changes in the
//! frame after that. Only which steps are reached counts, so nothing happens for most sizes.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::RequestRedraw;

use crate::props::text::TextProps;
use crate::props::view::ViewProps;
use crate::screens::Screens;
use crate::tree::ByoNode;

/// The same as in Tailwind
const WINDOW: [(&str, f32); 5] = [
    ("sm", 640.0),
    ("md", 768.0),
    ("lg", 1024.0),
    ("xl", 1280.0),
    ("2xl", 1536.0),
];

const CONTAINER: [(&str, f32); 13] = [
    ("@3xs", 256.0),
    ("@2xs", 288.0),
    ("@xs", 320.0),
    ("@sm", 384.0),
    ("@md", 448.0),
    ("@lg", 512.0),
    ("@xl", 576.0),
    ("@2xl", 672.0),
    ("@3xl", 768.0),
    ("@4xl", 896.0),
    ("@5xl", 1024.0),
    ("@6xl", 1152.0),
    ("@7xl", 1280.0),
];

/// How many steps the window and the container around something reach
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Widths {
    window: u8,
    container: u8,
}

fn reached(steps: &[(&str, f32)], width: f32) -> u8 {
    // Sizes that aren't whole pixels shouldn't miss it.
    steps.iter().take_while(|s| width + 0.01 >= s.1).count() as u8
}

impl Widths {
    /// Whether something like `md`, `max-md` or `@md` applies. `None` if it isn't about this.
    pub fn applies(self, variant: &str) -> Option<bool> {
        let (name, is_max) = match variant.split_once("max-") {
            Some(("", rest)) => (rest.to_owned(), true),
            Some(("@", rest)) => (format!("@{rest}"), true),
            _ => (variant.to_owned(), false),
        };
        let find = |steps: &[(&str, f32)], count: u8| {
            let at = steps.iter().position(|s| s.0 == name)?;
            Some((usize::from(count) > at) != is_max)
        };
        find(&WINDOW, self.window).or_else(|| find(&CONTAINER, self.container))
    }
}

/// What a view with `@container` or `@window` is for those inside of it
#[derive(Debug, Clone, Copy, PartialEq)]
struct Kind {
    is_window: bool,
    is_container: bool,
}

fn kind(props: &ViewProps) -> Kind {
    let has = |name| {
        let class = props.class.as_deref().unwrap_or_default();
        class.split_whitespace().any(|c| c == name)
    };
    Kind {
        is_window: has("@window"),
        is_container: has("@container"),
    }
}

#[derive(Resource, Default)]
pub struct Breakpoints {
    /// The main one
    screen: Widths,
    /// Those of the others, by ID
    others: HashMap<String, Widths>,
    /// The steps that those which measure have reached
    measured: HashMap<Entity, Widths>,
    /// Those for which that has changed
    changed: Vec<Entity>,
    is_other_screen: bool,
    /// What there is for those that are inside of a view, unless it is as for the whole screen
    insides: HashMap<Entity, Widths>,
}

impl Breakpoints {
    /// What there is for something at the top level
    fn on_screen(&self, node: Option<&ByoNode>) -> Widths {
        let id = node.and_then(|n| n.screen.as_deref());
        let id = id.map(|id| id.split_once(':').map_or(id, |(_, id)| id));
        let found = id.and_then(|id| self.others.get(id));
        found.copied().unwrap_or(self.screen)
    }

    fn inside(&self, entity: Entity, props: &ViewProps, around: Widths) -> Widths {
        let kind = kind(props);
        let own = self.measured.get(&entity).copied();
        let mut inside = around;
        if kind.is_window {
            // Until it has been laid out, it is as if there were a lot of space.
            inside = own.unwrap_or(around);
        } else if kind.is_container {
            inside.container = own.unwrap_or(around).container;
        }
        inside
    }
}

/// See how wide everything has become.
#[allow(clippy::type_complexity)]
pub fn measure(
    views: Query<
        (Entity, &ViewProps, &ComputedNode),
        Or<(Changed<ComputedNode>, Changed<ViewProps>)>,
    >,
    screens: Res<Screens>,
    mut gone: RemovedComponents<ViewProps>,
    mut breakpoints: ResMut<Breakpoints>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let breakpoints = &mut *breakpoints;
    for entity in gone.read() {
        breakpoints.measured.remove(&entity);
        breakpoints.insides.remove(&entity);
    }
    let of = |width: f32| Widths {
        window: reached(&WINDOW, width),
        container: reached(&CONTAINER, width),
    };
    if let Some(main) = screens.main() {
        let screen = of(main.width());
        let others = screens.iter().skip(1);
        let others: HashMap<_, _> = others.map(|s| (s.id.clone(), of(s.width()))).collect();
        if screen != breakpoints.screen || others != breakpoints.others {
            breakpoints.screen = screen;
            breakpoints.others = others;
            breakpoints.is_other_screen = true;
            redraw.write(RequestRedraw);
        }
    }
    for (entity, props, node) in &views {
        let kind = kind(props);
        let is_some = kind.is_window || kind.is_container;
        if !is_some {
            breakpoints.measured.remove(&entity);
            continue;
        }
        // What is hidden has no size, but isn't narrow because of that.
        if node.size.x <= 0.0 {
            continue;
        }
        let new = of(node.size.x * node.inverse_scale_factor);
        if breakpoints.measured.insert(entity, new) != Some(new) {
            breakpoints.changed.push(entity);
            redraw.write(RequestRedraw);
        }
    }
}

/// Tell each view and text what there is around it, before the classes are looked at.
#[allow(clippy::type_complexity)]
pub fn inherit(
    mut queries: ParamSet<(
        Query<
            Entity,
            Or<(
                Changed<ViewProps>,
                Changed<TextProps>,
                (Changed<ChildOf>, Or<(With<ViewProps>, With<TextProps>)>),
            )>,
        >,
        (Query<&mut ViewProps>, Query<&mut TextProps>),
    )>,
    all: Query<Entity, Or<(With<ViewProps>, With<TextProps>)>>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    nodes: Query<&ByoNode>,
    mut breakpoints: ResMut<Breakpoints>,
) {
    let changed: Vec<_> = queries.p0().iter().collect();
    if changed.is_empty() && breakpoints.changed.is_empty() && !breakpoints.is_other_screen {
        return;
    }
    let (mut views, mut texts) = queries.p1();
    let breakpoints = &mut *breakpoints;
    let mut stack: Vec<(Entity, Option<Widths>)> = Vec::new();
    if std::mem::take(&mut breakpoints.is_other_screen) {
        breakpoints.insides.clear();
        stack.extend(all.iter().map(|e| (e, None)));
    }
    stack.extend(changed.into_iter().map(|e| (e, None)));
    stack.extend(breakpoints.changed.drain(..).map(|e| (e, None)));
    while let Some((entity, around)) = stack.pop() {
        let around = around.unwrap_or_else(|| {
            let mut ancestors = parents.iter_ancestors(entity);
            let found = ancestors.find_map(|a| breakpoints.insides.get(&a));
            found.copied().unwrap_or_else(|| {
                let root = parents.iter_ancestors(entity).last().unwrap_or(entity);
                breakpoints.on_screen(nodes.get(root).ok())
            })
        });
        if let Ok(mut text) = texts.get_mut(entity) {
            if text.widths != around {
                text.widths = around;
            }
            continue;
        }
        let Ok(mut props) = views.get_mut(entity) else {
            // There can still be some in it.
            stack.extend(children_of(&children, entity).map(|c| (c, Some(around))));
            continue;
        };
        if props.widths != around {
            props.widths = around;
        }
        let new = breakpoints.inside(entity, &props, around);
        if breakpoints.insides.insert(entity, new) != Some(new) {
            stack.extend(children_of(&children, entity).map(|c| (c, Some(new))));
        }
    }
}

fn children_of<'a>(
    children: &'a Query<&Children>,
    entity: Entity,
) -> impl Iterator<Item = Entity> + 'a {
    children.get(entity).into_iter().flat_map(|c| c.iter())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        let widths = Widths {
            window: reached(&WINDOW, 768.0),
            container: reached(&CONTAINER, 400.0),
        };
        for (variant, applies) in [
            ("sm", Some(true)),
            ("md", Some(true)),
            ("lg", Some(false)),
            ("max-md", Some(false)),
            ("max-lg", Some(true)),
            ("@sm", Some(true)),
            ("@md", Some(false)),
            ("@max-md", Some(true)),
            ("dark", None),
            ("max-dark", None),
        ] {
            assert_eq!(widths.applies(variant), applies, "{variant}");
        }
    }
}
