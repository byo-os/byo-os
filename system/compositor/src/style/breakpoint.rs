//! Classes that depend on how much space there is: `md:flex-row` if the window is at least
//! 768 px wide, and `@md:flex-row` for the closest view with `@container`. See `THEME.md`.
//!
//! How wide something is only turns out when it is laid out, so what depends on it changes in the
//! frame after that. Only which steps are reached counts, so nothing happens for most sizes.
//!
//! In the same way, everything hears whether it is on a phone if not all is: from the closest view with `device`, or else
//! from its screen. Then `phone:` and sizes for fingers count for it. See `DEVICES.md`. The accent color is that of the
//! closest view with `accent`, see `THEME.md`.

use std::collections::HashMap;

use bevy::prelude::*;
use bevy::window::RequestRedraw;
use byo::screens;

use crate::id_map::IdMap;
use crate::props::text::TextProps;
use crate::props::tty::TtyProps;
use crate::props::view::ViewProps;
use crate::render::layer::LayerRender;
use crate::screens::{Screen, Screens};
use crate::style::color::parse_color;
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

/// How many steps the window and the container around something reach, what it is on, and its accent color
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Around {
    window: u8,
    container: u8,
    /// Whether that is a phone, if it is something else than the main screen
    pub is_phone: Option<bool>,
    /// The accent color of those that have one of their own
    pub accent: Option<[u8; 3]>,
    direction: Direction,
}

/// Where lines and rows begin. Only what has `dir-auto` is turned around with the language, as whoever draws it has to
/// be ready for that. See `services/localization/LOCALIZATION.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Direction {
    #[default]
    Ltr,
    Rtl,
    /// That of the language
    Auto,
}

/// What the classes of a view say about it
fn direction(props: &ViewProps) -> Option<Direction> {
    let classes = props.class.as_deref()?.split_whitespace();
    // The last one counts.
    let mut found = classes.rev().filter_map(|class| match class {
        "dir-ltr" => Some(Direction::Ltr),
        "dir-rtl" => Some(Direction::Rtl),
        "dir-auto" => Some(Direction::Auto),
        _ => None,
    });
    found.next()
}

fn reached(steps: &[(&str, f32)], width: f32) -> u8 {
    // Sizes that aren't whole pixels shouldn't miss it.
    steps.iter().take_while(|s| width + 0.01 >= s.1).count() as u8
}

impl Around {
    pub const NOTHING: Self = Self {
        window: 0,
        container: 0,
        is_phone: None,
        accent: None,
        direction: Direction::Ltr,
    };

    fn of(width: f32) -> Self {
        Self {
            window: reached(&WINDOW, width),
            container: reached(&CONTAINER, width),
            is_phone: None,
            accent: None,
            direction: Direction::Ltr,
        }
    }

    /// Whether rows begin at the right
    pub fn is_rtl(self) -> bool {
        match self.direction {
            Direction::Ltr => false,
            Direction::Rtl => true,
            Direction::Auto => super::theme::current().is_rtl,
        }
    }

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
    screen: Around,
    /// Those of the others, by ID
    others: HashMap<String, Around>,
    /// Whether the main one is that of a phone, as in the theme
    is_main_phone: bool,
    /// The steps that those which measure have reached
    measured: HashMap<Entity, Around>,
    /// Those for which that has changed
    changed: Vec<Entity>,
    is_other_screen: bool,
    /// What there is for those that are inside of a view, unless it is as for the whole screen
    insides: HashMap<Entity, Around>,
}

impl Breakpoints {
    /// Look at what the screens are like now.
    fn see(&mut self, screens: &Screens) {
        let Some(main) = screens.main() else {
            return;
        };
        let is_main_phone = main.is_phone();
        let screen = Around::of(main.width());
        let of = |s: &Screen| Around {
            is_phone: (s.is_phone() != is_main_phone).then_some(!is_main_phone),
            ..Around::of(s.width())
        };
        let others = screens.iter().skip(1);
        let others: HashMap<_, _> = others.map(|s| (s.id.clone(), of(s))).collect();
        let is_same =
            screen == self.screen && others == self.others && is_main_phone == self.is_main_phone;
        if !is_same {
            self.screen = screen;
            self.others = others;
            self.is_main_phone = is_main_phone;
            self.is_other_screen = true;
        }
    }

    /// What there is for something at the top level
    fn on_screen(&self, node: Option<&ByoNode>) -> Around {
        let id = node.and_then(|n| n.screen.as_deref());
        let id = id.map(|id| id.split_once(':').map_or(id, |(_, id)| id));
        let found = id.and_then(|id| self.others.get(id));
        found.copied().unwrap_or(self.screen)
    }

    /// What there is for a view itself: it may say what it is on.
    fn own(&self, props: &ViewProps, ids: Option<&IdMap>, around: Around) -> Around {
        let mut around = around;
        let from = props.accent_from.as_deref();
        let from = from.and_then(|id| self.insides.get(&ids?.get_entity(id)?));
        if let Some(from) = from {
            around.accent = from.accent;
        }
        if let Some(accent) = props.accent.as_deref() {
            // Anything else, such as `usual`, is the one of the theme.
            around.accent = parse_color(accent).map(|c| {
                let color = c.to_srgba().to_u8_array();
                [color[0], color[1], color[2]]
            });
        }
        around.direction = direction(props).unwrap_or(around.direction);
        let Some(device) = props.device.as_deref().filter(|d| screens::is_device(d)) else {
            return around;
        };
        let is_phone = screens::is_phone(device);
        Around {
            is_phone: (is_phone != self.is_main_phone).then_some(is_phone),
            ..around
        }
    }

