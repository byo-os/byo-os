//! Compositor-local newtypes wrapping Bevy types with ReadProp/WriteProp.
//!
//! We can't impl `ReadProp` on `bevy::Val` directly (orphan rule), so each
//! Bevy type gets a newtype wrapper that knows how to parse from BYO props.

use crate::gpu::AlphaMode;
use bevy::prelude::*;
use byo::Prop;
use byo::props::{ReadProp, WriteProp};

/// Parse a number. Infinity and NaN don't count: layout and rendering can't deal
/// with them.
pub fn parse_f32(s: &str) -> Option<f32> {
    s.parse().ok().filter(|v: &f32| v.is_finite())
}

// ---------------------------------------------------------------------------
// ByoVal — wraps bevy::Val
// ---------------------------------------------------------------------------

/// Parses `"256"` -> `Px(256.0)`, `"50%"` -> `Percent(50.0)`, `"auto"` -> `Auto`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ByoVal(pub Val);

impl ReadProp for ByoVal {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = parse_val(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoVal {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        let s = match self.0 {
            Val::Auto => "auto".to_string(),
            Val::Px(v) => format!("{v}"),
            Val::Percent(v) => format!("{v}%"),
            Val::Vw(v) => format!("{v}vw"),
            Val::Vh(v) => format!("{v}vh"),
            Val::VMin(v) => format!("{v}vmin"),
            Val::VMax(v) => format!("{v}vmax"),
            Val::Em(v) => format!("{v}em"),
            Val::Rem(v) => format!("{v}rem"),
        };
        out.push(Prop::val(key, s));
    }
}

pub fn parse_val(s: &str) -> Option<Val> {
    match s {
        "auto" => return Some(Val::Auto),
        "0" => return Some(Val::Px(0.0)),
        _ => {}
    }
    if let Some(rest) = s.strip_suffix("vmin") {
        return parse_f32(rest).map(Val::VMin);
    }
    if let Some(rest) = s.strip_suffix("vmax") {
        return parse_f32(rest).map(Val::VMax);
    }
    if let Some(rest) = s.strip_suffix("vw") {
        return parse_f32(rest).map(Val::Vw);
    }
    if let Some(rest) = s.strip_suffix("vh") {
        return parse_f32(rest).map(Val::Vh);
    }
    if let Some(rest) = s.strip_suffix('%') {
        return parse_f32(rest).map(Val::Percent);
    }
    if let Some(rest) = s.strip_suffix("px") {
        return parse_f32(rest).map(Val::Px);
    }
    if let Some(rest) = s.strip_suffix("rem") {
        return parse_f32(rest).map(|v| Val::Px(v * 16.0));
    }
    // Bare number -> Px
    parse_f32(s).map(Val::Px)
}

// ---------------------------------------------------------------------------
// ByoAngle — stores rotation as radians, parses deg/rad/turn/pi/tau
// ---------------------------------------------------------------------------

/// Stores a rotation in radians. Parses unit suffixes; bare numbers default to degrees.
///
/// Supported units: `deg`, `rad`, `grad`, `turn`, `pi`, `tau` (= `turn`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ByoAngle(pub f32);

impl ReadProp for ByoAngle {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = parse_angle(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoAngle {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        // Encode as degrees for wire readability
        let deg = self.0.to_degrees();
        out.push(Prop::val(key, format!("{deg}")));
    }
}

/// Parse an angle string, returning radians. Bare numbers default to degrees.
pub fn parse_angle(s: &str) -> Option<f32> {
    if let Some(rest) = s.strip_suffix("tau") {
        return parse_f32(rest).map(|v| v * std::f32::consts::TAU);
    }
    if let Some(rest) = s.strip_suffix("turn") {
        return parse_f32(rest).map(|v| v * std::f32::consts::TAU);
    }
    if let Some(rest) = s.strip_suffix("grad") {
        return parse_f32(rest).map(|v| v * std::f32::consts::TAU / 400.0);
    }
    if let Some(rest) = s.strip_suffix("rad") {
        return parse_f32(rest);
    }
    if let Some(rest) = s.strip_suffix("pi") {
        return parse_f32(rest).map(|v| v * std::f32::consts::PI);
    }
    if let Some(rest) = s.strip_suffix("deg") {
        return parse_f32(rest).map(|v| v.to_radians());
    }
    // Bare number → degrees (Tailwind/CSS convention)
    parse_f32(s).map(|v| v.to_radians())
}

// ---------------------------------------------------------------------------
// ByoColor — wraps bevy::Color
// ---------------------------------------------------------------------------

/// Parses `"#ff0000"`, `"rgb(255,0,0)"`, `"red"`, `"transparent"`, etc.
#[derive(Debug, Clone, PartialEq)]
pub struct ByoColor(pub Color);

impl Default for ByoColor {
    fn default() -> Self {
        Self(Color::NONE)
    }
}

impl ReadProp for ByoColor {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = crate::style::color::parse_color(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoColor {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        let Srgba {
            red,
            green,
            blue,
            alpha,
        } = self.0.to_srgba();
        let r = (red * 255.0) as u8;
        let g = (green * 255.0) as u8;
        let b = (blue * 255.0) as u8;
        if alpha < 1.0 {
            let a = (alpha * 255.0) as u8;
            out.push(Prop::val(key, format!("#{r:02x}{g:02x}{b:02x}{a:02x}")));
        } else {
            out.push(Prop::val(key, format!("#{r:02x}{g:02x}{b:02x}")));
        }
    }
}

// ---------------------------------------------------------------------------
// ByoRect — wraps bevy::UiRect
// ---------------------------------------------------------------------------

/// Parses shorthand: `"4"`, `"4 8"`, `"4 8 12 16"` (px values).
#[derive(Debug, Clone, Default)]
pub struct ByoRect(pub UiRect);

impl ReadProp for ByoRect {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = parse_rect(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoRect {
    fn encode(&self, _key: &str, _out: &mut Vec<Prop>) {
        // Not needed for compositor (write goes outbound, compositor is read-only)
    }
}

fn parse_rect(s: &str) -> Option<UiRect> {
    let parts: Vec<&str> = s.split_whitespace().collect();
    match parts.len() {
        1 => {
            let v = parse_val(parts[0])?;
            Some(UiRect::all(v))
        }
        2 => {
            let vertical = parse_val(parts[0])?;
            let horizontal = parse_val(parts[1])?;
            Some(UiRect::axes(horizontal, vertical))
        }
        4 => {
            let top = parse_val(parts[0])?;
            let right = parse_val(parts[1])?;
            let bottom = parse_val(parts[2])?;
            let left = parse_val(parts[3])?;
            Some(UiRect {
                left,
                right,
                top,
                bottom,
            })
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// ByoBorderRadius — wraps bevy::BorderRadius
// ---------------------------------------------------------------------------

/// Parses `"8"`, `"8 4 8 4"` (px corner radii), where each can be `concentric` or `concentric(4)`.
#[derive(Debug, Clone, Default)]
pub struct ByoBorderRadius {
    /// If a corner is concentric, it is at least as round as this.
    pub radius: BorderRadius,
    /// Top left, top right, bottom right, bottom left. See `style/concentric.rs`.
    pub concentric: [bool; 4],
}

impl From<BorderRadius> for ByoBorderRadius {
    fn from(radius: BorderRadius) -> Self {
        Self {
            radius,
            concentric: [false; 4],
        }
    }
}

impl ReadProp for ByoBorderRadius {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = parse_border_radius(value);
        parsed.map(|v| *self = v).is_some()
    }
}

impl WriteProp for ByoBorderRadius {
    fn encode(&self, _key: &str, _out: &mut Vec<Prop>) {}
}

fn parse_border_radius(s: &str) -> Option<ByoBorderRadius> {
    let corner = |s: &str| match s.strip_prefix("concentric") {
        Some("") => Some((Val::ZERO, true)),
        Some(min) => {
            let min = min.strip_prefix('(')?.strip_suffix(')')?;
            Some((parse_val(min)?, true))
        }
        None => Some((parse_val(s)?, false)),
    };
    let corners: Option<Vec<_>> = s.split_whitespace().map(corner).collect();
    let [tl, tr, br, bl] = match corners?.as_slice() {
        [all] => [*all; 4],
        [tl, tr, br, bl] => [*tl, *tr, *br, *bl],
        _ => return None,
    };
    Some(ByoBorderRadius {
        radius: BorderRadius {
            top_left: tl.0.into(),
            top_right: tr.0.into(),
            bottom_right: br.0.into(),
            bottom_left: bl.0.into(),
        },
        concentric: [tl.1, tr.1, br.1, bl.1],
    })
}

// ---------------------------------------------------------------------------
// Layout enums — mirror Bevy enums with ReadProp/WriteProp
// ---------------------------------------------------------------------------

macro_rules! byo_enum {
    (
        $(#[$meta:meta])*
        $name:ident => $bevy_ty:ty {
            $($variant:ident => $wire:literal => $bevy_variant:expr),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Default)]
        pub enum $name {
            #[default]
            $($variant),+
        }

        impl $name {
            #[allow(dead_code)]
            pub fn to_bevy(&self) -> $bevy_ty {
                match self {
                    $(Self::$variant => $bevy_variant),+
                }
            }
        }

        impl ReadProp for $name {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        match value.as_ref() {
                    $($wire => *self = Self::$variant,)+
            _ => return false,
        }
        true
    }
        }

        impl WriteProp for $name {
            fn encode(&self, key: &str, out: &mut Vec<Prop>) {
                let val = match self {
                    $(Self::$variant => $wire),+
                };
                out.push(Prop::val(key, val));
            }
        }
    };
}

byo_enum! {
    ByoDisplay => Display {
        Flex => "flex" => Display::Flex,
        Block => "block" => Display::Block,
        Grid => "grid" => Display::Grid,
        None => "none" => Display::None,
    }
}

byo_enum! {
    ByoFlexDirection => FlexDirection {
        Row => "row" => FlexDirection::Row,
        Column => "column" => FlexDirection::Column,
        RowReverse => "row-reverse" => FlexDirection::RowReverse,
        ColumnReverse => "column-reverse" => FlexDirection::ColumnReverse,
    }
}

byo_enum! {
    ByoAlignItems => AlignItems {
        Default => "default" => AlignItems::Default,
        Start => "start" => AlignItems::Start,
        End => "end" => AlignItems::End,
        FlexStart => "flex-start" => AlignItems::FlexStart,
        FlexEnd => "flex-end" => AlignItems::FlexEnd,
        Center => "center" => AlignItems::Center,
        Baseline => "baseline" => AlignItems::Baseline,
        Stretch => "stretch" => AlignItems::Stretch,
    }
}

byo_enum! {
    ByoJustifyContent => JustifyContent {
        Default => "default" => JustifyContent::Default,
        Start => "start" => JustifyContent::Start,
        End => "end" => JustifyContent::End,
        FlexStart => "flex-start" => JustifyContent::FlexStart,
        FlexEnd => "flex-end" => JustifyContent::FlexEnd,
        Center => "center" => JustifyContent::Center,
        Stretch => "stretch" => JustifyContent::Stretch,
        SpaceBetween => "space-between" => JustifyContent::SpaceBetween,
        SpaceEvenly => "space-evenly" => JustifyContent::SpaceEvenly,
        SpaceAround => "space-around" => JustifyContent::SpaceAround,
    }
}

byo_enum! {
    ByoFlexWrap => FlexWrap {
        NoWrap => "nowrap" => FlexWrap::NoWrap,
        Wrap => "wrap" => FlexWrap::Wrap,
        WrapReverse => "wrap-reverse" => FlexWrap::WrapReverse,
    }
}

byo_enum! {
    ByoOverflow => OverflowAxis {
        Visible => "visible" => OverflowAxis::Visible,
        Hidden => "hidden" => OverflowAxis::Hidden,
        Scroll => "scroll" => OverflowAxis::Scroll,
        Clip => "clip" => OverflowAxis::Clip,
    }
}

byo_enum! {
    ByoPositionType => PositionType {
        Relative => "relative" => PositionType::Relative,
        Absolute => "absolute" => PositionType::Absolute,
    }
}

byo_enum! {
    ByoAlignSelf => AlignSelf {
        Auto => "auto" => AlignSelf::Auto,
        Start => "start" => AlignSelf::Start,
        End => "end" => AlignSelf::End,
        FlexStart => "flex-start" => AlignSelf::FlexStart,
        FlexEnd => "flex-end" => AlignSelf::FlexEnd,
        Center => "center" => AlignSelf::Center,
        Baseline => "baseline" => AlignSelf::Baseline,
        Stretch => "stretch" => AlignSelf::Stretch,
    }
}

byo_enum! {
    /// Whether lines are broken where the text doesn't fit.
    ByoWhiteSpace => bevy::text::LineBreak {
        Normal => "normal" => bevy::text::LineBreak::WordBoundary,
        // Also inside words, if one is too long
        BreakWord => "break-word" => bevy::text::LineBreak::WordOrCharacter,
        NoWrap => "nowrap" => bevy::text::LineBreak::NoWrap,
    }
}

byo_enum! {
    /// Where lines of text go, and where the next one is, as in CSS. See `VERTICAL.md`.
    ByoWritingMode => bevy::text::Writing {
        Horizontal => "horizontal-tb" => bevy::text::Writing::Horizontal,
        // Japanese, Chinese
        VerticalRl => "vertical-rl" => bevy::text::Writing::VerticalRl,
        // Mongolian
        VerticalLr => "vertical-lr" => bevy::text::Writing::VerticalLr,
    }
}

impl From<bevy::text::Writing> for ByoWritingMode {
    fn from(writing: bevy::text::Writing) -> Self {
        match writing {
            bevy::text::Writing::Horizontal => Self::Horizontal,
            bevy::text::Writing::VerticalRl => Self::VerticalRl,
            bevy::text::Writing::VerticalLr => Self::VerticalLr,
        }
    }
}

byo_enum! {
    ByoTextAlign => bevy::text::Justify {
        Left => "left" => bevy::text::Justify::Left,
        Center => "center" => bevy::text::Justify::Center,
        Right => "right" => bevy::text::Justify::Right,
        Start => "start" => bevy::text::Justify::Start,
        Justified => "justify" => bevy::text::Justify::Justified,
    }
}

// Note: ByoOrderMode doesn't map to a Bevy type, so we use a dummy target.
// The to_bevy() method isn't used; we match on the enum directly.
byo_enum! {
    /// Controls how `order` is applied in 3D space.
    ByoOrderMode => u8 {
        TranslateZ => "translate-z" => 0,
        DepthBias => "depth-bias" => 1,
        None => "none" => 2,
    }
}

byo_enum! {
    ByoAlphaMode => AlphaMode {
        Opaque => "opaque" => AlphaMode::Opaque,
        Blend => "blend" => AlphaMode::Blend,
        Premultiplied => "premultiplied" => AlphaMode::Premultiplied,
        Add => "add" => AlphaMode::Add,
        Multiply => "multiply" => AlphaMode::Multiply,
    }
}

// ---------------------------------------------------------------------------
// ByoTextureFormat — layer render texture pixel format
// ---------------------------------------------------------------------------

/// Controls the pixel format of a layer's render texture.
/// Wire values use kebab-cased WebGPU format names (auto-derived from PascalCase).
#[derive(Debug, Clone, Default, byo::ReadProp, byo::WriteProp)]
pub enum ByoTextureFormat {
    #[default]
    Rgba8UnormSrgb,
    Rgba8Unorm,
    Rgb10a2Unorm,
    Rgba16Float,
    Rgba32Float,
}

impl ByoTextureFormat {
    pub fn to_wgpu(&self) -> wgpu_types::TextureFormat {
        use wgpu_types::TextureFormat;
        match self {
            Self::Rgba8UnormSrgb => TextureFormat::Rgba8UnormSrgb,
            Self::Rgba8Unorm => TextureFormat::Rgba8Unorm,
            Self::Rgb10a2Unorm => TextureFormat::Rgb10a2Unorm,
            Self::Rgba16Float => TextureFormat::Rgba16Float,
            Self::Rgba32Float => TextureFormat::Rgba32Float,
        }
    }

    /// Whether this format supports HDR values (>1.0 per channel).
    pub fn is_hdr(&self) -> bool {
        matches!(self, Self::Rgba16Float | Self::Rgba32Float)
    }
}

// ---------------------------------------------------------------------------
// ByoCullMode — maps to Option<wgpu_types::Face>
// ---------------------------------------------------------------------------

/// Controls face culling on layer materials.
/// - `none` → render both sides (no culling)
/// - `front` → cull front faces
/// - `back` → cull back faces (default)
#[derive(Debug, Clone, Default)]
pub enum ByoCullMode {
    None,
    Front,
    #[default]
    Back,
}

impl ByoCullMode {
    pub fn to_face(&self) -> Option<wgpu_types::Face> {
        match self {
            Self::None => None,
            Self::Front => Some(wgpu_types::Face::Front),
            Self::Back => Some(wgpu_types::Face::Back),
        }
    }
}

impl ReadProp for ByoCullMode {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        match value.as_ref() {
            "none" => *self = Self::None,
            "front" => *self = Self::Front,
            "back" => *self = Self::Back,
            _ => return false,
        }
        true
    }
}

impl WriteProp for ByoCullMode {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        let val = match self {
            Self::None => "none",
            Self::Front => "front",
            Self::Back => "back",
        };
        out.push(Prop::val(key, val));
    }
}

// ---------------------------------------------------------------------------
// ByoPointerEvents — maps to CSS pointer-events: auto/none
// ---------------------------------------------------------------------------

/// Controls whether an element participates in hit testing.
/// - `auto` → normal hit testing (default)
/// - `none` → transparent to pointer events (like CSS `pointer-events: none`)
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ByoPointerEvents {
    #[default]
    Auto,
    None,
}

impl ReadProp for ByoPointerEvents {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        match value.as_ref() {
            "auto" => *self = Self::Auto,
            "none" => *self = Self::None,
            _ => return false,
        }
        true
    }
}

impl WriteProp for ByoPointerEvents {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        let val = match self {
            Self::Auto => "auto",
            Self::None => "none",
        };
        out.push(Prop::val(key, val));
    }
}

// ---------------------------------------------------------------------------
// Focusable — who can give a view the focus
// ---------------------------------------------------------------------------

/// Whether a view can have the focus of a seat, see `INPUT.md`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Focusable {
    #[default]
    No,
    /// By pressing it, and always with Tab
    Yes,
    /// Always with Tab. Who has pressed it may want something else, so its owner asks for it.
    Tab,
    /// A button or something like it: not by pressing it, and with Tab only if someone uses the keyboard
    /// for controls, too
    Controls,
    /// It can be clicked, but so can something else that does the same, such as what it is the label of.
    Never,
}

impl ReadProp for Focusable {
    fn apply(&mut self, prop: &Prop) -> bool {
        *self = match prop {
            Prop::Value { value, .. } if value == "controls" => Self::Controls,
            Prop::Value { value, .. } if value == "tab" => Self::Tab,
            Prop::Value { value, .. } if value == "never" => Self::Never,
            prop => {
                let mut is_focusable = false;
                if !byo::ReadProp::apply(&mut is_focusable, prop) {
                    return false;
                }
                match is_focusable {
                    true => Self::Yes,
                    false => Self::No,
                }
            }
        };
        true
    }
}

impl WriteProp for Focusable {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        match self {
            Self::No => {}
            Self::Yes => out.push(Prop::flag(key)),
            Self::Tab => out.push(Prop::val(key, "tab")),
            Self::Controls => out.push(Prop::val(key, "controls")),
            Self::Never => out.push(Prop::val(key, "never")),
        }
    }
}

