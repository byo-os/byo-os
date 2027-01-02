//! Expansion logic — generates compositor-native view/text trees from control props.

use std::io;

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::localized::second::{self, Kind};

use std::collections::HashMap;

use crate::aria;
use crate::keys;
use crate::phone;
use crate::refresh;
use crate::rows::draw_second_in;
use crate::signs::Sign;
use crate::state::{ControlState, KindState};

fn button_size_classes(size: &str) -> (&'static str, &'static str) {
    // Returns (padding classes, text size class)
    match size {
        // They are too low for a finger otherwise.
        "sm" => ("px-control-sm h-control-sm phone:h-control", "text-xs"),
        "lg" => ("px-control-lg h-control-lg", "text-sm"),
        "xl" => ("px-control-xl h-control-xl", "text-base"),
        // "md" and default
        _ => ("px-control h-control", "text-sm"),
    }
}

/// How high something is that can be next to a button of this size
pub fn control_height(size: &str) -> &'static str {
    match size {
        "sm" => "h-control-sm phone:h-control",
        "lg" => "h-control-lg",
        "xl" => "h-control-xl",
        _ => "h-control",
    }
}

/// How large text in it is
pub fn control_text(size: &str) -> &'static str {
    button_size_classes(size).1
}

/// What a disabled control still wants to know if it had the focus
const BLUR: &str = "focus,blur";

/// What a part of a button is, whose look the theme decides: a button, of which kind, and what
/// happens to it. What comes later counts more.
fn button_skins(state: &ControlState, part: &str) -> String {
    let variant = match state.props.get("variant").map(String::as_str) {
        Some("primary") => "-primary",
        Some("danger") => "-danger",
        Some("ghost") => "-ghost",
        Some("row") => "-row",
        _ => "",
    };
    let is_held = state.props.get("pressed").is_some_and(|v| v != "false");
    let happens = if state.disabled {
        "-disabled"
    } else if state.pressed() || is_held {
        "-pressed"
    } else if state.hover() && part.is_empty() {
        "-hover"
    } else {
        ""
    };
    let mut skins = format!("skin-button{part}");
    if variant == "-row" {
        // It never looks like a button, whatever these are in a theme.
        return match happens.is_empty() {
            true => format!("skin-button-row{part}"),
            false => format!("skin-button-row{part} skin-button-row{part}{happens}"),
        };
    }
    if !variant.is_empty() {
        skins += &format!(" skin-button{variant}{part}");
    }
    // All labels move in the same way.
    let is_pressed_label = !part.is_empty() && happens == "-pressed";
    let variant = if is_pressed_label { "" } else { variant };
    if !happens.is_empty() {
        skins += &format!(" skin-button{variant}{part}{happens}");
    }
    skins
}

fn button_size(state: &ControlState) -> &str {
    state.props.get("size").map_or("md", String::as_str)
}

/// What a button shows instead of its label. Those with a color of their own always have text, as there
/// are only colors for that in each theme.
pub fn sign_of(state: &ControlState) -> Option<Sign> {
    let get = |name: &str| state.props.get(name).map_or("", String::as_str);
    let has_color = matches!(get("variant"), "primary" | "danger") || !get("tone").is_empty();
    Sign::of_button(get("sign")).filter(|_| !has_color)
}

/// What a control is called for those who can't see its label
pub fn spoken(state: &ControlState) -> &str {
    let get = |name: &str| state.props.get(name).map_or("", String::as_str);
    match (get("aria-label"), sign_of(state)) {
        ("", Some(_)) => get("label"),
        (own, _) => own,
    }
}

/// Build the root class string for a button given its current state.
pub fn button_root_class(state: &ControlState) -> String {
    let pad = match (sign_of(state), button_size(state)) {
        (None, size) => button_size_classes(size).0,
        // They are square.
        (Some(_), "sm") => "w-control-sm phone:w-control h-control-sm phone:h-control shrink-0",
        (Some(_), "lg") => "w-control-lg h-control-lg shrink-0",
        (Some(_), "xl") => "w-control-xl h-control-xl shrink-0",
        (Some(_), _) => "w-control h-control shrink-0",
    };
    let skins = button_skins(state, "");
    let mut class = format!("inline-flex items-center justify-center {pad} {skins}");
    if is_stacked(state) {
        class.push_str(STACKED);
    }
    if state.shows_focus() {
        class.push_str(" skin-button-focus");
    }
    // What the app says about its place and size counts more.
    if let Some(more) = state.props.get("class") {
        class.push(' ');
        class.push_str(more);
    }
    class
}

fn button_label_class(state: &ControlState) -> String {
    let text_size = control_text(button_size(state));
    let skins = button_skins(state, "-label");
    format!("{text_size} whitespace-nowrap {skins}")
}

/// Emit the expansion for a button.
pub fn expand_button<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let id = &state.id_prefix;
    let label = state.props.get("label").map(|s| s.as_str()).unwrap_or("");
    let root_class = button_root_class(state);
    if let Some(sign) = sign_of(state) {
        return expand_sign(em, state, sign, root_class);
    }
    let text_class = button_label_class(state);
    let name = spoken(state);
    let icon = state.props.get("icon").map_or("", String::as_str);
    let look = match (label.is_empty(), state.disabled) {
        (true, false) => "shrink-0",
        (false, false) => "shrink-0 me-1",
        (true, true) => "shrink-0 opacity-50",
        (false, true) => "shrink-0 me-1 opacity-50",
    };
    let size = match button_size(state) {
        "sm" => "12",
        "lg" | "xl" => "16",
        _ => "14",
    };

    byo_write!(em,
        +view {format!("{id}-root")} class={root_class}
            if !state.disabled {
                events={keys::EVENTS}
                pointer-events=auto
                focusable=controls
            } else {
                if state.has_focus { events={BLUR} }
            }
            if crate::toolbar::opens_menu(state) { touch-action=none aria-haspopup=menu }
            if !name.is_empty() { aria-label={name} }
            role=button
            if state.disabled { aria-disabled=true }
        {
            if !icon.is_empty() { +icon {format!("{id}-icon")} name={icon} size={size} class={look} }
            +text {format!("{id}-label")} content={label} class={text_class}
        }
    )?;
    if second::is_on() {
        patch_second(em, state)
    } else {
        Ok(())
    }
}

/// Whether it has a label that one sees
fn shows_text(state: &ControlState) -> bool {
    let has = |name: &str| state.props.get(name).is_some_and(|v| !v.is_empty());
    let is_bubble = crate::toolbar::is_ours(state);
    has("label") && sign_of(state).is_none() && !(is_bubble && has("icon"))
}

/// What a button with two labels above each other has
pub const STACKED: &str = " flex-col gap-px";

/// Whether a large button has both of its labels above each other. Next to an icon, they stay in one line.
pub fn is_stacked(state: &ControlState) -> bool {
    let get = |name: &str| state.props.get(name).map_or("", String::as_str);
    let is_large = matches!(get("size"), "lg" | "xl");
    let has_space = !crate::toolbar::is_ours(state) || crate::toolbar::has_space(state);
    let can = is_large && has_space && shows_text(state) && get("icon").is_empty();
    can && second::of(Kind::LargeButton, get("second"), get("label")).is_some()
}

/// The label of a button in the second language, next to the other one
pub fn patch_second<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let get = |name: &str| state.props.get(name).map_or("", String::as_str);
    let id = format!("{}-second", state.id_prefix);
    let kind = match get("size") {
        "lg" | "xl" => Kind::LargeButton,
        _ => Kind::Button,
    };
    let is_bubble = crate::toolbar::is_ours(state);
    if state.is_native || !shows_text(state) || is_bubble && !crate::toolbar::has_space(state) {
        return Ok(());
    }
    let root = match is_bubble {
        true => crate::toolbar::look_part(state),
        false => format!("{}-root", state.id_prefix),
    };
    // It can be there already, and have had another shape.
    let look = match is_bubble {
        true => crate::toolbar::root_class(state),
        false => button_root_class(state),
    };
    let look = [Prop::val("class", look)];
    if !second::is_on() {
        em.patch("view", &root, &look)?;
        return em.destroy("text", &id);
    }
    em.patch_with("view", &root, &look, |em| {
        // The colors of its label fit to what is behind it.
        let skins = match is_bubble {
            true => crate::toolbar::label_skins(state),
            false => button_skins(state, "-label"),
        };
        let skins = format!("skin-second-label {skins}");
        let place = if is_stacked(state) {
            "leading-none"
        } else {
            "ms-1.5"
        };
        let skins = format!("{place} {skins}");
        draw_second_in(em, &id, kind, get("second"), get("label"), &skins)
    })
}

fn expand_sign<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    sign: Sign,
    root_class: String,
) -> io::Result<()> {
    let id = &state.id_prefix;
    let mut root = vec![Prop::val("class", root_class)];
    if !state.disabled {
        root.extend([
            Prop::val("events", keys::EVENTS),
            Prop::val("pointer-events", "auto"),
        ]);
        root.extend(keys::focusable(false));
    } else if state.has_focus {
        root.push(Prop::val("events", BLUR));
    }
    let name = spoken(state);
    if !name.is_empty() {
        root.push(Prop::val("aria-label", name.to_owned()));
    }
    root.push(aria::role("button"));
    root.extend(aria::disabled(state.disabled));
    let color = match state.disabled {
        true => "skin-button-sign skin-button-sign-disabled",
        false => "skin-button-sign",
    };
    em.upsert_with("view", &format!("{id}-root"), &root, |em| {
        sign.draw_in(em, true, color, |part| format!("{id}-sign{part}"))
    })
}

