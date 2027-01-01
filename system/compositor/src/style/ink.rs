//! What `fg`, `fg-muted` and `fg-faint` are inside of something with another color behind it, such as the
//! selected rows of a list: `inside-fg-white`. So what an app has in there can still be read, and it knows
//! nothing about that. See `THEMES.md`.
//!
//! Skins have this, both ours and those of themes.

use std::collections::HashMap;

use bevy::prelude::*;

use super::tailwind::{any_color, applicable};
use super::theme;
use crate::props::text::TextProps;
use crate::props::view::{ViewFields, ViewProps};

/// With what these classes begin. After it comes a color, `normal` or `inherit`.
pub const CLASS: &str = "inside-fg-";

/// What a color is if `fg` is `ink`. `None` if it has nothing to do with it.
pub fn shade(name: &str, ink: Color) -> Option<Color> {
    let much = match name {
        "fg" => 1.0,
        "fg-muted" => 0.75,
        "fg-faint" => 0.55,
        _ => return None,
    };
    Some(ink.with_alpha(ink.alpha() * much))
}

/// Whether a view could have such a class
fn may_say(props: &ViewFields) -> bool {
    let class = props.class.as_deref().unwrap_or_default();
    class.contains(CLASS) || class.contains("skin-")
}

/// The color of text, and what is behind it, if that is only one color
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Inside {
    ink: Color,
    behind: Option<Color>,
}

/// A color on top of another one
fn over(color: Color, behind: Option<Color>) -> Option<Color> {
    if color.alpha() >= 1.0 {
        return Some(color);
    }
    let behind = behind.or_else(|| theme::current().color("surface"))?;
    let (top, below) = (color.to_srgba(), behind.to_srgba());
    let mixed = below.mix(&top.with_alpha(1.0), top.alpha);
    Some(mixed.with_alpha(1.0).into())
}

/// What it is for those inside of a view. The last class counts.
fn inside(props: &ViewFields, around: Option<Inside>) -> Option<Inside> {
    let (around, outer) = (around.map(|a| a.ink), around.and_then(|a| a.behind));
    let (mut ink, mut behind) = (around, outer);
    let classes = props.class.as_deref().unwrap_or_default();
    applicable(classes, props.around, |class| {
        let own = ["bg-", "from-"].iter().find_map(|b| class.strip_prefix(b));
        if let Some(color) = own.and_then(any_color) {
            behind = over(color, outer);
        }
        match class.strip_prefix(CLASS) {
            Some("normal") => ink = None,
            Some("inherit") => ink = around,
            // It is only another color if the theme says so.
            Some(name @ ("on-field" | "on-tooltip")) if !theme::current().says(name) => ink = None,
            Some(color) => ink = any_color(color).or(ink),
            None => {}
        }
    });
    ink.map(|ink| Inside { ink, behind })
}

/// Tell each view and text what it is around it, before the classes are looked at.
#[allow(clippy::type_complexity)]
pub fn inherit(
    mut queries: ParamSet<(
        Query<
            (Entity, Option<&ViewProps>),
            Or<(
                Changed<ViewProps>,
                Changed<TextProps>,
                (Changed<ChildOf>, Or<(With<ViewProps>, With<TextProps>)>),
            )>,
        >,
        (Query<&mut ViewProps>, Query<&mut TextProps>),
    )>,
    parents: Query<&ChildOf>,
    children: Query<&Children>,
    // Only of views where it isn't that of the theme
    mut insides: Local<HashMap<Entity, Inside>>,
) {
    let changed = queries.p0();
    let says = |props: Option<&ViewProps>| props.is_some_and(|p| may_say(p));
    if insides.is_empty() && !changed.iter().any(|(_, props)| says(props)) {
        return;
    }
    let mut stack: Vec<(Entity, Option<Option<Inside>>)> = Vec::new();
    stack.extend(changed.iter().map(|(entity, _)| (entity, None)));
    let (mut views, mut texts) = queries.p1();
    insides.retain(|entity, _| views.contains(*entity));
    while let Some((entity, around)) = stack.pop() {
        let around = around.unwrap_or_else(|| {
            let mut ancestors = parents.iter_ancestors(entity);
            let parent = ancestors.find(|a| views.contains(*a));
            parent.and_then(|p| insides.get(&p).copied())
        });
        if let Ok(mut text) = texts.get_mut(entity) {
            let ink = around.map(|a| a.ink);
            if text.ink != ink {
                text.ink = ink;
            }
            continue;
        }
        let inner = children.get(entity).into_iter().flat_map(|c| c.iter());
        let Ok(mut props) = views.get_mut(entity) else {
            // There can still be some in it.
            stack.extend(inner.map(|c| (c, Some(around))));
            continue;
        };
        let ink = around.map(|a| a.ink);
        let behind = around.and_then(|a| a.behind);
        if (props.ink, props.behind) != (ink, behind) {
            (props.ink, props.behind) = (ink, behind);
        }
        let new = match around.is_some() || may_say(&props) {
            true => inside(&props, around),
            false => None,
        };
        let old = match new {
            Some(new) => insides.insert(entity, new),
            None => insides.remove(&entity),
        };
        if old != new {
            stack.extend(inner.map(|c| (c, Some(new))));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_class_counts() {
        let of = |class: &str| {
            let props = ViewFields {
                class: Some(class.into()),
                ..default()
            };
            let around = Inside {
                ink: Color::BLACK,
                behind: None,
            };
            inside(&props, Some(around)).map(|i| i.ink)
        };
        assert_eq!(of("w-4"), Some(Color::BLACK));
        assert_eq!(of("inside-fg-normal"), None);
        assert_eq!(of("inside-fg-what"), Some(Color::BLACK));
        assert_eq!(of("inside-fg-normal inside-fg-inherit"), Some(Color::BLACK));
        assert_eq!(of("inside-fg-normal inside-fg-white"), any_color("white"));
        assert_eq!(of("inside-fg-on-accent"), any_color("on-accent"));
        assert_eq!(of("inside-fg-on-field"), None, "as usual");
    }

    #[test]
    fn what_is_behind() {
        let of = |class: &str| {
            let props = ViewFields {
                class: Some(class.into()),
                ..default()
            };
            inside(&props, None).and_then(|i| i.behind)
        };
        assert_eq!(of("bg-black"), None, "nothing else is there either");
        let hex = |class: &str| of(class).map(|c| c.to_srgba().to_hex());
        assert_eq!(hex("bg-black inside-fg-white").as_deref(), Some("#000000"));
        assert_eq!(hex("bg-linear-to-b inside-fg-white"), None);
        let half = over(Color::WHITE.with_alpha(0.5), Some(Color::BLACK)).unwrap();
        assert!((half.to_srgba().red - 0.5).abs() < 0.001);
        assert_eq!(half.alpha(), 1.0);
    }

    #[test]
    fn shades() {
        let alpha = |name| shade(name, Color::WHITE).map(|c| c.alpha());
        assert_eq!(alpha("fg"), Some(1.0));
        assert_eq!(alpha("fg-muted"), Some(0.75));
        assert_eq!(alpha("fg-faint"), Some(0.55));
        assert_eq!(alpha("line"), None);
    }
}