// ---------------------------------------------------------------------------
// ByoShadow — parsed CSS box-shadow value
// ---------------------------------------------------------------------------

/// A single parsed CSS box-shadow value.
#[derive(Debug, Clone, PartialEq)]
pub struct ByoShadow {
    pub color: Color,
    pub x_offset: Val,
    pub y_offset: Val,
    pub blur_radius: Val,
    pub spread_radius: Val,
    pub inset: bool,
}

impl Default for ByoShadow {
    fn default() -> Self {
        Self {
            color: Color::srgba(0.0, 0.0, 0.0, 1.0),
            x_offset: Val::Px(0.0),
            y_offset: Val::Px(0.0),
            blur_radius: Val::Px(0.0),
            spread_radius: Val::Px(0.0),
            inset: false,
        }
    }
}

impl ByoShadow {
    /// Transparent zero-offset shadow, used for CSS list padding during transitions.
    pub const TRANSPARENT_ZERO: Self = Self {
        color: Color::NONE,
        x_offset: Val::Px(0.0),
        y_offset: Val::Px(0.0),
        blur_radius: Val::Px(0.0),
        spread_radius: Val::Px(0.0),
        inset: false,
    };

    /// Convert to Bevy's `ShadowStyle` for rendering.
    ///
    /// Bevy's blur_radius is the Gaussian standard deviation (sigma),
    /// while CSS `blur-radius` is 2*sigma. We halve the value here to
    /// match CSS visual expectations.
    pub fn to_shadow_style(&self) -> bevy::ui::ShadowStyle {
        bevy::ui::ShadowStyle {
            color: self.color,
            x_offset: self.x_offset,
            y_offset: self.y_offset,
            blur_radius: halve_val(self.blur_radius),
            spread_radius: self.spread_radius,
        }
    }