/// Build the checkbox box class string.
fn checkbox_box_class(state: &ControlState) -> String {
    let checked = state.checked().unwrap_or(false) || state.is_mixed();
    let mut class =
        String::from("w-check h-check shrink-0 flex items-center justify-center skin-checkbox");
    if checked {
        class.push_str(" skin-checkbox-on");
    }
    class.push_str(match (state.disabled, state.hover(), checked) {
        (true, ..) => " skin-checkbox-disabled",
        (_, true, true) => " skin-checkbox-on-hover",
        (_, true, false) => " skin-checkbox-hover",
        _ => "",
    });
    if state.shows_focus() {
        class.push_str(" skin-focus-ring");
    }
    class
}

/// The tick, as two edges of a box that is turned, unless the theme has another sign. Characters
/// aren't in the middle of what they are drawn into, and look different in each font.
/// `services/toolkits` has the same shape. It stays as it is in an interface that is turned for Mongolian.
fn tick_class(state: &ControlState) -> &'static str {
    match state.checked().unwrap_or(false) {
        true => "flow-horizontal shrink-0 skin-checkbox-sign",
        false if state.is_mixed() => "shrink-0 skin-checkbox-mixed",
        false => "hidden",
    }
}

fn checked_name(state: &ControlState) -> &'static str {
    match state.checked().unwrap_or(false) {
        true => "true",
        false if state.is_mixed() => "mixed",
        false => "false",
    }
}

/// The colors of the text next to a control
pub fn label_skins(is_disabled: bool) -> &'static str {
    match is_disabled {
        true => "skin-control-label skin-control-label-disabled",
        false => "skin-control-label",
    }
}

/// Emit the expansion for a checkbox.
pub fn expand_checkbox<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let id = &state.id_prefix;
    let label = state.props.get("label").map(|s| s.as_str()).unwrap_or("");

    let mut root_class = String::from("inline-flex items-center gap-group");
    if state.disabled {
        root_class.push_str(" skin-control-disabled");
    }

    let box_class = checkbox_box_class(state);
    let tick = tick_class(state);

    let label_class = format!("text-sm {}", label_skins(state.disabled));
    let name = spoken(state);

    byo_write!(em,
        +view {format!("{id}-root")} class={root_class}
            if !state.disabled {
                events={keys::EVENTS}
                pointer-events=auto
                focusable=controls
            } else {
                if state.has_focus { events={BLUR} }
            }
            if !name.is_empty() { aria-label={name} }
            role=checkbox
            aria-checked={checked_name(state)}
            if state.disabled { aria-disabled=true }
        {
            +view {format!("{id}-box")} class={box_class} {
                +view {format!("{id}-check")} class={tick}
            }
            +text {format!("{id}-label")} content={label} class={label_class}
        }
    )
}

fn slider_line_class(state: &ControlState) -> &'static str {
    match state.shows_focus() {
        true => "h-track skin-slider-track skin-focus-ring",
        false => "h-track skin-slider-track",
    }
}

fn slider_fill_class(state: &ControlState) -> &'static str {
    let is_part = state.slider_filled().is_some();
    match !state.disabled && (state.pressed() || state.hover()) {
        true if is_part => {
            "relative h-full skin-slider-fill skin-slider-fill-hover skin-slider-fill-part"
        }
        false if is_part => "relative h-full skin-slider-fill skin-slider-fill-part",
        true => "h-full skin-slider-fill skin-slider-fill-hover",
        false => "h-full skin-slider-fill",
    }
}

/// The line before the knob and after it, for themes that leave a gap next to the knob. The fill goes from another
/// place than the start with `from`, so neither of them has its color then.
const SLIDER_REST: &str = "absolute top-0 end-0 h-full pointer-events-none skin-slider-rest";

fn slider_done_class(state: &ControlState) -> &'static str {
    match state.slider_filled() {
        Some(_) => {
            "absolute top-0 start-0 h-full pointer-events-none skin-slider-done skin-slider-done-plain"
        }
        None => "absolute top-0 start-0 h-full pointer-events-none skin-slider-done",
    }
}

/// With more of them, nobody could tell them apart.
const MOST_TICKS: f64 = 21.0;

/// How many lines there are below a slider, if the theme has any: as many as `ticks` says, or one for each
/// step.
pub fn slider_ticks(state: &ControlState) -> usize {
    let asked = state
        .props
        .get("ticks")
        .and_then(|t| crate::state::number(t));
    let steps = (state.slider_max() - state.slider_min()) / state.slider_step();
    let ticks = asked.unwrap_or(steps + 1.0).round();
    match (2.0..=MOST_TICKS).contains(&ticks) {
        true => ticks as usize,
        false => 0,
    }
}

/// Around the line of a slider: what one can press is higher than the line, without taking space for that.
const SLIDER_TRACK: &str = "flex flex-col py-1 -my-1";

/// Emit the expansion for a slider.
pub fn expand_slider<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let id = &state.id_prefix;
    let label = state.props.get("label").map(|s| s.as_str()).unwrap_or("");
    let value = state.slider_position().unwrap_or(50.0);
    let pct = state.slider_pct();

    let mut root_class = String::from("flex flex-col gap-1");
    if state.disabled {
        root_class.push_str(" skin-control-disabled");
    }
    if let Some(class) = state.props.get("class") {
        root_class.push(' ');
        root_class.push_str(class);
    }

    let filled = state.slider_filled();
    let length = filled.map_or(pct, |(_, length)| length);

    let value_display = format_value(value, state.slider_step());
    // Apps can say it in their own way next to it.
    let header_class = match state.props.contains_key("plain") {
        true => "hidden",
        false => "flex justify-between",
    };

    let label_class = if state.disabled {
        "text-sm text-fg-muted/40"
    } else {
        "text-sm text-fg-muted"
    };
    let value_class = format!("text-sm {}", label_skins(state.disabled));
    let name = spoken(state);
    let ticks = slider_ticks(state);
    let mark = state.slider_mark_pct();
    // What is around it is its outline, so that it can have any shape.
    let pointed = |part: &str| match ticks > 0 {
        true => format!("skin-slider-{part} skin-slider-{part}-ticks"),
        false => format!("skin-slider-{part}"),
    };
    let face = format!(
        "absolute left-px right-px top-px bottom-px flex flex-row items-start justify-center {}",
        pointed("face")
    );
    let knob = format!("absolute pointer-events-none {}", pointed("knob"));
    let grip = format!("shrink-0 {}", pointed("grip"));

    byo_write!(em,
        +view {format!("{id}-root")} class={root_class}
            if !state.disabled {
                events={keys::KEY_EVENTS}
                focusable=controls
                focus-group
                focus-enter
            } else {
                if state.has_focus { events={BLUR} }
            }
            aria-label={if name.is_empty() { label } else { name }}
            role=slider
            aria-valuenow={value_display.as_str()}
            aria-valuemin={state.slider_min().to_string()}
            aria-valuemax={state.slider_max().to_string()}
            if state.disabled { aria-disabled=true }
        {
            +view {format!("{id}-header")} class={header_class} {
                +text {format!("{id}-label")} content={label} class={label_class}
                +text {format!("{id}-value")} content={value_display.as_str()} class={value_class}
            }
            +view {format!("{id}-track")} class={SLIDER_TRACK}
                if !state.disabled {
                    events="pointerdown,pointermove,pointerup"
                    pointer-events=auto
                }
            {
                +view {format!("{id}-line")} class={slider_line_class(state)} {
                    +view {format!("{id}-rest")} class={SLIDER_REST} start={format!("{pct:.1}%")}
                    +view {format!("{id}-done")}
                        class={slider_done_class(state)}
                        end={format!("{:.1}%", 100.0 - pct)}
                    +view {format!("{id}-fill")}
                        class={slider_fill_class(state)}
                        width={format!("{length:.1}%")}
                        if let Some((from, _)) = filled { start={format!("{from:.1}%")} }
                    if let Some(mark) = mark {
                        +view {format!("{id}-mark")}
                            class="absolute pointer-events-none skin-slider-mark"
                            start={format!("{mark:.1}%")}
                    }
                    +view {format!("{id}-knob")}
                        class={knob}
                        start={format!("{pct:.1}%")}
                    {
                        +view {format!("{id}-face")} class={face} {
                            +view {format!("{id}-grip")} class={grip}
                        }
                    }
                }
            }
            if ticks > 0 {
                +view {format!("{id}-ticks")}
                    class="w-full flex-row justify-between pointer-events-none skin-slider-ticks"
                {
                    for i in 0..ticks {
                        +view {format!("{id}-tick{i}")} class="shrink-0 skin-slider-tick"
                    }
                }
            }
        }
    )
}

/// Format a slider's value for display, with as many decimals as its steps have.
pub fn format_value(v: f64, step: f64) -> String {
    let step = step.to_string();
    let decimals = step.split_once('.').map_or(0, |(_, d)| d.len());
    let text = format!("{v:.*}", decimals.clamp(1, 6));
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

/// Emit a patch for button hover/press state change (lightweight, no re-expand).
pub fn patch_button_state<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let id = &state.id_prefix;
    let class = button_root_class(state);
    // The color of a sign doesn't change below the pointer.
    if sign_of(state).is_some() {
        return byo_write!(em, @view {format!("{id}-root")} class={class});
    }
    let label_class = button_label_class(state);
    byo_write!(em,
        @view {format!("{id}-root")} class={class}
        @text {format!("{id}-label")} class={label_class}
    )
}

