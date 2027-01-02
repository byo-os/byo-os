//! Interfaces for scripts that are written from top to bottom, with the next line at the right, such as Mongolian: rows
//! become columns, widths become heights, and what was at the left is at the top. So it is as if all that is in a view
//! with `flow-vertical` were mirrored at the line from its top left to its bottom right, except for pictures and letters.
//! See `VERTICAL.md`.
//!
//! The next line can also be at the left, as in Japanese and Chinese. Then it is mirrored once more, so that left and right are
//! exchanged, and all in all turned to the right by 90 degrees.

use bevy::prelude::*;

use crate::props::types::{ByoAngle, ByoBorderRadius, ByoFlexDirection, ByoRect, ByoVal};
use crate::props::view::ViewFields;
use crate::style::safe::SafeArea;
use crate::transition::config::{
    AnimatableProp, TransitionConfig, TransitionProperty, TransitionType,
};

/// `h-screen` is as high as the screen, and as wide as it after that.
fn turned(value: Val) -> Val {
    match value {
        Val::Vw(v) => Val::Vh(v),
        Val::Vh(v) => Val::Vw(v),
        other => other,
    }
}

fn turn_rect(rect: &mut Option<ByoRect>, is_rl: bool) {
    if let Some(ByoRect(r)) = rect {
        *r = UiRect {
            left: turned(r.top),
            right: turned(r.bottom),
            top: turned(r.left),
            bottom: turned(r.right),
        };
        if is_rl {
            std::mem::swap(&mut r.left, &mut r.right);
        }
    }
}

impl SafeArea {
    /// What is covered stays where it is, so a class that is about another side after the turn has to find it there.
    pub(super) fn turned(self, is_rl: bool) -> Self {
        let [top, right, bottom, left] = self.edges;
        let [top_left, top_right, bottom_right, bottom_left] = self.corners;
        if is_rl {
            return Self {
                edges: [right, bottom, left, top],
                corners: [top_right, bottom_right, bottom_left, top_left],
                ..self
            };
        }
        Self {
            edges: [left, bottom, right, top],
            corners: [top_left, bottom_left, bottom_right, top_right],
            ..self
        }
    }
}

/// With `writing-mode` alone, rows go where lines do, and columns where the next line is. That one of `vertical-rl` is at the left,
/// which comes from the direction of the node. Widths, heights and sides stay, as in CSS.
pub(super) fn turn_rows(r: &mut ViewFields) {
    std::mem::swap(&mut r.column_gap, &mut r.row_gap);
    turn_direction(r);
}

fn turn_direction(r: &mut ViewFields) {
    r.flex_direction = Some(match r.flex_direction {
        None | Some(ByoFlexDirection::Row) => ByoFlexDirection::Column,
        Some(ByoFlexDirection::Column) => ByoFlexDirection::Row,
        Some(ByoFlexDirection::RowReverse) => ByoFlexDirection::ColumnReverse,
        Some(ByoFlexDirection::ColumnReverse) => ByoFlexDirection::RowReverse,
    });
}

/// Whether it is a picture of a certain size. Those are shown as they are, in the space that they need then.
fn is_picture(r: &ViewFields) -> bool {
    let image = r.background_image.as_deref().unwrap_or_default();
    let names = ["$img(", "$buf(", "$view("];
    names.iter().any(|n| image.contains(n)) && has_shape(r)
}

/// Whether both its width and its height are in pixels
fn has_shape(r: &ViewFields) -> bool {
    let is_fixed = |v: &Option<ByoVal>| matches!(v, Some(ByoVal(Val::Px(_))));
    is_fixed(&r.width) && is_fixed(&r.height)
}

/// What of a view is turned
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    All,
    /// It isn't in something that is turned itself. Its place, its size and its borders are about what is around it, as with
    /// `writing-mode` in CSS.
    Inside,
    /// Only the other ones: something horizontal in something that is turned
    Outside,
}