    fn inside(&self, entity: Entity, props: &ViewProps, around: Around) -> Around {
        let kind = kind(props);
        let own = self.measured.get(&entity).copied();
        let mut inside = around;
        if kind.is_window {
            // Until it has been laid out, it is as if there were a lot of space.
            inside = own.unwrap_or(around);
            inside.is_phone = around.is_phone;
            inside.accent = around.accent;
            inside.direction = around.direction;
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
    mut gone: RemovedComponents<ViewProps>,
    mut breakpoints: ResMut<Breakpoints>,
    mut redraw: MessageWriter<RequestRedraw>,
) {
    let breakpoints = &mut *breakpoints;
    for entity in gone.read() {
        breakpoints.measured.remove(&entity);
        breakpoints.insides.remove(&entity);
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
        let new = Around::of(node.size.x * node.inverse_scale_factor);
        if breakpoints.measured.insert(entity, new) != Some(new) {
            breakpoints.changed.push(entity);
            redraw.write(RequestRedraw);
        }
    }
}

/// Tell each view and text what there is around it, before the classes are looked at.
#[allow(clippy::type_complexity, clippy::too_many_arguments)]
pub fn inherit(
    mut queries: ParamSet<(
        Query<
            Entity,
            Or<(
                Changed<ViewProps>,
                Changed<TextProps>,
                Changed<TtyProps>,
                (
                    Changed<ChildOf>,
                    Or<(With<ViewProps>, With<TextProps>, With<TtyProps>)>,
                ),
            )>,
        >,
        (
            Query<&mut ViewProps>,
            Query<&mut TextProps>,
            Query<&mut TtyProps>,
        ),
    )>,
    all: Query<Entity, Or<(With<ViewProps>, With<TextProps>, With<TtyProps>)>>,
    screens: Res<Screens>,
    layers: Query<(Entity, &LayerRender)>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    nodes: Query<&ByoNode>,
    ids: Option<Res<IdMap>>,
    mut breakpoints: ResMut<Breakpoints>,
) {
    breakpoints.see(&screens);
    let changed: Vec<_> = queries.p0().iter().collect();
    if changed.is_empty() && breakpoints.changed.is_empty() && !breakpoints.is_other_screen {
        return;
    }
    let (mut views, mut texts, mut ttys) = queries.p1();
    let breakpoints = &mut *breakpoints;
    // What is in a layer is somewhere else, but is on the same device.
    let content = |entity| layers.get(entity).ok().map(|(_, layer)| layer.ui_root);
    let mut stack: Vec<(Entity, Option<Around>)> = Vec::new();
    if std::mem::take(&mut breakpoints.is_other_screen) {
        breakpoints.insides.clear();
        stack.extend(all.iter().map(|e| (e, None)));
    }
    stack.extend(changed.into_iter().map(|e| (e, None)));
    stack.extend(breakpoints.changed.drain(..).map(|e| (e, None)));
    while let Some((entity, around)) = stack.pop() {
        let around = around.unwrap_or_else(|| {
            let inside_of = |entity: Entity| {
                let mut ancestors = parents.iter_ancestors(entity);
                ancestors.find_map(|a| breakpoints.insides.get(&a).copied())
            };
            let root_of = |entity| parents.iter_ancestors(entity).last().unwrap_or(entity);
            inside_of(entity).unwrap_or_else(|| {
                let root = root_of(entity);
                let mut around = breakpoints.on_screen(nodes.get(root).ok());
                let layer = layers.iter().find(|(_, layer)| layer.ui_root == root);
                if let Some((layer, _)) = layer {
                    let own = breakpoints.insides.get(&layer).copied();
                    let found = own.or_else(|| inside_of(layer));
                    let found = found
                        .unwrap_or_else(|| breakpoints.on_screen(nodes.get(root_of(layer)).ok()));
                    around.is_phone = found.is_phone;
                    around.accent = found.accent;
                    around.direction = found.direction;
                }
                around
            })
        });
        if let Ok(mut text) = texts.get_mut(entity) {
            if text.around != around {
                text.around = around;
            }
            continue;
        }
        if let Ok(mut tty) = ttys.get_mut(entity)
            && (tty.around.is_phone, tty.around.accent) != (around.is_phone, around.accent)
        {
            tty.around.is_phone = around.is_phone;
            tty.around.accent = around.accent;
        }
        let Ok(mut props) = views.get_mut(entity) else {
            // There can still be some in it.
            stack.extend(children_of(&children, entity).map(|c| (c, Some(around))));
            continue;
        };
        let around = breakpoints.own(&props, ids.as_deref(), around);
        if props.around != around {
            props.around = around;
        }
        let new = breakpoints.inside(entity, &props, around);
        if breakpoints.insides.insert(entity, new) != Some(new) {
            stack.extend(children_of(&children, entity).map(|c| (c, Some(new))));
            if let Some(root) = content(entity) {
                // Without what there is around it, as the layer has a size of its own
                stack.extend(children_of(&children, root).map(|c| (c, None)));
            }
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
pub const RTL: Around = Around {
    direction: Direction::Rtl,
    ..Around::NOTHING
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps() {
        let around = Around {
            window: reached(&WINDOW, 768.0),
            container: reached(&CONTAINER, 400.0),
            ..Around::default()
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
            assert_eq!(around.applies(variant), applies, "{variant}");
        }
    }
}
