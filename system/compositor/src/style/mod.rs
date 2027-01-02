//! Style reconciliation — watches Changed<ViewProps>/Changed<TextProps>
//! and applies them to Bevy UI components.

pub mod breakpoint;
pub mod color;
pub mod concentric;
pub mod edges;
pub mod gradient;
pub mod images;
pub mod ink;
pub mod legible;
pub mod look;
pub mod matter;
pub mod palette;
pub mod safe;
pub mod shadow;
pub mod skins;
pub mod tailwind;
pub mod theme;
mod vertical;

use bevy::camera::RenderTarget;
use bevy::ecs::query::QueryData;
use bevy::prelude::*;
use bevy::text::{LineHeight, TextLayoutInfo, Writing};
use bevy::ui::{InlineDirection, ScrollPosition};
use byo::protocol::EventKind;

use crate::buffer::Picture;
use crate::components::LayerPlane;
use crate::events::config::EventSubscriptions;
use crate::font::{FontQuery, FontStore, FontStyleRequest, optical_size, parse_variations};
use crate::gpu::{MeshMaterial3d, StandardMaterial};
use crate::id_map::IdMap;
use crate::kitty_gfx::store::KittyGfxImageStore;
use crate::measure::FitWatch;
use crate::plugin::WorldScale;
use crate::props::layer::LayerProps;
use crate::props::text::{Shade, TextProps};
use crate::props::tty::TtyProps;
use crate::props::types::*;
use crate::props::view::{ViewFields, ViewProps};
use crate::props::window::WindowProps;
use crate::render::group::{Effects, Pane};
use crate::render::layer::{LayerRender, layer_material, layer_size, resize_layer_render};
use crate::render::mirror::Mirror;
use crate::render::splash::{self, Splash};
use crate::scale::Scale;
use crate::text::{Alone, Cut, Dots, Marks};
use crate::transition::config::{AnimatableProp, TransitionConfig, build_transition_config};
use crate::transition::state::{ActiveTransitions, AnimatableValue, Values};
use crate::tree::ByoNode;
use crate::tty::CellSize;
use edges::Edges;
use tailwind::TransformStyle;

/// Default scale factor for order → z/depth-bias mapping.
const DEFAULT_ORDER_SCALE: f32 = 0.001;

/// Resolve class + individual props. Individual props always override class-derived values.
pub(crate) fn resolve_view_props(props: &ViewFields) -> ViewFields {
    let mut r = ViewFields {
        safe: props.safe,
        ink: props.ink,
        around: props.around,
        ..ViewFields::default()
    };
    let is_turned = props.around.is_turned();
    if is_turned {
        r.safe = r.safe.turned();
    }
    if let Some(ref class) = props.class {
        tailwind::apply_classes(&mut r, class);
    }
    // Individual props override class-derived values
    macro_rules! merge {
        ($($field:ident),* $(,)?) => {
            $(if props.$field.is_some() { r.$field = props.$field.clone(); })*
        };
    }
    // A prop counts for all sides.
    if props.border_color.is_some() {
        r.tw_border_sides = [None; 4];
    }
    merge!(
        width,
        height,
        min_width,
        max_width,
        min_height,
        max_height,
        background_color,
        border_color,
        border_width,
        border_radius,
        padding,
        margin,
        gap,
        column_gap,
        row_gap,
        display,
        flex_direction,
        align_items,
        align_self,
        justify_content,
        flex_wrap,
        overflow,
        overflow_x,
        overflow_y,
        scroll_x,
        scroll_y,
        default_scroll_x,
        default_scroll_y,
        position,
        left,
        right,
        top,
        bottom,
        flex_grow,
        flex_shrink,
        flex_basis,
        order,
        opacity,
        backdrop_blur,
        backdrop_saturate,
        refraction,
        bevel,
        relief,
        mirror,
        bubble,
        film,
        cross,
        ripple,
        glass,
        glass_tint,
        glass_lines,
        glass_shadow,
        emerge,
        emerge_flat,
        curl,
        curl_from,
        clip_corners,
        backdrop_invert,
        translate_x,
        translate_y,
        rotate,
        scale,
        scale_x,
        scale_y,
        transition,
        tw_transition_property,
        tw_transition_duration,
        tw_transition_easing,
        tw_transition_delay,
        background_image,
        background_gradient,
        edges,
        background_image_slice,
        background_image_repeat,
        events,
        pointer_events,
        cursor,
        box_shadow,
        drop_shadow,
        outline,
        tw_box_shadow,
        tw_shadow_color,
        tw_ring,
        tw_ring_color,
    );
    // Everything is turned afterwards, other than with `writing-mode` alone.
    let is_written = !is_turned && props.around.writing().is_vertical();
    let (start, end) = match props.around.is_rtl() {
        _ if is_written => (&mut r.top, &mut r.bottom),
        true => (&mut r.right, &mut r.left),
        false => (&mut r.left, &mut r.right),
    };
    for (side, place) in [(start, &props.start), (end, &props.end)] {
        if place.is_some() {
            side.clone_from(place);
        }
    }
    if let Some(ByoVal(far)) = props.translate_start {
        let sign = if props.around.is_rtl() { -1.0 } else { 1.0 };
        let shift = Some(ByoVal(tailwind::negate_val(far, sign)));
        *if is_written {
            &mut r.translate_y
        } else {
            &mut r.translate_x
        } = shift;
    }
    if props.hidden {
        r.hidden = true;
    }
    if is_turned {
        r.safe = props.safe;
    }
    if let Some(part) = props.around.turned() {
        vertical::turn(&mut r, part);
    }
    if is_written {
        vertical::turn_rows(&mut r);
    }
    if r.cross.is_some_and(|part| part > 0.0) {
        // Bevy would draw a box.
        r.cross_color = r.background_color.take().map(|c| c.0);
    }
    if r.is_below_bar {
        begin_below_bar(&mut r);
    }
    r
}

/// Have the background begin below what covers the view at its top, such as the part of a window with its buttons.
/// One sees what is behind the view there.
fn begin_below_bar(r: &mut ViewFields) {
    let top = r.safe.top();
    if top <= 0.0 {
        return;
    }
    let Some(ByoColor(color)) = r.background_color.take() else {
        return;
    };
    let color = color.to_srgba();
    let (hex, clear) = (color.to_hex(), color.with_alpha(0.0).to_hex());
    let gradient = format!("linear-gradient(to bottom, {clear} {top}px, {hex} {top}px)");
    r.background_gradient.get_or_insert(gradient);
}

/// Resolve the final box-shadow list from wire prop, TW preset, and TW shadow color.
///
/// Priority: wire `box-shadow` prop > TW preset. Shadow color override is applied
/// to TW-derived shadows only.
pub(crate) fn resolve_box_shadow(resolved: &ViewFields) -> Vec<ByoShadow> {
    let mut shadows = resolve_shadow_alone(resolved);
    // The first one is on top in CSS, but the last one in Bevy.
    shadows.reverse();
    if let Some(width) = resolved.tw_ring {
        let color = resolved
            .tw_ring_color
            .or_else(|| theme::current().color("accent"));
        shadows.push(ByoShadow {
            color: color.unwrap_or(Color::BLACK),
            x_offset: Val::ZERO,
            y_offset: Val::ZERO,
            blur_radius: Val::ZERO,
            spread_radius: Val::Px(width),
            inset: false,
        });
    }
    shadows
}

fn resolve_shadow_alone(resolved: &ViewFields) -> Vec<ByoShadow> {
    // Wire prop takes priority
    if let Some(ref wire) = resolved.box_shadow {
        return shadow::parse_box_shadow(wire);
    }
    // TW-derived preset, or what comes with relief
    if let Some(ref shadows) = resolved.tw_box_shadow {
        let mut result = shadows.clone();
        // Apply shadow color override — replaces color entirely (Tailwind convention:
        // the preset defines geometry, the color utility defines the full color).
        if let Some(color) = resolved.tw_shadow_color {
            for s in &mut result {
                s.color = color;
            }
        }
        return result;
    }
    let relief = resolved.relief.unwrap_or_default();
    crate::render::relief::shadow(relief).into_iter().collect()
}

/// The sides of a border that have a color of their own: top, right, bottom, left. Only the color of the others
/// changes smoothly.
#[derive(Component, Debug, Default, Clone, Copy, PartialEq)]
pub struct BorderSides([Option<Color>; 4]);

/// The components that style a UI node.
#[derive(QueryData)]
#[query_data(mutable)]
pub struct NodeStyle {
    node: &'static mut Node,
    background: &'static mut BackgroundColor,
    gradient: &'static mut BackgroundGradient,
    border_color: &'static mut BorderColor,
    border_sides: &'static mut BorderSides,
    box_shadow: &'static mut BoxShadow,
    transform: &'static mut UiTransform,
    effects: &'static mut Effects,
}