/// Emit a patch for checkbox visual state (hover, checked).
pub fn patch_checkbox_state<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let id = &state.id_prefix;
    let box_class = checkbox_box_class(state);
    let tick = tick_class(state);

    byo_write!(em,
        @view {format!("{id}-root")} aria-checked={checked_name(state)}
        @view {format!("{id}-box")} class={box_class}
        @view {format!("{id}-check")} class={tick}
    )
}

/// Emit a patch for slider visual state (value, hover).
pub fn patch_slider_state<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let id = &state.id_prefix;
    let value = state.slider_position().unwrap_or(50.0);
    let pct = state.slider_pct();

    let filled = state.slider_filled();
    let length = filled.map_or(pct, |(_, length)| length);

    let value_display = format_value(value, state.slider_step());

    byo_write!(em,
        @view {format!("{id}-root")} aria-valuenow={value_display.as_str()}
        @text {format!("{id}-value")} content={value_display.as_str()}
        @view {format!("{id}-fill")}
            class={slider_fill_class(state)}
            width={format!("{length:.1}%")}
            if let Some((from, _)) = filled { start={format!("{from:.1}%")} }
        @view {format!("{id}-line")} class={slider_line_class(state)}
        @view {format!("{id}-rest")} start={format!("{pct:.1}%")}
        @view {format!("{id}-done")}
            class={slider_done_class(state)}
            end={format!("{:.1}%", 100.0 - pct)}
        @view {format!("{id}-knob")} start={format!("{pct:.1}%")}
    )
}

// ---------------------------------------------------------------------------
// Scrollbar
// ---------------------------------------------------------------------------

/// Minimum thumb size as a percentage of the track.
const MIN_THUMB_PCT: f64 = 5.0;

/// Minimum thumb size during overscroll squeeze, in logical pixels.
const MIN_SQUEEZE_THUMB_PX: f64 = 20.0;

/// Compute scrollbar thumb position and size as percentages.
/// Returns (offset_pct, thumb_pct) accounting for overscroll squeeze.
fn scrollbar_thumb_geometry(state: &ControlState) -> (f64, f64) {
    let KindState::Scrollbar {
        content_size,
        viewport_size,
        scroll_overflow,
        ..
    } = &state.kind_state
    else {
        return (0.0, 100.0);
    };
    let content_size = *content_size;
    let viewport_size = *viewport_size;
    let scroll_position = state
        .props
        .get("scroll-position")
        .and_then(|v| crate::state::number(v))
        .unwrap_or(0.0);
    let overflow = *scroll_overflow;

    if content_size <= viewport_size || content_size <= 0.0 {
        // Content fits in viewport — full-size thumb
        return (0.0, 100.0);
    }

    let thumb_pct = (viewport_size / content_size * 100.0).clamp(MIN_THUMB_PCT, 100.0);
    let max_scroll = content_size - viewport_size;
    let scroll_ratio = if max_scroll > 0.0 {
        (scroll_position / max_scroll).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let offset_pct = scroll_ratio * (100.0 - thumb_pct);

    // Overscroll squeeze: shrink thumb proportional to overflow relative to viewport
    if overflow.abs() > 0.5 && viewport_size > 0.0 {
        let min_squeeze_pct = MIN_SQUEEZE_THUMB_PX / viewport_size * 100.0;
        let squeeze_ratio = (overflow.abs() / viewport_size).min(1.0);
        let squeeze_pct = thumb_pct * squeeze_ratio;
        let squeezed_thumb = (thumb_pct - squeeze_pct).max(min_squeeze_pct).min(100.0);

        if overflow > 0.0 {
            // Past end: thumb squeezes upward from the bottom
            let bottom_edge = offset_pct + thumb_pct;
            let squeezed_offset = bottom_edge - squeezed_thumb;
            (
                squeezed_offset.clamp(0.0, 100.0 - squeezed_thumb),
                squeezed_thumb,
            )
        } else {
            // Past start: thumb squeezes downward from the top
            (
                offset_pct.clamp(0.0, 100.0 - squeezed_thumb),
                squeezed_thumb,
            )
        }
    } else {
        (offset_pct, thumb_pct)
    }
}

/// Given to a scroll-view if the theme wants scroll bars that are always there, next to what they scroll
pub const ALWAYS: &str = "always";
/// Given to scroll-views and scroll bars if the theme wants buttons at the ends of them: `ends`, `together` for
/// both after the track, or `thumb`
pub const ARROWS: &str = "arrows";
pub const TOGETHER: &str = "together";
/// They are on a knob that goes along the bar. How much of the content one sees is only a line behind it, and at the
/// ends of the bar are small buttons that go to the start and to the end.
pub const ON_KNOB: &str = "thumb";
/// The length of that knob, and what the buttons at both ends take, in pixels
const KNOB: f64 = 48.0;
const ANCHORS: f64 = 16.0;
/// Given to a scroll bar that ends before the corner where it would meet another one
const CORNER: &str = "corner";
/// Given to scroll-views and scroll bars if the theme wants the one that goes up and down at the left
pub const AT_LEFT: &str = "mirrored";
/// Given to a scroll bar that would take space, while there is nothing to scroll
const AWAY: &str = "away";
/// An app says that something lies on top of the edges of a scroll-view, such as a toolbar. The bars are where nothing
/// does, which its safe area says.
const COVERED: &str = "covered";
/// How much of what one sees a press on the track goes on by
const PAGE: f64 = 0.9;

/// Resolve the scrollbar style: "modern", "classic", or "auto" (what the theme says, which is
/// "modern" without one).
pub fn resolve_scrollbar_style(props: &HashMap<String, String>) -> &'static str {
    bar_style(props, "style")
}

pub fn bar_style(props: &HashMap<String, String>, name: &str) -> &'static str {
    match props.get(name).map(String::as_str) {
        Some("none") => "none",
        Some("classic") => "classic",
        Some("modern") => "modern",
        _ if props.contains_key(ALWAYS) => "classic",
        _ => "modern",
    }
}

/// Whether all of the content can be seen
fn has_nothing_to_scroll(state: &ControlState) -> bool {
    match &state.kind_state {
        KindState::Scrollbar {
            content_size,
            viewport_size,
            ..
        } => content_size <= viewport_size,
        _ => true,
    }
}

/// How far to scroll for a press on the track: a page towards it, or nothing if the thumb is there.
pub fn page_step(state: &ControlState, pressed_at: f64) -> f64 {
    let KindState::Scrollbar { viewport_size, .. } = &state.kind_state else {
        return 0.0;
    };
    let (start, size) = match (is_on_knob(state), knob_way(state)) {
        (true, Some(way)) => {
            let track = way + KNOB;
            let start = knob_offset(state) / 100.0 * way;
            (start / track * 100.0, KNOB / track * 100.0)
        }
        _ => scrollbar_thumb_geometry(state),
    };
    let page = viewport_size * PAGE;
    match pressed_at * 100.0 {
        at if at < start => -page,
        at if at > start + size => page,
        _ => 0.0,
    }
}

/// What the thumb is, whose look the theme decides. That it is hidden is a color, too, so that it
/// can fade.
fn scrollbar_thumb_skins(state: &ControlState, style: &str) -> &'static str {
    let hidden = "skin-scroll-thumb skin-scroll-thumb-hidden";
    let KindState::Scrollbar {
        thumb_pressed,
        thumb_hover,
        track_hover,
        fade_visible,
        ..
    } = &state.kind_state
    else {
        return hidden;
    };
    let is_classic = style == "classic";
    // There is nothing to scroll, or it has faded.
    if has_nothing_to_scroll(state) || !(is_classic || *fade_visible) {
        return hidden;
    }
    if *thumb_pressed {
        "skin-scroll-thumb skin-scroll-thumb-pressed"
    } else if *thumb_hover || (*track_hover && !is_classic) {
        "skin-scroll-thumb skin-scroll-thumb-hover"
    } else {
        "skin-scroll-thumb"
    }
}

/// Compute the `transition` wire prop for the scrollbar track.
/// Modern scrollbars transition both color and size; classic returns empty (no transition).
fn scrollbar_track_transition(style: &str, is_vertical: bool) -> &'static str {
    match style {
        "classic" => "",
        _ => {
            if is_vertical {
                "background-color 300ms ease-out, width 300ms ease-out"
            } else {
                "background-color 300ms ease-out, height 300ms ease-out"
            }
        }
    }
}

