//! TextProps — persistent Bevy component for BYO `text` type.

use bevy::prelude::*;
use byo::{FromProps, ToProps};

use super::types::*;

/// The shadow of a text, which isn't blurred
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Shade {
    /// In logical pixels
    pub offset: Vec2,
    pub color: Color,
}

impl Default for Shade {
    /// Something dark, 1 px lower, for text on pictures
    fn default() -> Self {
        Self {
            offset: Vec2::new(0.0, 1.0),
            color: Color::BLACK.with_alpha(0.7),
        }
    }
}

/// Persistent component storing all BYO props for a `text` entity.
#[derive(Component, Debug, Default, Clone, FromProps, ToProps)]
pub struct TextProps {
    pub content: Option<String>,
    pub class: Option<String>,
    /// How much space there is around it, for classes such as `md:text-lg`
    #[prop(skip)]
    pub around: crate::style::breakpoint::Around,
    /// What `fg` is there, unless it is that of the theme. See `ink.rs`.
    #[prop(skip)]
    pub ink: Option<Color>,
    /// With `truncate`, it ends with an ellipsis if there isn't enough space.
    #[prop(skip)]
    pub is_cut: bool,
    pub color: Option<ByoColor>,
    pub font_size: Option<f32>,
    pub text_align: Option<ByoTextAlign>,
    /// Whether lines go from top to bottom
    pub writing_mode: Option<ByoWritingMode>,
    /// What stands upright in such lines, such as `combine-digits`. In interfaces for Japanese and Chinese, that is all that is short.
    #[prop(skip)]
    pub combine: Option<bevy::text::Combine>,
    pub white_space: Option<ByoWhiteSpace>,
    pub line_height: Option<f32>,
    /// CSS font-family list (e.g. `"Fira Code", monospace`).
    pub font_family: Option<String>,
    /// CSS font-weight (keyword or 100-1000).
    pub font_weight: Option<ByoFontWeight>,
    /// CSS font-style: `normal`, `italic`, `oblique`, `oblique Xdeg`.
    pub font_style: Option<ByoFontStyle>,
    /// CSS font-stretch keyword or percentage.
    pub font_stretch: Option<ByoFontStretch>,
    /// Axes of variable fonts, as in CSS: `wght 350, wdth 80`
    pub font_variation_settings: Option<String>,
    /// Language as in HTML (e.g. `ja`), which decides how to write characters that
    /// several languages share. It is guessed without this.
    pub lang: Option<String>,
    /// The same letters behind it, as in CSS, but always sharp: `1px 1px white`
    pub text_shadow: Option<String>,
    /// What classes say about that
    #[prop(skip)]
    pub shade: Option<Shade>,
    pub underline: Option<bool>,
    pub line_through: Option<bool>,
    /// Parts in other styles, such as `0-5 font-bold, 7-9 text-accent`, in characters
    pub spans: Option<String>,
    /// What is drawn behind or over it, such as `3 bg-fg, 5-9 bg-selected`
    pub marks: Option<String>,
    /// CSS-like event subscription string (e.g. `"click, pointerdown verbose"`).
    pub events: Option<String>,
    /// CSS pointer-events behavior (`auto` or `none`).
    pub pointer_events: Option<ByoPointerEvents>,
}