impl NodeStyleItem<'_, '_> {
    /// Write the value of an animatable property.
    ///
    /// All that is in something is laid out again if its `Node` counts as changed. So that is only so if
    /// it is, and not if just a color or the opacity is another one.
    pub fn write(&mut self, prop: AnimatableProp, value: &AnimatableValue) {
        use AnimatableProp as P;
        let node = self.node.bypass_change_detection();
        match value {
            AnimatableValue::Val(v) => {
                let radius = &mut node.border_radius;
                let corner = match prop {
                    P::BorderRadiusTopLeft => Some(&mut radius.top_left),
                    P::BorderRadiusTopRight => Some(&mut radius.top_right),
                    P::BorderRadiusBottomRight => Some(&mut radius.bottom_right),
                    P::BorderRadiusBottomLeft => Some(&mut radius.bottom_left),
                    _ => None,
                };
                if let Some(corner) = corner {
                    if !(is_same(corner.x, *v) && is_same(corner.y, Val::Auto)) {
                        *corner = CornerRadius::from(*v);
                        self.node.set_changed();
                    }
                    return;
                }
                let field = match prop {
                    P::Width => &mut node.width,
                    P::Height => &mut node.height,
                    P::MinWidth => &mut node.min_width,
                    P::MaxWidth => &mut node.max_width,
                    P::MinHeight => &mut node.min_height,
                    P::MaxHeight => &mut node.max_height,
                    P::PaddingTop => &mut node.padding.top,
                    P::PaddingRight => &mut node.padding.right,
                    P::PaddingBottom => &mut node.padding.bottom,
                    P::PaddingLeft => &mut node.padding.left,
                    P::MarginTop => &mut node.margin.top,
                    P::MarginRight => &mut node.margin.right,
                    P::MarginBottom => &mut node.margin.bottom,
                    P::MarginLeft => &mut node.margin.left,
                    P::BorderWidthTop => &mut node.border.top,
                    P::BorderWidthRight => &mut node.border.right,
                    P::BorderWidthBottom => &mut node.border.bottom,
                    P::BorderWidthLeft => &mut node.border.left,
                    P::ColumnGap => &mut node.column_gap,
                    P::RowGap => &mut node.row_gap,
                    P::Left => &mut node.left,
                    P::Right => &mut node.right,
                    P::Top => &mut node.top,
                    P::Bottom => &mut node.bottom,
                    P::FlexBasis => &mut node.flex_basis,
                    P::TranslateX => {
                        self.transform.translation.x = *v;
                        return;
                    }
                    P::TranslateY => {
                        self.transform.translation.y = *v;
                        return;
                    }
                    _ => return,
                };
                if !is_same(*field, *v) {
                    *field = *v;
                    self.node.set_changed();
                }
            }
            AnimatableValue::F32(v) => match prop {
                P::FlexGrow if node.flex_grow != *v => self.node.flex_grow = *v,
                P::FlexShrink if node.flex_shrink != *v => self.node.flex_shrink = *v,
                P::Rotate => self.transform.rotation = Rot2::radians(*v),
                P::ScaleX => self.transform.scale.x = *v,
                P::ScaleY => self.transform.scale.y = *v,
                P::Opacity => self.effects.opacity = *v,
                P::BackdropBlur => self.effects.backdrop_blur = *v,
                P::BackdropSaturate => self.effects.backdrop_saturate = *v,
                P::Refraction => self.effects.refraction = *v,
                P::Bevel => self.effects.bevel = *v,
                P::Relief => self.effects.relief = *v,
                P::Mirror => self.effects.mirror = *v,
                P::Bubble => self.effects.bubble = *v,
                P::Film => self.effects.film = *v,
                P::Ripple => self.effects.ripple = *v,
                P::Emerge => self.effects.emerge = *v,
                P::Curl => self.effects.curl = Some(*v).filter(|v| *v >= 0.0),
                _ => {}
            },
            AnimatableValue::Color(c) => match prop {
                P::BackgroundColor => *self.background = BackgroundColor(*c),
                P::BorderColor => {
                    let [top, right, bottom, left] =
                        self.border_sides.0.map(|own| own.unwrap_or(*c));
                    *self.border_color = BorderColor {
                        top,
                        right,
                        bottom,
                        left,
                    };
                }
                _ => {}
            },
            AnimatableValue::ShadowList(shadows) => {
                self.box_shadow.0 = shadows.iter().map(|s| s.to_shadow_style()).collect();
            }
        }
    }
}

/// For Bevy, all zeros are equal, but `0%` of something whose size isn't known is `auto`.
fn is_same(a: Val, b: Val) -> bool {
    std::mem::discriminant(&a) == std::mem::discriminant(&b) && a == b
}

/// The values of all animatable properties of a view or tty.
fn node_values(r: &ViewFields) -> Values {
    use AnimatableProp as P;
    let d = Node::default();
    let val = |v: &Option<ByoVal>, default: Val| v.as_ref().map_or(default, |v| v.0);
    let gap = |v: &Option<ByoVal>, default: Val| val(v, val(&r.gap, default));
    let padding = r.padding.as_ref().map_or(d.padding, |r| r.0);
    let margin = r.margin.as_ref().map_or(d.margin, |r| r.0);
    let border = r.border_width.as_ref().map_or(d.border, |r| r.0);
    let radius = r
        .border_radius
        .as_ref()
        .map_or(d.border_radius, |r| r.radius);
    let scale = r.scale.unwrap_or(1.0);
    let vals = [
        (P::Width, val(&r.width, d.width)),
        (P::Height, val(&r.height, d.height)),
        (P::MinWidth, val(&r.min_width, d.min_width)),
        (P::MaxWidth, val(&r.max_width, d.max_width)),
        (P::MinHeight, val(&r.min_height, d.min_height)),
        (P::MaxHeight, val(&r.max_height, d.max_height)),
        (P::PaddingTop, padding.top),
        (P::PaddingRight, padding.right),
        (P::PaddingBottom, padding.bottom),
        (P::PaddingLeft, padding.left),
        (P::MarginTop, margin.top),
        (P::MarginRight, margin.right),
        (P::MarginBottom, margin.bottom),
        (P::MarginLeft, margin.left),
        (P::BorderWidthTop, border.top),
        (P::BorderWidthRight, border.right),
        (P::BorderWidthBottom, border.bottom),
        (P::BorderWidthLeft, border.left),
        (P::BorderRadiusTopLeft, radius.top_left.x),
        (P::BorderRadiusTopRight, radius.top_right.x),
        (P::BorderRadiusBottomRight, radius.bottom_right.x),
        (P::BorderRadiusBottomLeft, radius.bottom_left.x),
        (P::ColumnGap, gap(&r.column_gap, d.column_gap)),
        (P::RowGap, gap(&r.row_gap, d.row_gap)),
        (P::Left, val(&r.left, d.left)),
        (P::Right, val(&r.right, d.right)),
        (P::Top, val(&r.top, d.top)),
        (P::Bottom, val(&r.bottom, d.bottom)),
        (P::FlexBasis, val(&r.flex_basis, d.flex_basis)),
        (P::TranslateX, val(&r.translate_x, Val::ZERO)),
        (P::TranslateY, val(&r.translate_y, Val::ZERO)),
    ];
    let e = Effects::default();
    let finite = |v: Option<f32>, default: f32| v.filter(|v| v.is_finite()).unwrap_or(default);
    let numbers = [
        (P::Opacity, finite(r.opacity, e.opacity)),
        (P::BackdropBlur, finite(r.backdrop_blur, e.backdrop_blur)),
        (
            P::BackdropSaturate,
            finite(r.backdrop_saturate, e.backdrop_saturate),
        ),
        (P::Refraction, finite(r.refraction, e.refraction)),
        (P::Bevel, finite(r.bevel, e.bevel)),
        (P::Relief, finite(r.relief, e.relief)),
        (P::Mirror, finite(r.mirror, e.mirror)),
        (P::Bubble, finite(r.bubble, e.bubble)),
        (P::Film, finite(r.film, e.film)),
        (P::Ripple, finite(r.ripple, e.ripple)),
        (P::Emerge, finite(r.emerge, e.emerge)),
        // Below 0, it isn't a page.
        (P::Curl, finite(r.curl.map(|c| c.max(0.0)), -1.0)),
        (P::FlexGrow, r.flex_grow.unwrap_or(d.flex_grow)),
        (P::FlexShrink, r.flex_shrink.unwrap_or(d.flex_shrink)),
        (P::Rotate, r.rotate.as_ref().map_or(0.0, |a| a.0)),
        (P::ScaleX, r.scale_x.unwrap_or(scale)),
        (P::ScaleY, r.scale_y.unwrap_or(scale)),
    ];
    let color = |c: &Option<ByoColor>| c.as_ref().map_or(Color::NONE, |c| c.0);
    let colors = [
        (P::BackgroundColor, color(&r.background_color)),
        (P::BorderColor, color(&r.border_color)),
    ];
    let mut shadows = resolve_box_shadow(r);
    shadows.retain(|s| !s.inset); // Bevy doesn't support inset shadows

    let vals = vals.map(|(p, v)| (p, AnimatableValue::Val(v)));
    let numbers = numbers.map(|(p, v)| (p, AnimatableValue::F32(v)));
    let colors = colors.map(|(p, v)| (p, AnimatableValue::Color(v)));
    let shadows = [(P::BoxShadow, AnimatableValue::ShadowList(shadows))];
    vals.into_iter()
        .chain(numbers)
        .chain(colors)
        .chain(shadows)
        .collect()
}

/// Limit a value to the range that makes a difference to how a node looks.
///
/// Around and heights stay within their minimum and maximum. We don't use the size
/// from the last layout for them, because growing and shrinking happens after.
/// Corners can't be rounder than half the node, which `rounded-full` relies on.
fn visible_value(
    prop: AnimatableProp,
    value: &AnimatableValue,
    values: &Values,
    computed: &ComputedNode,
) -> AnimatableValue {
    use AnimatableProp as P;
    let AnimatableValue::Val(val) = value else {
        return value.clone();
    };
    let get = |prop| {
        let found = values.iter().find(|(p, _)| *p == prop);
        found.and_then(|(_, v)| v.as_val()).unwrap_or(Val::Auto)
    };
    AnimatableValue::Val(match prop {
        P::Width => clamp_val(*val, get(P::MinWidth), get(P::MaxWidth)),
        P::Height => clamp_val(*val, get(P::MinHeight), get(P::MaxHeight)),
        P::BorderRadiusTopLeft
        | P::BorderRadiusTopRight
        | P::BorderRadiusBottomRight
        | P::BorderRadiusBottomLeft => {
            let size = computed.size * computed.inverse_scale_factor;
            let size = size.min_element();
            let radius = match val {
                Val::Px(v) => *v,
                Val::Percent(v) => v / 100.0 * size,
                _ => return value.clone(),
            };
            Val::Px(radius.min(size / 2.0).max(0.0))
        }
        _ => *val,
    })
}

/// Clamp a Val by min and max constraints. Only clamps when the constraint is the
/// same variant (e.g. Px clamps Px, Percent clamps Percent). `Val::Auto` and
/// mismatched variants are treated as "no constraint". As in CSS, min wins over max.
fn clamp_val(val: Val, min: Val, max: Val) -> Val {
    match val {
        Val::Px(v) => {
            let hi = if let Val::Px(m) = max { v.min(m) } else { v };
            Val::Px(if let Val::Px(m) = min { hi.max(m) } else { hi })
        }
        Val::Percent(v) => {
            let hi = if let Val::Percent(m) = max {
                v.min(m)
            } else {
                v
            };
            Val::Percent(if let Val::Percent(m) = min {
                hi.max(m)
            } else {
                hi
            })
        }
        other => other,
    }
}

/// The same, but as some classes say, whatever the props are. Only what is good for something to
/// come from or go to counts.
fn with_classes(resolved: &ViewFields, classes: &str) -> ViewFields {
    let mut other = ViewFields {
        safe: resolved.safe,
        ink: resolved.ink,
        around: resolved.around,
        ..ViewFields::default()
    };
    tailwind::apply_classes(&mut other, classes);
    if let Some(part) = resolved.around.turned() {
        vertical::turn(&mut other, part);
    }
    let mut r = resolved.clone();
    macro_rules! merge {
        ($($field:ident),* $(,)?) => {
            $(if other.$field.is_some() { r.$field = other.$field.clone(); })*
        };
    }
    merge!(
        opacity,
        translate_x,
        translate_y,
        scale,
        scale_x,
        scale_y,
        rotate,
        width,
        height,
        max_width,
        max_height,
        background_color,
        emerge,
        curl,
    );
    r
}