    /// Interpolate between two shadows at parameter `t` in [0, 1].
    /// Mismatched `inset` flags snap to `b` (CSS spec: discrete interpolation).
    pub fn interpolate(&self, b: &ByoShadow, t: f32) -> ByoShadow {
        if self.inset != b.inset {
            // CSS spec: mismatched inset → discrete snap
            return if t < 0.5 { self.clone() } else { b.clone() };
        }
        ByoShadow {
            color: lerp_color(self.color, b.color, t),
            x_offset: lerp_val(self.x_offset, b.x_offset, t),
            y_offset: lerp_val(self.y_offset, b.y_offset, t),
            blur_radius: lerp_val(self.blur_radius, b.blur_radius, t),
            spread_radius: lerp_val(self.spread_radius, b.spread_radius, t),
            inset: self.inset,
        }
    }
}

/// Halve a Val (CSS blur-radius → Bevy sigma).
fn halve_val(v: Val) -> Val {
    match v {
        Val::Px(x) => Val::Px(x * 0.5),
        Val::Percent(x) => Val::Percent(x * 0.5),
        Val::Vw(x) => Val::Vw(x * 0.5),
        Val::Vh(x) => Val::Vh(x * 0.5),
        Val::VMin(x) => Val::VMin(x * 0.5),
        Val::VMax(x) => Val::VMax(x * 0.5),
        other => other,
    }
}