/// Emit the expansion for a scrollbar.
pub fn expand_scrollbar<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let KindState::Scrollbar { fade_visible, .. } = &state.kind_state else {
        return Ok(());
    };
    let id = &state.id_prefix;
    let is_vertical = state.is_vertical();
    let style = state.scrollbar_style();

    let (offset_pct, thumb_pct) = scrollbar_thumb_geometry(state);

    // Classic scrollbars are always interactive.
    // Modern scrollbars are only interactive when faded in.
    let interactive = style == "classic" || *fade_visible;
    let pe = if interactive { "auto" } else { "none" };

    // Modern track transitions both color and size (width for vertical, height for horizontal).
    let track_transition = scrollbar_track_transition(style, is_vertical);
    let classes = scrollbar_classes(state, style);
    let is_on_knob = is_on_knob(state);
    let has_arrows = has_arrows(state) && !is_on_knob;
    let is_classic = style == "classic";
    // A press on the track goes on until it is released.
    let track_events = match is_classic {
        true => "pointerdown,pointerup,pointerenter,pointerleave",
        false => "pointerdown,pointerenter,pointerleave",
    };

    let root = [Prop::val("class", classes.root)];
    em.upsert_with("view", &format!("{id}-root"), &root, |em| {
        if has_arrows {
            scrollbar_arrow(em, state, "less")?;
        }
        if is_on_knob {
            scrollbar_anchor(em, state, "start")?;
        }
        byo_write!(em,
            +view {format!("{id}-track")} class={classes.track}
                events={track_events}
                pointer-events={pe}
                if !track_transition.is_empty() { transition={track_transition} }
            {
                +view {format!("{id}-thumb")} class={classes.thumb}
                    events="pointerdown,pointermove,pointerup,pointerenter,pointerleave"
                    pointer-events={pe}
                    if is_vertical {
                        top={format!("{offset_pct:.2}%")}
                        height={format!("{thumb_pct:.2}%")}
                    } else {
                        start={format!("{offset_pct:.2}%")}
                        width={format!("{thumb_pct:.2}%")}
                    }
                {
                    if is_classic {
                        +view {format!("{id}-grip")} class={scrollbar_grip_class(state)}
                    }
                }
            }
        )?;
        if has_arrows {
            scrollbar_arrow(em, state, "more")?;
        }
        if is_on_knob {
            scrollbar_anchor(em, state, "end")?;
            let none: [Prop; 0] = [];
            em.patch_with("view", &format!("{id}-track"), &none, |em| {
                scrollbar_knob(em, state)
            })?;
        }
        Ok(())
    })
}

struct BarClasses {
    root: String,
    track: String,
    thumb: String,
}

/// Where a scroll bar is, and how large. One that takes space is as wide as the theme says.
pub fn scrollbar_place(state: &ControlState) -> String {
    let is_vertical = state.is_vertical();
    let is_classic = state.scrollbar_style() == "classic";
    let has_corner = is_classic && state.props.contains_key(CORNER);
    let is_covered = state.props.contains_key(COVERED);
    let place = match (is_vertical, has_corner, is_covered) {
        (true, false, false) => "absolute end-0 top-0 bottom-0",
        (true, true, false) => "absolute end-0 top-0 bottom-scroll-bar",
        (true, false, true) => "absolute end-safe top-safe bottom-safe",
        (true, true, true) => "absolute end-safe top-safe bottom-safe-offset-scroll-bar",
        (false, false, false) => "absolute bottom-0 start-0 end-0",
        (false, true, false) => "absolute bottom-0 start-0 end-scroll-bar",
        (false, false, true) => "absolute bottom-safe start-safe end-safe",
        (false, true, true) => "absolute bottom-safe start-safe end-safe-offset-scroll-bar",
    };
    let is_left = state.props.contains_key(AT_LEFT);
    let place = match (is_left, is_vertical, has_corner) {
        (true, true, _) => place.replace("end-", "start-"),
        // The corner is at the other side, too.
        (true, false, true) => match is_covered {
            true => "absolute bottom-safe start-safe-offset-scroll-bar end-safe".to_owned(),
            false => "absolute bottom-0 start-scroll-bar end-0".to_owned(),
        },
        _ => place.to_owned(),
    };
    let size = match (is_classic, is_vertical) {
        (true, true) => "w-scroll-bar",
        (true, false) => "h-scroll-bar",
        (false, true) => "w-4",
        (false, false) => "h-4",
    };
    let away = match is_classic && state.props.contains_key(AWAY) {
        true => " hidden",
        false => "",
    };
    format!("{place} {size}{away}")
}

/// Compute the classes of the parts of a scrollbar.
///
/// The root of a modern one is an invisible area to point at. The track is near its edge, and grows
/// from 8 to 16 pixels when it is hovered. Both are in pixels, so the transition system can
/// interpolate smoothly.
fn scrollbar_classes(state: &ControlState, style: &str) -> BarClasses {
    let is_vertical = state.is_vertical();
    let is_classic = style == "classic";
    let is_left = state.props.contains_key(AT_LEFT);
    // Those on top of the content keep away from the edge, and from round corners of windows.
    let (track_place, thumb_size) = match is_vertical {
        true if is_left => ("absolute start-0.5 top-1.5 bottom-1.5", "w-full"),
        true => ("absolute end-0.5 top-1.5 bottom-1.5", "w-full"),
        false => ("absolute bottom-0.5 start-1.5 end-1.5", "h-full"),
    };
    let (thin, full) = match is_vertical {
        true => ("w-2", "w-4"),
        false => ("h-2", "h-4"),
    };
    let row = match (has_arrows(state), is_vertical) {
        (false, _) => "",
        (true, true) => " flex-col",
        (true, false) => " flex-row",
    };
    let empty = match has_nothing_to_scroll(state) {
        true => " skin-scroll-track-empty",
        false => "",
    };
    let track = match (is_classic, has_arrows(state)) {
        (true, true) => format!("relative flex-1 min-w-0 min-h-0 skin-scroll-track{empty}"),
        (true, false) => format!("w-full h-full skin-scroll-track{empty}"),
        (false, _) if state.is_scrollbar_active() => {
            format!("{track_place} {full} skin-scroll-track")
        }
        (false, _) => format!("{track_place} {thin} skin-scroll-track-idle"),
    };
    let duration = if is_classic { 100 } else { 300 };
    let skins = scrollbar_thumb_skins(state, style);
    // What is only a line has to know which way it goes.
    let (track, skins) = match is_classic && !is_vertical {
        true => (
            format!("{track} skin-scroll-track-horizontal"),
            format!("{skins} skin-scroll-thumb-horizontal"),
        ),
        false => (track, skins.to_owned()),
    };
    // The lines in it are in the middle.
    let inside = match is_classic {
        true => " flex items-center justify-center",
        false => "",
    };
    // Behind the track and the buttons, which can leave some of it free at their ends
    let back = match (is_classic, is_vertical) {
        (false, _) => "",
        (true, true) => " skin-scroll-bar",
        (true, false) => " skin-scroll-bar skin-scroll-bar-horizontal",
    };
    BarClasses {
        root: format!(
            "{}{row} pointer-events-none writing-none{back}",
            scrollbar_place(state)
        ),
        track,
        thumb: format!(
            "absolute {thumb_size}{inside} transition-colors duration-{duration} {skins}"
        ),
    }
}

/// The lines in the middle of the thumb, which only some themes have
fn scrollbar_grip_class(state: &ControlState) -> &'static str {
    match (has_nothing_to_scroll(state), state.is_vertical()) {
        (true, _) => "hidden",
        (_, true) => "shrink-0 pointer-events-none skin-scroll-grip",
        _ => "shrink-0 pointer-events-none skin-scroll-grip skin-scroll-grip-horizontal",
    }
}

/// Whether there are buttons at the ends
pub fn has_arrows(state: &ControlState) -> bool {
    state.props.contains_key(ARROWS) && state.scrollbar_style() == "classic"
}

/// Whether these are on the knob
pub fn is_on_knob(state: &ControlState) -> bool {
    has_arrows(state) && state.props.get(ARROWS).is_some_and(|v| v == ON_KNOB)
}

/// How far the knob can go, in pixels. A scroll bar is as long as what it scrolls. There is no knob if that has no
/// space for it, or if there is nothing to scroll.
pub fn knob_way(state: &ControlState) -> Option<f64> {
    let KindState::Scrollbar { viewport_size, .. } = &state.kind_state else {
        return None;
    };
    let corner = if state.props.contains_key(CORNER) {
        16.0
    } else {
        0.0
    };
    let way = viewport_size - ANCHORS - corner - KNOB;
    (way >= 16.0 && !has_nothing_to_scroll(state)).then_some(way)
}

/// Where it is, in percent of that way
fn knob_offset(state: &ControlState) -> f64 {
    let KindState::Scrollbar {
        content_size,
        viewport_size,
        ..
    } = &state.kind_state
    else {
        return 0.0;
    };
    let position = state.props.get("scroll-position");
    let position = position
        .and_then(|v| crate::state::number(v))
        .unwrap_or(0.0);
    let most = content_size - viewport_size;
    match most > 0.0 {
        true => (position / most).clamp(0.0, 1.0) * 100.0,
        false => 0.0,
    }
}

fn knob_props(state: &ControlState) -> [Prop; 3] {
    let is_vertical = state.is_vertical();
    let KindState::Scrollbar { thumb_pressed, .. } = &state.kind_state else {
        return std::array::from_fn(|_| Prop::val("class", "hidden"));
    };
    let (shown, size) = match (knob_way(state), is_vertical) {
        (None, _) => ("hidden", ""),
        (_, true) => ("flex flex-col items-center", "start-0 w-full"),
        (_, false) => ("flex flex-row items-center", "top-0 h-full"),
    };
    let length = if is_vertical { "h" } else { "w" };
    let pressed = match thumb_pressed {
        true => " skin-scroll-knob-pressed",
        false => "",
    };
    let class = format!("absolute {shown} {size} {length}-[{KNOB}px] skin-scroll-knob{pressed}");
    let (place, other) = match is_vertical {
        true => ("top", "start"),
        false => ("start", "top"),
    };
    [
        Prop::val("class", class),
        Prop::val(place, format!("{:.2}%", knob_offset(state))),
        Prop::val(other, "0"),
    ]
}

