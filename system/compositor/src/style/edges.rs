//! Hard edges, as in `edges="white black, #dfdfdf gray"` or `edge-raised`: one line inside of the other,
//! each with a color for the top and left, and one for the bottom and right. `render/edges.rs` draws
//! them, and patterns of lines and checks along with them.

use bevy::prelude::*;

use super::gradient::{self, Pattern};
use super::shadow::{split_respecting_parens, tokenize_shadow};
use super::tailwind::any_color;
use crate::gpu::MaterialNode;
use crate::props::view::ViewFields;
use crate::render::edges::EdgesMaterial;

/// More lines than that aren't drawn. The same as in `edges.wgsl`.
pub const MOST: usize = 8;

/// One of the lines around something
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ring {
    /// Of the top and the left
    pub start: Color,
    /// Of the bottom and the right
    pub end: Color,
    /// Only every other pixel of it is there.
    pub is_dotted: bool,
    /// It has the opposite color of what is behind it, if that is drawn without a GPU. With one, it is black and white dots,
    /// which one can also see everywhere.
    pub is_inverted: bool,
}

/// What `render/edges.rs` draws for a node that has it
#[derive(Component, Debug, Clone, Default, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Edges {
    /// From the outside in
    pub rings: Vec<Ring>,
    /// Behind these
    pub pattern: Option<Pattern>,
    /// The pattern begins where the parent does, so it stays in its place if only the node moves.
    pub is_anchored: bool,
}

/// What a class such as `edge-raised` stands for
pub fn named(name: &str) -> Option<&'static str> {
    Some(match name {
        "raised" => "edge-light edge-darker, edge-lighter edge-dark",
        "pressed" => "edge-darker edge-light, edge-dark edge-lighter",
        "sunken" => "edge-dark edge-light",
        "field" => "edge-dark edge-light, edge-darker edge-lighter",
        "etched" => "edge-dark edge-light, edge-light edge-dark",
        // For outlines that follow a pointer
        "inverted" => "dotted inverted, dotted inverted",
        "none" => "",
        _ => return None,
    })
}

/// Parse the prop `edges`. With one color, that is the one of all sides. `dotted` can be in front. `inverted` is instead of a
/// color.
pub fn parse(value: &str) -> Vec<Ring> {
    let ring = |part: &str| {
        let mut words = tokenize_shadow(part).into_iter().peekable();
        let is_dotted = words.next_if_eq(&"dotted").is_some();
        let is_inverted = words.next_if_eq(&"inverted").is_some();
        let mut colors = words.map(any_color);
        let start = match is_inverted {
            true => Color::BLACK,
            false => colors.next()??,
        };
        let end = colors.next().unwrap_or(Some(start))?;
        Some(Ring {
            start,
            end,
            is_dotted,
            is_inverted,
        })
    };
    let rings = split_respecting_parens(value).into_iter().filter_map(ring);
    rings.take(MOST).collect()
}

/// The line of dots of `edge-dotted`. A pixel is left free around it.
fn dots(color: Color) -> [Ring; 2] {
    let ring = |color, is_dotted| Ring {
        start: color,
        end: color,
        is_dotted,
        is_inverted: false,
    };
    [ring(Color::NONE, false), ring(color, true)]
}

/// Give a node what its props say.
pub fn mark(commands: &mut Commands, entity: Entity, props: &ViewFields, old: Option<&Edges>) {
    let mut rings = props.edges.as_deref().map(parse).unwrap_or_default();
    if props.has_dotted_edge {
        rings.truncate(MOST - 2);
        let color = props.ink.or_else(|| any_color("fg"));
        rings.extend(color.into_iter().flat_map(dots));
    }
    let mut new = Edges {
        rings,
        pattern: match &props.background_gradient {
            Some(css) => gradient::parse_pattern(css),
            None => props.tw_gradient.pattern(),
        },
        is_anchored: false,
    };
    new.is_anchored = props.is_anchored && new.pattern.is_some();
    if new == Edges::default() {
        if old.is_some() {
            let mut entity = commands.entity(entity);
            entity.remove::<(Edges, MaterialNode<EdgesMaterial>)>();
        }
    } else if old != Some(&new) {
        commands.entity(entity).insert(new);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::color::parse_color;
    use crate::style::tailwind::apply_classes;

    fn color(name: &str) -> Color {
        any_color(name).unwrap()
    }

    #[test]
    fn patterns_can_be_anchored() {
        let mut props = ViewFields::default();
        apply_classes(
            &mut props,
            "bg-white bg-anchored bg-[repeating-linear-gradient(red_0px,blue_4px)]",
        );
        assert!(props.is_anchored && props.background_gradient.is_some());
        assert!(props.background_color.is_some());
    }

    #[test]
    fn rings() {
        let rings = parse("#ffffff #000000, rgb(1, 2, 3) edge-dark/50, red");
        assert_eq!(rings.len(), 3);
        assert_eq!(rings[0].start, parse_color("white").unwrap());
        assert_eq!(rings[0].end, parse_color("black").unwrap());
        assert_eq!(rings[1].start, parse_color("rgb(1,2,3)").unwrap());
        assert_eq!(rings[1].end.alpha(), 0.5);
        assert_eq!(rings[2].start, rings[2].end);
        for nothing in ["", "none", ",", "what black", "red what"] {
            assert!(parse(nothing).is_empty(), "{nothing}");
        }
        let inverted = parse("inverted, dotted inverted, red");
        let of = |r: &Ring| (r.is_dotted, r.is_inverted);
        let all: Vec<_> = inverted.iter().map(of).collect();
        assert_eq!(all, [(false, true), (true, true), (false, false)]);
        let dotted = parse("red, dotted blue");
        assert_eq!(
            dotted.iter().map(|r| r.is_dotted).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(dotted[1].start, color("blue"));
        assert_eq!(parse(&"red,".repeat(100)).len(), MOST);
    }

    #[test]
    fn dots_have_space_around_them() {
        let [free, line] = dots(color("fg"));
        assert_eq!((free.start.alpha(), free.is_dotted), (0.0, false));
        assert_eq!((line.start, line.is_dotted), (color("fg"), true));
    }

    #[test]
    fn classes() {
        let edges = |class: &str| {
            let mut props = ViewFields::default();
            apply_classes(&mut props, class);
            parse(&props.edges.unwrap_or_default())
        };
        let raised = edges("edge-raised");
        assert_eq!(raised.len(), 2);
        assert_eq!(raised[0].start, color("edge-light"));
        assert_eq!(raised[0].end, color("edge-darker"));
        let pressed = edges("edge-raised edge-pressed");
        assert_eq!(pressed[0].start, raised[0].end);
        for name in ["sunken", "field", "etched"] {
            assert!(!edges(&format!("edge-{name}")).is_empty(), "{name}");
        }
        assert!(edges("edge-raised edge-none").is_empty());
        let dotted = |class: &str| {
            let mut props = ViewFields::default();
            apply_classes(&mut props, class);
            props.has_dotted_edge
        };
        assert!(dotted("edge-dotted edge-pressed"), "it is one more");
        assert!(!dotted("edge-dotted edge-none"));
        assert_eq!(edges("edge-raised edge-what").len(), 2, "it is ignored");
        assert_eq!(edges("edge-[#fff_#000,red]"), parse("#fff #000, red"));
    }
}