/// Linearly interpolate between two `Val` values (same-variant only, else snap).
fn lerp_val(a: Val, b: Val, t: f32) -> Val {
    match (a, b) {
        (Val::Px(a), Val::Px(b)) => Val::Px(a + (b - a) * t),
        (Val::Percent(a), Val::Percent(b)) => Val::Percent(a + (b - a) * t),
        (Val::Vw(a), Val::Vw(b)) => Val::Vw(a + (b - a) * t),
        (Val::Vh(a), Val::Vh(b)) => Val::Vh(a + (b - a) * t),
        (Val::VMin(a), Val::VMin(b)) => Val::VMin(a + (b - a) * t),
        (Val::VMax(a), Val::VMax(b)) => Val::VMax(a + (b - a) * t),
        (_, b) => b,
    }
}

/// Linearly interpolate between two colors in sRGB space.
fn lerp_color(a: Color, b: Color, t: f32) -> Color {
    let a = a.to_srgba();
    let b = b.to_srgba();
    Color::srgba(
        a.red + (b.red - a.red) * t,
        a.green + (b.green - a.green) * t,
        a.blue + (b.blue - a.blue) * t,
        a.alpha + (b.alpha - a.alpha) * t,
    )
}

/// Approximate equality for shadow lists (used to detect changes).
pub fn shadow_list_approx_eq(a: &[ByoShadow], b: &[ByoShadow]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b.iter()).all(|(sa, sb)| {
        sa.inset == sb.inset
            && val_approx_eq(sa.x_offset, sb.x_offset)
            && val_approx_eq(sa.y_offset, sb.y_offset)
            && val_approx_eq(sa.blur_radius, sb.blur_radius)
            && val_approx_eq(sa.spread_radius, sb.spread_radius)
            && color_approx_eq(sa.color, sb.color)
    })
}