/// The knob with both buttons. Its place is in percent of a view that ends before the track does, by the length of
/// the knob.
fn scrollbar_knob<W: io::Write>(em: &mut Emitter<W>, state: &ControlState) -> io::Result<()> {
    let id = &state.id_prefix;
    let way = match state.is_vertical() {
        true => format!("absolute left-0 right-0 top-0 bottom-[{KNOB}px] pointer-events-none"),
        false => format!("absolute top-0 bottom-0 start-0 end-[{KNOB}px] pointer-events-none"),
    };
    em.upsert_with(
        "view",
        &format!("{id}-way"),
        &[Prop::val("class", way)],
        |em| {
            let mut props = knob_props(state).to_vec();
            props.push(Prop::val(
                "events",
                "pointerdown,pointermove,pointerup,pointerenter,pointerleave",
            ));
            props.push(Prop::val("pointer-events", "auto"));
            em.upsert_with("view", &format!("{id}-knob"), &props, |em| {
                scrollbar_arrow(em, state, "less")?;
                let class = "flex-1 min-w-0 min-h-0 pointer-events-none";
                em.upsert(
                    "view",
                    &format!("{id}-between"),
                    &[Prop::val("class", class)],
                )?;
                scrollbar_arrow(em, state, "more")
            })
        },
    )
}

/// The small button at an end of a bar with such a knob
fn scrollbar_anchor<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    name: &str,
) -> io::Result<()> {
    let size = match (state.is_vertical(), name) {
        (true, "start") => "w-full h-[6px] mb-[2px]",
        (true, _) => "w-full h-[6px] mt-[2px]",
        (false, "start") => "h-full w-[6px] me-[2px]",
        (false, _) => "h-full w-[6px] ms-[2px]",
    };
    let props = [
        Prop::val("class", format!("shrink-0 {size} skin-scroll-anchor")),
        Prop::val("events", "pointerdown"),
        Prop::val("pointer-events", "auto"),
    ];
    em.upsert("view", &format!("{}-{name}", state.id_prefix), &props)
}

fn scrollbar_arrow_class(state: &ControlState, name: &str) -> String {
    let KindState::Scrollbar { arrow, .. } = &state.kind_state else {
        return String::new();
    };
    let is_pressed = *arrow == Some(name == "more");
    let look = match (has_nothing_to_scroll(state), is_pressed) {
        (true, _) => " skin-scroll-button-disabled",
        (_, true) => " skin-scroll-button-pressed",
        _ => "",
    };
    let is_together = state.props.get(ARROWS).is_some_and(|v| v == TOGETHER);
    let order = match (is_together, name) {
        (true, "less") => " order-1",
        (true, _) => " order-2",
        _ => "",
    };
    // As wide as the bar without its lines
    let (size, side) = match state.is_vertical() {
        true => ("h-4", ""),
        false => ("w-4", " skin-scroll-button-horizontal"),
    };
    format!(
        "{size} self-stretch shrink-0 flex items-center justify-center{order} skin-scroll-button{side}{look}"
    )
}

fn scrollbar_sign_class(state: &ControlState, name: &str) -> String {
    // The corner of a box that is turned, as in a `select`. A theme can have something else for each direction.
    let (turn, direction) = match (state.is_vertical(), name) {
        (true, "less") => ("-rotate-135 translate-y-px", "up"),
        (true, _) => ("rotate-45 -translate-y-px", "down"),
        (false, "less") => ("rotate-135 rtl:-rotate-45 translate-start-px", "left"),
        (false, _) => ("-rotate-45 rtl:rotate-135 -translate-start-px", "right"),
    };
    let disabled = match has_nothing_to_scroll(state) {
        true => " skin-scroll-sign-disabled",
        false => "",
    };
    format!(
        "shrink-0 pointer-events-none {turn} skin-scroll-sign skin-scroll-sign-{direction}{disabled}"
    )
}

fn scrollbar_arrow<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
    name: &str,
) -> io::Result<()> {
    let id = format!("{}-{name}", state.id_prefix);
    let class = scrollbar_arrow_class(state, name);
    byo_write!(em,
        +view {id.as_str()} class={class}
            events="pointerdown,pointerup"
            pointer-events=auto
        {
            +view {format!("{id}-sign")} class={scrollbar_sign_class(state, name)}
        }
    )
}

/// Emit a patch for scrollbar visual state (thumb position/size, hover/press, style, fade).
pub fn patch_scrollbar_state<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let KindState::Scrollbar { fade_visible, .. } = &state.kind_state else {
        return Ok(());
    };
    let id = &state.id_prefix;
    let is_vertical = state.is_vertical();
    let style = state.scrollbar_style();

    let (offset_pct, thumb_pct) = scrollbar_thumb_geometry(state);
    let interactive = style == "classic" || *fade_visible;
    let pe = if interactive { "auto" } else { "none" };
    let track_transition = scrollbar_track_transition(style, is_vertical);
    let classes = scrollbar_classes(state, style);

    if has_arrows(state) {
        for name in ["less", "more"] {
            let class = scrollbar_arrow_class(state, name);
            byo_write!(em,
                @view {format!("{id}-{name}")} class={class}
                @view {format!("{id}-{name}-sign")} class={scrollbar_sign_class(state, name)}
            )?;
        }
    }
    if is_on_knob(state) {
        em.patch("view", &format!("{id}-knob"), &knob_props(state))?;
    }
    if style == "classic" {
        byo_write!(em, @view {format!("{id}-grip")} class={scrollbar_grip_class(state)})?;
    }
    byo_write!(em,
        @view {format!("{id}-root")} class={classes.root}
        @view {format!("{id}-track")} class={classes.track} pointer-events={pe}
            if !track_transition.is_empty() { transition={track_transition} }
        @view {format!("{id}-thumb")} class={classes.thumb} pointer-events={pe}
            if is_vertical {
                top={format!("{offset_pct:.2}%")}
                height={format!("{thumb_pct:.2}%")}
            } else {
                start={format!("{offset_pct:.2}%")}
                width={format!("{thumb_pct:.2}%")}
            }
    )
}

// ---------------------------------------------------------------------------
// Scroll-view
// ---------------------------------------------------------------------------

/// The classes that are about how what is in a view is placed
const PLACING: [&str; 6] = [
    "flex",
    "flex-row",
    "flex-col",
    "flex-wrap",
    "flex-row-reverse",
    "flex-col-reverse",
];
const PLACING_STARTS: [&str; 15] = [
    "p-", "px-", "py-", "pt-", "pr-", "pb-", "pl-", "ps-", "pe-", "gap-", "items-", "justify-",
    "content-", "pbs-", "pbe-",
];

/// The classes of a scroll-view, for what is around it, and for what is scrolled in it. So it can have the
/// same as any view with `overflow-y-scroll`, which itself isn't needed.
pub fn split_classes(classes: &str) -> (String, String) {
    let plain = |class: &str| class.rsplit(':').next().unwrap_or(class).to_owned();
    let all = classes.split_whitespace();
    // `hidden sm:flex` is about whether it is there at all.
    let is_sometimes_hidden = all.clone().any(|c| plain(c) == "hidden");
    let all = all.filter(|c| !plain(c).starts_with("overflow-"));
    let (inside, around): (Vec<&str>, Vec<&str>) = all.partition(|full| {
        let class = plain(full);
        if class == "flex" && is_sometimes_hidden && full.contains(':') {
            return false;
        }
        PLACING.contains(&class.as_str()) || PLACING_STARTS.iter().any(|s| class.starts_with(s))
    });
    (around.join(" "), inside.join(" "))
}