/// Exchange what is about the two axes of a view, once its classes are known. With `is_rl`, the next line is at the left.
pub(super) fn turn(r: &mut ViewFields, part: Part, is_rl: bool) {
    match part {
        Part::All => {
            turn_inside(r, is_rl);
            turn_outside(r, is_rl);
        }
        Part::Inside => turn_inside(r, is_rl),
        Part::Outside => {
            // What can't be turned has a shape, as a picture does.
            let is_fixed = has_shape(r);
            turn_outside(r, is_rl);
            if is_fixed && !is_picture(r) {
                std::mem::swap(&mut r.width, &mut r.height);
            }
        }
    }
}

/// Its own place, its size and its borders
fn turn_outside(r: &mut ViewFields, is_rl: bool) {
    use std::mem::swap;
    for value in [
        &mut r.width,
        &mut r.height,
        &mut r.min_width,
        &mut r.min_height,
        &mut r.max_width,
        &mut r.max_height,
        &mut r.flex_basis,
        &mut r.left,
        &mut r.top,
        &mut r.right,
        &mut r.bottom,
        &mut r.translate_x,
        &mut r.translate_y,
    ]
    .into_iter()
    .flatten()
    {
        *value = ByoVal(turned(value.0));
    }
    if !is_picture(r) {
        swap(&mut r.width, &mut r.height);
    }
    swap(&mut r.min_width, &mut r.min_height);
    swap(&mut r.max_width, &mut r.max_height);
    swap(&mut r.left, &mut r.top);
    swap(&mut r.right, &mut r.bottom);
    swap(&mut r.translate_x, &mut r.translate_y);
    swap(&mut r.scale_x, &mut r.scale_y);
    // An arrow to the left that is made of views is one to the top then.
    if let Some(ByoAngle(angle)) = r.rotate.as_mut().filter(|_| !is_rl) {
        *angle = -*angle;
    }
    turn_rect(&mut r.margin, is_rl);
    turn_rect(&mut r.border_width, is_rl);
    let [top, right, bottom, left] = r.tw_border_sides;
    r.tw_border_sides = match is_rl {
        true => [left, top, right, bottom],
        false => [left, bottom, right, top],
    };
    if let Some(ByoBorderRadius { radius, concentric }) = &mut r.border_radius {
        swap(&mut radius.top_right, &mut radius.bottom_left);
        concentric.swap(1, 3);
        if is_rl {
            swap(&mut radius.top_left, &mut radius.top_right);
            swap(&mut radius.bottom_left, &mut radius.bottom_right);
            concentric.swap(0, 1);
            concentric.swap(2, 3);
        }
    }
    if is_rl {
        swap(&mut r.left, &mut r.right);
        if let Some(ByoVal(far)) = &mut r.translate_x {
            *far = super::tailwind::negate_val(*far, -1.0);
        }
    }
}

/// Only how what is in it is laid out. Rows begin at the right by themselves if the next line is at the left, see
/// [`super::breakpoint::Around::is_from_right`].
fn turn_inside(r: &mut ViewFields, is_rl: bool) {
    use std::mem::swap;
    for value in [&mut r.column_gap, &mut r.row_gap, &mut r.gap]
        .into_iter()
        .flatten()
    {
        *value = ByoVal(turned(value.0));
    }
    swap(&mut r.column_gap, &mut r.row_gap);
    swap(&mut r.overflow_x, &mut r.overflow_y);
    swap(&mut r.scroll_x, &mut r.scroll_y);
    swap(&mut r.default_scroll_x, &mut r.default_scroll_y);
    turn_rect(&mut r.padding, is_rl);
    turn_direction(r);
}