fn val_approx_eq(a: Val, b: Val) -> bool {
    match (a, b) {
        (Val::Auto, Val::Auto) => true,
        (Val::Px(a), Val::Px(b)) => (a - b).abs() < 0.01,
        (Val::Percent(a), Val::Percent(b)) => (a - b).abs() < 0.01,
        (Val::Vw(a), Val::Vw(b)) => (a - b).abs() < 0.01,
        (Val::Vh(a), Val::Vh(b)) => (a - b).abs() < 0.01,
        (Val::VMin(a), Val::VMin(b)) => (a - b).abs() < 0.01,
        (Val::VMax(a), Val::VMax(b)) => (a - b).abs() < 0.01,
        _ => false,
    }
}

fn color_approx_eq(a: Color, b: Color) -> bool {
    let a = a.to_srgba();
    let b = b.to_srgba();
    (a.red - b.red).abs() < 0.005
        && (a.green - b.green).abs() < 0.005
        && (a.blue - b.blue).abs() < 0.005
        && (a.alpha - b.alpha).abs() < 0.005
}

// ---------------------------------------------------------------------------
// ByoFontWeight — wraps u16 font weight (100-1000)
// ---------------------------------------------------------------------------

/// Parses CSS font-weight keywords and numeric values (100-1000).
#[derive(Debug, Clone)]
pub struct ByoFontWeight(pub u16);