/// Emit the expansion for a scroll-view.
pub fn expand_scroll_view<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let KindState::ScrollView {
        scroll_x: sv_scroll_x,
        scroll_y: sv_scroll_y,
        ..
    } = &state.kind_state
    else {
        return Ok(());
    };
    let id = &state.id_prefix;
    let direction = state
        .props
        .get("direction")
        .map(|s| s.as_str())
        .unwrap_or("vertical");
    let scrollbar_style = bar_style(&state.props, "scrollbar");

    // Passthrough width/height/class from app props
    let width = state.props.get("width").map(|s| s.as_str()).unwrap_or("");
    let height = state.props.get("height").map(|s| s.as_str()).unwrap_or("");
    let extra_class = state.props.get("class").map(|s| s.as_str()).unwrap_or("");

    // Root uses flex-col so the viewport can fill it, or make it as high as the content is.
    // relative is needed for absolutely-positioned scrollbar overlays.
    let (around, _) = split_classes(extra_class);
    // What scrolls is turned if lines go from top to bottom, and goes to the side then. Only its place and its size stay.
    let root_class = format!("relative flex flex-col overflow-clip flow-auto {around}");

    // Determine which axes scroll
    let scroll_y = direction == "vertical" || direction == "both";
    let scroll_x = direction == "horizontal" || direction == "both";

    let overflow_y = if scroll_y { "scroll" } else { "hidden" };
    let overflow_x = if scroll_x { "scroll" } else { "hidden" };

    let show_scrollbar = scrollbar_style != "none";
    let show_y = show_scrollbar && scroll_y;
    let show_x = show_scrollbar && scroll_x;

    let viewport_class = scroll_viewport_class(state);
    let arrows = state.props.get(ARROWS);
    let is_left = state.props.contains_key(AT_LEFT);
    let corner = scroll_corner_class(state);
    let is_there = scroll_bars(state);
    let takes_space = scrollbar_style == "classic";
    let is_y_away = takes_space && !is_there.0;
    let is_x_away = takes_space && !is_there.1;
    let is_covered = state.props.contains_key(COVERED);

    // Passthrough controlled / default scroll props from scroll-view to viewport
    let scroll_x_prop = state.props.get("scroll-x");
    let scroll_y_prop = state.props.get("scroll-y");
    let default_scroll_x = state.props.get("default-scroll-x");
    let default_scroll_y = state.props.get("default-scroll-y");

    // Start root — scroll events are caught here (stable during overscroll)
    // and forwarded to the viewport via forward() for nested dispatch.
    let scroll_events = format!("scroll forward({id}-viewport)");
    let refreshes = refresh::can(&state.props);
    let has_more = refreshes && phone::is_on(&state.props);
    let sign = refresh::sign(state, 0.0);
    let sign = sign.iter().filter(|p| !matches!(p, Prop::Remove { .. }));
    let sign: Vec<Prop> = sign
        .cloned()
        .chain([Prop::val("enter", "rotate-0")])
        .collect();
    let pull = [
        &[Prop::val(
            "class",
            "relative w-full shrink-0 pointer-events-none",
        )][..],
        &refresh::space(state),
    ]
    .concat();
    byo_write!(em,
        +view {format!("{id}-root")} class={root_class.as_str()}
            events={scroll_events.as_str()}
            if !width.is_empty() { width={width} }
            if !height.is_empty() { height={height} }
            if state.props.contains_key("hidden") { hidden }
        {
            if refreshes {
                +view {format!("{id}-pull")} {..&pull} {
                    +view {format!("{id}-pull-place")}
                        class="absolute left-0 top-0 w-full h-12 flex items-center justify-center"
                    {
                        +view {format!("{id}-pull-sign")} {..&sign} {
                            for i in 0..refresh::LINES {
                                +view {format!("{id}-pull-l{i}")} class={refresh::line(i).0} {
                                    +view {format!("{id}-pull-m{i}")} class={refresh::line(i).1}
                                }
                            }
                        }
                    }
                }
            }
            +view {format!("{id}-viewport")} class={viewport_class}
                overflow-x={overflow_x}
                overflow-y={overflow_y}
                if let Some(v) = scroll_x_prop { scroll-x={v.as_str()} }
                if let Some(v) = scroll_y_prop { scroll-y={v.as_str()} }
                if let Some(v) = default_scroll_x { default-scroll-x={v.as_str()} }
                if let Some(v) = default_scroll_y { default-scroll-y={v.as_str()} }
                events="resize"
            {
                ::_ {}
                // Fingers can only pull at what can be scrolled.
                if has_more {
                    +view {format!("{id}-more")} class="absolute start-0 w-px h-px pointer-events-none"
                        top="100%"
                }
            }
            if show_y {
                +scrollbar {format!("{id}-scrollbar-y")}
                    direction=vertical
                    style={scrollbar_style}
                    scroll-position={sv_scroll_y.to_string()}
                    if let Some(place) = arrows { arrows={place.as_str()} }
                    if is_left { mirrored }
                    if show_x && corner.is_some() { corner }
                    if is_y_away { away }
                    if is_covered { covered }
            }
            if show_x {
                +scrollbar {format!("{id}-scrollbar-x")}
                    direction=horizontal
                    style={scrollbar_style}
                    scroll-position={sv_scroll_x.to_string()}
                    if let Some(place) = arrows { arrows={place.as_str()} }
                    if is_left { mirrored }
                    if show_y && corner.is_some() { corner }
                    if is_x_away { away }
                    if is_covered { covered }
            }
            if show_x && show_y {
                +view {format!("{id}-corner")} class={corner.unwrap_or("hidden")}
            }
        }
    )
}

/// Which bars there are that take space: the one at the end, and the one at the bottom
fn scroll_bars(state: &ControlState) -> (bool, bool) {
    let is_classic = bar_style(&state.props, "scrollbar") == "classic";
    let (axes, needed) = (state.scroll_axes(), state.needed_bars());
    (
        is_classic && axes.0 && needed.0,
        is_classic && axes.1 && needed.1,
    )
}

/// What is between two scroll bars that the theme wants to be always there
fn scroll_corner_class(state: &ControlState) -> Option<&'static str> {
    let is_wanted = state.props.contains_key(ALWAYS) && scroll_bars(state) == (true, true);
    let class = match state.props.contains_key(AT_LEFT) {
        true => {
            "absolute start-0 bottom-0 w-scroll-bar h-scroll-bar pointer-events-none skin-scroll-corner"
        }
        false => {
            "absolute end-0 bottom-0 w-scroll-bar h-scroll-bar pointer-events-none skin-scroll-corner"
        }
    };
    is_wanted.then_some(class)
}

/// The viewport is as high as its content (flex-auto), and grows or shrinks to the size of the root if that
/// has one. min-h-0 prevents the default min-height:auto from expanding it to fit its content, which is
/// essential for overflow clipping to work. Classic scrollbars shrink it via margin so they don't
/// overlap content, but only while there is something to scroll.
pub fn scroll_viewport_class(state: &ControlState) -> String {
    let classes = state.props.get("class").map_or("", String::as_str);
    let (_, inside) = split_classes(classes);
    let is_left = state.props.contains_key(AT_LEFT);
    let space = match scroll_bars(state) {
        (true, true) if is_left => "ms-scroll-bar mb-scroll-bar",
        (true, false) if is_left => "ms-scroll-bar",
        (true, true) => "me-scroll-bar mb-scroll-bar",
        (true, false) => "me-scroll-bar",
        (false, true) => "mb-scroll-bar",
        (false, false) => "",
    };
    format!("flex-auto min-h-0 min-w-0 {space} {inside}")
}