/// What moves smoothly is called something else, too.
pub(super) fn turn_transitions(config: &mut TransitionConfig, part: Part, is_rl: bool) {
    use AnimatableProp as P;
    for rule in &mut config.rules {
        let TransitionProperty::Properties(props) = &mut rule.property else {
            continue;
        };
        for prop in props {
            let is_inside = matches!(
                prop,
                P::PaddingTop
                    | P::PaddingLeft
                    | P::PaddingRight
                    | P::PaddingBottom
                    | P::ColumnGap
                    | P::RowGap
            );
            if part
                == (if is_inside {
                    Part::Outside
                } else {
                    Part::Inside
                })
            {
                continue;
            }
            *prop = match *prop {
                P::PaddingTop => P::PaddingLeft,
                P::PaddingLeft => P::PaddingTop,
                P::PaddingRight => P::PaddingBottom,
                P::PaddingBottom => P::PaddingRight,
                P::ColumnGap => P::RowGap,
                P::RowGap => P::ColumnGap,
                P::Width => P::Height,
                P::Height => P::Width,
                P::MinWidth => P::MinHeight,
                P::MinHeight => P::MinWidth,
                P::MaxWidth => P::MaxHeight,
                P::MaxHeight => P::MaxWidth,
                P::MarginTop => P::MarginLeft,
                P::MarginLeft => P::MarginTop,
                P::MarginRight => P::MarginBottom,
                P::MarginBottom => P::MarginRight,
                P::BorderWidthTop => P::BorderWidthLeft,
                P::BorderWidthLeft => P::BorderWidthTop,
                P::BorderWidthRight => P::BorderWidthBottom,
                P::BorderWidthBottom => P::BorderWidthRight,
                P::BorderRadiusTopRight => P::BorderRadiusBottomLeft,
                P::BorderRadiusBottomLeft => P::BorderRadiusTopRight,
                P::Left => P::Top,
                P::Top => P::Left,
                P::Right => P::Bottom,
                P::Bottom => P::Right,
                P::TranslateX => P::TranslateY,
                P::TranslateY => P::TranslateX,
                P::ScaleX => P::ScaleY,
                P::ScaleY => P::ScaleX,
                other => other,
            };
            if !is_rl {
                continue;
            }
            if let (P::TranslateX, TransitionType::PhysicsSpring { velocity, .. }) =
                (*prop, &mut rule.transition_type)
            {
                *velocity = -*velocity;
            }
            *prop = match *prop {
                P::PaddingLeft => P::PaddingRight,
                P::PaddingRight => P::PaddingLeft,
                P::MarginLeft => P::MarginRight,
                P::MarginRight => P::MarginLeft,
                P::BorderWidthLeft => P::BorderWidthRight,
                P::BorderWidthRight => P::BorderWidthLeft,
                P::BorderRadiusTopLeft => P::BorderRadiusTopRight,
                P::BorderRadiusTopRight => P::BorderRadiusTopLeft,
                P::BorderRadiusBottomLeft => P::BorderRadiusBottomRight,
                P::BorderRadiusBottomRight => P::BorderRadiusBottomLeft,
                P::Left => P::Right,
                P::Right => P::Left,
                other => other,
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::style::breakpoint::{RTL, VERTICAL};
    use crate::style::resolve_view_props;

    fn with(classes: &str, around: crate::style::breakpoint::Around) -> ViewFields {
        resolve_view_props(&ViewFields {
            class: Some(classes.to_owned()),
            around,
            ..default()
        })
    }

    /// Each has to be the same as the other if it is turned.
    #[test]
    fn classes_are_exchanged() {
        for (turned, plain) in [
            ("w-4 h-full", "w-full h-4 flex-col"),
            ("flex-col-reverse gap-x-2", "flex-row-reverse gap-y-2"),
            ("ps-4 pr-2 -mt-1", "pt-4 pb-2 -ml-1 flex-col"),
            ("left-0 bottom-3 flex-col", "top-0 right-3 flex-row"),
            (
                "h-screen overflow-x-hidden",
                "w-screen overflow-y-hidden flex-col",
            ),
            ("border-b rounded-tr-lg", "border-r rounded-bl-lg flex-col"),
            (
                "translate-x-2 rotate-45",
                "translate-y-2 -rotate-45 flex-col",
            ),
        ] {
            let of = |classes: &str, around| {
                let r = with(classes, around);
                let around = default();
                format!("{:?}", ViewFields { around, ..r })
            };
            let plain = of(plain, Default::default());
            assert_eq!(of(turned, VERTICAL), plain, "{turned}");
        }
        assert!(with("vertical:hidden", VERTICAL).hidden);
        assert!(!with("vertical:hidden", RTL).hidden);
    }

    /// The next line is at the left.
    #[test]
    fn from_right_to_left() {
        let around = crate::style::breakpoint::VERTICAL_RL;
        assert!(around.is_from_right());
        for (turned, plain) in [
            ("w-4 h-full", "w-full h-4 flex-col"),
            ("ps-4 pt-2 -mt-1", "pt-4 pr-2 -mr-1 flex-col"),
            ("left-0 top-3 flex-col", "top-0 right-3 flex-row"),
            (
                "border-b rounded-tr-lg rounded-tl-sm",
                "border-l rounded-br-lg rounded-tr-sm flex-col",
            ),
            (
                "translate-x-2 translate-y-3 rotate-45",
                "translate-y-2 -translate-x-3 rotate-45 flex-col",
            ),
        ] {
            let of = |classes: &str, around| {
                let r = with(classes, around);
                let around = default();
                format!("{:?}", ViewFields { around, ..r })
            };
            let plain = of(plain, Default::default());
            assert_eq!(of(turned, around), plain, "{turned}");
        }
    }

    /// The view that it begins with is as large and where it would be otherwise.
    #[test]
    fn places_at_the_edge_stay() {
        let classes = "w-4 mt-3 left-2 border-l rounded-tr-lg pl-1 flex-col gap-y-2";
        let around = crate::style::breakpoint::EDGE;
        let turned = with(classes, around);
        let plain = with(
            "w-4 mt-3 left-2 border-l rounded-tr-lg pt-1 flex-row gap-x-2",
            Default::default(),
        );
        let of = |r: ViewFields| {
            let around = default();
            format!("{:?}", ViewFields { around, ..r })
        };
        assert_eq!(of(turned), of(plain));
    }

    /// The other way around: it has the place of what is turned, but its rows are rows.
    #[test]
    fn what_is_horizontal_has_a_turned_place() {
        let around = crate::style::breakpoint::HORIZONTAL;
        let of = |classes: &str, around| {
            let r = with(classes, around);
            let around = default();
            format!("{:?}", ViewFields { around, ..r })
        };
        let plain = of(
            "h-4 w-full ml-3 top-2 border-t rounded-bl-lg pl-1 flex-row gap-x-2",
            Default::default(),
        );
        let classes = "w-4 h-full mt-3 left-2 border-l rounded-tr-lg pl-1 flex-row gap-x-2";
        assert_eq!(of(classes, around), plain);
        // A drawing of a certain size has a shape.
        let r = with("w-24 h-16", around);
        assert_eq!(r.width.map(|v| v.0), Some(Val::Px(96.0)));
    }

    #[test]
    fn pictures_keep_their_shape() {
        let size = |image: Option<&str>, class: &str| {
            let r = resolve_view_props(&ViewFields {
                class: Some(class.to_owned()),
                background_image: image.map(str::to_owned),
                around: VERTICAL,
                ..default()
            });
            (r.width.map(|v| v.0), r.height.map(|v| v.0))
        };
        let (wide, high) = (Some(Val::Px(32.0)), Some(Val::Px(16.0)));
        assert_eq!(size(Some("$img(1)"), "w-8 h-4"), (wide, high));
        assert_eq!(
            size(Some("$buf(a:b)"), "w-full h-4"),
            (high, Some(Val::Percent(100.0)))
        );
        assert_eq!(size(None, "w-8 h-4"), (high, wide));
    }

    #[test]
    fn turning_twice_changes_nothing() {
        let classes = "w-4 min-h-2 pl-1 mt-3 border-l rounded-bl-lg left-2 gap-x-3 translate-y-1 h-screen flex-col";
        let once = with(classes, Default::default());
        let mut twice = once.clone();
        turn(&mut twice, Part::All, false);
        assert_ne!(format!("{once:?}"), format!("{twice:?}"));
        turn(&mut twice, Part::All, false);
        assert_eq!(format!("{once:?}"), format!("{twice:?}"));
    }
}