impl Default for ByoFontWeight {
    fn default() -> Self {
        Self(400)
    }
}

impl ReadProp for ByoFontWeight {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = crate::font::parse_font_weight(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoFontWeight {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        out.push(Prop::val(key, self.0.to_string()));
    }
}

// ---------------------------------------------------------------------------
// ByoFontStyle — wraps FontStyleRequest
// ---------------------------------------------------------------------------

/// Parses CSS font-style: `normal`, `italic`, `oblique`, `oblique Xdeg`.
#[derive(Debug, Clone)]
pub struct ByoFontStyle(pub crate::font::FontStyleRequest);

impl Default for ByoFontStyle {
    fn default() -> Self {
        Self(crate::font::FontStyleRequest::Normal)
    }
}

impl ReadProp for ByoFontStyle {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = crate::font::parse_font_style(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoFontStyle {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        let val = match self.0 {
            crate::font::FontStyleRequest::Normal => "normal".to_string(),
            crate::font::FontStyleRequest::Italic => "italic".to_string(),
            crate::font::FontStyleRequest::Oblique(deg) => {
                if (deg - 14.0).abs() < 0.01 {
                    "oblique".to_string()
                } else {
                    format!("oblique {deg}deg")
                }
            }
        };
        out.push(Prop::val(key, val));
    }
}

// ---------------------------------------------------------------------------
// ByoFontStretch — wraps f32 percentage (50-200)
// ---------------------------------------------------------------------------

/// Parses CSS font-stretch keywords and percentage values.
#[derive(Debug, Clone)]
pub struct ByoFontStretch(pub f32);

impl Default for ByoFontStretch {
    fn default() -> Self {
        Self(100.0)
    }
}

impl ReadProp for ByoFontStretch {
    fn apply(&mut self, prop: &Prop) -> bool {
        let Prop::Value { value, .. } = prop else {
            return false;
        };
        let parsed = crate::font::parse_font_stretch(value);
        parsed.map(|v| self.0 = v).is_some()
    }
}

impl WriteProp for ByoFontStretch {
    fn encode(&self, key: &str, out: &mut Vec<Prop>) {
        out.push(Prop::val(key, format!("{}%", self.0)));
    }
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_val_bare_number() {
        assert_eq!(parse_val("256"), Some(Val::Px(256.0)));
    }