/// Without what a flat theme doesn't have. Shadows with sharp edges stay.
fn flattened(r: &ViewFields) -> ViewFields {
    let is_sharp = |shadow: &ByoShadow| matches!(shadow.blur_radius, Val::Px(b) if b <= 0.0);
    let mut flat = ViewFields {
        backdrop_blur: None,
        backdrop_saturate: None,
        refraction: None,
        ripple: None,
        mirror: None,
        bubble: None,
        relief: None,
        glass: None,
        ..r.clone()
    };
    if let Some(shadows) = &r.box_shadow {
        let mut shadows = shadow::parse_box_shadow(shadows);
        shadows.retain(is_sharp);
        (flat.box_shadow, flat.tw_box_shadow) = (None, Some(shadows));
        flat.tw_shadow_color = None;
    } else if let Some(shadows) = &mut flat.tw_box_shadow {
        shadows.retain(is_sharp);
    }
    // One that is `atop` belongs to a picture.
    let is_soft = |css: &String| {
        let shadow = shadow::parse_drop_shadow(css);
        shadow.is_some_and(|s| s.blur > 0.0 && !s.atop)
    };
    flat.drop_shadow = flat.drop_shadow.filter(|css| !is_soft(css));
    flat.bloom = None;
    flat
}

/// The pane of glass that a view is, if it is one
fn pane(r: &ViewFields) -> Option<Pane> {
    let finite = |value: Option<f32>, usual: f32| value.filter(|v| v.is_finite()).unwrap_or(usual);
    let strength = finite(r.glass, 0.0).clamp(0.0, 2.0);
    (strength > 0.0).then(|| Pane {
        strength,
        tint: r.glass_tint.as_ref().map_or(Color::NONE, |c| c.0),
        lines: finite(r.glass_lines, 1.0).clamp(0.0, 1.0),
        shadow: finite(r.glass_shadow, 0.0).clamp(0.0, 100.0),
    })
}

/// Style a view or tty by its resolved props, and start transitions.
fn style_node(
    r: &ViewFields,
    computed: &ComputedNode,
    active: &mut ActiveTransitions,
    style: &mut NodeStyleItem,
) {
    let flat = theme::current().is_flat().then(|| flattened(r));
    let r = flat.as_ref().unwrap_or(r);
    let mut config = build_transition_config(
        &r.transition,
        &r.tw_transition_property,
        r.tw_transition_duration,
        r.tw_transition_easing,
        r.tw_transition_delay,
        r.around.is_rtl(),
    );
    if let Some(part) = r.around.turned() {
        vertical::turn_transitions(&mut config, part);
    }
    active.set_targets(&config, node_values(r), |prop, value, values| {
        visible_value(prop, value, values, computed)
    });
    style
        .border_sides
        .set_if_neq(BorderSides(r.tw_border_sides));
    for (prop, value) in active.values() {
        style.write(prop, &value);
    }

    // What isn't animatable.
    let gradients = match &r.background_gradient {
        // Those that repeat are drawn like edges.
        Some(css) => gradient::parse(css),
        None => r.tw_gradient.build().into_iter().collect(),
    };
    style.gradient.set_if_neq(BackgroundGradient(gradients));
    let drop_shadow = r.drop_shadow.as_deref().and_then(shadow::parse_drop_shadow);
    let bloom = || r.bloom.as_deref().and_then(shadow::parse_bloom);
    style.effects.drop_shadow = drop_shadow.or_else(bloom);
    style.effects.clip_corners = r.clip_corners == Some(true);
    style.effects.backdrop_invert = r.backdrop_invert == Some(true);
    style.effects.emerge_flat = r.emerge_flat == Some(true);
    style.effects.curl_from_left = r.curl_from.as_deref() == Some("left");
    style.effects.cross = r.cross.unwrap_or_default().clamp(0.0, 1.0);
    style.effects.cross_color = r.cross_color.unwrap_or(Color::NONE);
    style.effects.glass = pane(r);
    let outlines = r.outline.as_deref().map(shadow::parse_outline);
    style.effects.outlines = outlines.unwrap_or_default();
    let d = Node::default();
    let mut node = Node::clone(&style.node);
    node.display = r.display.as_ref().map_or(d.display, |v| v.to_bevy());
    node.direction = if r.around.is_from_right() {
        InlineDirection::Rtl
    } else {
        InlineDirection::Ltr
    };
    node.flex_direction = r
        .flex_direction
        .as_ref()
        .map_or(d.flex_direction, |v| v.to_bevy());
    node.align_items = r
        .align_items
        .as_ref()
        .map_or(d.align_items, |v| v.to_bevy());
    node.align_self = r.align_self.as_ref().map_or(d.align_self, |v| v.to_bevy());
    node.justify_content = r
        .justify_content
        .as_ref()
        .map_or(d.justify_content, |v| v.to_bevy());
    node.flex_wrap = r.flex_wrap.as_ref().map_or(d.flex_wrap, |v| v.to_bevy());
    node.position_type = r.position.as_ref().map_or(d.position_type, |v| v.to_bevy());
    // Per-axis overrides base
    let overflow = |axis: &Option<ByoOverflow>, default| {
        let value = axis.as_ref().or(r.overflow.as_ref());
        value.map_or(default, |v| v.to_bevy())
    };
    node.overflow = Overflow {
        x: overflow(&r.overflow_x, d.overflow.x),
        y: overflow(&r.overflow_y, d.overflow.y),
    };
    style.node.set_if_neq(node);
}

/// Reconcile `ViewFields` changes onto Bevy `Node` + `BackgroundColor` etc., and
/// start transitions.
#[allow(clippy::type_complexity)]
pub fn reconcile_views(
    mut commands: Commands,
    mut query: Query<
        (
            Entity,
            &ViewProps,
            &ComputedNode,
            &mut ActiveTransitions,
            NodeStyle,
            Option<&mut Visibility>,
            Option<&ScrollPosition>,
            (Option<&Edges>, Option<&matter::MatterLook>),
            Option<&images::Skinned>,
            Option<&Splash>,
        ),
        Changed<ViewProps>,
    >,
) {
    for (
        entity,
        props,
        computed,
        mut active,
        mut style,
        visibility,
        existing_scroll,
        (old_edges, old_matter),
        old_image,
        old_splash,
    ) in &mut query
    {
        // All colors of it are looked up with what is around it.
        let _within = theme::within(props.around);
        let resolved = resolve_view_props(props);
        if let Some(enter) = props.enter.as_deref().filter(|_| active.is_new()) {
            let start = with_classes(&resolved, enter);
            style_node(&start, computed, &mut active, &mut style);
        }
        let resolved = match props.exit.as_deref().filter(|_| props.is_leaving) {
            Some(exit) => with_classes(&resolved, exit),
            None => resolved,
        };
        style_node(&resolved, computed, &mut active, &mut style);
        let corners = resolved.border_radius.as_ref().map(|r| r.concentric);
        let cuts = resolved.clip_corners == Some(true);
        concentric::mark(&mut commands, entity, corners.unwrap_or_default(), cuts);
        edges::mark(&mut commands, entity, &resolved, old_edges);
        matter::mark(
            &mut commands,
            entity,
            resolved.matter.as_deref(),
            old_matter,
        );
        splash::mark(&mut commands, entity, resolved.splash, old_splash);
        images::mark(
            &mut commands,
            entity,
            resolved.skin_image.as_deref(),
            old_image,
        );

        // ScrollPosition — controlled vs uncontrolled scroll semantics.
        // When scroll_x/scroll_y props are set, they "lock" that axis (controlled mode).
        // When removed (~scroll-x/~scroll-y), physics resumes from current position.
        // default-scroll-x/y only apply on initial insertion.
        if let Some(sp) = existing_scroll {
            if resolved.scroll_x.is_some() || resolved.scroll_y.is_some() {
                // Controlled: write prop values, preserve other axis from existing SP
                let sx = resolved.scroll_x.unwrap_or(sp.x);
                let sy = resolved.scroll_y.unwrap_or(sp.y);
                commands
                    .entity(entity)
                    .insert(ScrollPosition(Vec2::new(sx, sy)));
            }
        } else {
            // Initial insertion: scroll_x > default_scroll_x > 0
            let sx = resolved
                .scroll_x
                .or(resolved.default_scroll_x)
                .unwrap_or(0.0);
            let sy = resolved
                .scroll_y
                .or(resolved.default_scroll_y)
                .unwrap_or(0.0);
            commands
                .entity(entity)
                .insert(ScrollPosition(Vec2::new(sx, sy)));
        }

        // Visibility
        if let Some(mut vis) = visibility {
            *vis = if resolved.hidden {
                Visibility::Hidden
            } else {
                Visibility::Inherited
            };
        }
    }
}

/// Parse `background-image-slice` prop into per-side pixel values.
/// Accepts CSS-like shorthand: "16", "10 20", "10 16 20 24" (top right bottom left).
/// Values are in **logical pixels** (the app-facing unit).
fn parse_slice_border(s: &str) -> Option<[f32; 4]> {
    let parts: Vec<f32> = s
        .split_whitespace()
        .filter_map(|p| p.parse().ok())
        .collect();
    match parts.len() {
        1 => Some([parts[0]; 4]),
        2 => Some([parts[0], parts[1], parts[0], parts[1]]),
        4 => Some([parts[0], parts[1], parts[2], parts[3]]),
        _ => None,
    }
}

/// Build a `TextureSlicer` from logical-pixel border values and image scale.
/// The border values are multiplied by `image_scale` to get source-pixel slice lines.
/// Corners and tiles are drawn that much smaller again.
/// Border order: [top, right, bottom, left] → min_inset = (left, top), max_inset = (right, bottom).
fn build_slicer(border: [f32; 4], image_scale: f32, repeat_mode: &str) -> TextureSlicer {
    let scale_mode = match repeat_mode {
        "tile" => SliceScaleMode::Tile {
            stretch_value: 1.0 / image_scale,
        },
        _ => SliceScaleMode::Stretch,
    };
    let [top, right, bottom, left] = border;
    TextureSlicer {
        border: BorderRect {
            min_inset: Vec2::new(left * image_scale, top * image_scale),
            max_inset: Vec2::new(right * image_scale, bottom * image_scale),
        },
        center_scale_mode: scale_mode,
        sides_scale_mode: scale_mode,
        max_corner_scale: 1.0 / image_scale,
    }
}

/// The buffer that a view shows, and which part of it.
fn background_buffer(
    props: &ViewFields,
    ids: &IdMap,
    buffers: &Query<&Picture>,
) -> Option<(Handle<Image>, Option<Rect>)> {
    let refs = byo::vars::scan(props.background_image.as_deref()?);
    let buffer = refs.iter().find(|r| r.name == "buf")?;
    let picture = buffers.get(ids.get_entity(buffer.args.trim())?).ok()?;
    let image = picture.image.clone()?;
    let source = props.background_image_source.as_deref().and_then(|source| {
        let numbers: Vec<f32> = source.split(' ').filter_map(|n| n.parse().ok()).collect();
        let [x, y, w, h] = numbers[..] else {
            return None;
        };
        let all = Rect::from_corners(Vec2::ZERO, picture.size.as_vec2());
        let part = Rect::new(x, y, x + w, y + h).intersect(all);
        (!part.is_empty()).then_some(part)
    });
    Some((image, source))
}

