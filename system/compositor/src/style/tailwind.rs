//! Tailwind CSS class parser for BYO/OS compositor.
//!
//! Splits a `class` string on whitespace and applies each recognized utility
//! class by setting the corresponding field on [`ViewFields`]. Unknown classes
//! are silently ignored.

use std::borrow::Cow;

use crate::props::types::parse_f32;
use bevy::prelude::*;

use crate::props::text::{Shade, TextProps};
use crate::props::types::*;
use crate::props::view::ViewFields;
use crate::style::breakpoint::Around;
use crate::style::color::parse_color;
use crate::style::palette::tailwind_color;
use crate::style::shadow::{parse_box_shadow, parse_text_shadow};
use crate::style::theme::Theme;
use crate::transition::config::{
    EaseFn, TransitionProperty, tw_transition_colors, tw_transition_default, tw_transition_opacity,
    tw_transition_transform,
};

/// What [`applicable`] has after the classes of a skin with an image. The name of the skin follows.
const SKIN_IMAGE: &str = "skin-image-";

/// Do something for the classes that count with the current appearance, without what they depend on:
/// with `dark:bg-black`, there is `bg-black` only in the dark, and `md:flex` needs enough space. For
/// one like `skin-button`, there are those that it stands for.
pub fn applicable(class_str: &str, around: Around, mut apply: impl FnMut(&str)) {
    // Sizes and colors depend on that, too.
    let _within = super::theme::within(around);
    let theme = super::theme::current();
    for class in class_str.split_whitespace() {
        let Some(class) = without_variants(class, &theme, around) else {
            continue;
        };
        let Some(name) = class.strip_prefix("skin-") else {
            apply(&sided(class, around));
            continue;
        };
        for class in theme.skin(name).split_whitespace() {
            // One can't have others in it, so that this has an end.
            let class = without_variants(class, &theme, around);
            if let Some(class) = class.filter(|c| !c.starts_with("skin-")) {
                apply(&sided(class, around));
            }
        }
        // Nobody else can write this, as it would be a skin of that name.
        if theme.image(name).is_some() {
            apply(&format!("{SKIN_IMAGE}{name}"));
        }
    }
}

/// `pl-4` for `ps-4`, or `pr-4` if rows begin at the right, and the same for all others that are about the start and the end
fn sided(class: &str, around: Around) -> Cow<'_, str> {
    const SIDES: [(&str, &str, &str); 14] = [
        ("ps", "pl", "pr"),
        ("pe", "pr", "pl"),
        ("ms", "ml", "mr"),
        ("me", "mr", "ml"),
        ("start", "left", "right"),
        ("end", "right", "left"),
        ("border-s", "border-l", "border-r"),
        ("border-e", "border-r", "border-l"),
        ("rounded-s", "rounded-l", "rounded-r"),
        ("rounded-e", "rounded-r", "rounded-l"),
        ("rounded-ss", "rounded-tl", "rounded-tr"),
        ("rounded-se", "rounded-tr", "rounded-tl"),
        ("rounded-es", "rounded-bl", "rounded-br"),
        ("rounded-ee", "rounded-br", "rounded-bl"),
    ];
    if class == "text-start" || class == "text-end" {
        let is_left = (class == "text-start") != around.is_rtl();
        return if is_left { "text-left" } else { "text-right" }.into();
    }
    let plain = class.strip_prefix('-').unwrap_or(class);
    let sign = &class[..class.len() - plain.len()];
    let is_written = around.writing().is_vertical() && !around.is_turned();
    if let Some(rest) = plain
        .strip_prefix("translate-start-")
        .filter(|_| is_written)
    {
        return format!("{sign}translate-y-{rest}").into();
    }
    if let Some(rest) = plain.strip_prefix("translate-start-") {
        // That is how far from the start, so it goes the other way if it is at the right.
        let sign = if sign.is_empty() == around.is_rtl() {
            "-"
        } else {
            ""
        };
        return format!("{sign}translate-x-{rest}").into();
    }
    if let Some(class) = on_page(sign, plain, around) {
        return class.into();
    }
    for (name, ltr, rtl) in SIDES {
        if let Some(rest) = plain.strip_prefix(name)
            && (rest.is_empty() || rest.starts_with('-'))
        {
            let side = if around.is_rtl() { rtl } else { ltr };
            return format!("{sign}{side}{rest}").into();
        }
    }
    class.into()
}

/// What a class about where lines begin, or where the next one is, stands for on the page: `pt-4` for `ps-4` if lines go from top to
/// bottom, and `pt-4` for `pbs-4` if they don't. `None` if it is about something else, or as in [`sided`].
fn on_page(sign: &str, class: &str, around: Around) -> Option<String> {
    // Along a line (`inline` in CSS), and from line to line (`block`), with the names of Tailwind
    const ALONG: [(&str, &str, [&str; 3]); 8] = [
        ("ps", "pbs", ["pt", "pl", "pr"]),
        ("pe", "pbe", ["pb", "pr", "pl"]),
        ("ms", "mbs", ["mt", "ml", "mr"]),
        ("me", "mbe", ["mb", "mr", "ml"]),
        ("start", "inset-bs", ["top", "left", "right"]),
        ("end", "inset-be", ["bottom", "right", "left"]),
        (
            "border-s",
            "border-bs",
            ["border-t", "border-l", "border-r"],
        ),
        (
            "border-e",
            "border-be",
            ["border-b", "border-r", "border-l"],
        ),
    ];
    const SIZES: [(&str, &str); 6] = [
        ("inline-", "block-"),
        ("min-inline-", "min-block-"),
        ("max-inline-", "max-block-"),
        ("w-", "h-"),
        ("min-w-", "min-h-"),
        ("max-w-", "max-h-"),
    ];
    // The corners are called after the next line first: `rounded-se` is at its start, and at the end of the line.
    const ROUNDED: [(&str, &str, &str); 6] = [
        ("rounded-s", "rounded-t", "rounded-t"),
        ("rounded-e", "rounded-b", "rounded-b"),
        ("rounded-ss", "rounded-tr", "rounded-tl"),
        ("rounded-se", "rounded-br", "rounded-bl"),
        ("rounded-es", "rounded-tl", "rounded-tr"),
        ("rounded-ee", "rounded-bl", "rounded-br"),
    ];
    let writing = around.writing();
    // If everything is turned, that comes after the classes.
    let is_vertical = writing.is_vertical() && !around.is_turned();
    let is_rl = writing == bevy::text::Writing::VerticalRl;
    let after = |name: &str| {
        let rest = class.strip_prefix(name)?;
        (rest.is_empty() || rest.starts_with('-')).then_some(rest)
    };
    for (i, (along, next, [top, left, right])) in ALONG.into_iter().enumerate() {
        if let Some(rest) = after(along).filter(|_| is_vertical) {
            return Some(format!("{sign}{top}{rest}"));
        }
        if let Some(rest) = after(next) {
            let side = match is_vertical {
                true if is_rl => right,
                true => left,
                // The top or the bottom, as for lines that go down
                false => ALONG[i].2[0],
            };
            return Some(format!("{sign}{side}{rest}"));
        }
    }
    for (name, rl, lr) in ROUNDED.into_iter().filter(|_| is_vertical) {
        if let Some(rest) = after(name) {
            return Some(format!("{}{rest}", if is_rl { rl } else { lr }));
        }
    }
    // `inline-flex` is something else.
    for (i, (inline, block)) in SIZES[..3].iter().enumerate() {
        let (wide, high) = SIZES[i + 3];
        for (name, is_wide) in [(inline, !is_vertical), (block, is_vertical)] {
            let rest = class.strip_prefix(name);
            let rest = rest.filter(|r| !matches!(*r, "flex" | "block" | "grid" | "table"));
            if let Some(rest) = rest {
                return Some(format!("{}{rest}", if is_wide { wide } else { high }));
            }
        }
    }
    None
}

/// What is left of a class like `dark:bg-black`, if it counts
fn without_variants<'a>(mut class: &'a str, theme: &Theme, around: Around) -> Option<&'a str> {
    // There can be several.
    while let Some((variant, rest)) = class.split_once(':') {
        let applies = match variant {
            "dark" => !theme.is_light,
            "light" => theme.is_light,
            "multicolor" => theme.is_multicolor(),
            "contrast-more" => theme.has_contrast,
            "motion-reduce" => theme.has_reduced_motion,
            "motion-safe" => !theme.has_reduced_motion,
            "phone" => theme.is_phone,
            "desktop" => !theme.is_phone,
            "rtl" => around.is_rtl(),
            "ltr" => !around.is_rtl(),
            "vertical" => around.writing().is_vertical(),
            "horizontal" => !around.writing().is_vertical(),
            // The same for the language, whether something is turned itself or not
            "vertical-ui" => theme.is_vertical,
            "horizontal-ui" => !theme.is_vertical,
            "gpu" => !theme.drawn.is_software,
            "software" => theme.drawn.is_software,
            "flat" => theme.drawn.is_flat,
            "eink" => theme.drawn.is_eink,
            "few-colors" => theme.is_hard,
            "no-grays" => !theme.has_gray,
            "gray" => theme.drawn.is_gray,
            "mono" => theme.drawn.is_mono,
            _ => match around.applies(variant) {
                Some(applies) => applies,
                None => break,
            },
        };
        if !applies {
            return None;
        }
        class = rest;
    }
    Some(class)
}

/// Apply all Tailwind utility classes in `class_str` to `props`.
pub fn apply_classes(props: &mut ViewFields, class_str: &str) {
    applicable(class_str, props.around, |class| {
        let class = match class.strip_prefix("chrome:") {
            Some(class) if props.safe.is_chrome => class,
            Some(_) => return,
            None => class,
        };
        apply_class(props, class);
    });
    if !props.is_always_round && super::theme::current().is_square() {
        props.border_radius = None;
    }
}

/// Apply Tailwind utility classes relevant to text styling.
///
/// Handles `text-{size}`, `text-{color}`, `text-{align}`, and `font-{weight}` classes.
pub fn apply_text_classes(props: &mut TextProps, class_str: &str) {
    applicable(class_str, props.around, |class| {
        apply_text_class(props, class);
    });
}

/// It isn't `hidden` any more, as in `hidden md:flex`.
fn show(props: &mut ViewFields, display: ByoDisplay) {
    if matches!(props.display, Some(ByoDisplay::None)) {
        props.hidden = false;
    }
    props.display = Some(display);
}

fn apply_text_class(props: &mut TextProps, class: &str) {
    // Text alignment
    match class {
        "text-left" => {
            props.text_align = Some(ByoTextAlign::Left);
            return;
        }
        "writing-horizontal" => {
            props.writing_mode = Some(ByoWritingMode::Horizontal);
            return;
        }
        "writing-vertical-rl" => {
            props.writing_mode = Some(ByoWritingMode::VerticalRl);
            return;
        }
        "writing-vertical-lr" => {
            props.writing_mode = Some(ByoWritingMode::VerticalLr);
            return;
        }
        // Numbers with one or two digits stand upright in vertical text.
        "combine-digits" => {
            props.combine_digits = true;
            return;
        }
        "underline" => props.underline = Some(true),
        "no-underline" => {
            props.underline = Some(false);
            props.line_through = Some(false);
        }
        "line-through" => props.line_through = Some(true),
        "text-shadow" => {
            props.shade = Some(Shade::default());
            return;
        }
        "text-shadow-none" => {
            props.shade = None;
            return;
        }
        "text-center" => {
            props.text_align = Some(ByoTextAlign::Center);
            return;
        }
        "text-right" => {
            props.text_align = Some(ByoTextAlign::Right);
            return;
        }
        // Where one begins to read each paragraph, which is at the right in Arabic or Hebrew. `text-start` is about the view, see
        // `sided`.
        "text-auto" => {
            props.text_align = Some(ByoTextAlign::Start);
            return;
        }
        "text-justify" => {
            props.text_align = Some(ByoTextAlign::Justified);
            return;
        }
        "whitespace-normal" => {
            props.white_space = Some(ByoWhiteSpace::Normal);
            props.is_cut = false;
            return;
        }
        "break-words" => {
            props.white_space = Some(ByoWhiteSpace::BreakWord);
            return;
        }
        "whitespace-nowrap" => {
            props.white_space = Some(ByoWhiteSpace::NoWrap);
            return;
        }
        // On one line, with an ellipsis if there isn't enough space
        "truncate" | "text-ellipsis" => {
            props.white_space = Some(ByoWhiteSpace::NoWrap);
            props.is_cut = true;
            return;
        }
        // Font style classes
        "italic" => {
            props.font_style = Some(ByoFontStyle(crate::font::FontStyleRequest::Italic));
            return;
        }
        "not-italic" => {
            props.font_style = Some(ByoFontStyle(crate::font::FontStyleRequest::Normal));
            return;
        }
        _ => {}
    }

    // Font weight classes: font-thin(100) through font-black(900)
    if let Some(weight) = tw_font_weight(class) {
        props.font_weight = Some(ByoFontWeight(weight));
        return;
    }

    // Font family classes: font-sans, font-serif, font-mono, etc.
    // These store the tailwind class name so FontStore can resolve at reconcile time.
    if tw_font_family(class) {
        props.font_family = Some(class.to_string());
        return;
    }

    // Line height: leading-{name}, or a multiple of the font size
    if let Some(rest) = class.strip_prefix("leading-") {
        let arbitrary = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']'));
        let factor = match rest {
            "none" => Some(1.0),
            "tight" => Some(1.25),
            "snug" => Some(1.375),
            "normal" => Some(1.5),
            "relaxed" => Some(1.625),
            "loose" => Some(2.0),
            _ => arbitrary.and_then(parse_f32),
        };
        props.line_height = factor.or(props.line_height);
        return;
    }

    // The same letters behind it: text-shadow-[1px_1px_0_white], or text-shadow-{color}
    if let Some(rest) = class.strip_prefix("text-shadow-") {
        if let Some(shade) = bracketed(rest).and_then(|s| parse_text_shadow(&s)) {
            props.shade = Some(shade);
        } else if let Some(color) = parse_color_class(rest, props.ink) {
            props.shade.get_or_insert_default().color = color;
        }
        return;
    }

    // Text size: text-{size}
    if let Some(rest) = class.strip_prefix("text-") {
        // Check size names first
        if let Some(size) = super::theme::current().text_size(rest) {
            props.font_size = Some(size);
            return;
        }
        // Arbitrary size: text-[14px]
        let arbitrary = rest.strip_prefix('[').and_then(|r| r.strip_suffix(']'));
        if let Some(Val::Px(size)) = arbitrary.and_then(parse_val) {
            props.font_size = Some(size);
            return;
        }
        // Otherwise try as color: text-{color}-{shade}[/{opacity}]
        if let Some(color) = parse_color_class(rest, props.ink) {
            props.color = Some(ByoColor(color));
        }
    }
}

/// Map Tailwind text size class names to font sizes in px. A theme can have others, see
/// [`Theme::text_size`].
pub fn text_size(name: &str) -> Option<f32> {
    Some(match name {
        "xs" => 12.0,
        "sm" => 14.0,
        "base" => 16.0,
        "lg" => 18.0,
        "xl" => 20.0,
        "2xl" => 24.0,
        "3xl" => 30.0,
        "4xl" => 36.0,
        "5xl" => 48.0,
        "6xl" => 60.0,
        "7xl" => 72.0,
        "8xl" => 96.0,
        "9xl" => 128.0,
        _ => return None,
    })
}

/// Map Tailwind font-weight class to numeric weight.
fn tw_font_weight(class: &str) -> Option<u16> {
    Some(match class {
        "font-thin" => 100,
        "font-extralight" => 200,
        "font-light" => 300,
        "font-normal" => 400,
        "font-medium" => 500,
        "font-semibold" => 600,
        "font-bold" => 700,
        "font-extrabold" => 800,
        "font-black" => 900,
        _ => return None,
    })
}