    #[test]
    fn parse_val_px_suffix() {
        assert_eq!(parse_val("100px"), Some(Val::Px(100.0)));
    }

    #[test]
    fn parse_val_percent() {
        assert_eq!(parse_val("50%"), Some(Val::Percent(50.0)));
    }

    #[test]
    fn parse_val_auto() {
        assert_eq!(parse_val("auto"), Some(Val::Auto));
    }

    #[test]
    fn parse_val_vw() {
        assert_eq!(parse_val("100vw"), Some(Val::Vw(100.0)));
    }

    #[test]
    fn parse_val_zero() {
        assert_eq!(parse_val("0"), Some(Val::Px(0.0)));
    }

    #[test]
    fn parse_val_invalid() {
        assert_eq!(parse_val("abc"), None);
    }

    #[test]
    fn parse_rect_single() {
        let r = parse_rect("4").unwrap();
        assert_eq!(r, UiRect::all(Val::Px(4.0)));
    }

    #[test]
    fn parse_rect_two() {
        let r = parse_rect("4 8").unwrap();
        assert_eq!(r.top, Val::Px(4.0));
        assert_eq!(r.right, Val::Px(8.0));
        assert_eq!(r.bottom, Val::Px(4.0));
        assert_eq!(r.left, Val::Px(8.0));
    }