/// How many pixels of the display one of ours has
fn density(computed: &ComputedNode) -> f32 {
    match computed.inverse_scale_factor {
        s if s > 0.0 => 1.0 / s,
        _ => 1.0,
    }
}

/// The image that a view shows, and how.
fn background_image(
    props: &ViewFields,
    computed: &ComputedNode,
    store: &KittyGfxImageStore,
) -> Option<(Handle<Image>, NodeImageMode)> {
    let refs = byo::vars::scan(props.background_image.as_deref()?);
    let img = refs.iter().find(|r| r.name == "img")?;

    // Pick the density that fits the display best.
    let display_scale = density(computed);
    let entries = byo::vars::parse_img_args(img.args)?;
    let best = byo::vars::best_img_match(&entries, display_scale)?;
    let image = store.get(best.id)?.handle.clone();
    let image_scale = if best.scale > 0.0 { best.scale } else { 1.0 };

    let slice = props.background_image_slice.as_deref();
    let repeat = props.background_image_repeat.as_deref();
    let repeat = repeat.unwrap_or("stretch");
    let mode = if let Some(border) = slice.and_then(parse_slice_border) {
        NodeImageMode::Sliced(build_slicer(border, image_scale, repeat))
    } else if repeat == "tile" {
        NodeImageMode::Tiled {
            tile_x: true,
            tile_y: true,
            stretch_value: 1.0 / image_scale,
        }
    } else {
        // Not `Auto`: a background doesn't affect the layout.
        NodeImageMode::Stretch
    };
    Some((image, mode))
}

/// What an image is multiplied with. One that is white gets that color. `fg` is that of the text around it.
fn image_color(props: &ViewFields) -> Color {
    let Some(name) = props.background_image_color.as_deref() else {
        return Color::WHITE;
    };
    let _within = theme::within(props.around);
    let color = |name| tailwind::color_in(name, props.ink);
    color(name).or_else(|| color("fg")).unwrap_or(Color::WHITE)
}

/// Reconcile `background-image` prop → `ImageNode` component.
///
/// Runs over all views, not just those that changed, because images may be
/// uploaded or deleted at any time.
#[allow(clippy::type_complexity)]
pub fn reconcile_view_images(
    mut commands: Commands,
    query: Query<
        (
            Entity,
            &ViewProps,
            &ComputedNode,
            Option<&ImageNode>,
            Option<&Mirror>,
            Option<&images::Skinned>,
        ),
        (With<Node>, Without<crate::tree::Retired>),
    >,
    store: Res<KittyGfxImageStore>,
    ids: Res<IdMap>,
    buffers: Query<&Picture>,
    mut images: ResMut<Assets<Image>>,
    mut copies: Local<legible::Copies>,
) {
    copies.begin();
    for (entity, props, computed, existing, mirror, skinned) in &query {
        let skinned = skinned.filter(|_| props.background_image.is_none());
        if props.background_image.is_none() && existing.is_none() && skinned.is_none() {
            continue;
        }
        let buffer = background_buffer(props, &ids, &buffers);
        let mirrored = mirror.map(|m| (m.image.clone(), None));
        let shown = match mirrored.or(buffer) {
            Some((image, source)) => Some((image, NodeImageMode::Stretch, source)),
            None => match skinned {
                Some(skinned) => skinned.0.shown(density(computed)),
                None => background_image(props, computed, &store),
            }
            .map(|(i, m)| (i, m, None)),
        };
        match shown {
            Some((image, image_mode, rect)) => {
                let image = copies.instead_of(image, props, &mut images);
                let color = image_color(props);
                let is_same = |e: &ImageNode| {
                    e.image == image
                        && e.image_mode == image_mode
                        && e.rect == rect
                        && e.color == color
                };
                if !existing.is_some_and(is_same) {
                    commands.entity(entity).insert(ImageNode {
                        image,
                        image_mode,
                        rect,
                        color,
                        visual_box: VisualBox::BorderBox,
                        ..default()
                    });
                }
            }
            None if existing.is_some() => {
                commands.entity(entity).remove::<ImageNode>();
            }
            None => {}
        }
    }
    copies.end();
}

/// Size of text that doesn't say otherwise.
const DEFAULT_FONT_SIZE: f32 = 20.0;

/// Limit a font size to what can be laid out and drawn. Glyphs are cached in
/// textures, which can't be arbitrarily large.
fn usable_font_size(size: f32) -> f32 {
    size.clamp(1.0, 1000.0)
}

/// Resolve class + individual props for text. Individual props always override class-derived values.
fn resolve_text_props(props: &TextProps) -> TextProps {
    let mut r = TextProps {
        around: props.around,
        ink: props.ink,
        ..TextProps::default()
    };
    if let Some(ref class) = props.class {
        tailwind::apply_text_classes(&mut r, class);
    }
    // Individual props override class-derived values
    if props.content.is_some() {
        r.content = props.content.clone();
    }
    if props.color.is_some() {
        r.color = props.color.clone();
    }
    if props.font_size.is_some() {
        r.font_size = props.font_size;
    }
    if props.text_align.is_some() {
        r.text_align = props.text_align.clone();
    }
    r.writing_mode = props.writing_mode.clone().or(r.writing_mode);
    if r.writing_mode.is_none() {
        r.writing_mode = Some(props.around.writing().into());
    }
    if props.white_space.is_some() {
        r.white_space = props.white_space.clone();
    }
    if props.line_height.is_some() {
        r.line_height = props.line_height;
    }
    if props.font_family.is_some() {
        r.font_family = props.font_family.clone();
    }
    if props.font_weight.is_some() {
        r.font_weight = props.font_weight.clone();
    }
    if props.font_style.is_some() {
        r.font_style = props.font_style.clone();
    }
    if props.font_stretch.is_some() {
        r.font_stretch = props.font_stretch.clone();
    }
    if let Some(css) = &props.text_shadow {
        r.shade = shadow::parse_text_shadow(css);
    }
    r.font_variation_settings = props.font_variation_settings.clone();
    r.underline = props.underline.or(r.underline);
    r.line_through = props.line_through.or(r.line_through);
    r
}

/// A part of a text that has another style than its beginning
#[derive(Component)]
pub struct SpanPart;

/// What the parts of a text were made from. They are laid out again if they are made again, which takes long in long
/// paragraphs, and isn't needed for carets and selections. There is nothing before that.
#[derive(Component, Default, PartialEq)]
pub struct Drawn(Option<Vec<Part>>);

#[derive(PartialEq)]
struct Part {
    text: String,
    style: (TextFont, TextColor, LineHeight),
    lines: (Option<bool>, Option<bool>),
}

/// Font, color and line height of a text with these props
fn text_style(
    resolved: &TextProps,
    content: &str,
    lang: Option<&str>,
    font_store: &mut FontStore,
    asset_server: &AssetServer,
) -> (TextFont, TextColor, LineHeight) {
    let theme = theme::current();
    let size = resolved.font_size.unwrap_or(DEFAULT_FONT_SIZE) * theme.text_scale;
    let style = resolved.font_style.as_ref();
    // The usual weight of the theme is for its own font. Others may not have that one, and would get bold.
    let usual_weight = match resolved.font_family {
        Some(_) => 400,
        None => theme.font_weight(),
    };
    let mut query = FontQuery {
        weight: resolved.font_weight.as_ref().map_or(usual_weight, |w| w.0),
        style: style.map_or(FontStyleRequest::Normal, |s| s.0),
        stretch: resolved.font_stretch.as_ref().map_or(100.0, |s| s.0),
    };
    let usual = &font_store.default_text_family;
    let is_bold = query.weight >= 600;
    let of_theme = if is_bold {
        theme.bold_font()
    } else {
        theme.font()
    };
    let family = resolved.font_family.as_deref();
    let mut families = font_store.families(family.or(of_theme), usual);
    let mut size = size;
    // There are no slanted ones of these.
    let is_upright = query.style == FontStyleRequest::Normal;
    let of_bold = theme.bold_font().filter(|name| {
        let first = font_store.families(Some(name), usual).swap_remove(0);
        // Only what is really bold, as those fonts are often much wider, and for titles
        query.weight >= 700 && font_store.pixel_size(&first, size, theme.density).is_some()
    });
    if let Some(name) = theme
        .pixel_font()
        .map(|name| of_bold.unwrap_or(name))
        .filter(|_| family.is_none() && is_upright)
    {
        let first = font_store.families(Some(name), usual).swap_remove(0);
        if let Some(new) = font_store.pixel_size(&first, size, theme.density) {
            size = new;
            families.insert(0, first);
            // They only have two.
            query.weight = if is_bold { 700 } else { 400 };
        }
    } else if let Some(whole) = font_store.whole_size(&families[0], size, theme.density) {
        size = whole;
    }
    let variations = resolved.font_variation_settings.as_deref();
    let font = TextFont {
        font: font_store.font_source(&families, &query, content, lang, asset_server),
        font_size: FontSize::Px(usable_font_size(size)),
        font_variations: parse_variations(variations.unwrap_or_default(), optical_size(size)),
        // Ours are one file each, but the system chooses one of a family by these.
        weight: bevy::text::FontWeight(query.weight),
        width: bevy::text::FontWidth(query.stretch / 100.0),
        style: match query.style {
            FontStyleRequest::Normal => bevy::text::FontStyle::Normal,
            FontStyleRequest::Italic => bevy::text::FontStyle::Italic,
            FontStyleRequest::Oblique(angle) => bevy::text::FontStyle::Oblique(Some(angle)),
        },
        language: font_store.language_of(content, lang),
        font_smoothing: theme.smoothing(size),
        ..default()
    };
    let color = resolved.color.as_ref();
    let color = color.map_or(TextColor::default(), |c| TextColor(c.0));
    let line_height = match resolved.line_height {
        Some(factor) => LineHeight::RelativeToFont(factor.clamp(0.1, 100.0)),
        None => LineHeight::default(),
    };
    (font, color, line_height)
}