/// Check whether a class is a Tailwind font-family class.
fn tw_font_family(class: &str) -> bool {
    matches!(
        class,
        "font-sans"
            | "font-serif"
            | "font-mono"
            | "font-cursive"
            | "font-fantasy"
            | "font-system"
            | "font-ui-serif"
            | "font-ui-sans"
            | "font-ui-mono"
            | "font-ui-rounded"
            | "font-code"
            | "font-emoji"
    )
}

/// Convert a Tailwind spacing token to a [`Val`].
///
/// The Tailwind spacing scale maps a number `n` to `n * 4.0` px. Fractions,
/// `full`, `px` and arbitrary values in brackets (e.g. `[100px]`, `[50%]`) are also
/// supported.
///
/// Returns `None` if the token is not a recognized spacing value.
pub fn spacing_scale(s: &str) -> Option<Val> {
    // Arbitrary value: [...]
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return parse_val(inner);
    }

    match s {
        "px" => return Some(Val::Px(1.0)),
        "full" => return Some(Val::Percent(100.0)),
        _ => {}
    }
    if s.bytes().all(|b| b.is_ascii_digit() || b == b'.')
        && let Some(n) = parse_f32(s)
    {
        return Some(Val::Px(n * 4.0));
    }

    // Fractions
    if let Some(pct) = parse_fraction(s) {
        return Some(Val::Percent(pct));
    }

    super::theme::current().padding(s).map(Val::Px)
}

/// Negate a `Val`'s inner value by a sign multiplier.
pub(super) fn negate_val(val: Val, sign: f32) -> Val {
    if sign >= 0.0 {
        return val;
    }
    match val {
        Val::Px(v) => Val::Px(v * sign),
        Val::Percent(v) => Val::Percent(v * sign),
        Val::Vw(v) => Val::Vw(v * sign),
        Val::Vh(v) => Val::Vh(v * sign),
        Val::VMin(v) => Val::VMin(v * sign),
        Val::VMax(v) => Val::VMax(v * sign),
        other => other,
    }
}

// ---------------------------------------------------------------------------
// Sizing scale — extends spacing with named values
// ---------------------------------------------------------------------------

/// Extended sizing scale used by `w-`, `h-`, `min-w-`, etc.
/// Adds `auto`, `screen` and sizes by content on top of spacing_scale.
fn sizing_scale(s: &str, is_height: bool) -> Option<Val> {
    match s {
        // Bevy has no sizes by content, but that is usually what `auto` is.
        "auto" | "min" | "max" | "fit" | "none" => Some(Val::Auto),
        "screen" if is_height => Some(Val::Vh(100.0)),
        "screen" => Some(Val::Vw(100.0)),
        "svw" | "lvw" | "dvw" => Some(Val::Vw(100.0)),
        "svh" | "lvh" | "dvh" => Some(Val::Vh(100.0)),
        _ => (super::theme::current().size(s).map(Val::Px))
            .or_else(|| spacing_scale(s))
            .or_else(|| container_size(s).filter(|_| !is_height)),
    }
}

/// Around by name, e.g. for `max-w-md`.
fn container_size(s: &str) -> Option<Val> {
    Some(Val::Px(match s {
        "3xs" => 256.0,
        "2xs" => 288.0,
        "xs" => 320.0,
        "sm" => 384.0,
        "md" => 448.0,
        "lg" => 512.0,
        "xl" => 576.0,
        "2xl" => 672.0,
        "3xl" => 768.0,
        "4xl" => 896.0,
        "5xl" => 1024.0,
        "6xl" => 1152.0,
        "7xl" => 1280.0,
        _ => return None,
    }))
}

/// Spacing for margins and offsets, which can be `auto`, or negative if the class
/// starts with a `-`.
fn signed_spacing(s: &str, sign: f32) -> Option<Val> {
    match s {
        "auto" if sign > 0.0 => Some(Val::Auto),
        _ => spacing_scale(s).map(|v| negate_val(v, sign)),
    }
}

/// Parse a fraction like `1/2`, `2/3`, `3/4` into a percentage.
fn parse_fraction(s: &str) -> Option<f32> {
    let (num, den) = s.split_once('/')?;
    let n: f32 = parse_f32(num)?;
    let d: f32 = parse_f32(den)?;
    if d == 0.0 {
        return None;
    }
    Some((n / d * 1000.0).round() / 10.0)
}

// ---------------------------------------------------------------------------
// Color parsing helpers
// ---------------------------------------------------------------------------

/// Parse a color class value, handling Tailwind palette colors, special names,
/// arbitrary values, and opacity modifiers.
///
/// Patterns:
/// - `transparent` / `black` / `white`
/// - `[#hex]` or `[rgb(...)]`
/// - `{color}-{shade}` or `{color}-{shade}/{opacity}`
///
/// The color of a class like `bg-…`. `ink` is what `fg` is there, see `ink.rs`.
fn parse_color_class(value: &str, ink: Option<Color>) -> Option<Color> {
    // Check for opacity modifier first: value/opacity
    let (base, opacity) = if let Some((b, op)) = value.rsplit_once('/') {
        let alpha: f32 = parse_f32(op)?;
        (b, Some(alpha / 100.0))
    } else {
        (value, None)
    };

    if let Some(color) = ink.and_then(|ink| super::ink::shade(base, ink)) {
        let much = opacity.map_or(1.0, |o: f32| o.clamp(0.0, 1.0));
        return Some(color.with_alpha(color.alpha() * much));
    }

    // Resolve the base color
    let mut color = match base {
        "transparent" => Color::NONE,
        "black" => Color::srgba_u8(0, 0, 0, 255),
        "white" => Color::srgba_u8(255, 255, 255, 255),
        "inherit" | "current" => return None,
        _ if let Some(color) = super::theme::current().color(base) => color,
        _ => {
            // Arbitrary: [#hex] or [rgb(...)]
            if let Some(inner) = base.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
                parse_color(inner)?
            } else {
                // Split into color name and shade
                let (color_name, shade_str) = base.rsplit_once('-')?;
                let shade: u16 = shade_str.parse().ok()?;
                tailwind_color(color_name, shade)?
            }
        }
    };

    // Apply opacity modifier
    if let Some(alpha) = opacity {
        let srgba = color.to_srgba();
        color = Color::srgba(srgba.red, srgba.green, srgba.blue, alpha.clamp(0.0, 1.0));
    }

    Some(color)
}

/// A color as in CSS, or one of those that classes can have, such as `edge-dark` or `zinc-500/50`
pub(super) fn any_color(value: &str) -> Option<Color> {
    parse_color(value).or_else(|| parse_color_class(value, None))
}

/// The same where `fg` may be another one, see `ink.rs`
pub(super) fn color_in(value: &str, ink: Option<Color>) -> Option<Color> {
    parse_color(value).or_else(|| parse_color_class(value, ink))
}

// ---------------------------------------------------------------------------
// Border radius sizes
// ---------------------------------------------------------------------------

fn rounded_size(suffix: &str) -> Option<Val> {
    Some(match suffix {
        "" | "DEFAULT" => Val::Px(4.0),
        "none" => Val::Px(0.0),
        "sm" => Val::Px(2.0),
        "md" => Val::Px(6.0),
        "lg" => Val::Px(8.0),
        "xl" => Val::Px(12.0),
        "2xl" => Val::Px(16.0),
        "3xl" => Val::Px(24.0),
        "full" => Val::Px(9999.0),
        _ if !suffix.starts_with('[') => Val::Px(super::theme::current().corner(suffix)?),
        _ => return parse_val(suffix.strip_prefix('[')?.strip_suffix(']')?),
    })
}

// ---------------------------------------------------------------------------
// Directional rect helpers
// ---------------------------------------------------------------------------

/// Ensure `opt` contains a `ByoRect` and return a mutable reference to the
/// inner `UiRect`.
fn ensure_rect(opt: &mut Option<ByoRect>) -> &mut UiRect {
    &mut opt.get_or_insert_with(|| ByoRect(UiRect::DEFAULT)).0
}

// ---------------------------------------------------------------------------
// Main class application
// ---------------------------------------------------------------------------