    #[test]
    fn parse_rect_four() {
        let r = parse_rect("1 2 3 4").unwrap();
        assert_eq!(r.top, Val::Px(1.0));
        assert_eq!(r.right, Val::Px(2.0));
        assert_eq!(r.bottom, Val::Px(3.0));
        assert_eq!(r.left, Val::Px(4.0));
    }

    #[test]
    fn byo_val_read_write_round_trip() {
        let mut v = ByoVal::default();
        assert!(v.apply(&Prop::val("width", "100")));
        assert_eq!(v.0, Val::Px(100.0));

        let mut out = Vec::new();
        v.encode("width", &mut out);
        assert_eq!(out[0], Prop::val("width", "100"));
    }

    #[test]
    fn byo_display_read() {
        let mut d = ByoDisplay::default();
        assert!(d.apply(&Prop::val("display", "grid")));
        assert!(matches!(d, ByoDisplay::Grid));
        assert!(matches!(d.to_bevy(), Display::Grid));
    }

    // ── ByoShadow blur radius conversion (CSS 2*sigma → Bevy sigma) ────

    #[test]
    fn to_shadow_style_halves_blur_radius() {
        let shadow = ByoShadow {
            blur_radius: Val::Px(20.0),
            ..ByoShadow::default()
        };
        let style = shadow.to_shadow_style();
        // CSS blur-radius 20px → Bevy sigma 10px
        assert_eq!(style.blur_radius, Val::Px(10.0));
    }

    #[test]
    fn to_shadow_style_preserves_other_fields() {
        let shadow = ByoShadow {
            x_offset: Val::Px(4.0),
            y_offset: Val::Px(8.0),
            blur_radius: Val::Px(12.0),
            spread_radius: Val::Px(-2.0),
            color: Color::srgba(1.0, 0.0, 0.0, 0.5),
            inset: false,
        };
        let style = shadow.to_shadow_style();
        assert_eq!(style.x_offset, Val::Px(4.0));
        assert_eq!(style.y_offset, Val::Px(8.0));
        assert_eq!(style.blur_radius, Val::Px(6.0)); // halved
        assert_eq!(style.spread_radius, Val::Px(-2.0));
        let c = style.color.to_srgba();
        assert!((c.red - 1.0).abs() < 0.01);
        assert!((c.alpha - 0.5).abs() < 0.01);
    }

    #[test]
    fn halve_val_percent() {
        assert_eq!(halve_val(Val::Percent(50.0)), Val::Percent(25.0));
    }

    // ── ByoAngle / parse_angle ──────────────────────────────────────

    #[test]
    fn parse_angle_bare_degrees() {
        let r = parse_angle("45").unwrap();
        assert!((r - 45.0_f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn parse_angle_deg_suffix() {
        let r = parse_angle("90deg").unwrap();
        assert!((r - 90.0_f32.to_radians()).abs() < 1e-6);
    }

    #[test]
    fn parse_angle_rad_suffix() {
        let r = parse_angle("1.5708rad").unwrap();
        assert!((r - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    }

    #[test]
    fn parse_angle_turn_suffix() {
        let r = parse_angle("0.25turn").unwrap();
        assert!((r - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn parse_angle_tau_suffix() {
        let r = parse_angle("0.5tau").unwrap();
        assert!((r - std::f32::consts::PI).abs() < 1e-5);
    }

    #[test]
    fn parse_angle_pi_suffix() {
        let r = parse_angle("1pi").unwrap();
        assert!((r - std::f32::consts::PI).abs() < 1e-5);
    }

    #[test]
    fn parse_angle_grad_suffix() {
        // 100grad = 90deg = π/2
        let r = parse_angle("100grad").unwrap();
        assert!((r - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn parse_angle_negative() {
        let r = parse_angle("-45").unwrap();
        assert!((r - (-45.0_f32).to_radians()).abs() < 1e-6);
    }
}