/// Where text is among others. What a view would draw, such as its background, isn't for text.
fn place_text(
    props: &TextProps,
    is_cut: bool,
    writing: Writing,
    node: &mut Mut<Node>,
    transform: &mut Mut<UiTransform>,
) {
    let mut r = ViewFields {
        around: props.around,
        ..default()
    };
    tailwind::apply_classes(&mut r, props.class.as_deref().unwrap_or_default());
    // What is in a text isn't laid out here.
    use vertical::Part;
    if let Some(Part::All | Part::Outside) = props.around.turned() {
        vertical::turn(&mut r, Part::All);
    }
    let d = Node::default();
    let val = |v: &Option<ByoVal>, default: Val| v.as_ref().map_or(default, |v| v.0);
    // Less than its words need is fine then.
    let (min, max) = match is_cut {
        true => (Val::ZERO, Val::Percent(100.0)),
        false => (d.min_width, d.max_width),
    };
    // The height of a text is what its lines need. If they are vertical, that is so for its width, and the height says how
    // long they are.
    let (wide, high) = match writing.is_vertical() {
        true => ((d.min_width, d.max_width), (min, max)),
        false => ((min, max), (d.min_height, d.max_height)),
    };
    let higher = |v: &Option<ByoVal>, default: Val| match writing.is_vertical() {
        true => val(v, default),
        false => default,
    };
    let new = Node {
        width: val(&r.width, d.width),
        min_width: val(&r.min_width, wide.0),
        max_width: val(&r.max_width, wide.1),
        height: higher(&r.height, d.height),
        min_height: higher(&r.min_height, high.0),
        max_height: higher(&r.max_height, high.1),
        flex_basis: val(&r.flex_basis, d.flex_basis),
        flex_grow: r.flex_grow.unwrap_or(d.flex_grow),
        flex_shrink: r.flex_shrink.unwrap_or(d.flex_shrink),
        align_self: r.align_self.as_ref().map_or(d.align_self, |a| a.to_bevy()),
        margin: r.margin.as_ref().map_or(d.margin, |m| m.0),
        padding: r.padding.as_ref().map_or(d.padding, |p| p.0),
        // Only `hidden` makes sense for text.
        display: match r.display {
            Some(ByoDisplay::None) => Display::None,
            _ => d.display,
        },
        // Others look after this.
        position_type: node.position_type,
        ..(**node).clone()
    };
    if new != **node {
        **node = new;
    }
    // The label of a button that is pressed may go down with it.
    let shift = Val2::new(
        val(&r.translate_x, Val::ZERO),
        val(&r.translate_y, Val::ZERO),
    );
    if transform.translation != shift {
        transform.translation = shift;
    }
}

/// A text in a theme that nobody used a ruler for
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct Tilted {
    /// At most, in degrees
    most: f32,
    /// Where it would be otherwise
    shift: Val2,
}

/// How much and around what a text is turned, if its letters go from one place to another, as seen from the middle of its
/// box. Long ones are turned less, as their ends would be far from where they belong.
fn tilted(most: f32, number: u32, from: f32, to: f32) -> (Rot2, Vec2) {
    /// How far an end may go up or down, in pixels
    const UP: f32 = 3.5;
    let half = ((to - from) * 0.5).max(1.0);
    let most = most.to_radians().min((UP / half).atan());
    // From -1 to 1, and never so little that one doesn't notice it
    let part = (number as f32 * 0.618_034).fract() * 2.0 - 1.0;
    let turn = Rot2::radians(most * part.signum() * (0.4 + 0.6 * part.abs()));
    let middle = Vec2::new((from + to) * 0.5, 0.0);
    (turn, middle - turn * middle)
}

/// Turn texts a bit, each one differently, around the middle of their letters. Their box can be much wider.
#[allow(clippy::type_complexity)]
pub fn tilt_texts(
    mut texts: Query<
        (
            Entity,
            &Tilted,
            &ComputedNode,
            &TextLayoutInfo,
            &mut UiTransform,
        ),
        Or<(
            Changed<Tilted>,
            Changed<ComputedNode>,
            Changed<TextLayoutInfo>,
        )>,
    >,
    mut redraw: MessageWriter<bevy::window::RequestRedraw>,
) {
    for (entity, tilt, node, info, mut transform) in &mut texts {
        let places = info.glyphs.iter().map(|g| g.position.x);
        let (from, to) = places.fold((f32::MAX, f32::MIN), |(a, b), x| (a.min(x), b.max(x)));
        let (turn, moved) = match from <= to {
            true => {
                let scale = node.inverse_scale_factor;
                let half = node.content_box().width() * 0.5;
                tilted(
                    tilt.most,
                    entity.index_u32(),
                    (from - half) * scale,
                    (to - half) * scale,
                )
            }
            false => (Rot2::IDENTITY, Vec2::ZERO),
        };
        let px = |v: Val| match v {
            Val::Px(v) => v,
            _ => 0.0,
        };
        let shift = Vec2::new(px(tilt.shift.x), px(tilt.shift.y)) + moved;
        let new = Val2::px(shift.x, shift.y);
        if transform.rotation != turn || transform.translation != new {
            (transform.rotation, transform.translation) = (turn, new);
            // The layout of this frame is done already.
            redraw.write(bevy::window::RequestRedraw);
        }
    }
}

/// Lines below and through text
fn decorate((underline, line_through): (Option<bool>, Option<bool>), mut entity: EntityCommands) {
    match underline {
        Some(true) => entity.insert(Underline),
        _ => entity.remove::<Underline>(),
    };
    match line_through {
        Some(true) => entity.insert(Strikethrough),
        _ => entity.remove::<Strikethrough>(),
    };
}

/// Reconcile `TextProps` changes onto Bevy `Text` + `TextFont` + `TextColor`.
#[allow(clippy::type_complexity)]
pub fn reconcile_text(
    mut query: Query<
        (
            Entity,
            &TextProps,
            &mut Text,
            &mut TextFont,
            &mut TextColor,
            &mut TextLayout,
            &mut LineHeight,
            &mut Node,
            &mut UiTransform,
            Option<&Children>,
            &mut Marks,
            &mut Drawn,
            (Has<Cut>, Has<Alone>, Has<Tilted>),
        ),
        Changed<TextProps>,
    >,
    spans: Query<(), With<SpanPart>>,
    mut font_store: ResMut<FontStore>,
    asset_server: Res<AssetServer>,
    hidden: Option<Res<crate::access::phobias::Hidden>>,
    mut commands: Commands,
) {
    for (
        entity,
        props,
        mut text,
        mut font,
        mut color,
        mut layout,
        mut line_height,
        mut node,
        mut transform,
        children,
        mut marks,
        mut drawn,
        (was_cut, was_alone, was_tilted),
    ) in &mut query
    {
        let _within = theme::within(props.around);
        let resolved = resolve_text_props(props);
        match resolved.shade {
            Some(Shade { offset, color }) => {
                let shadow = bevy::ui::widget::TextShadow { offset, color };
                commands.entity(entity).insert(shadow);
            }
            None => drop(
                commands
                    .entity(entity)
                    .remove::<bevy::ui::widget::TextShadow>(),
            ),
        }
        // Nothing, or only numbers, can't say where it begins, so that is as in the rest of the layout.
        let has_letters = || {
            let content = resolved.content.as_deref().unwrap_or_default();
            content.chars().any(char::is_alphabetic)
        };
        let justify = resolved
            .text_align
            .as_ref()
            .filter(|a| !matches!(a, ByoTextAlign::Start) || has_letters())
            // Without this, a time or an untranslated word would be at the other side than the rest.
            .map_or(
                if props.around.is_rtl() {
                    Justify::Right
                } else {
                    Justify::default()
                },
                |a| a.to_bevy(),
            );
        let linebreak = resolved
            .white_space
            .as_ref()
            .map_or(LineBreak::default(), |w| w.to_bevy());
        let writing = resolved.writing_mode.as_ref();
        let writing = writing.map_or(Writing::default(), |w| w.to_bevy());
        let new = TextLayout {
            writing,
            combine_digits: resolved.combine_digits,
            ..TextLayout::new(justify, linebreak)
        };
        let of = |l: &TextLayout| (l.justify, l.linebreak, l.writing, l.combine_digits);
        if of(&layout) != of(&new) {
            *layout = new;
        }

        place_text(props, resolved.is_cut, writing, &mut node, &mut transform);
        let most = theme::current().text_tilt();
        if most > 0.0 && !writing.is_vertical() {
            let shift = transform.translation;
            commands.entity(entity).insert(Tilted { most, shift });
        } else if was_tilted {
            transform.rotation = Rot2::IDENTITY;
            commands.entity(entity).remove::<Tilted>();
        }
        match (resolved.is_cut, was_cut) {
            (true, false) => drop(commands.entity(entity).insert(Cut)),
            (false, true) => drop(commands.entity(entity).remove::<(Cut, Dots)>()),
            _ => {}
        }
        let is_nowrap = linebreak == LineBreak::NoWrap && !resolved.is_cut;
        match (is_nowrap && props.around.is_rtl(), was_alone) {
            (true, false) => drop(commands.entity(entity).insert(Alone)),
            (false, true) => drop(commands.entity(entity).remove::<Alone>()),
            _ => {}
        }

        let new = Marks::new(props);
        if *marks != new {
            *marks = new;
        }

        let content = resolved.content.as_deref().unwrap_or_default();
        let without = hidden.as_ref().and_then(|h| h.avoided.clean(content));
        let content = without.as_deref().unwrap_or(content);
        let lang = props.lang.as_deref();
        let class = props.class.as_deref().unwrap_or_default();
        let styled = props.spans.as_deref().unwrap_or_default();
        let parts = crate::text::split(content, styled, props.font_family.is_some());
        let new = parts.into_iter().map(|(range, classes)| {
            let part = &content[range];
            let resolved = match classes.is_empty() {
                true => resolved.clone(),
                false => resolve_text_props(&TextProps {
                    class: Some(format!("{class} {classes}")),
                    ..props.clone()
                }),
            };
            Part {
                text: part.to_owned(),
                style: text_style(&resolved, part, lang, &mut font_store, &asset_server),
                lines: (resolved.underline, resolved.line_through),
            }
        });
        let new = Drawn(Some(new.collect()));
        if *drawn == new {
            continue;
        }
        for child in children.into_iter().flatten() {
            if spans.contains(*child) {
                commands.entity(*child).despawn();
            }
        }
        for (i, part) in new.0.iter().flatten().enumerate() {
            let (new_font, new_color, new_height) = part.style.clone();
            if i == 0 {
                if text.0 != part.text {
                    text.0.clone_from(&part.text);
                }
                font.set_if_neq(new_font);
                color.set_if_neq(new_color);
                line_height.set_if_neq(new_height);
                decorate(part.lines, commands.entity(entity));
            } else {
                let style = (new_font, new_color, new_height);
                let span = (SpanPart, TextSpan::new(&part.text), style, ChildOf(entity));
                let span = commands.spawn(span).id();
                decorate(part.lines, commands.entity(span));
            }
        }
        *drawn = new;
    }
}

/// Resolved tty-specific properties (class merged with wire props, defaults applied).
pub struct ResolvedTtyProps {
    pub font_size: f32,
    pub scrollback: u32,
    pub cols: Option<u32>,
    pub rows: Option<u32>,
    pub font_family: Option<String>,
}

