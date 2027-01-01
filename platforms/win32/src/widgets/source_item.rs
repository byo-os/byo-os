//! `source-item`: a row as in the navigation pane of Explorer. Our layout has boxes in it for its symbol and its texts, and
//! pointers go to the engine, as what is in the row can be anything.

use super::*;

pub const ROW: i32 = 1;
const ARROW: i32 = 2;
const HOT_ARROW: i32 = 4;

pub const SELECTED: i32 = 3;
const SELECTED_WITHOUT_FOCUS: i32 = 5;
const HOT_SELECTED: i32 = 6;

const CLOSED: i32 = 1;
const OPEN: i32 = 2;

/// The side of its symbol
const SIGN: f32 = 16.0;

/// Whether what is below it can be hidden
pub fn can_close(props: Props) -> bool {
    props.has("heading") && props.has("collapsible")
}

/// Its width is up to the list, and its height is in its classes.
pub fn size(d: &Drawing) -> [i32; 2] {
    [0, d.height()]
}

/// `has_focus` says whether keys go to the list, if that matters.
pub fn state(d: &Drawing, has_focus: bool) -> i32 {
    let is_hot = d.hover.is_some();
    let is_selected = d.props.has("selected") && !d.props.has("editing");
    if d.props.has("disabled") {
        DISABLED
    } else if d.props.has("highlighted") || is_selected && is_hot {
        HOT_SELECTED
    } else if is_selected && d.is_active && has_focus {
        SELECTED
    } else if is_selected {
        SELECTED_WITHOUT_FOCUS
    } else if is_hot {
        HOT
    } else {
        NORMAL
    }
}

/// The colors of what is written in it: what it is called, what is less important, and what stands out
fn inks(d: &Drawing, state: i32) -> [[u8; 3]; 3] {
    let own = d.ink();
    if state == DISABLED {
        return [own; 3];
    }
    let is_themed = d.theme.has_part(Class::TreeView, ROW, d.dpi);
    if !is_themed && matches!(state, SELECTED | HOT_SELECTED) {
        return [system(COLOR_HIGHLIGHTTEXT); 3];
    }
    let known = match d.is_dark {
        true => None,
        false => d
            .theme
            .text_color(Class::TreeView, (ROW, state), false, d.dpi),
    };
    [known.unwrap_or(own), d.faint(), d.accent()]
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    let is_heading = d.props.has("heading");
    let can_close = can_close(d.props);
    let state = state(d, true);
    // There is nothing behind the others, although some themes draw something then.
    if state != NORMAL && (!is_heading || can_close) {
        d.part(Class::TreeView, (ROW, state), [0, 0, width, height]);
    }
    let [ink, faint, accent] = inks(d, state);
    if let Some([x, y, w, h]) = d.boxes.start
        && let Some(sign) = d.sign_of_icon()
    {
        let side = d.px(SIGN).min(w).min(h);
        let square = [x + (w - side) / 2, y + (h - side) / 2, side, side];
        d.sign(sign, ink, square);
    }
    if let Some(at) = d.boxes.label.filter(|_| !d.props.has("editing")) {
        if is_heading {
            heading(d, at, can_close, faint);
        } else {
            texts(d, at, [ink, faint, accent]);
        }
    }
    let line = d.px(1.0);
    d.focus([line, line, width - 2 * line, height - 2 * line]);
}

/// What it is called, and an arrow right after that
fn heading(d: &mut Drawing, [x, y, w, h]: [i32; 4], can_close: bool, color: [u8; 3]) {
    let gap = d.px(4.0);
    let side = d.px(SIGN);
    let arrow = if can_close { gap + side } else { 0 };
    let label = d.props.label();
    // Windows can need a bit more than it says.
    let width = (d.text_size(label)[0] + d.px(1.0)).min(w - arrow).max(0);
    d.text(label, color, Align::Start, [x, y, width, h]);
    if !can_close {
        return;
    }
    let is_hot = d.hover.is_some() && d.theme.has_part(Class::TreeView, HOT_ARROW, d.dpi);
    let part = if is_hot { HOT_ARROW } else { ARROW };
    let state = match d.props.has("collapsed") {
        true => CLOSED,
        false => OPEN,
    };
    let square = [x + width + gap, y + (h - side) / 2, side, side];
    d.part(Class::TreeView, (part, state), square);
}

fn texts(d: &mut Drawing, [x, y, w, h]: [i32; 4], [ink, faint, accent]: [[u8; 3]; 3]) {
    let gap = d.px(6.0);
    let mut rest = w;
    for (name, color) in [("badge", accent), ("count", faint)] {
        let Some(text) = d.props.get(name).filter(|text| !text.is_empty()) else {
            continue;
        };
        let width = (d.text_size(text)[0] + d.px(1.0)).min(rest);
        d.text(text, color, Align::End, [x + rest - width, y, width, h]);
        rest -= width + gap;
    }
    let label = d.props.label();
    let Some(detail) = d.props.get("detail").filter(|text| !text.is_empty()) else {
        return d.text(label, ink, Align::Start, [x, y, rest, h]);
    };
    let high = d.text_size("")[1];
    let top = y + (h - 2 * high) / 2;
    d.text(label, ink, Align::Start, [x, top, rest, high]);
    d.text(detail, faint, Align::Start, [x, top + high, rest, high]);
}

/// The engine gets its pointers.
pub fn hit(_: &Drawing, _: i32, _: i32) -> Option<usize> {
    None
}