/// Emit a patch for scroll-view visual state, after the theme has changed what scroll bars are.
/// Scroll position is compositor-owned: it is managed via controlled props (scroll-x/scroll-y) on
/// the viewport during thumb drag, and by the compositor otherwise.
pub fn patch_scroll_view_state<W: io::Write>(
    em: &mut Emitter<W>,
    state: &ControlState,
) -> io::Result<()> {
    let id = &state.id_prefix;
    let style = bar_style(&state.props, "scrollbar");
    byo_write!(em, @view {format!("{id}-viewport")} class={scroll_viewport_class(state)})?;
    refresh::patch(em, state, 0.0)?;
    if style == "none" {
        return Ok(());
    }
    let arrows = match state.props.get(ARROWS) {
        Some(place) => Prop::val(ARROWS, place.clone()),
        None => Prop::remove(ARROWS),
    };
    let side = match state.props.contains_key(AT_LEFT) {
        true => Prop::flag(AT_LEFT),
        false => Prop::remove(AT_LEFT),
    };
    let mut props = vec![Prop::val("style", style), arrows, side];
    let (y, x) = state.scroll_axes();
    if y && x {
        let corner = scroll_corner_class(state);
        props.push(match corner {
            Some(_) => Prop::flag(CORNER),
            None => Prop::remove(CORNER),
        });
        byo_write!(em, @view {format!("{id}-corner")} class={corner.unwrap_or("hidden")})?;
    }
    let bars = scroll_bars(state);
    for (_, is_shown, axis) in [(y, bars.0, "y"), (x, bars.1, "x")]
        .iter()
        .filter(|(can_scroll, ..)| *can_scroll)
    {
        let mut props = props.clone();
        props.push(match style == "classic" && !is_shown {
            true => Prop::flag(AWAY),
            false => Prop::remove(AWAY),
        });
        em.patch("scrollbar", &format!("{id}-scrollbar-{axis}"), &props)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ControlKind, ControlState, KindState};
    use std::collections::HashMap;

    fn make_props(pairs: &[(&str, &str)]) -> HashMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    fn expand_to_string(f: impl FnOnce(&mut Emitter<&mut Vec<u8>>) -> io::Result<()>) -> String {
        let mut buf = Vec::new();
        let mut em = Emitter::new(&mut buf);
        em.frame(|em| em.expanded_with(0, f)).unwrap();
        String::from_utf8(buf).unwrap()
    }

    #[test]
    fn button_default_expansion() {
        let props = make_props(&[("label", "Save")]);
        let state = ControlState::new(ControlKind::Button, "app:save", &props);
        let out = expand_to_string(|em| expand_button(em, &state));
        assert!(out.contains("+view app_-save-root"));
        assert!(out.contains("+text app_-save-label content=Save"));
        assert!(out.contains("h-control skin-button\""), "{out}");
        assert!(out.contains("skin-button-label\""), "{out}");
        assert!(out.contains("events="));
        assert!(out.contains("pointer-events=auto"));
    }

    #[test]
    fn button_primary_variant() {
        let props = make_props(&[("label", "Save"), ("variant", "primary")]);
        let state = ControlState::new(ControlKind::Button, "app:save", &props);
        let out = expand_to_string(|em| expand_button(em, &state));
        assert!(out.contains("skin-button skin-button-primary\""), "{out}");
        assert!(out.contains("skin-button-label skin-button-primary-label\""));
    }

    #[test]
    fn button_pressed() {
        let props = make_props(&[("label", "No"), ("variant", "danger"), ("class", "w-20")]);
        let mut state = ControlState::new(ControlKind::Button, "app:no", &props);
        state.kind_state = KindState::Button {
            hover: true,
            pressed: true,
        };
        let class = button_root_class(&state);
        let skins = "skin-button skin-button-danger skin-button-danger-pressed w-20";
        assert!(class.ends_with(skins), "{class}");
        // All labels move in the same way.
        let label = button_label_class(&state);
        let skins = "skin-button-label skin-button-danger-label skin-button-label-pressed";
        assert!(label.ends_with(skins), "{label}");
    }

    #[test]
    fn button_disabled() {
        let props = make_props(&[("label", "Save"), ("disabled", "")]);
        let state = ControlState::new(ControlKind::Button, "app:save", &props);
        let out = expand_to_string(|em| expand_button(em, &state));
        assert!(out.contains("skin-button skin-button-disabled"));
        assert!(out.contains("skin-button-label-disabled"));
        assert!(!out.contains("events="));
    }

    #[test]
    fn checkbox_unchecked() {
        let props = make_props(&[("label", "Agree")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:agree", &props);
        let out = expand_to_string(|em| expand_checkbox(em, &state));
        assert!(out.contains("+view app_-agree-root"));
        assert!(out.contains("+view app_-agree-box"));
        assert!(out.contains("+view app_-agree-check class=hidden"));
        assert!(out.contains("+text app_-agree-label content=Agree"));
        assert!(out.contains("skin-checkbox\""), "{out}");
    }

    #[test]
    fn checkbox_checked() {
        let props = make_props(&[("label", "Agree"), ("checked", "true")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:agree", &props);
        let out = expand_to_string(|em| expand_checkbox(em, &state));
        assert!(out.contains("skin-checkbox skin-checkbox-on\""), "{out}");
        assert!(out.contains("skin-checkbox-sign"));
        // Only some of what it stands for
        let props = make_props(&[("label", "Agree"), ("checked", "mixed")]);
        let state = ControlState::new(ControlKind::Checkbox, "app:agree", &props);
        assert_eq!(state.checked(), Some(false));
        let out = expand_to_string(|em| expand_checkbox(em, &state));
        assert!(out.contains("skin-checkbox-mixed") && out.contains("skin-checkbox-on"));
    }

    #[test]
    fn slider_default() {
        let props = make_props(&[("label", "Volume"), ("class", "w-40")]);
        let state = ControlState::new(ControlKind::Slider, "app:vol", &props);
        let out = expand_to_string(|em| expand_slider(em, &state));
        assert!(out.contains("+view app_-vol-root class=\"flex flex-col gap-1 w-40\""));
        assert!(out.contains("+view app_-vol-track"));
        assert!(out.contains("+view app_-vol-fill"));
        assert!(out.contains("+text app_-vol-label content=Volume"));
        assert!(out.contains("+text app_-vol-value content=50"));
        assert!(out.contains("width=50.0%"));
    }

    #[test]
    fn slider_readout() {
        for (value, step, text) in [
            (4.995, 1.0, "5"),
            (0.25, 0.05, "0.25"),
            (33.333, 1.0, "33.3"),
            (-0.001, 1.0, "0"),
            (100.0, 0.5, "100"),
        ] {
            assert_eq!(format_value(value, step), text);
        }
    }

    #[test]
    fn slider_filled_from_the_middle() {
        let fill = |value: &str| {
            let props = make_props(&[
                ("min", "-100"),
                ("max", "100"),
                ("from", "0"),
                ("value", value),
            ]);
            let state = ControlState::new(ControlKind::Slider, "app:tint", &props);
            let out = expand_to_string(|em| expand_slider(em, &state));
            let line = out.lines().find(|l| l.contains("-fill ")).unwrap();
            line.split_once(" width=").unwrap().1.to_owned()
        };
        assert_eq!(fill("0"), "0.0% start=50.0%");
        assert_eq!(fill("50"), "25.0% start=50.0%");
        assert_eq!(fill("-100"), "50.0% start=0.0%");
    }

    #[test]
    fn slider_custom_value() {
        let props = make_props(&[("label", "Brightness"), ("value", "75")]);
        let state = ControlState::new(ControlKind::Slider, "app:bright", &props);
        let out = expand_to_string(|em| expand_slider(em, &state));
        assert!(out.contains("content=75"));
        assert!(out.contains("width=75.0%"));
    }

    #[test]
    fn slider_shows_its_mark() {
        let all = [("max", "4"), ("value", "1"), ("mark", "3")];
        let state = ControlState::new(ControlKind::Slider, "app:s", &make_props(&all));
        let out = expand_to_string(|em| expand_slider(em, &state));
        let mark = out.lines().find(|l| l.contains("app_-s-mark")).unwrap();
        assert!(
            mark.contains("skin-slider-mark") && mark.contains("start=75.0%"),
            "{mark}"
        );
        let state = ControlState::new(ControlKind::Slider, "app:s", &make_props(&all[..2]));
        let out = expand_to_string(|em| expand_slider(em, &state));
        assert!(!out.contains("-mark"), "{out}");
    }

    #[test]
    fn slider_has_a_tick_for_each_step() {
        let ticks = |props: &[(&str, &str)]| {
            slider_ticks(&ControlState::new(
                ControlKind::Slider,
                "app:s",
                &make_props(props),
            ))
        };
        assert_eq!(ticks(&[("max", "4")]), 5);
        assert_eq!(ticks(&[]), 0, "101 are too many");
        assert_eq!(ticks(&[("ticks", "11")]), 11);
        assert_eq!(ticks(&[("max", "4"), ("ticks", "0")]), 0);
        assert_eq!(ticks(&[("max", "1"), ("step", "0")]), 0);
        assert_eq!(ticks(&[("ticks", "1e30")]), 0);
    }

    #[test]
    fn classic_bars_have_their_parts_where_the_theme_wants() {
        let props = make_props(&[
            ("style", "classic"),
            ("arrows", "together"),
            ("corner", ""),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        for part in [
            "top-0 bottom-scroll-bar",
            "order-1 skin-scroll-button\"",
            "order-2 skin-scroll-button\"",
            "skin-scroll-sign-up\"",
            "skin-scroll-grip\"",
        ] {
            assert!(out.contains(part), "{part}: {out}");
        }
        // The thumb is in the first half.
        assert_eq!(page_step(&state, 0.9), 450.0);
        assert_eq!(page_step(&state, 0.2), 0.0);
        let mut props = props;
        props.insert("viewport-size".to_owned(), "2000".to_owned());
        props.insert("arrows".to_owned(), "ends".to_owned());
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        for part in [
            "skin-scroll-track-empty",
            "skin-scroll-button-disabled",
            "skin-scroll-sign-disabled",
            "sb-grip class=hidden",
        ] {
            assert!(out.contains(part), "{part}: {out}");
        }
        assert!(!out.contains("order-"), "{out}");
    }

    #[test]
    fn a_knob_with_both_arrows_goes_along_the_bar() {
        let props = make_props(&[
            ("style", "classic"),
            ("arrows", "thumb"),
            ("content-size", "1064"),
            ("viewport-size", "564"),
            ("scroll-position", "250"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        // 564 without both ends and the knob
        assert_eq!(knob_way(&state), Some(500.0));
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        for part in [
            "sb-start ",
            "sb-end ",
            "bottom-[48px]",
            "h-[48px] skin-scroll-knob\"",
            "top=50.00%",
            "skin-scroll-sign-up\"",
        ] {
            assert!(out.contains(part), "{part}: {out}");
        }
        assert_eq!(out.matches("sb-less class=").count(), 1, "{out}");
        assert_eq!(page_step(&state, 0.5), 0.0);
        assert!(page_step(&state, 0.4) < 0.0 && page_step(&state, 0.6) > 0.0);
        // Without space for it, there is only the line.
        let mut props = props;
        props.insert("viewport-size".to_owned(), "70".to_owned());
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        assert_eq!(knob_way(&state), None);
    }

    // ── Scrollbar ──────────────────────────────────────────────────

    #[test]
    fn scrollbar_vertical_default() {
        let props = make_props(&[
            ("direction", "vertical"),
            ("scroll-position", "0"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        assert!(out.contains("+view controls_-sb-root"));
        assert!(out.contains("+view controls_-sb-track"));
        assert!(out.contains("+view controls_-sb-thumb"));
        assert!(out.contains("end-0 top-0 bottom-0"));
        assert!(out.contains("w-2")); // modern default: thin track
        assert!(out.contains("height=50.00%"));
        assert!(out.contains("top=0.00%"));
    }

    /// A toolbar that one can see through is on top of the content, but not of the bar.
    #[test]
    fn scrollbars_below_a_toolbar() {
        let props = make_props(&[("covered", ""), ("direction", "both")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:s", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert_eq!(out.matches(" covered").count(), 2, "{out}");
        let props = make_props(&[("covered", ""), ("content-size", "1000")]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        assert!(out.contains("end-safe top-safe bottom-safe w-4"), "{out}");
        assert!(out.contains("end-0.5 top-1.5 bottom-1.5 w-2"), "{out}");
    }

    #[test]
    fn scrollbar_vertical_scrolled() {
        let props = make_props(&[
            ("direction", "vertical"),
            ("scroll-position", "250"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        // thumb is 50% size, at 50% scroll → offset = 0.5 * (100 - 50) = 25%
        assert!(out.contains("top=25.00%"));
        assert!(out.contains("height=50.00%"));
    }

    #[test]
    fn scrollbar_horizontal() {
        let props = make_props(&[
            ("direction", "horizontal"),
            ("scroll-position", "0"),
            ("content-size", "2000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        assert!(out.contains("bottom-0 start-0 end-0"));
        assert!(out.contains("h-2")); // modern default: thin track
        assert!(out.contains("width=25.00%"));
        assert!(out.contains("start=0.00%"));
    }

    #[test]
    fn scrollbar_content_fits() {
        let props = make_props(&[
            ("direction", "vertical"),
            ("scroll-position", "0"),
            ("content-size", "100"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        // When content fits, thumb should be 100%
        assert!(out.contains("height=100.00%"));
        assert!(out.contains("top=0.00%"));
    }

    // ── Scroll-view ────────────────────────────────────────────────

    #[test]
    fn scroll_view_vertical_default() {
        let props = make_props(&[("height", "400")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:content", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        eprintln!("=== SCROLL-VIEW EXPANSION ===\n{out}\n=== END ===");
        assert!(out.contains("+view app_-content-root"));
        assert!(out.contains("+view app_-content-viewport"));
        assert!(out.contains("overflow-y=scroll"));
        assert!(out.contains("overflow-x=hidden"));
        // No scroll-y in output: uncontrolled mode (compositor owns scroll position)
        assert!(!out.contains("scroll-y="));
        // Scroll events on root with forward() to viewport, resize on viewport
        assert!(out.contains("events=\"scroll forward(app_-content-viewport)\""));
        assert!(out.contains("events=resize"));
        assert!(out.contains("::_ {"));
        assert!(out.contains("+scrollbar app_-content-scrollbar-y"));
        assert!(out.contains("direction=vertical"));
    }

    #[test]
    fn scroll_view_horizontal() {
        let props = make_props(&[("direction", "horizontal"), ("width", "600")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:hscroll", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(out.contains("overflow-x=scroll"));
        assert!(out.contains("overflow-y=hidden"));
        assert!(out.contains("+scrollbar app_-hscroll-scrollbar-x"));
        assert!(out.contains("direction=horizontal"));
        // Should NOT have vertical scrollbar
        assert!(!out.contains("+scrollbar app_-hscroll-scrollbar-y"));
    }

    #[test]
    fn scroll_view_both_axes() {
        let props = make_props(&[("direction", "both"), ("width", "600"), ("height", "400")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:both", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(out.contains("overflow-x=scroll"));
        assert!(out.contains("overflow-y=scroll"));
        assert!(out.contains("+scrollbar app_-both-scrollbar-y"));
        assert!(out.contains("+scrollbar app_-both-scrollbar-x"));
    }

    #[test]
    fn scroll_view_no_scrollbar() {
        let props = make_props(&[("scrollbar", "none"), ("height", "400")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:nosb", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(out.contains("+view app_-nosb-viewport"));
        assert!(!out.contains("+scrollbar"));
    }

    #[test]
    fn scroll_view_like_any_view() {
        let class =
            "w-full max-h-72 md:flex-row flex-col gap-2 pb-safe-or-6 bg-field overflow-y-scroll";
        let (around, inside) = split_classes(class);
        assert_eq!(around, "w-full max-h-72 bg-field");
        assert_eq!(inside, "md:flex-row flex-col gap-2 pb-safe-or-6");
        // Whether it is there at all is about all of it.
        for (class, outside, content) in [
            ("hidden sm:flex flex-col", "hidden sm:flex", "flex-col"),
            ("flex max-sm:hidden gap-2", "max-sm:hidden", "flex gap-2"),
            ("hidden @md:block p-2", "hidden @md:block", "p-2"),
            ("sm:flex sm:flex-col", "", "sm:flex sm:flex-col"),
        ] {
            let expected = (outside.to_owned(), content.to_owned());
            assert_eq!(split_classes(class), expected, "{class}");
        }
        // How the view itself is in something else isn't about what is in it.
        assert_eq!(split_classes("flex-1 min-h-0").0, "flex-1 min-h-0");
        let props = make_props(&[("class", class)]);
        let state = ControlState::new(ControlKind::ScrollView, "app:any", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(
            out.contains("overflow-clip flow-auto w-full max-h-72 bg-field\""),
            "{out}"
        );
        assert!(out.contains("flex-col gap-2 pb-safe-or-6\""), "{out}");
    }

    #[test]
    fn scroll_view_passthrough_class() {
        let props = make_props(&[("class", "bg-zinc-900"), ("height", "400")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:styled", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(out.contains("bg-zinc-900"));
        assert!(!out.contains(" hidden"));
        let props = make_props(&[("hidden", "")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:away", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        assert!(out.contains(" hidden {"), "{out}");
    }

    // ── Scrollbar thumb geometry ───────────────────────────────────

    #[test]
    fn thumb_geometry_half_viewport() {
        let props = make_props(&[
            ("scroll-position", "0"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let (offset, size) = scrollbar_thumb_geometry(&state);
        assert!((size - 50.0).abs() < 0.01);
        assert!(offset.abs() < 0.01);
    }

    #[test]
    fn thumb_geometry_fully_scrolled() {
        let props = make_props(&[
            ("scroll-position", "500"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let (offset, size) = scrollbar_thumb_geometry(&state);
        assert!((size - 50.0).abs() < 0.01);
        // offset should be 100 - 50 = 50%
        assert!((offset - 50.0).abs() < 0.01);
    }

    #[test]
    fn scrollbar_classic_style() {
        let props = make_props(&[
            ("direction", "vertical"),
            ("style", "classic"),
            ("scroll-position", "0"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        assert!(out.contains("w-scroll-bar")); // classic: as wide as the theme says
        assert!(out.contains("w-full h-full skin-scroll-track\"")); // classic: visible track
        assert!(!out.contains("-less"), "{out}");
    }

    #[test]
    fn scrollbar_modern_thickens_on_hover() {
        let props = make_props(&[
            ("direction", "vertical"),
            ("style", "modern"),
            ("scroll-position", "0"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let mut state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        // Not hovered — thin track, root always w-4
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        assert!(out.contains("w-4")); // root is always w-4 for hover hit area
        assert!(out.contains("w-2 skin-scroll-track-idle")); // track is thin
        assert!(out.contains("skin-scroll-thumb-hidden"));

        // Hovered — track expands to full width
        if let KindState::Scrollbar {
            thumb_hover,
            fade_visible,
            ..
        } = &mut state.kind_state
        {
            *thumb_hover = true;
            *fade_visible = true;
        }
        let out = expand_to_string(|em| expand_scrollbar(em, &state));
        // Both root and track are w-4 when hovered
        assert!(out.contains("w-4"));
        assert!(out.contains("w-4 skin-scroll-track\"")); // track visible on hover
        assert!(out.contains("skin-scroll-thumb-hover"));
    }

    #[test]
    fn scroll_view_classic_scrollbar() {
        let props = make_props(&[("scrollbar", "classic"), ("height", "400")]);
        let state = ControlState::new(ControlKind::ScrollView, "app:content", &props);
        let out = expand_to_string(|em| expand_scroll_view(em, &state));
        // Classic style should still emit scrollbar
        assert!(out.contains("+scrollbar app_-content-scrollbar-y"));
        assert!(out.contains("style=classic"));
        // It isn't there before anyone knows that there is something to scroll.
        assert!(out.contains(" away"), "{out}");
        assert!(!out.contains("mr-scroll-bar"), "{out}");
    }

    #[test]
    fn thumb_geometry_min_size() {
        let props = make_props(&[
            ("scroll-position", "0"),
            ("content-size", "100000"),
            ("viewport-size", "100"),
        ]);
        let state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        let (_, size) = scrollbar_thumb_geometry(&state);
        assert!((size - MIN_THUMB_PCT).abs() < 0.01);
    }

    #[test]
    fn thumb_geometry_overscroll_squeeze_start() {
        let props = make_props(&[
            ("scroll-position", "0"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let mut state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        // No overflow — normal thumb
        let (offset, size) = scrollbar_thumb_geometry(&state);
        assert!((size - 50.0).abs() < 0.01);
        assert!((offset - 0.0).abs() < 0.01);

        // Overflow past start (negative) — thumb shrinks, stays at top
        if let KindState::Scrollbar {
            scroll_overflow, ..
        } = &mut state.kind_state
        {
            *scroll_overflow = -50.0;
        }
        let (offset2, size2) = scrollbar_thumb_geometry(&state);
        assert!(size2 < size, "thumb should shrink during overscroll");
        let min_pct = MIN_SQUEEZE_THUMB_PX / 500.0 * 100.0; // 4%
        assert!(size2 >= min_pct);
        assert!((offset2 - 0.0).abs() < 0.01, "should stay near top");
    }

    #[test]
    fn thumb_geometry_overscroll_squeeze_end() {
        let props = make_props(&[
            ("scroll-position", "500"),
            ("content-size", "1000"),
            ("viewport-size", "500"),
        ]);
        let mut state = ControlState::new(ControlKind::Scrollbar, "controls:sb", &props);
        // Fully scrolled, no overflow
        let (offset, size) = scrollbar_thumb_geometry(&state);
        assert!((size - 50.0).abs() < 0.01);
        assert!((offset - 50.0).abs() < 0.01);

        // Overflow past end (positive) — thumb shrinks, pushed toward bottom
        if let KindState::Scrollbar {
            scroll_overflow, ..
        } = &mut state.kind_state
        {
            *scroll_overflow = 50.0;
        }
        let (offset2, size2) = scrollbar_thumb_geometry(&state);
        assert!(size2 < size, "thumb should shrink during overscroll");
        let min_pct = MIN_SQUEEZE_THUMB_PX / 500.0 * 100.0; // 4%
        assert!(size2 >= min_pct);
        // Bottom edge should remain roughly at 100%
        assert!((offset2 + size2 - 100.0).abs() < 0.5);
    }
}
