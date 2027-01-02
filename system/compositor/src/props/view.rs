//! ViewProps — persistent Bevy component for BYO `view` type.

use bevy::prelude::*;
use byo::{FromProps, ToProps};

use super::types::*;
use crate::transition::config::{EaseFn, TransitionProperty};

/// Persistent component storing all BYO props for a `view` entity.
/// Reconciliation systems watch `Changed<ViewProps>` to update Bevy UI.
///
/// They are in memory of their own. The ECS has a table for each set of components, with room for many entities, and none
/// of these gets smaller again. So each byte of a component is there several times, and there are about 1600 of these.
#[derive(Component, Debug, Default, Clone, Deref, DerefMut)]
pub struct ViewProps(Box<ViewFields>);

impl FromProps for ViewProps {
    fn from_props(props: &[byo::Prop]) -> Self {
        Self(Box::new(ViewFields::from_props(props)))
    }

    fn apply_props(&mut self, props: &[byo::Prop]) {
        self.0.apply_props(props);
    }
}

/// What is in [`ViewProps`], and what these are once all classes are looked up
#[derive(Debug, Default, Clone, FromProps, ToProps)]
pub struct ViewFields {
    pub class: Option<String>,
    pub width: Option<ByoVal>,
    pub height: Option<ByoVal>,
    pub min_width: Option<ByoVal>,
    pub max_width: Option<ByoVal>,
    pub min_height: Option<ByoVal>,
    pub max_height: Option<ByoVal>,
    pub background_color: Option<ByoColor>,
    pub border_color: Option<ByoColor>,
    // Sides with another color than the others: top, right, bottom, left
    #[prop(skip)]
    pub tw_border_sides: [Option<Color>; 4],
    pub border_width: Option<ByoRect>,
    pub border_radius: Option<ByoBorderRadius>,
    pub padding: Option<ByoRect>,
    pub margin: Option<ByoRect>,
    pub gap: Option<ByoVal>,
    pub column_gap: Option<ByoVal>,
    pub row_gap: Option<ByoVal>,
    pub display: Option<ByoDisplay>,
    pub flex_direction: Option<ByoFlexDirection>,
    pub align_items: Option<ByoAlignItems>,
    pub align_self: Option<ByoAlignSelf>,
    pub justify_content: Option<ByoJustifyContent>,
    pub flex_wrap: Option<ByoFlexWrap>,
    pub overflow: Option<ByoOverflow>,
    pub overflow_x: Option<ByoOverflow>,
    pub overflow_y: Option<ByoOverflow>,
    pub scroll_x: Option<f32>,
    pub scroll_y: Option<f32>,
    pub default_scroll_x: Option<f32>,
    pub default_scroll_y: Option<f32>,
    pub position: Option<ByoPositionType>,
    pub left: Option<ByoVal>,
    /// `left`, or `right` where lines begin at the right
    pub start: Option<ByoVal>,
    /// The other one
    pub end: Option<ByoVal>,
    pub right: Option<ByoVal>,
    pub top: Option<ByoVal>,
    pub bottom: Option<ByoVal>,
    pub flex_grow: Option<f32>,
    pub flex_shrink: Option<f32>,
    pub flex_basis: Option<ByoVal>,
    pub order: Option<i32>,
    /// Where lines and rows go in it, as in CSS. See `VERTICAL.md`.
    pub writing_mode: Option<ByoWritingMode>,
    pub hidden: bool,
    pub opacity: Option<f32>,
    // What is seen through it (logical px, except for the factor `saturate`)
    pub backdrop_blur: Option<f32>,
    pub backdrop_saturate: Option<f32>,
    // Whether that gets its opposite colors
    pub backdrop_invert: Option<bool>,
    pub refraction: Option<f32>,
    pub bevel: Option<f32>,
    // How far it is raised, in logical px
    pub relief: Option<f32>,
    // How much that edge mirrors what is around it, up to 1
    pub mirror: Option<f32>,
    // Nothing in it mirrors anything
    pub matte: Option<bool>,
    // How much it looks like a soap bubble, up to 1
    pub bubble: Option<f32>,
    // How strong the colors of its film are, up to 1
    pub film: Option<f32>,
    // All of that and the background are a cross, whose arms are as wide as this part of it
    pub cross: Option<f32>,
    // The color of that background
    #[prop(skip)]
    pub cross_color: Option<Color>,
    // How much what is behind is bent by ripples, up to 1
    pub ripple: Option<f32>,
    // How much it looks like a pane of glass, up to 1, and what color that has (see LAYERS.md)
    pub glass: Option<f32>,
    pub glass_tint: Option<ByoColor>,
    // How strong the lines at its edge are, up to 1, and how far its shadow goes, in logical px
    pub glass_lines: Option<f32>,
    pub glass_shadow: Option<f32>,
    // How much of it has come out of a slot at its top, up to 1
    pub emerge: Option<f32>,
    // Whether it isn't bent on the way
    pub emerge_flat: Option<bool>,
    // How far the page that it is has been turned, up to 1. Its halves are the two sides of it.
    pub curl: Option<f32>,
    // Where the page comes from: `right` or `left`
    pub curl_from: Option<String>,
    // Whether its round corners cut off what is in it, too
    pub clip_corners: Option<bool>,
    // Whether what is in it belongs to the frame (`chrome`) or is what one looks at (`content`)
    pub surface: Option<String>,
    // 2D transforms
    pub translate_x: Option<ByoVal>,
    pub translate_y: Option<ByoVal>,
    /// `translate-x` away from where lines begin, which is to the left if they begin at the right
    pub translate_start: Option<ByoVal>,
    pub rotate: Option<ByoAngle>,
    pub scale: Option<f32>,
    pub scale_x: Option<f32>,
    pub scale_y: Option<f32>,
    // Background image (e.g. "$img(42)" or "$img(1 @1x, 2 @2x)")
    pub background_image: Option<String>,
    // What color it has, if it is only a shape: "fg", or whatever classes can have
    pub background_image_color: Option<String>,
    // The color in it that is the one of a symbol. Where that is hard to see, it is another one. See `legible.rs`.
    pub background_image_key: Option<String>,
    // Below that image, but on top of the color, as in CSS: "linear-gradient(red, blue)"
    pub background_gradient: Option<String>,
    #[prop(skip)]
    pub tw_gradient: crate::style::gradient::Classes,
    // Hard edges from the outside in, each with two colors: "white black, #dfdfdf gray"
    pub edges: Option<String>,
    // What it is made of, instead of a background: "clay rough 3px, #c49a6c #a87c50, white black". See `style/matter.rs`.
    pub matter: Option<String>,
    // What `fg` is in it, unless it is that of the theme. See `ink.rs`.
    #[prop(skip)]
    pub ink: Option<Color>,
    // What is behind it there, if that is only one color
    #[prop(skip)]
    pub behind: Option<Color>,
    // One more inside of these, for what has the focus: `edge-dotted`
    #[prop(skip)]
    pub has_dotted_edge: bool,
    // A repeating pattern begins where the parent does: `bg-anchored`
    #[prop(skip)]
    pub is_anchored: bool,
    // The color that spreads from where it is pressed: `splash`. See `render/splash.rs`.
    #[prop(skip)]
    pub splash: Option<Color>,
    // It keeps its round corners in a theme that has none.
    #[prop(skip)]
    pub is_always_round: bool,
    // Its color begins below what covers it at the top: `bg-below-bar`
    #[prop(skip)]
    pub is_below_bar: bool,
    // A skin whose image of the theme is there instead of the background. See `images.rs`.
    #[prop(skip)]
    pub skin_image: Option<String>,
    // The part of a buffer to show: "x y width height" in its pixels
    pub background_image_source: Option<String>,
    // 9-slice: border insets in logical px ("16" or "10 16 20 24")
    pub background_image_slice: Option<String>,
    // 9-slice: repeat mode ("stretch" or "tile")
    pub background_image_repeat: Option<String>,
    // Input events
    pub events: Option<String>,
    pub pointer_events: Option<ByoPointerEvents>,
    // What the mouse pointer looks like over it
    pub cursor: Option<String>,
    // Focus (see INPUT.md)
    pub focusable: Focusable,
    // Tab goes to only one of the controls in it, and arrows to the others
    pub focus_group: bool,
    // It is what shows that something around it has the focus, such as the row of a list where one is
    pub focus_mark: bool,
    // It has a use for arrows itself, but someone with a controller goes past it with them until they press Enter on it
    pub focus_enter: bool,
    pub focus_over: bool,
    // Nothing in the view with that ID gets the focus as long as this is there
    pub focus_instead: Option<String>,
    // Get how far the mouse moves instead of where it is
    pub pointer_lock: bool,
    // As long as it has the mouse, shortcuts of others don't take keys from it, unless they are for `always`
    pub all_keys: bool,
    // At the top level: also below the keyboard that takes a part of the screen (`screen-inset`, see SCREENS.md)
    pub whole_screen: bool,
    // Someone who presses it may be about to drag it (see INPUT.md)
    pub draggable: bool,
    // What fingers do on it: `none` if it handles all of that, `scroll` if it scrolls by itself
    pub touch_action: Option<String>,
    // At the top level: it stays at the caret before that character of a text, see “At a caret” in TEXT.md
    pub at_text: Option<String>,
    pub at_index: Option<u32>,
    pub at_upstream: bool,
    // Where the line begins there, not where it ends towards the next one
    pub at_start: bool,
    // Whoever watches it isn't idle
    pub keep_awake: bool,
    pub autofocus: Option<String>,
    pub input_purpose: Option<String>,
    // How much something else covers at the edges and corners of what is in it (see
    // SAFE_AREAS.md)
    pub safe_area: Option<String>,
    pub safe_corners: Option<String>,
    #[prop(skip)]
    pub safe: crate::style::safe::SafeArea,
    /// What it and all that is in it is on, such as `phone`, or `desktop`, unless it is as its screen
    pub device: Option<String>,
    /// The accent color of it and all that is in it, or `usual` for that of the theme
    pub accent: Option<String>,
    /// The ID of another view that has the accent color that it should have, such as what a menu belongs to
    pub accent_from: Option<String>,
    /// How much space there is around it, for classes such as `md:flex`, whether it is on a phone, and the accent color
    #[prop(skip)]
    pub around: crate::style::breakpoint::Around,
    // Box shadow
    pub box_shadow: Option<String>,
    #[prop(skip)]
    pub tw_box_shadow: Option<Vec<ByoShadow>>,
    #[prop(skip)]
    pub tw_shadow_color: Option<Color>,
    /// A line around it that takes no space, as in `ring-2 ring-accent`
    #[prop(skip)]
    pub tw_ring: Option<f32>,
    #[prop(skip)]
    pub tw_ring_color: Option<Color>,
    // The same, but of the shape of what is drawn, and lines around it
    pub drop_shadow: Option<String>,
    // Light that spreads from what is bright in it: "8px 15%"
    pub bloom: Option<String>,
    pub outline: Option<String>,
    // Classes for where transitions start when it is new, and where they end when it is
    // destroyed (see LAYERS.md)
    pub enter: Option<String>,
    pub exit: Option<String>,
    #[prop(skip)]
    pub is_leaving: bool,
    // Transition
    pub transition: Option<String>,
    #[prop(skip)]
    pub tw_transition_property: Option<TransitionProperty>,
    #[prop(skip)]
    pub tw_transition_duration: Option<f32>,
    #[prop(skip)]
    pub tw_transition_easing: Option<EaseFn>,
    #[prop(skip)]
    pub tw_transition_delay: Option<f32>,
}