/// Resolve tty-specific props: class values are the base, wire props override, defaults fill gaps.
pub fn resolve_tty_props(props: &TtyProps) -> ResolvedTtyProps {
    use crate::props::tty::{DEFAULT_FONT_SIZE, DEFAULT_SCROLLBACK};

    let class_props = props
        .class
        .as_ref()
        .map(|c| tailwind::apply_tty_classes(c, props.around))
        .unwrap_or_default();

    ResolvedTtyProps {
        font_size: usable_font_size(
            props
                .font_size
                .or(class_props.font_size)
                .unwrap_or(DEFAULT_FONT_SIZE)
                * theme::current().text_scale,
        ),
        scrollback: props
            .scrollback
            .or(class_props.scrollback)
            .unwrap_or(DEFAULT_SCROLLBACK),
        cols: props.cols.or(class_props.cols),
        rows: props.rows.or(class_props.rows),
        font_family: props
            .font_family
            .clone()
            .or(class_props.font_family)
            .or_else(|| theme::current().monospace_font().map(str::to_owned)),
    }
}

/// Reconcile the `TtyProps` class onto the tty's `Node`, `BackgroundColor`, etc., and
/// start transitions. The class is parsed as for views, but the defaults differ: a
/// tty fills its parent, or has the size that its `cols` and `rows` need.
#[allow(clippy::type_complexity)]
pub fn reconcile_tty_style(
    mut commands: Commands,
    mut query: Query<
        (
            Entity,
            &TtyProps,
            &CellSize,
            &ComputedNode,
            &mut ActiveTransitions,
            NodeStyle,
            Option<&Edges>,
        ),
        Or<(Changed<TtyProps>, Changed<CellSize>)>,
    >,
) {
    for (entity, props, cell, computed, mut active, mut style, old_edges) in &mut query {
        let _within = theme::within(props.around);
        let mut r = ViewFields {
            around: props.around,
            ..default()
        };
        if let Some(ref class) = props.class {
            tailwind::apply_classes(&mut r, class);
        }
        if props.box_shadow.is_some() {
            r.box_shadow.clone_from(&props.box_shadow);
        }
        if props.transition.is_some() {
            r.transition.clone_from(&props.transition);
        }

        let tty = resolve_tty_props(props);
        let border = r.border_width.as_ref().map_or(UiRect::ZERO, |b| b.0);
        let padding = r.padding.as_ref().map_or(UiRect::ZERO, |p| p.0);
        let px = |vals: [Val; 4]| -> f32 {
            let px = vals.map(|v| if let Val::Px(v) = v { v.max(0.0) } else { 0.0 });
            px.iter().sum()
        };
        let extra = px([border.left, border.right, padding.left, padding.right]);
        r.width.get_or_insert(ByoVal(match tty.cols {
            Some(cols) => Val::Px(cols as f32 * cell.0.x + extra),
            None => Val::Percent(100.0),
        }));
        let extra = px([border.top, border.bottom, padding.top, padding.bottom]);
        r.height.get_or_insert(ByoVal(match tty.rows {
            Some(rows) => Val::Px(rows as f32 * cell.0.y + extra),
            None => Val::Percent(100.0),
        }));
        r.flex_direction.get_or_insert(ByoFlexDirection::Column);
        r.align_items.get_or_insert(ByoAlignItems::Start);
        r.overflow.get_or_insert(ByoOverflow::Clip);
        style_node(&r, computed, &mut active, &mut style);
        edges::mark(&mut commands, entity, &r, old_edges);
    }
}

/// Apply overscroll visual offset and authoritative scroll position.
///
/// Runs in PostUpdate after `reconcile_views` (which may set `ScrollPosition`
/// from daemon props). We override `ScrollPosition` with the clamped value
/// from our physics (source of truth), and apply the overflow to the
/// `UiTransform`, which moves or stretches it as [`Ends`](crate::scroll::Ends) say.
pub fn apply_overscroll_offset(
    mut commands: Commands,
    mut physics: ResMut<crate::scroll::ScrollPhysics>,
    software: Option<Res<crate::software::Software>>,
    view_props_query: Query<&ViewProps>,
    mut scroll_query: Query<&mut ScrollPosition>,
    mut overscroll_query: Query<(
        Entity,
        &mut UiTransform,
        &crate::scroll::OverscrollState,
        &ActiveTransitions,
        &ComputedNode,
    )>,
) {
    // Apply controlled scroll prop overrides to physics.
    // When scroll-x/scroll-y props are set, they "lock" that axis —
    // override the physics position and kill momentum.
    for entity in physics.active() {
        let Ok(props) = view_props_query.get(entity) else {
            continue;
        };
        let resolved = resolve_view_props(props);
        if resolved.scroll_x.is_some() || resolved.scroll_y.is_some() {
            physics.apply_controlled(entity, resolved.scroll_x, resolved.scroll_y);
        }
    }

    // Write authoritative clamped scroll positions to Bevy (now
    // incorporating any controlled overrides from above).
    for update in physics.scroll_position_updates() {
        if let Ok(mut sp) = scroll_query.get_mut(update.entity) {
            sp.x = update.x as f32;
            sp.y = update.y as f32;
        }
    }

    // Apply visual overscroll offset (or reset to base when overscroll clears).
    // We must NOT skip the (0,0) case — the UiTransform needs to be reset
    // to the base value when overscroll transitions from non-zero to zero.
    let ends = physics.ends;
    for (entity, mut ui_transform, overscroll, active, computed) in &mut overscroll_query {
        let offset = |prop, offset: f32| {
            let base = active.value(prop).and_then(|v| v.as_val());
            match base.unwrap_or(Val::ZERO) {
                Val::Px(px) => Val::Px(px + offset),
                other if offset == 0.0 => other,
                _ => Val::Px(offset),
            }
        };
        let scale = |prop| active.value(prop).and_then(|v| v.as_f32()).unwrap_or(1.0);
        let own = Vec2::new(scale(AnimatableProp::ScaleX), scale(AnimatableProp::ScaleY));
        let size = computed.size() * computed.inverse_scale_factor() * own;
        let (x, more_x) = ends.place(overscroll.offset_x, size.x);
        let (y, more_y) = ends.place(overscroll.offset_y, size.y);
        // Without a GPU, pixels that are there already can be moved by whole ones, which is much faster than to draw them again.
        let whole = |v: f32, more: f32| match computed.inverse_scale_factor() {
            pixel if software.is_some() && more == 1.0 && pixel > 0.0 => {
                (v / pixel).round() * pixel
            }
            _ => v,
        };
        let (x, y) = (whole(x, more_x), whole(y, more_y));
        ui_transform.translation.x = offset(AnimatableProp::TranslateX, x);
        ui_transform.translation.y = offset(AnimatableProp::TranslateY, y);
        ui_transform.scale = own * Vec2::new(more_x, more_y);

        // Once overscroll is zero and UiTransform has been reset to base,
        // remove the component so we don't re-run this every frame.
        if overscroll.offset_x == 0.0 && overscroll.offset_y == 0.0 {
            commands
                .entity(entity)
                .remove::<crate::scroll::OverscrollState>();
        }
    }
}

/// The values of a window's or layer's 3D transform. Props override classes, and
/// `rotate-z` overrides `rotate`.
macro_rules! transform_values {
    ($props:expr, $class:expr, $own_size:expr) => {{
        use AnimatableProp as P;
        let (props, class, own_size) = ($props, $class, $own_size);
        let translate = |v: &Option<ByoVal>, c: &Option<ByoVal>, own: f32| {
            resolve_translate_val(v.as_ref(), c.as_ref(), own)
        };
        let angle = |v: &Option<ByoAngle>, c: &Option<ByoAngle>, default: f32| {
            v.as_ref().or(c.as_ref()).map_or(default, |a| a.0)
        };
        let rotate = angle(&props.rotate, &class.rotate, 0.0);
        let scale = props.scale.or(class.scale).unwrap_or(1.0);
        [
            (
                P::TranslateX,
                translate(&props.translate_x, &class.translate_x, own_size.0),
            ),
            (
                P::TranslateY,
                translate(&props.translate_y, &class.translate_y, own_size.1),
            ),
            (
                P::TranslateZ,
                props.translate_z.or(class.translate_z).unwrap_or(0.0),
            ),
            (P::RotateX, angle(&props.rotate_x, &class.rotate_x, 0.0)),
            (P::RotateY, angle(&props.rotate_y, &class.rotate_y, 0.0)),
            (P::RotateZ, angle(&props.rotate_z, &class.rotate_z, rotate)),
            (P::ScaleX, props.scale_x.or(class.scale_x).unwrap_or(scale)),
            (P::ScaleY, props.scale_y.or(class.scale_y).unwrap_or(scale)),
            (P::ScaleZ, props.scale_z.or(class.scale_z).unwrap_or(scale)),
        ]
        .map(|(prop, value)| (prop, AnimatableValue::F32(value)))
    }};
}

/// Build a 3D transform from the current values of its properties.
///
/// `order_z` is added to `translate-z`. `world_scale` converts pixel translations to
/// meters (= 1.0 / pixels_per_meter).
pub fn compose_transform(active: &ActiveTransitions, order_z: f32, world_scale: f32) -> Transform {
    use AnimatableProp as P;
    let vec = |x, y, z| Vec3::new(active.f32(x), active.f32(y), active.f32(z));
    let rotation = vec(P::RotateX, P::RotateY, P::RotateZ);
    Transform {
        translation: vec(P::TranslateX, P::TranslateY, P::TranslateZ) * world_scale
            + Vec3::Z * order_z,
        rotation: Quat::from_euler(EulerRot::XYZ, rotation.x, rotation.y, rotation.z),
        scale: vec(P::ScaleX, P::ScaleY, P::ScaleZ),
    }
}

fn transform_config(transition: &Option<String>, class: &TransformStyle) -> TransitionConfig {
    build_transition_config(
        transition,
        &class.tw_transition_property,
        class.tw_transition_duration,
        class.tw_transition_easing,
        class.tw_transition_delay,
        false,
    )
}

/// Reconcile `WindowProps` 3D transform changes onto `Transform`, and start
/// transitions.
pub fn reconcile_windows(
    mut query: Query<(&WindowProps, &mut Transform, &mut ActiveTransitions), Changed<WindowProps>>,
    world_scale: Res<WorldScale>,
) {
    for (props, mut transform, mut active) in &mut query {
        let class = TransformStyle::from_class(props.class.as_deref());
        // Own size, for self-relative translate %
        let size = |v: &Option<ByoVal>, c: &Option<ByoVal>| match v.as_ref().or(c.as_ref()) {
            Some(ByoVal(Val::Px(px))) => *px,
            _ => 0.0,
        };
        let own_size = (
            size(&props.width, &class.width),
            size(&props.height, &class.height),
        );
        let values = transform_values!(props, &class, own_size);
        let config = transform_config(&props.transition, &class);
        active.set_targets(&config, values.into(), |_, v, _| v.clone());
        *transform = compose_transform(&active, window_order_z(props, &class), world_scale.0);
    }
}

