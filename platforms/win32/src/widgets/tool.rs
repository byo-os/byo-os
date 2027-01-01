//! `button` with `toolbar`: flat until the pointer is on it, with a symbol, its name, or both

use super::*;

const BUTTON: i32 = 1;
/// The same for one that opens a menu
const DROP_DOWN: i32 = 2;

const CHECKED: i32 = 5;
const HOT_CHECKED: i32 = 6;

/// The side of its symbol, as in Explorer
const SIGN: f32 = 16.0;
/// The side of the arrow that says that there is a menu
const ARROW: f32 = 10.0;

const DOWN: &str = "fd:pan-down";

pub fn is_tool(props: Props) -> bool {
    props.has("toolbar")
}

/// Nobody sees its name, so the pointer has to show it.
pub fn is_unnamed(props: Props) -> bool {
    is_tool(props) && props.get("icon").is_some() && !props.has("caption")
}

/// Its symbol, and what is written on it
fn face<'a>(d: &Drawing<'a>) -> (Option<char>, &'a str) {
    let sign = d.sign_of_icon();
    let text = match (sign, d.props.has("caption")) {
        (None, _) => button::label(d),
        (Some(_), true) => d.props.label(),
        (Some(_), false) => "",
    };
    (sign, text)
}

/// How much space the arrow takes at the end
fn arrow(d: &Drawing) -> i32 {
    match d.props.has("opens-menu") {
        true => d.px(ARROW + 4.0),
        false => 0,
    }
}

pub fn size(d: &Drawing) -> [i32; 2] {
    let (sign, text) = face(d);
    let side = d.px(SIGN);
    let [wide, high] = d.text_size(text);
    let [width, height] = match sign {
        Some(_) if text.is_empty() => [side + 2 * d.px(4.0), side],
        Some(_) => [wide.max(side) + 2 * d.px(6.0), side + d.px(2.0) + high],
        None => [wide + 2 * d.px(6.0), high],
    };
    let least = d.height().max(d.px(24.0));
    [width + arrow(d), (height + 2 * d.px(4.0)).max(least)]
}

/// What is behind something flat in a state of a toolbar, if anything
pub fn flat(d: &Drawing, part: i32, state: i32) -> Option<(Class, (i32, i32))> {
    // The visual style has no dark toolbar. Explorer has the same colors for its rows.
    if d.is_dark && d.theme.has_part(Class::TreeView, source_item::ROW, d.dpi) {
        let state = match state {
            // These have nothing behind them, but Windows would fill them with white.
            NORMAL | DISABLED => return None,
            CHECKED => source_item::SELECTED,
            state => state,
        };
        return Some((Class::TreeView, (source_item::ROW, state)));
    }
    Some((Class::Toolbar, (part, state)))
}

fn back(d: &Drawing) -> Option<(Class, (i32, i32))> {
    let state = match d.state(0) {
        DISABLED => DISABLED,
        _ if d.props.has("pressed") => PRESSED,
        NORMAL if d.props.has("selected") => CHECKED,
        HOT if d.props.has("selected") => HOT_CHECKED,
        state => state,
    };
    let has_menu = d.props.has("opens-menu");
    let part = match has_menu && d.theme.has_part(Class::Toolbar, DROP_DOWN, d.dpi) {
        true => DROP_DOWN,
        false => BUTTON,
    };
    flat(d, part, state)
}

pub fn draw(d: &mut Drawing) {
    let [width, height] = d.size;
    if let Some((class, part)) = back(d) {
        d.part(class, part, [0, 0, width, height]);
    }
    let is_important = d.props.get("tone") == Some("accent") && !d.props.has("disabled");
    let color = match is_important {
        true => d.accent(),
        false => d.ink(),
    };
    let (sign, text) = face(d);
    let (arrow, side) = (arrow(d), d.px(SIGN));
    let rest = width - arrow;
    let inside = d.px(3.0);
    let line = [inside, rest - 2 * inside];
    match sign {
        Some(sign) => {
            let high = if text.is_empty() {
                0
            } else {
                d.px(2.0) + d.text_size(text)[1]
            };
            let top = (height - side - high) / 2;
            d.sign(sign, color, [(rest - side) / 2, top, side, side]);
            let below = [line[0], top + side, line[1], high];
            d.text(text, color, Align::Center, below);
        }
        None => d.text(text, color, Align::Center, [line[0], 0, line[1], height]),
    }
    if arrow > 0 {
        let side = d.px(ARROW);
        match d.theme.sign(DOWN, d.dpi) {
            Some(sign) => d.sign(sign, color, [rest, (height - side) / 2, side, side]),
            None => d.text("▾", color, Align::Center, [rest, 0, arrow, height]),
        }
    }
    d.focus([inside, inside, width - 2 * inside, height - 2 * inside]);
}