fn apply_class(props: &mut ViewFields, class: &str) {
    let ink = props.ink;
    if super::safe::apply_class(props, class) {
        return;
    }
    if let Some(name) = class.strip_prefix(SKIN_IMAGE) {
        super::images::replace_background(props, name);
        return;
    }
    if class == "bg-none" {
        // Also the image of a skin, such as for a state without one
        props.skin_image = None;
    }
    // ── Exact matches ─────────────────────────────────────────────────
    match class {
        // Display
        "flex" => {
            show(props, ByoDisplay::Flex);
            return;
        }
        "block" => {
            show(props, ByoDisplay::Block);
            return;
        }
        "grid" => {
            show(props, ByoDisplay::Grid);
            return;
        }
        "hidden" => {
            props.hidden = true;
            props.display = Some(ByoDisplay::None);
            return;
        }
        "invisible" => {
            props.hidden = true;
            return;
        }
        "inline-flex" => {
            props.display = Some(ByoDisplay::Flex);
            return;
        }

        // Position
        "relative" | "static" => {
            props.position = Some(ByoPositionType::Relative);
            return;
        }
        "absolute" | "fixed" => {
            props.position = Some(ByoPositionType::Absolute);
            return;
        }

        // Flex direction
        "flex-row" => {
            props.flex_direction = Some(ByoFlexDirection::Row);
            return;
        }
        "flex-col" => {
            props.flex_direction = Some(ByoFlexDirection::Column);
            return;
        }
        "flex-row-reverse" => {
            props.flex_direction = Some(ByoFlexDirection::RowReverse);
            return;
        }
        "flex-col-reverse" => {
            props.flex_direction = Some(ByoFlexDirection::ColumnReverse);
            return;
        }

        // Flex wrap
        "flex-wrap" => {
            props.flex_wrap = Some(ByoFlexWrap::Wrap);
            return;
        }
        "flex-nowrap" => {
            props.flex_wrap = Some(ByoFlexWrap::NoWrap);
            return;
        }
        "flex-wrap-reverse" => {
            props.flex_wrap = Some(ByoFlexWrap::WrapReverse);
            return;
        }

        // Align items
        "items-start" => {
            props.align_items = Some(ByoAlignItems::Start);
            return;
        }
        "items-end" => {
            props.align_items = Some(ByoAlignItems::End);
            return;
        }
        "items-center" => {
            props.align_items = Some(ByoAlignItems::Center);
            return;
        }
        "items-baseline" => {
            props.align_items = Some(ByoAlignItems::Baseline);
            return;
        }
        "items-stretch" => {
            props.align_items = Some(ByoAlignItems::Stretch);
            return;
        }

        // Justify content
        "justify-start" => {
            props.justify_content = Some(ByoJustifyContent::Start);
            return;
        }
        "justify-end" => {
            props.justify_content = Some(ByoJustifyContent::End);
            return;
        }
        "justify-center" => {
            props.justify_content = Some(ByoJustifyContent::Center);
            return;
        }
        "justify-between" => {
            props.justify_content = Some(ByoJustifyContent::SpaceBetween);
            return;
        }
        "justify-around" => {
            props.justify_content = Some(ByoJustifyContent::SpaceAround);
            return;
        }
        "justify-evenly" => {
            props.justify_content = Some(ByoJustifyContent::SpaceEvenly);
            return;
        }
        "justify-stretch" => {
            props.justify_content = Some(ByoJustifyContent::Stretch);
            return;
        }

        // Align self
        "self-auto" => {
            props.align_self = Some(ByoAlignSelf::Auto);
            return;
        }
        "self-start" => {
            props.align_self = Some(ByoAlignSelf::Start);
            return;
        }
        "self-end" => {
            props.align_self = Some(ByoAlignSelf::End);
            return;
        }
        "self-center" => {
            props.align_self = Some(ByoAlignSelf::Center);
            return;
        }
        "self-baseline" => {
            props.align_self = Some(ByoAlignSelf::Baseline);
            return;
        }
        "self-stretch" => {
            props.align_self = Some(ByoAlignSelf::Stretch);
            return;
        }

        // Flex grow/shrink
        "grow" | "flex-grow" => {
            props.flex_grow = Some(1.0);
            return;
        }
        "grow-0" | "flex-grow-0" => {
            props.flex_grow = Some(0.0);
            return;
        }
        "shrink" | "flex-shrink" => {
            props.flex_shrink = Some(1.0);
            return;
        }
        "shrink-0" | "flex-shrink-0" => {
            props.flex_shrink = Some(0.0);
            return;
        }

        // Flex shorthands
        "flex-1" => {
            props.flex_grow = Some(1.0);
            props.flex_shrink = Some(1.0);
            props.flex_basis = Some(ByoVal(Val::Px(0.0)));
            return;
        }
        "flex-auto" => {
            props.flex_grow = Some(1.0);
            props.flex_shrink = Some(1.0);
            props.flex_basis = Some(ByoVal(Val::Auto));
            return;
        }
        "flex-initial" => {
            props.flex_grow = Some(0.0);
            props.flex_shrink = Some(1.0);
            props.flex_basis = Some(ByoVal(Val::Auto));
            return;
        }
        "flex-none" => {
            props.flex_grow = Some(0.0);
            props.flex_shrink = Some(0.0);
            props.flex_basis = Some(ByoVal(Val::Auto));
            return;
        }

        // Overflow
        "overflow-hidden" => {
            props.overflow = Some(ByoOverflow::Hidden);
            return;
        }
        "overflow-visible" => {
            props.overflow = Some(ByoOverflow::Visible);
            return;
        }
        "overflow-scroll" | "overflow-auto" => {
            props.overflow = Some(ByoOverflow::Scroll);
            return;
        }
        "overflow-clip" => {
            props.overflow = Some(ByoOverflow::Clip);
            return;
        }

        // Per-axis overflow
        "overflow-x-hidden" => {
            props.overflow_x = Some(ByoOverflow::Hidden);
            return;
        }
        "overflow-x-visible" => {
            props.overflow_x = Some(ByoOverflow::Visible);
            return;
        }
        "overflow-x-scroll" | "overflow-x-auto" => {
            props.overflow_x = Some(ByoOverflow::Scroll);
            return;
        }
        "overflow-x-clip" => {
            props.overflow_x = Some(ByoOverflow::Clip);
            return;
        }
        "overflow-y-hidden" => {
            props.overflow_y = Some(ByoOverflow::Hidden);
            return;
        }
        "overflow-y-visible" => {
            props.overflow_y = Some(ByoOverflow::Visible);
            return;
        }
        "overflow-y-scroll" | "overflow-y-auto" => {
            props.overflow_y = Some(ByoOverflow::Scroll);
            return;
        }
        "overflow-y-clip" => {
            props.overflow_y = Some(ByoOverflow::Clip);
            return;
        }

        // Pointer events
        "pointer-events-none" => {
            props.pointer_events = Some(ByoPointerEvents::None);
            return;
        }
        "pointer-events-auto" => {
            props.pointer_events = Some(ByoPointerEvents::Auto);
            return;
        }
        _ if class.starts_with("cursor-") => {
            props.cursor = class.strip_prefix("cursor-").map(str::to_owned);
            return;
        }

        // Border (bare) — 1px all sides
        "border" => {
            props.border_width = Some(ByoRect(UiRect::all(Val::Px(1.0))));
            return;
        }

        // Rounded (bare) — 4px
        "rounded" => {
            props.border_radius = Some(BorderRadius::all(Val::Px(4.0)).into());
            return;
        }

        // Also if all else is square
        "rounded-always" => {
            props.is_always_round = true;
            return;
        }

        // Box shadow presets (Tailwind v3)
        "shadow-sm" => {
            props.tw_box_shadow = Some(vec![ByoShadow {
                x_offset: Val::Px(0.0),
                y_offset: Val::Px(1.0),
                blur_radius: Val::Px(2.0),
                spread_radius: Val::Px(0.0),
                color: Color::srgba(0.0, 0.0, 0.0, 0.05),
                inset: false,
            }]);
            return;
        }
        "shadow" => {
            props.tw_box_shadow = Some(vec![
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(1.0),
                    blur_radius: Val::Px(3.0),
                    spread_radius: Val::Px(0.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(1.0),
                    blur_radius: Val::Px(2.0),
                    spread_radius: Val::Px(-1.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
            ]);
            return;
        }
        "shadow-md" => {
            props.tw_box_shadow = Some(vec![
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(4.0),
                    blur_radius: Val::Px(6.0),
                    spread_radius: Val::Px(-1.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(2.0),
                    blur_radius: Val::Px(4.0),
                    spread_radius: Val::Px(-2.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
            ]);
            return;
        }
        "shadow-lg" => {
            props.tw_box_shadow = Some(vec![
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(10.0),
                    blur_radius: Val::Px(15.0),
                    spread_radius: Val::Px(-3.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(4.0),
                    blur_radius: Val::Px(6.0),
                    spread_radius: Val::Px(-4.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
            ]);
            return;
        }
        "shadow-xl" => {
            props.tw_box_shadow = Some(vec![
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(20.0),
                    blur_radius: Val::Px(25.0),
                    spread_radius: Val::Px(-5.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
                ByoShadow {
                    x_offset: Val::Px(0.0),
                    y_offset: Val::Px(8.0),
                    blur_radius: Val::Px(10.0),
                    spread_radius: Val::Px(-6.0),
                    color: Color::srgba(0.0, 0.0, 0.0, 0.1),
                    inset: false,
                },
            ]);
            return;
        }
        "shadow-2xl" => {
            props.tw_box_shadow = Some(vec![ByoShadow {
                x_offset: Val::Px(0.0),
                y_offset: Val::Px(25.0),
                blur_radius: Val::Px(50.0),
                spread_radius: Val::Px(-12.0),
                color: Color::srgba(0.0, 0.0, 0.0, 0.25),
                inset: false,
            }]);
            return;
        }
        "shadow-inner" => {
            props.tw_box_shadow = Some(vec![ByoShadow {
                x_offset: Val::Px(0.0),
                y_offset: Val::Px(2.0),
                blur_radius: Val::Px(4.0),
                spread_radius: Val::Px(0.0),
                color: Color::srgba(0.0, 0.0, 0.0, 0.05),
                inset: true,
            }]);
            return;
        }
        "shadow-none" => {
            props.tw_box_shadow = Some(Vec::new());
            return;
        }

        _ => {}
    }

    // ── Prefix-based matches ──────────────────────────────────────────

    // Width: w-{value}
    if let Some(rest) = class.strip_prefix("w-") {
        if let Some(val) = sizing_scale(rest, false) {
            props.width = Some(ByoVal(val));
        }
        return;
    }

    // Height: h-{value}
    if let Some(rest) = class.strip_prefix("h-") {
        if let Some(val) = sizing_scale(rest, true) {
            props.height = Some(ByoVal(val));
        }
        return;
    }

    // Min-width: min-w-{value}
    if let Some(rest) = class.strip_prefix("min-w-") {
        if let Some(val) = sizing_scale(rest, false) {
            props.min_width = Some(ByoVal(val));
        }
        return;
    }

    // Max-width: max-w-{value}
    if let Some(rest) = class.strip_prefix("max-w-") {
        if let Some(val) = sizing_scale(rest, false) {
            props.max_width = Some(ByoVal(val));
        }
        return;
    }

    // Min-height: min-h-{value}
    if let Some(rest) = class.strip_prefix("min-h-") {
        if let Some(val) = sizing_scale(rest, true) {
            props.min_height = Some(ByoVal(val));
        }
        return;
    }

    // Max-height: max-h-{value}
    if let Some(rest) = class.strip_prefix("max-h-") {
        if let Some(val) = sizing_scale(rest, true) {
            props.max_height = Some(ByoVal(val));
        }
        return;
    }

    // Gap: gap-x-{n}, gap-y-{n}, gap-{n}
    if let Some(rest) = class.strip_prefix("gap-") {
        if let Some(rest2) = rest.strip_prefix("x-") {
            if let Some(val) = spacing_scale(rest2) {
                props.column_gap = Some(ByoVal(val));
            }
        } else if let Some(rest2) = rest.strip_prefix("y-") {
            if let Some(val) = spacing_scale(rest2) {
                props.row_gap = Some(ByoVal(val));
            }
        } else if let Some(val) = spacing_scale(rest) {
            props.gap = Some(ByoVal(val));
        }
        return;
    }

    // Padding: px-, py-, pt-, pr-, pb-, pl-, p-
    if let Some(rest) = class.strip_prefix("px-") {
        if let Some(val) = spacing_scale(rest) {
            let rect = ensure_rect(&mut props.padding);
            rect.left = val;
            rect.right = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("py-") {
        if let Some(val) = spacing_scale(rest) {
            let rect = ensure_rect(&mut props.padding);
            rect.top = val;
            rect.bottom = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("pt-") {
        if let Some(val) = spacing_scale(rest) {
            ensure_rect(&mut props.padding).top = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("pr-") {
        if let Some(val) = spacing_scale(rest) {
            ensure_rect(&mut props.padding).right = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("pb-") {
        if let Some(val) = spacing_scale(rest) {
            ensure_rect(&mut props.padding).bottom = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("pl-") {
        if let Some(val) = spacing_scale(rest) {
            ensure_rect(&mut props.padding).left = val;
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("p-") {
        if let Some(val) = spacing_scale(rest) {
            props.padding = Some(ByoRect(UiRect::all(val)));
        }
        return;
    }

    // Margins and offsets, which can start with a `-`
    let (name, sign) = match class.strip_prefix('-') {
        Some(rest) => (rest, -1.0),
        None => (class, 1.0),
    };
    if apply_position_class(props, name, sign) {
        return;
    }

    // Both sizes: size-{value}
    if let Some(rest) = class.strip_prefix("size-") {
        if let Some(val) = sizing_scale(rest, false) {
            props.width = Some(ByoVal(val));
            props.height = Some(ByoVal(val));
        }
        return;
    }

    // Flex basis: basis-{value}
    if let Some(rest) = class.strip_prefix("basis-") {
        if let Some(val) = sizing_scale(rest, false) {
            props.flex_basis = Some(ByoVal(val));
        }
        return;
    }

    // What is seen through a view
    if let Some(rest) = class.strip_prefix("backdrop-saturate-") {
        props.backdrop_saturate = arbitrary_or(rest, |v| Some(v.parse::<f32>().ok()? / 100.0));
        return;
    }
    if let "backdrop-invert" | "backdrop-invert-0" = class {
        props.backdrop_invert = Some(class == "backdrop-invert");
        return;
    }
    if let Some(rest) = class.strip_prefix("backdrop-blur") {
        let named = |v: &str| {
            Some(match v {
                "-none" => 0.0,
                "-xs" => 4.0,
                "" | "-sm" => 8.0,
                "-md" => 12.0,
                "-lg" => 16.0,
                "-xl" => 24.0,
                "-2xl" => 40.0,
                "-3xl" => 64.0,
                _ => return None,
            })
        };
        let value = rest.strip_prefix('-').unwrap_or(rest);
        let blur = arbitrary(value).or_else(|| named(rest));
        props.backdrop_blur = blur.or(props.backdrop_blur);
        return;
    }
    if let Some(rest) = class.strip_prefix("refraction-") {
        props.refraction = arbitrary_or(rest, |v| v.parse().ok());
        return;
    }
    let (sign, name) = match class.strip_prefix('-') {
        Some(name) => (-1.0, name),
        None => (1.0, class),
    };
    if let Some(rest) = name.strip_prefix("relief-") {
        let height = arbitrary_or(rest, |v| v.parse::<f32>().ok());
        props.relief = height.map(|h| h * sign).or(props.relief);
        return;
    }
    if let Some(rest) = class.strip_prefix("mirror-") {
        let percent = rest.parse::<f32>().ok().filter(|p| p.is_finite());
        props.mirror = percent.map(|p| p / 100.0).or(props.mirror);
        return;
    }
    if let Some(rest) = class.strip_prefix("bubble") {
        let percent = match rest {
            "" => Some(100.0),
            _ => rest.strip_prefix('-').and_then(|r| r.parse::<f32>().ok()),
        };
        let percent = percent.filter(|p| p.is_finite());
        props.bubble = percent.map(|p| p / 100.0).or(props.bubble);
        return;
    }
    if let Some(rest) = class.strip_prefix("cross-") {
        let percent = rest.parse::<f32>().ok().filter(|p| p.is_finite());
        props.cross = percent.map(|p| p / 100.0).or(props.cross);
        return;
    }
    if let Some(rest) = class.strip_prefix("film-") {
        let percent = rest.parse::<f32>().ok().filter(|p| p.is_finite());
        props.film = percent.map(|p| p / 100.0).or(props.film);
        return;
    }
    if let Some(rest) = class.strip_prefix("ripple") {
        let percent = match rest {
            "" => Some(100.0),
            _ => rest.strip_prefix('-').and_then(|r| r.parse::<f32>().ok()),
        };
        let percent = percent.filter(|p| p.is_finite());
        props.ripple = percent.map(|p| p / 100.0).or(props.ripple);
        return;
    }
    if let Some(rest) = class.strip_prefix("glass-tint-") {
        let color = parse_color_class(rest, ink).map(ByoColor);
        props.glass_tint = color.or(props.glass_tint.take());
        return;
    }
    if let Some(rest) = class.strip_prefix("glass-shadow-") {
        props.glass_shadow = arbitrary_or(rest, |v| v.parse().ok()).or(props.glass_shadow);
        return;
    }
    if let Some(rest) = class.strip_prefix("glass") {
        let percent = |v: &str| v.parse::<f32>().ok().filter(|p| p.is_finite());
        if let Some(lines) = rest.strip_prefix("-lines-") {
            props.glass_lines = percent(lines).map(|p| p / 100.0).or(props.glass_lines);
            return;
        }
        let strength = match rest {
            "" => Some(100.0),
            _ => rest.strip_prefix('-').and_then(percent),
        };
        props.glass = strength.map(|p| p / 100.0).or(props.glass);
        return;
    }
    if let Some(rest) = class.strip_prefix("emerge-") {
        let percent = rest.parse::<f32>().ok().filter(|p| p.is_finite());
        props.emerge = percent.map(|p| p / 100.0).or(props.emerge);
        return;
    }
    if let Some(rest) = class.strip_prefix("curl-") {
        let percent = rest.parse::<f32>().ok().filter(|p| p.is_finite());
        props.curl = percent.map(|p| p / 100.0).or(props.curl);
        return;
    }
    if let Some(rest) = class.strip_prefix("bevel-") {
        props.bevel = arbitrary_or(rest, |v| v.parse().ok());
        return;
    }

    // Opacity: opacity-{0..100}
    if let Some(rest) = class.strip_prefix("opacity-") {
        if let Ok(n) = rest.parse::<u32>() {
            props.opacity = Some(n as f32 / 100.0);
        }
        return;
    }

    // Border radius: rounded-{side or corner}-{size} and rounded-{size}
    if let Some(rest) = class.strip_prefix("rounded-") {
        let (corners, size) = rest.split_once('-').unwrap_or((rest, ""));
        // Top left, top right, bottom right, bottom left
        let (which, size) = match corners {
            "tl" => ([true, false, false, false], size),
            "tr" => ([false, true, false, false], size),
            "br" => ([false, false, true, false], size),
            "bl" => ([false, false, false, true], size),
            "t" => ([true, true, false, false], size),
            "r" => ([false, true, true, false], size),
            "b" => ([false, false, true, true], size),
            "l" => ([true, false, false, true], size),
            _ => ([true; 4], rest),
        };
        // The rest is how round it is at least.
        let (size, is_concentric) = match size.strip_prefix("concentric") {
            Some("") => ("none", true),
            Some(min) => (min.strip_prefix('-').unwrap_or(min), true),
            None => (size, false),
        };
        if let Some(val) = rounded_size(size) {
            let rounding = props.border_radius.get_or_insert_default();
            let radius = &mut rounding.radius;
            let corners = [
                &mut radius.top_left,
                &mut radius.top_right,
                &mut radius.bottom_right,
                &mut radius.bottom_left,
            ];
            let corners = corners.into_iter().zip(&mut rounding.concentric);
            for ((corner, concentric), _) in corners.zip(which).filter(|(_, w)| *w) {
                *corner = val.into();
                *concentric = is_concentric;
            }
        }
        return;
    }

    // Border width: border-{side}, border-{side}-{n}, border-{n}
    // and border-{color}-{shade}[/{opacity}]
    if let Some(rest) = class.strip_prefix("border-") {
        let width = |s: &str| match s.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            Some(inner) => parse_val(inner),
            None => parse_f32(s).map(Val::Px),
        };
        let (side, size) = rest.split_once('-').unwrap_or((rest, "1"));
        // Top, right, bottom, left
        let (which, size) = match side {
            "t" => ([true, false, false, false], size),
            "r" => ([false, true, false, false], size),
            "b" => ([false, false, true, false], size),
            "l" => ([false, false, false, true], size),
            "x" => ([false, true, false, true], size),
            "y" => ([true, false, true, false], size),
            _ => ([true; 4], rest),
        };
        if let Some(val) = width(size) {
            let border = ensure_rect(&mut props.border_width);
            let sides = [
                &mut border.top,
                &mut border.right,
                &mut border.bottom,
                &mut border.left,
            ];
            for (side, _) in sides.into_iter().zip(which).filter(|(_, w)| *w) {
                *side = val;
            }
        } else if let Some(color) = parse_color_class(rest, ink) {
            props.border_color = Some(ByoColor(color));
            props.tw_border_sides = [None; 4];
        } else if let Some(color) = parse_color_class(size, ink) {
            for (side, _) in props
                .tw_border_sides
                .iter_mut()
                .zip(which)
                .filter(|(_, w)| *w)
            {
                *side = Some(color);
            }
        }
        return;
    }

    // Light that spreads from what is bright: bloom-[8px_15%], bloom-none
    if let Some(rest) = class.strip_prefix("bloom-") {
        props.bloom = match rest {
            "none" => None,
            _ => bracketed(rest).or(props.bloom.take()),
        };
        return;
    }

    // Of what is drawn in it, whatever shape that has: drop-shadow-[1px_1px_0_white]
    if let Some(rest) = class.strip_prefix("drop-shadow-") {
        let none = (rest == "none").then(|| rest.to_owned());
        props.drop_shadow = none
            .or_else(|| bracketed(rest))
            .or(props.drop_shadow.take());
        return;
    }

    // Shadow color: shadow-{color}-{shade}[/{opacity}]
    // Must come before bg- to avoid prefix conflicts, and after shadow exact matches
    if let Some(rest) = class.strip_prefix("shadow-") {
        // Already handled exact matches (sm/md/lg/xl/2xl/inner/none) above.
        // Arbitrary: shadow-[2px_2px_0_black]
        if let Some(shadows) = bracketed(rest).map(|s| parse_box_shadow(&s))
            && !shadows.is_empty()
        {
            props.tw_box_shadow = Some(shadows);
            return;
        }
        // If we get here, try as color.
        if let Some(color) = parse_color_class(rest, ink) {
            props.tw_shadow_color = Some(color);
        }
        return;
    }

    // A line around it: ring, ring-2, ring-accent
    if class == "ring" {
        props.tw_ring = Some(1.0);
        return;
    }
    if let Some(rest) = class.strip_prefix("ring-") {
        let width = arbitrary(rest).or_else(|| rest.parse().ok());
        if let Some(width) = width.filter(|w: &f32| w.is_finite()) {
            props.tw_ring = Some(width.clamp(0.0, 100.0));
        } else if let Some(color) = parse_color_class(rest, ink) {
            props.tw_ring_color = Some(color);
        }
        return;
    }

    // Gradients: bg-linear-to-b from-{value} via-{value} to-{value}
    for (prefix, stop) in [
        ("from-", &mut props.tw_gradient.from),
        ("via-", &mut props.tw_gradient.via),
        ("to-", &mut props.tw_gradient.to),
    ] {
        let Some(rest) = class.strip_prefix(prefix) else {
            continue;
        };
        if let Some(at) = rest.strip_suffix('%') {
            stop.at = parse_f32(at).or(stop.at);
        } else {
            stop.color = parse_color_class(rest, ink).or(stop.color);
        }
        return;
    }

    // What spreads from where it is pressed: splash, splash-white/25, splash-none
    if let Some(rest) = class.strip_prefix("splash") {
        let color = match rest {
            "" => "fg/12",
            "-none" => "transparent",
            _ => rest.strip_prefix('-').unwrap_or_default(),
        };
        props.splash = parse_color_class(color, ink).or(props.splash);
        return;
    }

    // Hard edges: edge-raised, edge-[#fff_#000,edge-lighter_edge-dark]
    if let Some(rest) = class.strip_prefix("edge-") {
        // The others may change while something has the focus, so this one doesn't replace them.
        if rest == "dotted" {
            props.has_dotted_edge = true;
            return;
        }
        props.has_dotted_edge &= rest != "none";
        let named = crate::style::edges::named(rest).map(str::to_owned);
        props.edges = named.or_else(|| bracketed(rest)).or(props.edges.take());
        return;
    }

    // What something is made of: matter-[clay_rough_3px,#c49a6c_#a87c50], matter-none
    if let Some(rest) = class.strip_prefix("matter-") {
        props.matter = match rest {
            "none" => None,
            _ => bracketed(rest).or(props.matter.take()),
        };
        return;
    }

    // Background color: bg-{value}
    if class == "bg-below-bar" {
        props.is_below_bar = true;
        return;
    }
    if let Some(rest) = class.strip_prefix("bg-") {
        if rest == "anchored" {
            props.is_anchored = true;
            return;
        }
        if props.tw_gradient.shape(rest) {
            props.background_gradient = None;
            return;
        }
        // Arbitrary: bg-[repeating-linear-gradient(to_bottom,white_0_1px,#0000_1px_2px)]
        if let Some(gradient) = bracketed(rest).filter(|g| g.contains("-gradient(")) {
            props.background_gradient = Some(gradient);
            return;
        }
        if let Some(color) = parse_color_class(rest, ink) {
            props.background_color = Some(ByoColor(color));
        }
        return;
    }

    // Transition classes
    apply_transition_class(
        class,
        &mut props.tw_transition_property,
        &mut props.tw_transition_duration,
        &mut props.tw_transition_easing,
        &mut props.tw_transition_delay,
    );

    // 2D transforms on views
    apply_2d_transform_class(
        class,
        &mut props.translate_x,
        &mut props.translate_y,
        &mut props.rotate,
        &mut props.scale,
        &mut props.scale_x,
        &mut props.scale_y,
    );

    // Unknown classes — silently ignored
}

/// Parse classes for margins, offsets and `order`. Returns whether it is one.
fn apply_position_class(props: &mut ViewFields, class: &str, sign: f32) -> bool {
    let Some((name, value)) = class.split_once('-') else {
        return false;
    };
    // inset-x-4 and inset-y-4
    let (name, value) = match (name, value.split_once('-')) {
        ("inset", Some((axis @ ("x" | "y"), value))) => (axis, value),
        _ => (name, value),
    };
    if name == "order" {
        props.order = parse_order(value, sign).or(props.order.take());
        return true;
    }
    let offset = signed_spacing(value, sign);

    // Top, right, bottom, left
    let margins = match name {
        "m" => [true; 4],
        "mx" => [false, true, false, true],
        "my" => [true, false, true, false],
        "mt" => [true, false, false, false],
        "mr" => [false, true, false, false],
        "mb" => [false, false, true, false],
        "ml" => [false, false, false, true],
        _ => [false; 4],
    };
    let offsets = match name {
        "inset" => [true; 4],
        "x" if class.starts_with("inset") => [false, true, false, true],
        "y" if class.starts_with("inset") => [true, false, true, false],
        "top" => [true, false, false, false],
        "right" => [false, true, false, false],
        "bottom" => [false, false, true, false],
        "left" => [false, false, false, true],
        _ => [false; 4],
    };
    if margins != [false; 4] {
        if let Some(val) = offset {
            let margin = ensure_rect(&mut props.margin);
            let sides = [
                &mut margin.top,
                &mut margin.right,
                &mut margin.bottom,
                &mut margin.left,
            ];
            for (side, _) in sides.into_iter().zip(margins).filter(|(_, w)| *w) {
                *side = val;
            }
        }
        return true;
    }
    if offsets != [false; 4] {
        if let Some(val) = offset {
            let sides = [
                &mut props.top,
                &mut props.right,
                &mut props.bottom,
                &mut props.left,
            ];
            for (side, _) in sides.into_iter().zip(offsets).filter(|(_, w)| *w) {
                *side = Some(ByoVal(val));
            }
        }
        return true;
    }
    false
}

/// The value of an `order-{value}` class.
fn parse_order(value: &str, sign: f32) -> Option<i32> {
    match value {
        "first" => Some(-9999),
        "last" => Some(9999),
        "none" => Some(0),
        _ => {
            let value = value
                .strip_prefix('[')
                .and_then(|v| v.strip_suffix(']'))
                .unwrap_or(value);
            let n = value.parse::<i32>().ok()?;
            Some(if sign < 0.0 { n.saturating_neg() } else { n })
        }
    }
}

/// The order that classes give an object among its siblings.
pub fn class_order(class: &str) -> Option<i32> {
    let mut order = None;
    for class in class.split_whitespace() {
        let (class, sign) = match class.strip_prefix('-') {
            Some(rest) => (rest, -1.0),
            None => (class, 1.0),
        };
        if let Some(value) = class.strip_prefix("order-") {
            order = parse_order(value, sign).or(order);
        }
    }
    order
}

// ---------------------------------------------------------------------------
// Transform class parsing (shared 2D helper)
// ---------------------------------------------------------------------------

/// Parse 2D transform classes: translate-x/y, rotate, scale, scale-x/y.
/// Used by both view `apply_classes()` and `apply_transform_classes()`.
fn apply_2d_transform_class(
    class: &str,
    translate_x: &mut Option<ByoVal>,
    translate_y: &mut Option<ByoVal>,
    rotate: &mut Option<ByoAngle>,
    scale: &mut Option<f32>,
    scale_x: &mut Option<f32>,
    scale_y: &mut Option<f32>,
) {
    // Negative prefix support
    let (class, neg) = if let Some(rest) = class.strip_prefix('-') {
        (rest, true)
    } else {
        (class, false)
    };
    let sign = if neg { -1.0 } else { 1.0 };

    // translate-x-{n}, translate-y-{n}
    if let Some(rest) = class.strip_prefix("translate-x-") {
        if let Some(val) = spacing_scale(rest) {
            *translate_x = Some(ByoVal(negate_val(val, sign)));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("translate-y-") {
        if let Some(val) = spacing_scale(rest) {
            *translate_y = Some(ByoVal(negate_val(val, sign)));
        }
        return;
    }

    // scale-x-{n}, scale-y-{n}, scale-{n}
    if let Some(rest) = class.strip_prefix("scale-x-") {
        if let Some(v) = parse_scale_value(rest) {
            *scale_x = Some(v * sign);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("scale-y-") {
        if let Some(v) = parse_scale_value(rest) {
            *scale_y = Some(v * sign);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("scale-") {
        if let Some(v) = parse_scale_value(rest) {
            *scale = Some(v);
        }
        return;
    }

    // rotate-{n}
    if let Some(rest) = class.strip_prefix("rotate-")
        && let Some(v) = parse_rotation_value(rest)
    {
        *rotate = Some(ByoAngle(v * sign));
    }
}

/// Parse a scale class value: integer (percentage → f32) or arbitrary `[value]`.
fn parse_scale_value(s: &str) -> Option<f32> {
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return parse_f32(inner);
    }
    s.parse::<u32>().ok().map(|n| n as f32 / 100.0)
}

/// Parse a rotation class value, returning radians.
/// Integer → degrees→radians, arbitrary `[value]` → `parse_angle()`.
fn parse_rotation_value(s: &str) -> Option<f32> {
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return crate::props::types::parse_angle(inner);
    }
    // Bare integer → degrees
    parse_f32(s).map(|v| v.to_radians())
}

// ---------------------------------------------------------------------------
// 3D transform + PBR class parsing (windows/layers)
// ---------------------------------------------------------------------------

/// All class-resolved values for 3D objects (windows/layers).
/// Covers transforms, PBR material properties, colors, and transitions.
#[derive(Debug, Default, Clone)]
pub struct TransformStyle {
    // Layer format
    pub format: Option<ByoTextureFormat>,
    /// Whether layers in this one are in 3D space.
    pub preserve_3d: Option<bool>,
    // Sizing
    pub width: Option<ByoVal>,
    pub height: Option<ByoVal>,
    // Order
    pub order: Option<i32>,
    pub order_mode: Option<ByoOrderMode>,
    pub order_scale: Option<f32>,
    // Transitions (tw-derived)
    pub tw_transition_property: Option<TransitionProperty>,
    pub tw_transition_duration: Option<f32>,
    pub tw_transition_easing: Option<EaseFn>,
    pub tw_transition_delay: Option<f32>,
    // Transforms
    pub translate_x: Option<ByoVal>,
    pub translate_y: Option<ByoVal>,
    pub translate_z: Option<f32>,
    pub rotate: Option<ByoAngle>,
    pub rotate_x: Option<ByoAngle>,
    pub rotate_y: Option<ByoAngle>,
    pub rotate_z: Option<ByoAngle>,
    pub scale: Option<f32>,
    pub scale_x: Option<f32>,
    pub scale_y: Option<f32>,
    pub scale_z: Option<f32>,
    // PBR: 0-100 scale properties
    pub perceptual_roughness: Option<f32>,
    pub metallic: Option<f32>,
    pub reflectance: Option<f32>,
    pub clearcoat: Option<f32>,
    pub clearcoat_perceptual_roughness: Option<f32>,
    pub anisotropy_strength: Option<f32>,
    pub specular_transmission: Option<f32>,
    pub diffuse_transmission: Option<f32>,
    // PBR: arbitrary-only floats
    pub emissive_exposure_weight: Option<f32>,
    pub ior: Option<f32>,
    pub thickness: Option<f32>,
    pub attenuation_distance: Option<f32>,
    pub anisotropy_rotation: Option<f32>,
    pub depth_bias: Option<f32>,
    // PBR: colors
    pub base_color: Option<Color>,
    pub emissive_color: Option<Color>,
    pub attenuation_color: Option<Color>,
    // PBR: booleans
    pub unlit: Option<bool>,
    pub double_sided: Option<bool>,
    pub fog_enabled: Option<bool>,
    // PBR: enum
    pub alpha_mode: Option<ByoAlphaMode>,
    pub cull_mode: Option<ByoCullMode>,
}

impl TransformStyle {
    pub fn from_class(class: Option<&str>) -> Self {
        let mut style = Self::default();
        apply_transform_classes(&mut style, class.unwrap_or_default());
        style
    }
}

/// Something in brackets, where `_` is a space
fn bracketed(value: &str) -> Option<String> {
    let value = value.strip_prefix('[')?.strip_suffix(']')?;
    Some(value.replace('_', " "))
}

/// A number in brackets, with or without `px`.
fn arbitrary(value: &str) -> Option<f32> {
    let value = value.strip_prefix('[')?.strip_suffix(']')?;
    let number: f32 = value.strip_suffix("px").unwrap_or(value).parse().ok()?;
    number.is_finite().then_some(number)
}

fn arbitrary_or(value: &str, other: impl Fn(&str) -> Option<f32>) -> Option<f32> {
    arbitrary(value).or_else(|| other(value).filter(|v| v.is_finite()))
}

/// Apply transform + PBR shorthand classes for windows and layers. They are in 3D space, and as on the main screen.
pub fn apply_transform_classes(style: &mut TransformStyle, class_str: &str) {
    applicable(class_str, Around::default(), |class| {
        apply_transform_class(style, class);
    });
}

fn apply_transform_class(style: &mut TransformStyle, class: &str) {
    // ── Layer format ─────────────────────────────────────────────────
    match class {
        "transform-3d" => {
            style.preserve_3d = Some(true);
            return;
        }
        "transform-flat" => {
            style.preserve_3d = Some(false);
            return;
        }
        "format-rgba8unorm-srgb" => {
            style.format = Some(ByoTextureFormat::Rgba8UnormSrgb);
            return;
        }
        "format-rgba8unorm" => {
            style.format = Some(ByoTextureFormat::Rgba8Unorm);
            return;
        }
        "format-rgb10a2unorm" => {
            style.format = Some(ByoTextureFormat::Rgb10a2Unorm);
            return;
        }
        "format-rgba16float" => {
            style.format = Some(ByoTextureFormat::Rgba16Float);
            return;
        }
        "format-rgba32float" => {
            style.format = Some(ByoTextureFormat::Rgba32Float);
            return;
        }
        _ => {}
    }

    // ── Exact matches (booleans, enums) ──────────────────────────────
    match class {
        "unlit" => {
            style.unlit = Some(true);
            return;
        }
        "lit" => {
            style.unlit = Some(false);
            return;
        }
        "double-sided" => {
            style.double_sided = Some(true);
            return;
        }
        "fog-enabled" => {
            style.fog_enabled = Some(true);
            return;
        }
        "fog-disabled" => {
            style.fog_enabled = Some(false);
            return;
        }
        // Alpha mode
        "alpha-opaque" => {
            style.alpha_mode = Some(ByoAlphaMode::Opaque);
            return;
        }
        "alpha-blend" => {
            style.alpha_mode = Some(ByoAlphaMode::Blend);
            return;
        }
        "alpha-premultiplied" => {
            style.alpha_mode = Some(ByoAlphaMode::Premultiplied);
            return;
        }
        "alpha-add" => {
            style.alpha_mode = Some(ByoAlphaMode::Add);
            return;
        }
        "alpha-multiply" => {
            style.alpha_mode = Some(ByoAlphaMode::Multiply);
            return;
        }
        // Cull mode
        "cull-none" => {
            style.cull_mode = Some(ByoCullMode::None);
            return;
        }
        "cull-front" => {
            style.cull_mode = Some(ByoCullMode::Front);
            return;
        }
        "cull-back" => {
            style.cull_mode = Some(ByoCullMode::Back);
            return;
        }
        // Order mode
        "order-translate-z" => {
            style.order_mode = Some(ByoOrderMode::TranslateZ);
            return;
        }
        "order-depth-bias" => {
            style.order_mode = Some(ByoOrderMode::DepthBias);
            return;
        }
        "order-none" => {
            style.order_mode = Some(ByoOrderMode::None);
            return;
        }
        _ => {}
    }

    // ── Transition classes ──────────────────────────────────────────────
    apply_transition_class(
        class,
        &mut style.tw_transition_property,
        &mut style.tw_transition_duration,
        &mut style.tw_transition_easing,
        &mut style.tw_transition_delay,
    );

    // ── Width / Height ─────────────────────────────────────────────
    if let Some(rest) = class.strip_prefix("w-") {
        if let Some(val) = sizing_scale(rest, false) {
            style.width = Some(ByoVal(val));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("h-") {
        if let Some(val) = sizing_scale(rest, true) {
            style.height = Some(ByoVal(val));
        }
        return;
    }

    // ── Order (integer, supports negative via prefix) ────────────────
    // order-scale-[v] must come before order-{n} to avoid prefix conflict
    if let Some(rest) = class.strip_prefix("order-scale-") {
        if let Some(v) = parse_arbitrary_value(rest) {
            style.order_scale = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("order-") {
        if let Ok(n) = rest.parse::<i32>() {
            style.order = Some(n);
        }
        return;
    }
    // Negative order: -order-5 → order = -5
    if let Some(rest) = class.strip_prefix("-order-") {
        if let Ok(n) = rest.parse::<i32>() {
            style.order = Some(-n);
        }
        return;
    }

    // ── Negative prefix for transforms ───────────────────────────────
    let (class, neg) = if let Some(rest) = class.strip_prefix('-') {
        (rest, true)
    } else {
        (class, false)
    };
    let sign = if neg { -1.0 } else { 1.0 };

    // ── Translations ─────────────────────────────────────────────────
    if let Some(rest) = class.strip_prefix("translate-z-") {
        if let Some(Val::Px(px)) = spacing_scale(rest) {
            style.translate_z = Some(px * sign);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("translate-x-") {
        if let Some(val) = spacing_scale(rest) {
            style.translate_x = Some(ByoVal(negate_val(val, sign)));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("translate-y-") {
        if let Some(val) = spacing_scale(rest) {
            style.translate_y = Some(ByoVal(negate_val(val, sign)));
        }
        return;
    }

    // ── Rotations ────────────────────────────────────────────────────
    if let Some(rest) = class.strip_prefix("rotate-x-") {
        if let Some(v) = parse_rotation_value(rest) {
            style.rotate_x = Some(ByoAngle(v * sign));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("rotate-y-") {
        if let Some(v) = parse_rotation_value(rest) {
            style.rotate_y = Some(ByoAngle(v * sign));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("rotate-z-") {
        if let Some(v) = parse_rotation_value(rest) {
            style.rotate_z = Some(ByoAngle(v * sign));
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("rotate-")
        && let Some(v) = parse_rotation_value(rest)
    {
        style.rotate = Some(ByoAngle(v * sign));
        return;
    }

    // ── Scale ────────────────────────────────────────────────────────
    if let Some(rest) = class.strip_prefix("scale-x-") {
        if let Some(v) = parse_scale_value(rest) {
            style.scale_x = Some(v * sign);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("scale-y-") {
        if let Some(v) = parse_scale_value(rest) {
            style.scale_y = Some(v * sign);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("scale-z-") {
        if let Some(v) = parse_scale_value(rest) {
            style.scale_z = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("scale-") {
        if let Some(v) = parse_scale_value(rest) {
            style.scale = Some(v);
        }
        return;
    }

    // ── PBR colors: base-{color}, emissive-{color}, attenuation-{color} ──
    if let Some(rest) = class.strip_prefix("emissive-") {
        // emissive-exposure-[v] must be checked before color parsing
        if let Some(rest2) = rest.strip_prefix("exposure-") {
            if let Some(v) = parse_arbitrary_value(rest2) {
                style.emissive_exposure_weight = Some(v);
            }
        } else if let Some(color) = parse_color_class(rest, None) {
            style.emissive_color = Some(color);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("base-") {
        if let Some(color) = parse_color_class(rest, None) {
            style.base_color = Some(color);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("attenuation-") {
        // attenuation-distance-[v] vs attenuation-{color}
        if let Some(inner) = rest.strip_prefix("distance-") {
            if let Some(v) = parse_arbitrary_value(inner) {
                style.attenuation_distance = Some(v);
            }
            return;
        }
        if let Some(color) = parse_color_class(rest, None) {
            style.attenuation_color = Some(color);
        }
        return;
    }

    // ── PBR 0-100 scale: roughness, metallic, reflectance, etc. ──────
    if let Some(rest) = class.strip_prefix("roughness-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.perceptual_roughness = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("metallic-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.metallic = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("reflectance-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.reflectance = Some(v);
        }
        return;
    }
    // clearcoat-roughness-{n} must come before clearcoat-{n}
    if let Some(rest) = class.strip_prefix("clearcoat-roughness-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.clearcoat_perceptual_roughness = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("clearcoat-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.clearcoat = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("anisotropy-rotation-") {
        if let Some(v) = parse_arbitrary_value(rest) {
            style.anisotropy_rotation = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("anisotropy-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.anisotropy_strength = Some(v);
        }
        return;
    }
    // diffuse-transmission-{n} must come before transmission-{n}
    if let Some(rest) = class.strip_prefix("diffuse-transmission-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.diffuse_transmission = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("transmission-") {
        if let Some(v) = parse_pbr_value(rest) {
            style.specular_transmission = Some(v);
        }
        return;
    }

    // ── PBR arbitrary-only floats ────────────────────────────────────
    if let Some(rest) = class.strip_prefix("ior-") {
        if let Some(v) = parse_arbitrary_value(rest) {
            style.ior = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("thickness-") {
        if let Some(v) = parse_arbitrary_value(rest) {
            style.thickness = Some(v);
        }
        return;
    }
    if let Some(rest) = class.strip_prefix("depth-bias-")
        && let Some(v) = parse_arbitrary_value(rest)
    {
        style.depth_bias = Some(v);
    }
}

// ---------------------------------------------------------------------------
// Transition class parsing (shared helper)
// ---------------------------------------------------------------------------

/// Parse transition-related Tailwind utility classes.
fn apply_transition_class(
    class: &str,
    property: &mut Option<TransitionProperty>,
    duration: &mut Option<f32>,
    easing: &mut Option<EaseFn>,
    delay: &mut Option<f32>,
) {
    match class {
        "transition" => {
            *property = Some(tw_transition_default());
            if duration.is_none() {
                *duration = Some(0.15);
            }
            if easing.is_none() {
                *easing = Some(EaseFn::SmoothStep);
            }
            return;
        }
        "transition-all" => {
            *property = Some(TransitionProperty::All);
            if duration.is_none() {
                *duration = Some(0.15);
            }
            if easing.is_none() {
                *easing = Some(EaseFn::SmoothStep);
            }
            return;
        }
        "transition-colors" => {
            *property = Some(tw_transition_colors());
            if duration.is_none() {
                *duration = Some(0.15);
            }
            if easing.is_none() {
                *easing = Some(EaseFn::SmoothStep);
            }
            return;
        }
        "transition-opacity" => {
            *property = Some(tw_transition_opacity());
            if duration.is_none() {
                *duration = Some(0.15);
            }
            if easing.is_none() {
                *easing = Some(EaseFn::SmoothStep);
            }
            return;
        }
        "transition-transform" => {
            *property = Some(tw_transition_transform());
            if duration.is_none() {
                *duration = Some(0.15);
            }
            if easing.is_none() {
                *easing = Some(EaseFn::SmoothStep);
            }
            return;
        }
        "transition-none" => {
            *property = None;
            *duration = None;
            *easing = None;
            *delay = None;
            return;
        }
        "ease-linear" => {
            *easing = Some(EaseFn::Linear);
            return;
        }
        "ease-in" => {
            *easing = Some(EaseFn::CubicIn);
            return;
        }
        "ease-out" => {
            *easing = Some(EaseFn::CubicOut);
            return;
        }
        "ease-in-out" => {
            *easing = Some(EaseFn::CubicInOut);
            return;
        }
        "ease-spring" => {
            *easing = Some(EaseFn::spring(100.0, 12.0));
            return;
        }
        "ease-spring-bouncy" => {
            *easing = Some(EaseFn::spring(100.0, 6.0));
            return;
        }
        "ease-spring-stiff" => {
            *easing = Some(EaseFn::spring(300.0, 24.0));
            return;
        }
        "ease-spring-soft" => {
            *easing = Some(EaseFn::spring(50.0, 8.0));
            return;
        }
        "ease-physics-spring" => {
            *easing = Some(EaseFn::PhysicsSpring {
                stiffness: 100.0,
                damping: 12.0,
            });
            return;
        }
        "ease-physics-spring-bouncy" => {
            *easing = Some(EaseFn::PhysicsSpring {
                stiffness: 80.0,
                damping: 6.0,
            });
            return;
        }
        "ease-physics-spring-stiff" => {
            *easing = Some(EaseFn::PhysicsSpring {
                stiffness: 300.0,
                damping: 24.0,
            });
            return;
        }
        "ease-physics-spring-soft" => {
            *easing = Some(EaseFn::PhysicsSpring {
                stiffness: 50.0,
                damping: 8.0,
            });
            return;
        }
        _ => {}
    }

    // duration-{N} or duration-[Nms]
    if let Some(rest) = class.strip_prefix("duration-") {
        if let Some(d) = parse_duration_class(rest) {
            *duration = Some(d);
        }
        return;
    }

    // delay-{N} or delay-[Nms]
    if let Some(rest) = class.strip_prefix("delay-")
        && let Some(d) = parse_duration_class(rest)
    {
        *delay = Some(d);
    }
}

/// Parse a duration/delay class value: integer (ms) or arbitrary `[Nms]`/`[Ns]`.
fn parse_duration_class(s: &str) -> Option<f32> {
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return crate::transition::config::parse_duration(inner);
    }
    s.parse::<u32>().ok().map(|n| n as f32 / 1000.0)
}

// ---------------------------------------------------------------------------
// PBR parsing helpers
// ---------------------------------------------------------------------------

/// Parse a PBR shorthand value: 0-100 → 0.0-1.0, or arbitrary `[value]`.
fn parse_pbr_value(s: &str) -> Option<f32> {
    if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        return parse_f32(inner);
    }
    s.parse::<u32>()
        .ok()
        .map(|n| (n as f32 / 100.0).clamp(0.0, 1.0))
}

/// Parse an arbitrary-only value: `[value]`.
fn parse_arbitrary_value(s: &str) -> Option<f32> {
    let inner = s.strip_prefix('[')?.strip_suffix(']')?;
    parse_f32(inner)
}

// ---------------------------------------------------------------------------
// TTY-specific class parser
// ---------------------------------------------------------------------------

/// Resolved tty-specific class values.
#[derive(Debug, Default)]
pub struct TtyClassProps {
    pub font_size: Option<f32>,
    pub cols: Option<u32>,
    pub rows: Option<u32>,
    pub scrollback: Option<u32>,
    pub font_family: Option<String>,
}

/// Parse tty-specific classes from a class string.
///
/// Recognized classes:
/// - `text-{size}` — font size (`text-sm`, `text-base`, `text-lg`, etc.)
/// - `cols-{N}` — fixed column count
/// - `rows-{N}` — fixed row count
/// - `scrollback-{N}` — scrollback buffer size
///
/// View-layout classes (flex, bg, border, etc.) are ignored here —
/// they are handled separately by [`apply_classes`].
pub fn apply_tty_classes(class_str: &str, around: Around) -> TtyClassProps {
    let mut props = TtyClassProps::default();
    applicable(class_str, around, |class| {
        if let Some(rest) = class.strip_prefix("text-") {
            if let Some(size) = super::theme::current().text_size(rest) {
                props.font_size = Some(size);
            }
        } else if let Some(rest) = class.strip_prefix("cols-") {
            if let Ok(n) = rest.parse::<u32>() {
                props.cols = Some(n);
            }
        } else if let Some(rest) = class.strip_prefix("rows-") {
            if let Ok(n) = rest.parse::<u32>() {
                props.rows = Some(n);
            }
        } else if let Some(rest) = class.strip_prefix("scrollback-") {
            if let Ok(n) = rest.parse::<u32>() {
                props.scrollback = Some(n);
            }
        } else if tw_font_family(class) {
            props.font_family = Some(class.to_string());
        }
    });
    props
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn props_from(classes: &str) -> ViewFields {
        let mut props = ViewFields::default();
        apply_classes(&mut props, classes);
        props
    }

    /// The start is the right side if it is written from there.
    #[test]
    fn starts_and_ends() {
        let of = |classes: &str, around| {
            let mut all = Vec::new();
            applicable(classes, around, |class| all.push(class.to_owned()));
            all.join(" ")
        };
        let classes = "ps-4 -ms-2 end-0 border-s rounded-e-lg rounded-ss-md text-start rtl:p-1 pl-2 rounded-sm border-slate-500 me-auto start translate-start-4 -translate-start-full";
        let ltr = "pl-4 -ml-2 right-0 border-l rounded-r-lg rounded-tl-md text-left pl-2 rounded-sm border-slate-500 mr-auto left translate-x-4 -translate-x-full";
        let rtl = "pr-4 -mr-2 left-0 border-r rounded-l-lg rounded-tr-md text-right p-1 pl-2 rounded-sm border-slate-500 ml-auto right -translate-x-4 translate-x-full";
        assert_eq!(of(classes, Around::NOTHING), ltr);
        assert_eq!(of(classes, crate::style::breakpoint::RTL), rtl);
    }

    fn assert_color_approx(actual: Color, expected: Color) {
        let a = actual.to_srgba();
        let e = expected.to_srgba();
        assert!(
            (a.red - e.red).abs() < 0.02
                && (a.green - e.green).abs() < 0.02
                && (a.blue - e.blue).abs() < 0.02
                && (a.alpha - e.alpha).abs() < 0.02,
            "Colors differ: {a:?} vs {e:?}"
        );
    }

    // ── Display ───────────────────────────────────────────────────────

    #[test]
    fn gradients() {
        use bevy::ui::{Gradient, LinearGradient};
        let build = |class| props_from(class).tw_gradient.build();
        let g = build("bg-linear-to-b from-transparent via-red-500/50 via-30% to-black/40");
        let Some(Gradient::Linear(g)) = g else {
            panic!("{g:?}")
        };
        assert_eq!(g.angle, LinearGradient::TO_BOTTOM);
        assert_eq!(g.stops.len(), 3);
        assert_eq!(g.stops[1].point, Val::Percent(30.0));
        assert!(matches!(
            build("bg-radial from-white"),
            Some(Gradient::Radial(_))
        ));
        assert!(matches!(
            build("bg-conic-45 to-white"),
            Some(Gradient::Conic(_))
        ));
        assert_eq!(build("from-white to-black"), None);
        assert_eq!(build("bg-gradient-to-r from-white bg-none"), None);
        assert!(
            props_from("bg-linear-to-b bg-white")
                .background_color
                .is_some()
        );
    }

    #[test]
    fn display_flex() {
        let p = props_from("flex");
        assert!(matches!(p.display, Some(ByoDisplay::Flex)));
    }

    #[test]
    fn display_hidden() {
        let p = props_from("hidden");
        assert!(p.hidden);
        assert!(matches!(p.display, Some(ByoDisplay::None)));
        assert!(!props_from("hidden flex").hidden);
        assert!(props_from("invisible flex").hidden);
    }

    #[test]
    fn display_grid() {
        let p = props_from("grid");
        assert!(matches!(p.display, Some(ByoDisplay::Grid)));
    }

    #[test]
    fn display_inline_flex() {
        let p = props_from("inline-flex");
        assert!(matches!(p.display, Some(ByoDisplay::Flex)));
    }

    // ── Sizing ────────────────────────────────────────────────────────

    #[test]
    fn width_64() {
        let p = props_from("w-64");
        assert_eq!(p.width.unwrap().0, Val::Px(256.0));
    }

    #[test]
    fn width_full() {
        let p = props_from("w-full");
        assert_eq!(p.width.unwrap().0, Val::Percent(100.0));
    }

    #[test]
    fn width_auto() {
        let p = props_from("w-auto");
        assert_eq!(p.width.unwrap().0, Val::Auto);
    }

    #[test]
    fn width_screen() {
        let p = props_from("w-screen");
        assert_eq!(p.width.unwrap().0, Val::Vw(100.0));
    }

    #[test]
    fn height_screen() {
        let p = props_from("h-screen");
        assert_eq!(p.height.unwrap().0, Val::Vh(100.0));
    }

    #[test]
    fn width_fraction_half() {
        let p = props_from("w-1/2");
        assert_eq!(p.width.unwrap().0, Val::Percent(50.0));
    }

    #[test]
    fn width_fraction_two_thirds() {
        let p = props_from("w-2/3");
        let pct = match p.width.unwrap().0 {
            Val::Percent(v) => v,
            other => panic!("expected Percent, got {other:?}"),
        };
        assert!((pct - 66.7).abs() < 0.1);
    }

    #[test]
    fn height_48() {
        let p = props_from("h-48");
        assert_eq!(p.height.unwrap().0, Val::Px(192.0));
    }

    #[test]
    fn min_width() {
        let p = props_from("min-w-0");
        assert_eq!(p.min_width.unwrap().0, Val::Px(0.0));
    }

    #[test]
    fn max_height() {
        let p = props_from("max-h-full");
        assert_eq!(p.max_height.unwrap().0, Val::Percent(100.0));
    }

    // ── Spacing ───────────────────────────────────────────────────────

    #[test]
    fn padding_4() {
        let p = props_from("p-4");
        assert_eq!(p.padding.unwrap().0, UiRect::all(Val::Px(16.0)));
    }

    #[test]
    fn padding_x_2() {
        let p = props_from("px-2");
        let rect = p.padding.unwrap().0;
        assert_eq!(rect.left, Val::Px(8.0));
        assert_eq!(rect.right, Val::Px(8.0));
    }

    #[test]
    fn padding_y_4() {
        let p = props_from("py-4");
        let rect = p.padding.unwrap().0;
        assert_eq!(rect.top, Val::Px(16.0));
        assert_eq!(rect.bottom, Val::Px(16.0));
    }

    #[test]
    fn padding_top() {
        let p = props_from("pt-8");
        assert_eq!(p.padding.unwrap().0.top, Val::Px(32.0));
    }

    #[test]
    fn margin_4() {
        let p = props_from("m-4");
        assert_eq!(p.margin.unwrap().0, UiRect::all(Val::Px(16.0)));
    }

    #[test]
    fn margin_x_auto() {
        // spacing_scale does not support "auto", so mx-auto won't work
        // via spacing_scale. This is expected — only sizing has auto.
        let p = props_from("mx-2");
        let rect = p.margin.unwrap().0;
        assert_eq!(rect.left, Val::Px(8.0));
        assert_eq!(rect.right, Val::Px(8.0));
    }

    #[test]
    fn directional_padding_combined() {
        let p = props_from("pt-2 pb-4 pl-1 pr-3");
        let rect = p.padding.unwrap().0;
        assert_eq!(rect.top, Val::Px(8.0));
        assert_eq!(rect.bottom, Val::Px(16.0));
        assert_eq!(rect.left, Val::Px(4.0));
        assert_eq!(rect.right, Val::Px(12.0));
    }

    #[test]
    fn gap() {
        let p = props_from("gap-4");
        assert_eq!(p.gap.unwrap().0, Val::Px(16.0));
    }

    #[test]
    fn gap_x_y() {
        let p = props_from("gap-x-2 gap-y-4");
        assert_eq!(p.column_gap.unwrap().0, Val::Px(8.0));
        assert_eq!(p.row_gap.unwrap().0, Val::Px(16.0));
    }

    // ── Colors ────────────────────────────────────────────────────────

    #[test]
    fn bg_red_500() {
        let p = props_from("bg-red-500");
        let color = p.background_color.unwrap().0;
        assert_color_approx(color, Color::srgba_u8(0xef, 0x44, 0x44, 255));
    }

    #[test]
    fn bg_blue_500_with_opacity() {
        let p = props_from("bg-blue-500/50");
        let color = p.background_color.unwrap().0;
        let srgba = color.to_srgba();
        assert!((srgba.red - 59.0 / 255.0).abs() < 0.02);
        assert!((srgba.green - 130.0 / 255.0).abs() < 0.02);
        assert!((srgba.blue - 246.0 / 255.0).abs() < 0.02);
        assert!((srgba.alpha - 0.5).abs() < 0.02);
    }

    #[test]
    fn bg_transparent() {
        let p = props_from("bg-transparent");
        assert_eq!(p.background_color.unwrap().0, Color::NONE);
    }

    #[test]
    fn bg_black() {
        let p = props_from("bg-black");
        assert_color_approx(p.background_color.unwrap().0, Color::srgba_u8(0, 0, 0, 255));
    }

    #[test]
    fn bg_white() {
        let p = props_from("bg-white");
        assert_color_approx(
            p.background_color.unwrap().0,
            Color::srgba_u8(255, 255, 255, 255),
        );
    }

    #[test]
    fn bg_arbitrary_hex() {
        let p = props_from("bg-[#ff0000]");
        assert_color_approx(
            p.background_color.unwrap().0,
            Color::srgba_u8(255, 0, 0, 255),
        );
    }

    #[test]
    fn borders_with_a_color_for_each_side() {
        let sides = |class| props_from(class).tw_border_sides.map(|c| c.is_some());
        let p = props_from("border border-red-500 border-b-[#0000ff] border-x-2");
        assert_color_approx(
            p.tw_border_sides[2].unwrap(),
            Color::srgba_u8(0, 0, 255, 255),
        );
        assert_eq!(
            sides("border border-red-500 border-b-black"),
            [false, false, true, false]
        );
        assert_eq!(
            sides("border-x-black border-t-white"),
            [true, true, false, true]
        );
        // One for all of them counts for all of them.
        assert_eq!(sides("border-b-black border-white"), [false; 4]);
        assert!(p.border_color.is_some());
    }

    #[test]
    fn border_color() {
        let p = props_from("border-zinc-700");
        assert_color_approx(
            p.border_color.unwrap().0,
            Color::srgba_u8(0x3f, 0x3f, 0x46, 255),
        );
    }

    // ── Border ────────────────────────────────────────────────────────

    #[test]
    fn border_bare() {
        let p = props_from("border");
        assert_eq!(p.border_width.unwrap().0, UiRect::all(Val::Px(1.0)));
    }

    #[test]
    fn border_0() {
        let p = props_from("border-0");
        assert_eq!(p.border_width.unwrap().0, UiRect::all(Val::Px(0.0)));
    }

    #[test]
    fn border_2() {
        let p = props_from("border-2");
        assert_eq!(p.border_width.unwrap().0, UiRect::all(Val::Px(2.0)));
    }

    #[test]
    fn border_4() {
        let p = props_from("border-4");
        assert_eq!(p.border_width.unwrap().0, UiRect::all(Val::Px(4.0)));
    }

    #[test]
    fn border_8() {
        let p = props_from("border-8");
        assert_eq!(p.border_width.unwrap().0, UiRect::all(Val::Px(8.0)));
    }

    #[test]
    fn border_directional() {
        let p = props_from("border-t-2 border-b-4");
        let rect = p.border_width.unwrap().0;
        assert_eq!(rect.top, Val::Px(2.0));
        assert_eq!(rect.bottom, Val::Px(4.0));
    }

    // ── Border radius ─────────────────────────────────────────────────

    #[test]
    fn rounded_bare() {
        let p = props_from("rounded");
        assert_eq!(
            p.border_radius.unwrap().radius,
            BorderRadius::all(Val::Px(4.0))
        );
    }

    #[test]
    fn rounded_lg() {
        let p = props_from("rounded-lg");
        assert_eq!(
            p.border_radius.unwrap().radius,
            BorderRadius::all(Val::Px(8.0))
        );
    }

    #[test]
    fn rounded_full() {
        let p = props_from("rounded-full");
        assert_eq!(
            p.border_radius.unwrap().radius,
            BorderRadius::all(Val::Px(9999.0))
        );
    }

    #[test]
    fn rounded_none() {
        let p = props_from("rounded-none");
        assert_eq!(
            p.border_radius.unwrap().radius,
            BorderRadius::all(Val::Px(0.0))
        );
    }

    #[test]
    fn rounded_per_corner() {
        let p = props_from("rounded-tl-lg rounded-br-sm");
        let br = p.border_radius.unwrap().radius;
        assert_eq!(br.top_left, Val::Px(8.0).into());
        assert_eq!(br.bottom_right, Val::Px(2.0).into());
    }

    // ── Flex shorthands ───────────────────────────────────────────────

    #[test]
    fn flex_1() {
        let p = props_from("flex-1");
        assert_eq!(p.flex_grow, Some(1.0));
        assert_eq!(p.flex_shrink, Some(1.0));
        assert_eq!(p.flex_basis.unwrap().0, Val::Px(0.0));
    }

    #[test]
    fn flex_col() {
        let p = props_from("flex-col");
        assert!(matches!(p.flex_direction, Some(ByoFlexDirection::Column)));
    }

    #[test]
    fn flex_auto() {
        let p = props_from("flex-auto");
        assert_eq!(p.flex_grow, Some(1.0));
        assert_eq!(p.flex_shrink, Some(1.0));
        assert_eq!(p.flex_basis.unwrap().0, Val::Auto);
    }

    #[test]
    fn flex_none() {
        let p = props_from("flex-none");
        assert_eq!(p.flex_grow, Some(0.0));
        assert_eq!(p.flex_shrink, Some(0.0));
        assert_eq!(p.flex_basis.unwrap().0, Val::Auto);
    }

    // ── Arbitrary values ──────────────────────────────────────────────

    #[test]
    fn arbitrary_width_px() {
        let p = props_from("w-[100px]");
        assert_eq!(p.width.unwrap().0, Val::Px(100.0));
    }

    #[test]
    fn arbitrary_width_percent() {
        let p = props_from("w-[50%]");
        assert_eq!(p.width.unwrap().0, Val::Percent(50.0));
    }

    #[test]
    fn arbitrary_height_bare() {
        let p = props_from("h-[200]");
        assert_eq!(p.height.unwrap().0, Val::Px(200.0));
    }

    #[test]
    fn arbitrary_padding() {
        let p = props_from("p-[12px]");
        assert_eq!(p.padding.unwrap().0, UiRect::all(Val::Px(12.0)));
    }

    // ── Overflow ──────────────────────────────────────────────────────

    #[test]
    fn overflow_hidden() {
        let p = props_from("overflow-hidden");
        assert!(matches!(p.overflow, Some(ByoOverflow::Hidden)));
    }

    // ── Opacity ───────────────────────────────────────────────────────

    #[test]
    fn opacity_50() {
        let p = props_from("opacity-50");
        assert!((p.opacity.unwrap() - 0.5).abs() < 0.01);
    }

    #[test]
    fn glass() {
        let p = props_from("backdrop-blur-md backdrop-saturate-150 refraction-[30px] bevel-[24]");
        assert_eq!(p.backdrop_blur, Some(12.0));
        assert_eq!(p.backdrop_saturate, Some(1.5));
        assert_eq!(p.backdrop_invert, None);
        let inverted = |class| props_from(class).backdrop_invert;
        assert_eq!(inverted("backdrop-invert"), Some(true));
        assert_eq!(inverted("backdrop-invert backdrop-invert-0"), Some(false));
        assert_eq!(p.refraction, Some(30.0));
        assert_eq!(p.bevel, Some(24.0));
        assert_eq!(props_from("backdrop-blur").backdrop_blur, Some(8.0));
        assert_eq!(props_from("backdrop-blur-[3.5]").backdrop_blur, Some(3.5));
        assert_eq!(props_from("backdrop-blur-huge").backdrop_blur, None);
    }

    #[test]
    fn panes_of_glass() {
        let p = props_from("glass glass-tint-red-500/40 glass-shadow-[18px] glass-lines-50");
        assert_eq!((p.glass, p.glass_shadow), (Some(1.0), Some(18.0)));
        assert_eq!(p.glass_lines, Some(0.5));
        let tint = p.glass_tint.unwrap().0;
        assert!((tint.alpha() - 0.4).abs() < 0.01);
        let p = props_from("glass-60 glass-what glass-tint-what");
        assert_eq!(p.glass, Some(0.6));
        assert!(p.glass_tint.is_none());
        assert_eq!(props_from("glass glass-0").glass, Some(0.0));
    }

    #[test]
    fn opacity_100() {
        let p = props_from("opacity-100");
        assert!((p.opacity.unwrap() - 1.0).abs() < 0.01);
    }

    // ── Position ──────────────────────────────────────────────────────

    #[test]
    fn position_absolute() {
        let p = props_from("absolute");
        assert!(matches!(p.position, Some(ByoPositionType::Absolute)));
    }

    #[test]
    fn position_offsets() {
        let p = props_from("top-4 left-2");
        assert_eq!(p.top.unwrap().0, Val::Px(16.0));
        assert_eq!(p.left.unwrap().0, Val::Px(8.0));
    }

    // ── Combined classes ──────────────────────────────────────────────

    #[test]
    fn combined_typical_view() {
        let p = props_from("flex flex-col w-64 h-full bg-zinc-800 p-4 gap-2 rounded-lg");
        assert!(matches!(p.display, Some(ByoDisplay::Flex)));
        assert!(matches!(p.flex_direction, Some(ByoFlexDirection::Column)));
        assert_eq!(p.width.unwrap().0, Val::Px(256.0));
        assert_eq!(p.height.unwrap().0, Val::Percent(100.0));
        assert!(p.background_color.is_some());
        assert_eq!(p.padding.unwrap().0, UiRect::all(Val::Px(16.0)));
        assert_eq!(p.gap.unwrap().0, Val::Px(8.0));
        assert_eq!(
            p.border_radius.unwrap().radius,
            BorderRadius::all(Val::Px(8.0))
        );
    }

    #[test]
    fn auto_and_negative_margins() {
        let margin = |class: &str| props_from(class).margin.unwrap().0;
        assert_eq!(margin("mx-auto").left, Val::Auto);
        assert_eq!(margin("mx-auto").top, Val::ZERO);
        assert_eq!(margin("-mt-4").top, Val::Px(-16.0));
        assert_eq!(margin("m-2 ml-[3px]").left, Val::Px(3.0));
        assert_eq!(margin("m-2 ml-[3px]").right, Val::Px(8.0));
    }

    #[test]
    fn insets() {
        let p = props_from("inset-0 -left-2 inset-y-4");
        assert_eq!(p.right.unwrap().0, Val::Px(0.0));
        assert_eq!(p.left.unwrap().0, Val::Px(-8.0));
        assert_eq!(p.top.unwrap().0, Val::Px(16.0));
        assert_eq!(p.bottom.unwrap().0, Val::Px(16.0));
        assert_eq!(props_from("top-1/2").top.unwrap().0, Val::Percent(50.0));
        assert_eq!(props_from("-top-full").top.unwrap().0, Val::Percent(-100.0));
    }

    #[test]
    fn sides_of_borders() {
        let border = |class: &str| props_from(class).border_width.unwrap().0;
        assert_eq!(border("border-t").top, Val::Px(1.0));
        assert_eq!(border("border-t").left, Val::ZERO);
        assert_eq!(
            border("border border-b-0"),
            UiRect {
                bottom: Val::ZERO,
                ..UiRect::all(Val::Px(1.0))
            }
        );
        assert_eq!(border("border-x-2"), UiRect::horizontal(Val::Px(2.0)));
        assert_eq!(border("border-[3px]"), UiRect::all(Val::Px(3.0)));

        let radius = |class: &str| props_from(class).border_radius.unwrap().radius;
        assert_eq!(radius("rounded-t-lg"), BorderRadius::top(Val::Px(8.0)));
        assert_eq!(radius("rounded-l"), BorderRadius::left(Val::Px(4.0)));
        assert_eq!(radius("rounded-tl").top_left, Val::Px(4.0).into());
        assert_eq!(
            radius("rounded-concentric-md"),
            BorderRadius::all(Val::Px(6.0))
        );
        let concentric = |class: &str| props_from(class).border_radius.unwrap().concentric;
        assert_eq!(concentric("rounded-concentric-item"), [true; 4]);
        let some = "rounded-concentric rounded-t-lg rounded-tr-concentric";
        assert_eq!(concentric(some), [false, true, true, true]);
        assert_eq!(radius("rounded-[5px]"), BorderRadius::all(Val::Px(5.0)));
    }

    #[test]
    fn sizes() {
        let p = props_from("size-4 basis-1/2");
        assert_eq!(p.width.unwrap().0, Val::Px(16.0));
        assert_eq!(p.height.unwrap().0, Val::Px(16.0));
        assert_eq!(p.flex_basis.unwrap().0, Val::Percent(50.0));
        assert_eq!(props_from("w-13").width.unwrap().0, Val::Px(52.0));
        assert_eq!(props_from("w-[2rem]").width.unwrap().0, Val::Px(32.0));
        assert_eq!(props_from("w-full w-max").width.unwrap().0, Val::Auto);
        assert_eq!(props_from("max-w-md").max_width.unwrap().0, Val::Px(448.0));
        assert_eq!(props_from("max-w-none").max_width.unwrap().0, Val::Auto);
        assert!(props_from("w-NaN w-inf w-. w-md2").width.is_none());
    }

    #[test]
    fn orders() {
        assert_eq!(class_order("flex -order-2 p-4"), Some(-2));
        assert_eq!(class_order("order-2 order-last"), Some(9999));
        assert_eq!(class_order("border-2"), None);
        assert_eq!(props_from("order-3").order, Some(3));
    }

    #[test]
    fn arbitrary_text() {
        let p = text_props_from("text-[14px] text-[#ff0000] leading-tight");
        assert_eq!(p.font_size, Some(14.0));
        assert_eq!(p.color.unwrap().0, Color::srgb_u8(255, 0, 0));
        assert_eq!(p.line_height, Some(1.25));
    }

    #[test]
    fn unknown_classes_ignored() {
        let p = props_from("foo-bar baz-qux flex");
        assert!(matches!(p.display, Some(ByoDisplay::Flex)));
        // Nothing else was set incorrectly
        assert!(p.width.is_none());
        assert!(p.background_color.is_none());
    }

    // ── Text classes ──────────────────────────────────────────────────

    fn text_props_from(classes: &str) -> TextProps {
        let mut props = TextProps::default();
        apply_text_classes(&mut props, classes);
        props
    }

    #[test]
    fn text_size_2xl() {
        let p = text_props_from("text-2xl");
        assert_eq!(p.font_size, Some(24.0));
    }

    #[test]
    fn text_size_xs() {
        let p = text_props_from("text-xs");
        assert_eq!(p.font_size, Some(12.0));
    }

    #[test]
    fn text_size_9xl() {
        let p = text_props_from("text-9xl");
        assert_eq!(p.font_size, Some(128.0));
    }

    #[test]
    fn text_color_white() {
        let p = text_props_from("text-white");
        assert_color_approx(p.color.unwrap().0, Color::srgba_u8(255, 255, 255, 255));
    }

    #[test]
    fn text_color_zinc_500() {
        let p = text_props_from("text-zinc-500");
        assert!(p.color.is_some());
    }

    #[test]
    fn text_color_sky_400() {
        let p = text_props_from("text-sky-400");
        assert!(p.color.is_some());
    }

    #[test]
    fn text_shadow() {
        let shade = |class| text_props_from(class).shade;
        assert_eq!(shade("text-shadow"), Some(Shade::default()));
        assert_eq!(shade("text-shadow text-shadow-none"), None);
        let white = Shade {
            offset: Vec2::ONE,
            color: any_color("white").unwrap(),
        };
        assert_eq!(shade("text-shadow-[1px_1px_0_#fff]"), Some(white));
        assert_eq!(
            shade("text-shadow-[1px_1px] text-shadow-white"),
            Some(white)
        );
        assert_eq!(shade("text-shadow-what"), None);
        let icon = props_from("drop-shadow-[1px_1px_0_white]");
        assert_eq!(icon.drop_shadow.as_deref(), Some("1px 1px 0 white"));
    }

    #[test]
    fn text_align_center() {
        let p = text_props_from("text-center");
        assert!(matches!(p.text_align, Some(ByoTextAlign::Center)));
    }

    #[test]
    fn text_align_right() {
        let p = text_props_from("text-right");
        assert!(matches!(p.text_align, Some(ByoTextAlign::Right)));
    }

    #[test]
    fn text_combined() {
        let p = text_props_from("text-2xl text-white");
        assert_eq!(p.font_size, Some(24.0));
        assert_color_approx(p.color.unwrap().0, Color::srgba_u8(255, 255, 255, 255));
    }

    #[test]
    fn text_color_with_opacity() {
        let p = text_props_from("text-sky-500/50");
        let c = p.color.unwrap().0.to_srgba();
        assert!((c.alpha - 0.5).abs() < 0.02);
    }

    // ── Spacing scale edge cases ──────────────────────────────────────

    #[test]
    fn spacing_px() {
        let p = props_from("w-px");
        assert_eq!(p.width.unwrap().0, Val::Px(1.0));
    }

    #[test]
    fn spacing_half() {
        let p = props_from("p-0.5");
        assert_eq!(p.padding.unwrap().0, UiRect::all(Val::Px(2.0)));
    }

    #[test]
    fn spacing_1_5() {
        let p = props_from("m-1.5");
        assert_eq!(p.margin.unwrap().0, UiRect::all(Val::Px(6.0)));
    }

    // ── 2D Transform classes (views) ─────────────────────────────────

    #[test]
    fn translate_x_4() {
        let p = props_from("translate-x-4");
        assert_eq!(p.translate_x, Some(ByoVal(Val::Px(16.0))));
    }

    #[test]
    fn translate_y_8() {
        let p = props_from("translate-y-8");
        assert_eq!(p.translate_y, Some(ByoVal(Val::Px(32.0))));
    }

    #[test]
    fn neg_translate_x() {
        let p = props_from("-translate-x-4");
        assert_eq!(p.translate_x, Some(ByoVal(Val::Px(-16.0))));
    }

    #[test]
    fn translate_x_arbitrary() {
        let p = props_from("translate-x-[100]");
        assert_eq!(p.translate_x, Some(ByoVal(Val::Px(100.0))));
    }

    #[test]
    fn translate_x_percent() {
        let p = props_from("translate-x-1/2");
        assert_eq!(p.translate_x, Some(ByoVal(Val::Percent(50.0))));
    }

    #[test]
    fn translate_y_arbitrary_percent() {
        let p = props_from("translate-y-[75%]");
        assert_eq!(p.translate_y, Some(ByoVal(Val::Percent(75.0))));
    }

    #[test]
    fn neg_translate_x_percent() {
        let p = props_from("-translate-x-1/2");
        assert_eq!(p.translate_x, Some(ByoVal(Val::Percent(-50.0))));
    }

    #[test]
    fn rotate_45() {
        let p = props_from("rotate-45");
        assert_eq!(p.rotate, Some(ByoAngle(45.0_f32.to_radians())));
    }

    #[test]
    fn neg_rotate_45() {
        let p = props_from("-rotate-45");
        assert_eq!(p.rotate, Some(ByoAngle(-45.0_f32.to_radians())));
    }

    #[test]
    fn rotate_arbitrary() {
        // Bare number in [] → degrees → radians
        let p = props_from("rotate-[30]");
        assert_eq!(p.rotate, Some(ByoAngle(30.0_f32.to_radians())));
    }

    #[test]
    fn rotate_arbitrary_rad() {
        let p = props_from("rotate-[1.5708rad]");
        let got = p.rotate.unwrap().0;
        assert!((got - std::f32::consts::FRAC_PI_2).abs() < 1e-4);
    }

    #[test]
    fn rotate_arbitrary_turn() {
        let p = props_from("rotate-[0.25turn]");
        let got = p.rotate.unwrap().0;
        assert!((got - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn rotate_arbitrary_pi() {
        let p = props_from("rotate-[0.5pi]");
        let got = p.rotate.unwrap().0;
        assert!((got - std::f32::consts::FRAC_PI_2).abs() < 1e-5);
    }

    #[test]
    fn scale_50() {
        let p = props_from("scale-50");
        assert_eq!(p.scale, Some(0.5));
    }

    #[test]
    fn scale_150() {
        let p = props_from("scale-150");
        assert_eq!(p.scale, Some(1.5));
    }

    #[test]
    fn scale_x_75() {
        assert_eq!(props_from("-scale-x-100").scale_x, Some(-1.0));
        let p = props_from("scale-x-75");
        assert_eq!(p.scale_x, Some(0.75));
    }

    #[test]
    fn scale_y_125() {
        let p = props_from("scale-y-125");
        assert_eq!(p.scale_y, Some(1.25));
    }

    #[test]
    fn scale_arbitrary() {
        let p = props_from("scale-[0.85]");
        assert_eq!(p.scale, Some(0.85));
    }

    // ── 3D Transform + PBR classes ───────────────────────────────────

    fn transform_from(classes: &str) -> TransformStyle {
        let mut style = TransformStyle::default();
        apply_transform_classes(&mut style, classes);
        style
    }

    #[test]
    fn transform_translate_z() {
        let s = transform_from("translate-z-4");
        assert_eq!(s.translate_z, Some(16.0));
    }

    #[test]
    fn transform_rotate_x() {
        let s = transform_from("rotate-x-45");
        assert_eq!(s.rotate_x, Some(ByoAngle(45.0_f32.to_radians())));
    }

    #[test]
    fn transform_rotate_y() {
        let s = transform_from("rotate-y-90");
        assert_eq!(s.rotate_y, Some(ByoAngle(90.0_f32.to_radians())));
    }

    #[test]
    fn transform_rotate_z() {
        let s = transform_from("rotate-z-180");
        assert_eq!(s.rotate_z, Some(ByoAngle(180.0_f32.to_radians())));
    }

    #[test]
    fn transform_scale_z() {
        let s = transform_from("scale-z-50");
        assert_eq!(s.scale_z, Some(0.5));
    }

    #[test]
    fn roughness_25() {
        let s = transform_from("roughness-25");
        assert_eq!(s.perceptual_roughness, Some(0.25));
    }

    #[test]
    fn metallic_100() {
        let s = transform_from("metallic-100");
        assert_eq!(s.metallic, Some(1.0));
    }

    #[test]
    fn roughness_arbitrary() {
        let s = transform_from("roughness-[0.3]");
        assert_eq!(s.perceptual_roughness, Some(0.3));
    }

    #[test]
    fn metallic_arbitrary() {
        let s = transform_from("metallic-[0.8]");
        assert_eq!(s.metallic, Some(0.8));
    }

    #[test]
    fn combined_3d_transforms() {
        let s = transform_from("translate-x-4 rotate-y-90 scale-150 metallic-50 roughness-75");
        assert_eq!(s.translate_x, Some(ByoVal(Val::Px(16.0))));
        assert_eq!(s.rotate_y, Some(ByoAngle(90.0_f32.to_radians())));
        assert_eq!(s.scale, Some(1.5));
        assert_eq!(s.metallic, Some(0.5));
        assert_eq!(s.perceptual_roughness, Some(0.75));
    }

    // ── PBR color classes ────────────────────────────────────────────

    #[test]
    fn base_color_red_500() {
        let s = transform_from("base-red-500");
        assert!(s.base_color.is_some());
        assert_color_approx(
            s.base_color.unwrap(),
            Color::srgba_u8(0xef, 0x44, 0x44, 255),
        );
    }

    #[test]
    fn base_color_arbitrary() {
        let s = transform_from("base-[#00ff00]");
        assert!(s.base_color.is_some());
        assert_color_approx(s.base_color.unwrap(), Color::srgba_u8(0, 255, 0, 255));
    }

    #[test]
    fn base_color_with_opacity() {
        let s = transform_from("base-blue-500/50");
        let c = s.base_color.unwrap().to_srgba();
        assert!((c.alpha - 0.5).abs() < 0.02);
    }

    #[test]
    fn emissive_color_red_500() {
        let s = transform_from("emissive-red-500");
        assert!(s.emissive_color.is_some());
    }

    #[test]
    fn emissive_color_arbitrary_hdr() {
        let s = transform_from("emissive-[rgb(510,0,0)]");
        assert!(s.emissive_color.is_some());
        let c = s.emissive_color.unwrap().to_srgba();
        assert!(c.red > 1.5); // HDR value
    }

    #[test]
    fn attenuation_color() {
        let s = transform_from("attenuation-sky-400");
        assert!(s.attenuation_color.is_some());
    }

    #[test]
    fn attenuation_distance_arbitrary() {
        let s = transform_from("attenuation-distance-[0.5]");
        assert_eq!(s.attenuation_distance, Some(0.5));
    }

    // ── PBR 0-100 scale classes ──────────────────────────────────────

    #[test]
    fn reflectance_50() {
        let s = transform_from("reflectance-50");
        assert_eq!(s.reflectance, Some(0.5));
    }

    #[test]
    fn clearcoat_75() {
        let s = transform_from("clearcoat-75");
        assert_eq!(s.clearcoat, Some(0.75));
    }

    #[test]
    fn clearcoat_roughness_25() {
        let s = transform_from("clearcoat-roughness-25");
        assert_eq!(s.clearcoat_perceptual_roughness, Some(0.25));
    }

    #[test]
    fn anisotropy_50() {
        let s = transform_from("anisotropy-50");
        assert_eq!(s.anisotropy_strength, Some(0.5));
    }

    #[test]
    fn transmission_75() {
        let s = transform_from("transmission-75");
        assert_eq!(s.specular_transmission, Some(0.75));
    }

    #[test]
    fn diffuse_transmission_25() {
        let s = transform_from("diffuse-transmission-25");
        assert_eq!(s.diffuse_transmission, Some(0.25));
    }

    // ── PBR arbitrary-only floats ────────────────────────────────────

    #[test]
    fn ior_arbitrary() {
        let s = transform_from("ior-[1.5]");
        assert_eq!(s.ior, Some(1.5));
    }

    #[test]
    fn thickness_arbitrary() {
        let s = transform_from("thickness-[0.5]");
        assert_eq!(s.thickness, Some(0.5));
    }

    #[test]
    fn emissive_exposure_arbitrary() {
        let s = transform_from("emissive-exposure-[0.8]");
        assert_eq!(s.emissive_exposure_weight, Some(0.8));
    }

    #[test]
    fn anisotropy_rotation_arbitrary() {
        let s = transform_from("anisotropy-rotation-[1.57]");
        assert_eq!(s.anisotropy_rotation, Some(1.57));
    }

    #[test]
    fn depth_bias_arbitrary() {
        let s = transform_from("depth-bias-[0.01]");
        assert_eq!(s.depth_bias, Some(0.01));
    }

    // ── PBR boolean toggles ──────────────────────────────────────────

    #[test]
    fn unlit_class() {
        let s = transform_from("unlit");
        assert_eq!(s.unlit, Some(true));
    }

    #[test]
    fn lit_class() {
        let s = transform_from("lit");
        assert_eq!(s.unlit, Some(false));
    }

    #[test]
    fn double_sided_class() {
        let s = transform_from("double-sided");
        assert_eq!(s.double_sided, Some(true));
    }

    #[test]
    fn fog_enabled_class() {
        let s = transform_from("fog-enabled");
        assert_eq!(s.fog_enabled, Some(true));
    }

    #[test]
    fn fog_disabled_class() {
        let s = transform_from("fog-disabled");
        assert_eq!(s.fog_enabled, Some(false));
    }

    // ── PBR alpha mode classes ───────────────────────────────────────

    #[test]
    fn alpha_blend_class() {
        let s = transform_from("alpha-blend");
        assert!(matches!(s.alpha_mode, Some(ByoAlphaMode::Blend)));
    }

    #[test]
    fn alpha_opaque_class() {
        let s = transform_from("alpha-opaque");
        assert!(matches!(s.alpha_mode, Some(ByoAlphaMode::Opaque)));
    }

    #[test]
    fn alpha_add_class() {
        let s = transform_from("alpha-add");
        assert!(matches!(s.alpha_mode, Some(ByoAlphaMode::Add)));
    }

    // ── Combined PBR ─────────────────────────────────────────────────

    #[test]
    fn combined_pbr_layer() {
        let s = transform_from(
            "base-zinc-800 emissive-red-500 metallic-100 roughness-25 \
             lit alpha-blend double-sided clearcoat-50 ior-[1.5]",
        );
        assert!(s.base_color.is_some());
        assert!(s.emissive_color.is_some());
        assert_eq!(s.metallic, Some(1.0));
        assert_eq!(s.perceptual_roughness, Some(0.25));
        assert_eq!(s.unlit, Some(false));
        assert!(matches!(s.alpha_mode, Some(ByoAlphaMode::Blend)));
        assert_eq!(s.double_sided, Some(true));
        assert_eq!(s.clearcoat, Some(0.5));
        assert_eq!(s.ior, Some(1.5));
    }

    // ── Format classes ──────────────────────────────────────────────

    #[test]
    fn format_rgba8unorm_srgb() {
        let s = transform_from("format-rgba8unorm-srgb");
        assert!(matches!(s.format, Some(ByoTextureFormat::Rgba8UnormSrgb)));
    }

    #[test]
    fn format_rgba8unorm() {
        let s = transform_from("format-rgba8unorm");
        assert!(matches!(s.format, Some(ByoTextureFormat::Rgba8Unorm)));
    }

    #[test]
    fn format_rgb10a2unorm() {
        let s = transform_from("format-rgb10a2unorm");
        assert!(matches!(s.format, Some(ByoTextureFormat::Rgb10a2Unorm)));
    }

    #[test]
    fn format_rgba16float() {
        let s = transform_from("format-rgba16float");
        assert!(matches!(s.format, Some(ByoTextureFormat::Rgba16Float)));
    }

    #[test]
    fn format_rgba32float() {
        let s = transform_from("format-rgba32float");
        assert!(matches!(s.format, Some(ByoTextureFormat::Rgba32Float)));
    }

    #[test]
    fn format_default_none() {
        let s = transform_from("lit alpha-blend");
        assert!(s.format.is_none());
    }

    // ── Transition classes (view-level) ─────────────────────────────

    #[test]
    fn transition_default() {
        let p = props_from("transition");
        assert!(p.tw_transition_property.is_some());
        assert_eq!(p.tw_transition_duration, Some(0.15));
        assert_eq!(p.tw_transition_easing, Some(EaseFn::SmoothStep));
    }

    #[test]
    fn transition_all() {
        let p = props_from("transition-all");
        assert!(matches!(
            p.tw_transition_property,
            Some(TransitionProperty::All)
        ));
        assert_eq!(p.tw_transition_duration, Some(0.15));
    }

    #[test]
    fn transition_colors() {
        let p = props_from("transition-colors");
        assert!(p.tw_transition_property.is_some());
        assert_eq!(p.tw_transition_duration, Some(0.15));
    }

    #[test]
    fn transition_opacity() {
        let p = props_from("transition-opacity");
        assert!(p.tw_transition_property.is_some());
    }

    #[test]
    fn transition_transform() {
        let p = props_from("transition-transform");
        assert!(p.tw_transition_property.is_some());
        assert_eq!(p.tw_transition_duration, Some(0.15));
        assert_eq!(p.tw_transition_easing, Some(EaseFn::SmoothStep));
    }

    #[test]
    fn transition_none() {
        let p = props_from("transition transition-none");
        assert!(p.tw_transition_property.is_none());
        assert!(p.tw_transition_duration.is_none());
        assert!(p.tw_transition_easing.is_none());
        assert!(p.tw_transition_delay.is_none());
    }

    #[test]
    fn ease_linear() {
        let p = props_from("transition ease-linear");
        assert_eq!(p.tw_transition_easing, Some(EaseFn::Linear));
    }

    #[test]
    fn ease_in() {
        let p = props_from("transition ease-in");
        assert_eq!(p.tw_transition_easing, Some(EaseFn::CubicIn));
    }

    #[test]
    fn ease_out() {
        let p = props_from("transition ease-out");
        assert_eq!(p.tw_transition_easing, Some(EaseFn::CubicOut));
    }

    #[test]
    fn ease_in_out() {
        let p = props_from("transition ease-in-out");
        assert_eq!(p.tw_transition_easing, Some(EaseFn::CubicInOut));
    }

    #[test]
    fn relief_depends_on_the_surface() {
        assert_eq!(props_from("relief-2").relief, Some(2.0));
        assert_eq!(props_from("-relief-[1.5]").relief, Some(-1.5));
        assert_eq!(props_from("mirror-40").mirror, Some(0.4));
        assert_eq!(props_from("bubble").bubble, Some(1.0));
        assert_eq!(props_from("bubble-40").bubble, Some(0.4));
        assert_eq!(props_from("bubbles").bubble, None);
        assert_eq!(props_from("film-60").film, Some(0.6));
        assert_eq!(props_from("cross-35").cross, Some(0.35));
        assert_eq!(props_from("ripple").ripple, Some(1.0));
        assert_eq!(props_from("ripple-50").ripple, Some(0.5));
        assert_eq!(props_from("emerge-0").emerge, Some(0.0));
        assert_eq!(props_from("curl-25").curl, Some(0.25));
        assert_eq!(
            props_from("splash").splash,
            parse_color_class("fg/12", None)
        );
        let white = props_from("splash splash-white/25").splash;
        assert_eq!(white.map(|c| c.alpha()), Some(0.25));
        assert_eq!(props_from("splash splash-none").splash, Some(Color::NONE));
        assert_eq!(props_from("splashing").splash, None);
        assert_eq!(props_from("chrome:relief-2").relief, None);
        let mut props = ViewFields::default();
        props.safe.is_chrome = true;
        apply_classes(&mut props, "chrome:relief-2");
        assert_eq!(props.relief, Some(2.0));
    }

    #[test]
    fn ease_physics_spring() {
        let p = props_from("transition-all ease-physics-spring");
        assert!(
            matches!(p.tw_transition_easing, Some(EaseFn::PhysicsSpring { stiffness, damping }) if (stiffness - 100.0).abs() < 0.01 && (damping - 12.0).abs() < 0.01)
        );
    }

    #[test]
    fn ease_physics_spring_bouncy() {
        let p = props_from("transition-all ease-physics-spring-bouncy");
        assert!(
            matches!(p.tw_transition_easing, Some(EaseFn::PhysicsSpring { stiffness, damping }) if (stiffness - 80.0).abs() < 0.01 && (damping - 6.0).abs() < 0.01)
        );
    }

    #[test]
    fn ease_physics_spring_stiff() {
        let p = props_from("transition-all ease-physics-spring-stiff");
        assert!(
            matches!(p.tw_transition_easing, Some(EaseFn::PhysicsSpring { stiffness, damping }) if (stiffness - 300.0).abs() < 0.01 && (damping - 24.0).abs() < 0.01)
        );
    }

    #[test]
    fn ease_physics_spring_soft() {
        let p = props_from("transition-all ease-physics-spring-soft");
        assert!(
            matches!(p.tw_transition_easing, Some(EaseFn::PhysicsSpring { stiffness, damping }) if (stiffness - 50.0).abs() < 0.01 && (damping - 8.0).abs() < 0.01)
        );
    }

    #[test]
    fn duration_150() {
        let p = props_from("transition duration-150");
        assert_eq!(p.tw_transition_duration, Some(0.15));
    }

    #[test]
    fn duration_300() {
        let p = props_from("transition duration-300");
        assert_eq!(p.tw_transition_duration, Some(0.3));
    }

    #[test]
    fn duration_1000() {
        let p = props_from("transition duration-1000");
        assert_eq!(p.tw_transition_duration, Some(1.0));
    }

    #[test]
    fn duration_arbitrary_ms() {
        let p = props_from("transition duration-[200ms]");
        assert_eq!(p.tw_transition_duration, Some(0.2));
    }

    #[test]
    fn duration_arbitrary_s() {
        let p = props_from("transition duration-[0.5s]");
        assert_eq!(p.tw_transition_duration, Some(0.5));
    }

    #[test]
    fn delay_100() {
        let p = props_from("transition delay-100");
        assert_eq!(p.tw_transition_delay, Some(0.1));
    }

    #[test]
    fn delay_arbitrary_ms() {
        let p = props_from("transition delay-[500ms]");
        assert_eq!(p.tw_transition_delay, Some(0.5));
    }

    #[test]
    fn transition_combined() {
        let p = props_from("transition-all duration-500 ease-out delay-100");
        assert!(matches!(
            p.tw_transition_property,
            Some(TransitionProperty::All)
        ));
        assert_eq!(p.tw_transition_duration, Some(0.5));
        assert_eq!(p.tw_transition_easing, Some(EaseFn::CubicOut));
        assert_eq!(p.tw_transition_delay, Some(0.1));
    }

    // ── Transition classes (transform/layer-level) ──────────────────

    #[test]
    fn transform_transition_default() {
        let s = transform_from("transition lit");
        assert!(s.tw_transition_property.is_some());
        assert_eq!(s.tw_transition_duration, Some(0.15));
        assert_eq!(s.tw_transition_easing, Some(EaseFn::SmoothStep));
    }

    #[test]
    fn transform_transition_all_with_duration() {
        let s = transform_from("transition-all duration-700 ease-in");
        assert!(matches!(
            s.tw_transition_property,
            Some(TransitionProperty::All)
        ));
        assert_eq!(s.tw_transition_duration, Some(0.7));
        assert_eq!(s.tw_transition_easing, Some(EaseFn::CubicIn));
    }

    #[test]
    fn transform_transition_none_clears() {
        let s = transform_from("transition-all duration-500 transition-none");
        assert!(s.tw_transition_property.is_none());
        assert!(s.tw_transition_duration.is_none());
    }

    #[test]
    fn transform_delay() {
        let s = transform_from("transition delay-[250ms]");
        assert_eq!(s.tw_transition_delay, Some(0.25));
    }

    #[test]
    fn transform_physics_spring() {
        let s = transform_from("transition-all ease-physics-spring");
        assert!(matches!(
            s.tw_transition_easing,
            Some(EaseFn::PhysicsSpring { .. })
        ));
    }

    // ── Width / Height classes ───────────────────────────────────────

    #[test]
    fn transform_w_64() {
        let s = transform_from("w-64");
        assert_eq!(s.width.unwrap().0, Val::Px(256.0));
    }

    #[test]
    fn transform_h_48() {
        let s = transform_from("h-48");
        assert_eq!(s.height.unwrap().0, Val::Px(192.0));
    }

    #[test]
    fn transform_w_full() {
        let s = transform_from("w-full");
        assert_eq!(s.width.unwrap().0, Val::Percent(100.0));
    }

    #[test]
    fn transform_h_screen() {
        let s = transform_from("h-screen");
        assert_eq!(s.height.unwrap().0, Val::Vh(100.0));
    }

    #[test]
    fn transform_w_arbitrary() {
        let s = transform_from("w-[200px]");
        assert_eq!(s.width.unwrap().0, Val::Px(200.0));
    }

    #[test]
    fn transform_h_arbitrary() {
        let s = transform_from("h-[50%]");
        assert_eq!(s.height.unwrap().0, Val::Percent(50.0));
    }

    // ── Order classes ────────────────────────────────────────────────

    #[test]
    fn transform_order_5() {
        let s = transform_from("order-5");
        assert_eq!(s.order, Some(5));
    }

    #[test]
    fn transform_order_0() {
        let s = transform_from("order-0");
        assert_eq!(s.order, Some(0));
    }

    #[test]
    fn transform_neg_order() {
        let s = transform_from("-order-3");
        assert_eq!(s.order, Some(-3));
    }

    #[test]
    fn transform_order_scale_arbitrary() {
        let s = transform_from("order-scale-[0.01]");
        assert_eq!(s.order_scale, Some(0.01));
    }

    // ── Order mode classes ───────────────────────────────────────────

    #[test]
    fn transform_order_translate_z() {
        let s = transform_from("order-translate-z");
        assert!(matches!(s.order_mode, Some(ByoOrderMode::TranslateZ)));
    }

    #[test]
    fn transform_order_depth_bias() {
        let s = transform_from("order-depth-bias");
        assert!(matches!(s.order_mode, Some(ByoOrderMode::DepthBias)));
    }

    #[test]
    fn transform_order_mode_none() {
        let s = transform_from("order-none");
        assert!(matches!(s.order_mode, Some(ByoOrderMode::None)));
    }

    // ── Cull mode classes ────────────────────────────────────────────

    #[test]
    fn cull_none_class() {
        let s = transform_from("cull-none");
        assert!(matches!(s.cull_mode, Some(ByoCullMode::None)));
    }

    #[test]
    fn cull_front_class() {
        let s = transform_from("cull-front");
        assert!(matches!(s.cull_mode, Some(ByoCullMode::Front)));
    }

    #[test]
    fn cull_back_class() {
        let s = transform_from("cull-back");
        assert!(matches!(s.cull_mode, Some(ByoCullMode::Back)));
    }

    // ── Box shadow classes ─────────────────────────────────────────

    #[test]
    fn shadow_sm_preset() {
        let p = props_from("shadow-sm");
        let shadows = p.tw_box_shadow.unwrap();
        assert_eq!(shadows.len(), 1);
        assert_eq!(shadows[0].y_offset, Val::Px(1.0));
        assert_eq!(shadows[0].blur_radius, Val::Px(2.0));
    }

    #[test]
    fn shadow_lg_preset() {
        let p = props_from("shadow-lg");
        let shadows = p.tw_box_shadow.unwrap();
        assert_eq!(shadows.len(), 2);
        assert_eq!(shadows[0].blur_radius, Val::Px(15.0));
        assert_eq!(shadows[1].blur_radius, Val::Px(6.0));
    }

    #[test]
    fn shadow_2xl_preset() {
        let p = props_from("shadow-2xl");
        let shadows = p.tw_box_shadow.unwrap();
        assert_eq!(shadows.len(), 1);
        assert_eq!(shadows[0].y_offset, Val::Px(25.0));
    }

    #[test]
    fn shadow_none_clears() {
        let p = props_from("shadow-lg shadow-none");
        let shadows = p.tw_box_shadow.unwrap();
        assert!(shadows.is_empty());
    }

    #[test]
    fn shadow_inner_is_inset() {
        let p = props_from("shadow-inner");
        let shadows = p.tw_box_shadow.unwrap();
        assert_eq!(shadows.len(), 1);
        assert!(shadows[0].inset);
    }

    #[test]
    fn rings() {
        use crate::style::resolve_box_shadow;
        let shadows = resolve_box_shadow(&props_from("shadow-sm ring-2 ring-blue-500"));
        let ring = shadows.last().unwrap();
        assert!(shadows.len() > 1);
        assert_eq!(ring.spread_radius, Val::Px(2.0));
        assert_eq!(Some(ring.color), parse_color_class("blue-500", None));
        assert!(resolve_box_shadow(&props_from("rounded")).is_empty());
    }

    #[test]
    fn shadow_color_sets_tw_shadow_color() {
        let p = props_from("shadow-blue-500");
        assert!(p.tw_shadow_color.is_some());
    }

    #[test]
    fn shadow_color_full_replace_not_alpha_preserving() {
        // In Tailwind, shadow-lg shadow-blue-500 replaces the shadow color
        // entirely — the preset's rgba(0,0,0,0.1) alpha is NOT preserved.
        // The color utility sets the full color (100% alpha for palette colors).
        use crate::style::resolve_box_shadow;

        let p = props_from("shadow-lg shadow-blue-500");
        let resolved = resolve_box_shadow(&p);
        assert_eq!(resolved.len(), 2);
        for shadow in &resolved {
            let c = shadow.color.to_srgba();
            // blue-500 = #3b82f6, should be at full opacity
            assert!(
                (c.alpha - 1.0).abs() < 0.02,
                "Shadow color alpha should be 1.0 (full replace), got {}",
                c.alpha
            );
            // Verify it's actually blue (not black)
            assert!(c.blue > 0.9, "Should be blue, got blue={}", c.blue);
        }
    }

    #[test]
    fn shadow_color_with_opacity_modifier() {
        // shadow-blue-500/50 should produce blue at 50% alpha
        use crate::style::resolve_box_shadow;

        let p = props_from("shadow-lg shadow-blue-500/50");
        let resolved = resolve_box_shadow(&p);
        assert_eq!(resolved.len(), 2);
        for shadow in &resolved {
            let c = shadow.color.to_srgba();
            assert!(
                (c.alpha - 0.5).abs() < 0.02,
                "Expected alpha ~0.5, got {}",
                c.alpha
            );
            assert!(c.blue > 0.9);
        }
    }

    // ── Combined sizing + order + cull ───────────────────────────────

    #[test]
    fn combined_layer_classes() {
        let s = transform_from(
            "w-[1280px] h-[720px] order-2 order-scale-[0.01] \
             order-depth-bias cull-none metallic-50",
        );
        assert_eq!(s.width.unwrap().0, Val::Px(1280.0));
        assert_eq!(s.height.unwrap().0, Val::Px(720.0));
        assert_eq!(s.order, Some(2));
        assert_eq!(s.order_scale, Some(0.01));
        assert!(matches!(s.order_mode, Some(ByoOrderMode::DepthBias)));
        assert!(matches!(s.cull_mode, Some(ByoCullMode::None)));
        assert_eq!(s.metallic, Some(0.5));
    }
}