/// Reconcile `LayerProps` 3D transform + PBR material + size changes, and start
/// transitions.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn reconcile_layers(
    mut layers: Query<
        (&LayerProps, &mut LayerRender, &mut ActiveTransitions),
        Or<(Changed<LayerProps>, Added<LayerRender>)>,
    >,
    mut planes: Query<(&mut Transform, &MeshMaterial3d<StandardMaterial>), With<LayerPlane>>,
    mesh_handles: Query<&Mesh3d, With<LayerPlane>>,
    mut targets: Query<&mut RenderTarget>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut images: ResMut<Assets<Image>>,
    mut meshes: ResMut<Assets<Mesh>>,
    world_scale: Res<WorldScale>,
    scale: Res<Scale>,
) {
    for (props, mut render, mut active) in &mut layers {
        // Parse class once for shared use across sizing, order, transforms, PBR
        let class = TransformStyle::from_class(props.class.as_deref());

        // Resize render texture + plane mesh if width/height changed
        let (width, height) = layer_size(props, &class);
        let has_other_scale = render.scale_factor != scale.drawn;
        resize_layer_render(
            &mut render,
            width,
            height,
            scale.drawn,
            world_scale.0,
            &mut images,
            &mut meshes,
            &mesh_handles,
        );
        if has_other_scale && let Ok(mut target) = targets.get_mut(render.camera) {
            *target = render.target();
        }

        let mut material = layer_material(render.image.clone());
        apply_pbr_props(&mut material, props, &class, world_scale.0);
        // Order-based depth-bias, unless there is an explicit one
        let (order, mode, scale) = layer_order(props, &class);
        if matches!(mode, ByoOrderMode::DepthBias)
            && props.depth_bias.or(class.depth_bias).is_none()
        {
            material.depth_bias = order * scale;
        }

        let own_size = (render.width as f32, render.height as f32);
        let mut values = Values::from(transform_values!(props, &class, own_size));
        values.extend(material_values(&material));
        let config = transform_config(&props.transition, &class);
        active.set_targets(&config, values, |_, v, _| v.clone());

        let Ok((mut transform, handle)) = planes.get_mut(render.plane) else {
            continue;
        };
        *transform = compose_transform(&active, layer_order_z(props, &class), world_scale.0);
        for (prop, value) in active.values() {
            write_material_value(&mut material, prop, &value);
        }
        if let Some(mut existing) = materials.get_mut(&handle.0) {
            *existing = material;
        }
    }
}

/// The values of the animatable properties of a layer's material.
fn material_values(m: &StandardMaterial) -> [(AnimatableProp, AnimatableValue); 5] {
    use AnimatableProp as P;
    let e = m.emissive;
    let emissive = Color::srgba(e.red, e.green, e.blue, e.alpha);
    [
        (
            P::PerceptualRoughness,
            AnimatableValue::F32(m.perceptual_roughness),
        ),
        (P::Metallic, AnimatableValue::F32(m.metallic)),
        (P::Reflectance, AnimatableValue::F32(m.reflectance)),
        (P::BaseColor, AnimatableValue::Color(m.base_color)),
        (P::EmissiveColor, AnimatableValue::Color(emissive)),
    ]
}

pub fn is_material_prop(prop: AnimatableProp) -> bool {
    use AnimatableProp as P;
    matches!(
        prop,
        P::PerceptualRoughness | P::Metallic | P::Reflectance | P::BaseColor | P::EmissiveColor
    )
}

/// Write one of the [`material_values`].
pub fn write_material_value(
    material: &mut StandardMaterial,
    prop: AnimatableProp,
    value: &AnimatableValue,
) {
    use AnimatableProp as P;
    match (prop, value) {
        (P::PerceptualRoughness, AnimatableValue::F32(v)) => material.perceptual_roughness = *v,
        (P::Metallic, AnimatableValue::F32(v)) => material.metallic = *v,
        (P::Reflectance, AnimatableValue::F32(v)) => material.reflectance = *v,
        (P::BaseColor, AnimatableValue::Color(c)) => material.base_color = *c,
        (P::EmissiveColor, AnimatableValue::Color(c)) => material.emissive = emissive_color(*c),
        _ => {}
    }
}

/// Emissive colors are linear, and can be brighter than white.
fn emissive_color(color: Color) -> LinearRgba {
    let c = color.to_srgba();
    LinearRgba::new(c.red, c.green, c.blue, c.alpha)
}

/// Resolve a `ByoVal` to pixels given the element's own size along that axis.
/// Percent is self-relative (like CSS translate), viewport units use that axis.
pub(crate) fn resolve_translate_val(
    val: Option<&ByoVal>,
    fallback: Option<&ByoVal>,
    own_size_px: f32,
) -> f32 {
    let v = val.or(fallback).map_or(Val::Px(0.0), |bv| bv.0);
    match v {
        Val::Px(px) => px,
        Val::Percent(pct) => own_size_px * pct / 100.0,
        // Viewport units are not meaningful in 3D space — treat as raw pixels
        Val::Vw(v) | Val::Vh(v) | Val::VMin(v) | Val::VMax(v) => v,
        Val::Em(v) | Val::Rem(v) => v * 16.0,
        Val::Auto => 0.0,
    }
}

fn resolve_order(
    class: &TransformStyle,
    order: Option<i32>,
    mode: &Option<ByoOrderMode>,
    scale: Option<f32>,
) -> (f32, ByoOrderMode, f32) {
    let order = order.or(class.order).unwrap_or(0) as f32;
    let mode = mode.as_ref().or(class.order_mode.as_ref());
    let mode = mode.cloned().unwrap_or(ByoOrderMode::TranslateZ);
    let scale = scale.or(class.order_scale).unwrap_or(DEFAULT_ORDER_SCALE);
    (order, mode, scale)
}

/// The order, order mode and order scale of a layer.
fn layer_order(props: &LayerProps, class: &TransformStyle) -> (f32, ByoOrderMode, f32) {
    resolve_order(class, props.order, &props.order_mode, props.order_scale)
}

fn order_z((order, mode, scale): (f32, ByoOrderMode, f32)) -> f32 {
    match mode {
        ByoOrderMode::TranslateZ => order * scale,
        _ => 0.0,
    }
}

/// How far a layer is moved forward by its order.
pub fn layer_order_z(props: &LayerProps, class: &TransformStyle) -> f32 {
    order_z(layer_order(props, class))
}

/// How far a window is moved forward by its order.
pub fn window_order_z(props: &WindowProps, class: &TransformStyle) -> f32 {
    order_z(resolve_order(
        class,
        props.order,
        &props.order_mode,
        props.order_scale,
    ))
}

/// Apply PBR material props from LayerProps onto a StandardMaterial.
/// Uses pre-parsed TransformStyle for class-derived values. Individual wire props override.
/// `world_scale` converts pixel-based spatial values (thickness, attenuation_distance) to meters.
fn apply_pbr_props(
    mat: &mut StandardMaterial,
    props: &LayerProps,
    cs: &TransformStyle,
    world_scale: f32,
) {
    // Helper: convert ByoColor to sRGB Color for base_color
    fn resolve_color(prop: &Option<ByoColor>, class: Option<Color>) -> Option<Color> {
        prop.as_ref().map(|c| c.0).or(class)
    }

    // Helper: convert ByoColor to LinearRgba for emissive
    fn resolve_emissive(prop: &Option<ByoColor>, class: Option<Color>) -> Option<LinearRgba> {
        prop.as_ref().map(|c| c.0).or(class).map(emissive_color)
    }

    // Colors
    if let Some(c) = resolve_color(&props.base_color, cs.base_color) {
        mat.base_color = c;
    }
    if let Some(e) = resolve_emissive(&props.emissive_color, cs.emissive_color) {
        mat.emissive = e;
    }
    if let Some(c) = resolve_color(&props.attenuation_color, cs.attenuation_color) {
        mat.attenuation_color = c;
    }

    // 0-100 scale properties (prop overrides class)
    if let Some(v) = props.perceptual_roughness.or(cs.perceptual_roughness) {
        mat.perceptual_roughness = v;
    }
    if let Some(v) = props.metallic.or(cs.metallic) {
        mat.metallic = v;
    }
    if let Some(v) = props.reflectance.or(cs.reflectance) {
        mat.reflectance = v;
    }
    if let Some(v) = props.clearcoat.or(cs.clearcoat) {
        mat.clearcoat = v;
    }
    if let Some(v) = props
        .clearcoat_perceptual_roughness
        .or(cs.clearcoat_perceptual_roughness)
    {
        mat.clearcoat_perceptual_roughness = v;
    }
    if let Some(v) = props.anisotropy_strength.or(cs.anisotropy_strength) {
        mat.anisotropy_strength = v;
    }
    if let Some(v) = props.specular_transmission.or(cs.specular_transmission) {
        mat.specular_transmission = v;
    }
    if let Some(v) = props.diffuse_transmission.or(cs.diffuse_transmission) {
        mat.diffuse_transmission = v;
    }

    // Arbitrary float properties (prop overrides class)
    if let Some(v) = props
        .emissive_exposure_weight
        .or(cs.emissive_exposure_weight)
    {
        mat.emissive_exposure_weight = v;
    }
    if let Some(v) = props.ior.or(cs.ior) {
        mat.ior = v;
    }
    if let Some(v) = props.thickness.or(cs.thickness) {
        mat.thickness = v * world_scale;
    }
    if let Some(v) = props.attenuation_distance.or(cs.attenuation_distance) {
        mat.attenuation_distance = v * world_scale;
    }
    if let Some(v) = props.anisotropy_rotation.or(cs.anisotropy_rotation) {
        mat.anisotropy_rotation = v;
    }
    if let Some(v) = props.depth_bias.or(cs.depth_bias) {
        mat.depth_bias = v;
    }

    // Booleans (prop overrides class)
    if let Some(v) = props.unlit.or(cs.unlit) {
        mat.unlit = v;
    }
    if let Some(v) = props.double_sided.or(cs.double_sided) {
        mat.double_sided = v;
    }
    let cull_mode = props.cull_mode.as_ref().or(cs.cull_mode.as_ref());
    if let Some(mode) = cull_mode {
        mat.cull_mode = mode.to_face();
    }
    if let Some(v) = props.fog_enabled.or(cs.fog_enabled) {
        mat.fog_enabled = v;
    }

    // Enum (prop overrides class)
    let alpha_mode = props.alpha_mode.as_ref().or(cs.alpha_mode.as_ref());
    if let Some(mode) = alpha_mode {
        mat.alpha_mode = mode.to_bevy();
    }
}

/// An object's own `pointer-events`, if it has any. Otherwise it inherits them.
#[derive(Component, Default, PartialEq)]
pub struct OwnPointerEvents(Option<ByoPointerEvents>);

impl OwnPointerEvents {
    pub const NONE: Self = Self(Some(ByoPointerEvents::None));
}

type Picking<'w, 's> = Query<
    'w,
    's,
    (
        &'static mut EventSubscriptions,
        &'static mut OwnPointerEvents,
    ),
>;

fn set_picking(
    commands: &mut Commands,
    picking: &mut Picking,
    entity: Entity,
    events: Option<&str>,
    pointer_events: Option<&ByoPointerEvents>,
) {
    let events = events.map(EventSubscriptions::parse).unwrap_or_default();
    match events.contains(&EventKind::from_wire("fit")) {
        // What it has heard still counts.
        true => drop(commands.entity(entity).insert_if_new(FitWatch::default())),
        false => drop(commands.entity(entity).remove::<FitWatch>()),
    }
    let own = OwnPointerEvents(pointer_events.cloned());
    let Ok((mut old_events, mut old_own)) = picking.get_mut(entity) else {
        commands.entity(entity).insert((events, own));
        return;
    };
    if !(events.is_empty() && old_events.is_empty()) {
        *old_events = events;
    }
    // If one has others, all are looked at again.
    old_own.set_if_neq(own);
}

/// Reconcile `events` and `pointer-events` props onto `EventSubscriptions` and
/// `OwnPointerEvents` components.
#[allow(clippy::type_complexity)]
pub fn reconcile_picking(
    mut commands: Commands,
    mut picking: Picking,
    views: Query<(Entity, &ViewProps), (With<Node>, Changed<ViewProps>)>,
    texts: Query<(Entity, &TextProps), Changed<TextProps>>,
    // Nested layers count as views.
    layers: Query<
        (Entity, &LayerProps),
        (
            With<LayerRender>,
            Or<(Changed<LayerProps>, Added<LayerRender>)>,
        ),
    >,
    windows: Query<(Entity, &WindowProps), Changed<WindowProps>>,
) {
    let mut set = |entity, events: &Option<String>, pointer_events: &Option<ByoPointerEvents>| {
        let (events, pointer_events) = (events.as_deref(), pointer_events.as_ref());
        set_picking(&mut commands, &mut picking, entity, events, pointer_events);
    };
    for (entity, props) in &views {
        let r = resolve_view_props(props);
        set(entity, &r.events, &r.pointer_events);
    }
    for (entity, props) in &texts {
        set(entity, &props.events, &props.pointer_events);
    }
    for (entity, props) in &layers {
        set(entity, &props.events, &props.pointer_events);
    }
    for (entity, props) in &windows {
        set(entity, &props.events, &props.pointer_events);
    }
}

/// Make objects pickable or not by their `pointer-events`, which are inherited as in
/// CSS: `none` applies to everything inside, except where it is `auto` again.
#[allow(clippy::type_complexity)]
pub fn inherit_pointer_events(
    mut commands: Commands,
    changed: Query<(), Or<(Changed<ByoNode>, Changed<OwnPointerEvents>)>>,
    roots: Query<(Entity, &ByoNode)>,
    mut objects: Query<(&ByoNode, Option<&OwnPointerEvents>, Option<&mut Pickable>)>,
) {
    if changed.is_empty() {
        return;
    }
    let roots = roots.iter().filter(|(_, node)| node.parent.is_none());
    let mut todo: Vec<(Entity, bool)> = roots.map(|(entity, _)| (entity, true)).collect();
    while let Some((entity, inherited)) = todo.pop() {
        let Ok((node, own, pickable)) = objects.get_mut(entity) else {
            continue;
        };
        let own = own.and_then(|o| o.0.as_ref());
        let is_pickable = own.map_or(inherited, |o| *o == ByoPointerEvents::Auto);
        let new = match is_pickable {
            true => Pickable::default(),
            false => Pickable::IGNORE,
        };
        match pickable {
            Some(mut pickable) => drop(pickable.set_if_neq(new)),
            // That is the same as the default.
            None if is_pickable => {}
            None => drop(commands.entity(entity).insert(new)),
        }
        todo.extend(node.children.iter().map(|c| (*c, is_pickable)));
    }
}

/// PostUpdate system: let what isn't inside another UI node be smaller than its
/// content.
///
/// Bevy puts it in a grid that is as large as the window or layer. The automatic
/// minimum size of a grid item would make `w-full h-full` grow with the content.
/// Widgets of the platform are never there, and say themselves how small they can be.
#[allow(clippy::type_complexity)]
pub fn free_root_nodes(
    mut nodes: Query<
        (&mut Node, &ActiveTransitions, Option<&ChildOf>),
        (
            Or<(Changed<Node>, Changed<ByoNode>)>,
            Without<crate::native::Known>,
        ),
    >,
    ui: Query<(), With<ComputedNode>>,
) {
    use AnimatableProp as P;
    for (mut node, active, parent) in &mut nodes {
        let is_root = parent.is_none_or(|p| !ui.contains(p.parent()));
        let min = |prop| match active.value(prop).and_then(|v| v.as_val()) {
            None | Some(Val::Auto) if is_root => Val::ZERO,
            None => Val::Auto,
            Some(val) => val,
        };
        let (width, height) = (min(P::MinWidth), min(P::MinHeight));
        if (node.min_width, node.min_height) != (width, height) {
            node.min_width = width;
            node.min_height = height;
        }
    }
}

/// Lines begin at the right in it. Who hears of events asks this, as others change the [`Node`] at the same time.
#[derive(Component)]
pub struct FromRight;

/// PostUpdate system: say so for those that begin there now.
pub fn mark_from_right(
    nodes: Query<(Entity, &Node, Has<FromRight>), Changed<Node>>,
    mut commands: Commands,
) {
    for (entity, node, was_rtl) in &nodes {
        match (node.direction == InlineDirection::Rtl, was_rtl) {
            (true, false) => _ = commands.entity(entity).insert(FromRight),
            (false, true) => _ = commands.entity(entity).remove::<FromRight>(),
            _ => {}
        }
    }
}

/// PostUpdate system: keep sizes within what Bevy's layout can handle.
///
/// Sizes, padding and borders can't be negative, as in CSS. Bevy panics if they
/// make a node smaller than nothing. They come from props as well as from
/// transitions that overshoot, so this looks at the result.
pub fn limit_node_sizes(mut nodes: Query<&mut Node, Changed<Node>>) {
    /// Well over any screen, and small enough to calculate with.
    const MAX: f32 = 1e6;

    fn limit(val: &mut Val, min: f32) {
        match val {
            Val::Auto => {}
            Val::Px(v)
            | Val::Percent(v)
            | Val::Vw(v)
            | Val::Vh(v)
            | Val::VMin(v)
            | Val::VMax(v)
            | Val::Em(v)
            | Val::Rem(v) => {
                *v = if v.is_finite() {
                    v.clamp(min, MAX)
                } else {
                    0.0
                }
            }
        }
    }

    for mut node in &mut nodes {
        let node = &mut *node;
        for val in [
            &mut node.width,
            &mut node.height,
            &mut node.min_width,
            &mut node.min_height,
            &mut node.max_width,
            &mut node.max_height,
            &mut node.flex_basis,
            &mut node.row_gap,
            &mut node.column_gap,
        ] {
            limit(val, 0.0);
        }
        for rect in [&mut node.padding, &mut node.border] {
            for val in [
                &mut rect.left,
                &mut rect.right,
                &mut rect.top,
                &mut rect.bottom,
            ] {
                limit(val, 0.0);
            }
        }
        let margin = &mut node.margin;
        for val in [
            &mut margin.left,
            &mut margin.right,
            &mut margin.top,
            &mut margin.bottom,
            &mut node.left,
            &mut node.right,
            &mut node.top,
            &mut node.bottom,
        ] {
            limit(val, -MAX);
        }
        for factor in [&mut node.flex_grow, &mut node.flex_shrink] {
            *factor = if factor.is_finite() {
                factor.clamp(0.0, MAX)
            } else {
                0.0
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crooked_texts_stay_in_place() {
        // Words at the start of a wide box, and a long line
        for (from, to) in [(-300.0, -240.0), (-300.0, 300.0)] {
            for number in 0..20 {
                let (turn, moved) = tilted(3.0, number, from, to);
                let middle = Vec2::new((from + to) * 0.5, 0.0);
                assert!((turn * middle + moved).distance(middle) < 0.01);
                let end = turn * Vec2::new(from, 0.0) + moved;
                assert!(end.y != 0.0 && end.y.abs() <= 3.6, "{end}");
            }
        }
    }

    // ── parse_slice_border tests ─────────────────────────────────

    #[test]
    fn parse_slice_uniform() {
        assert_eq!(parse_slice_border("16"), Some([16.0; 4]));
    }

    #[test]
    fn parse_slice_two_values() {
        // vertical horizontal → top right bottom left
        assert_eq!(parse_slice_border("10 20"), Some([10.0, 20.0, 10.0, 20.0]));
    }

    #[test]
    fn parse_slice_four_values() {
        assert_eq!(
            parse_slice_border("10 16 20 24"),
            Some([10.0, 16.0, 20.0, 24.0])
        );
    }

    #[test]
    fn parse_slice_invalid() {
        assert!(parse_slice_border("abc").is_none());
        assert!(parse_slice_border("").is_none());
        assert!(parse_slice_border("1 2 3").is_none()); // 3 values not supported
    }

    #[test]
    fn parse_slice_fractional() {
        assert_eq!(parse_slice_border("8.5"), Some([8.5; 4]));
    }

    // ── build_slicer tests ───────────────────────────────────────

    #[test]
    fn build_slicer_stretch_1x() {
        let slicer = build_slicer([16.0, 16.0, 16.0, 16.0], 1.0, "stretch");
        assert_eq!(slicer.border, BorderRect::all(16.0));
        assert!(matches!(slicer.center_scale_mode, SliceScaleMode::Stretch));
        assert!(matches!(slicer.sides_scale_mode, SliceScaleMode::Stretch));
    }

    #[test]
    fn build_slicer_tile_2x() {
        let slicer = build_slicer([10.0, 20.0, 10.0, 20.0], 2.0, "tile");
        // min_inset = (left, top) = (20*2, 10*2) = (40, 20)
        // max_inset = (right, bottom) = (20*2, 10*2) = (40, 20)
        assert_eq!(slicer.border.min_inset, Vec2::new(40.0, 20.0));
        assert_eq!(slicer.border.max_inset, Vec2::new(40.0, 20.0));
        // Drawn at half the size of the source.
        let tile = SliceScaleMode::Tile { stretch_value: 0.5 };
        assert_eq!(slicer.center_scale_mode, tile);
        assert_eq!(slicer.max_corner_scale, 0.5);
    }

    #[test]
    fn build_slicer_asymmetric() {
        let slicer = build_slicer([10.0, 16.0, 20.0, 24.0], 1.0, "stretch");
        // min_inset = (left=24, top=10), max_inset = (right=16, bottom=20)
        assert_eq!(slicer.border.min_inset, Vec2::new(24.0, 10.0));
        assert_eq!(slicer.border.max_inset, Vec2::new(16.0, 20.0));
    }
}
