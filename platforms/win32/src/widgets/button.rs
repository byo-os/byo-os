//! `button`: a push button, or a flat one. Those of toolbars are in `tool.rs`.

use super::*;

/// Symbols that the font of the system has. For all others, the name is written.
const SYMBOLS: &[(&str, &str)] = &[
    ("list-add", "+"),
    ("list-remove", "−"),
    ("window-close", "×"),
    ("go-previous", "‹"),
    ("go-next", "›"),
    ("view-more", "…"),
];

/// What is written on it
pub fn label<'a>(d: &Drawing<'a>) -> &'a str {
    let label = d.props.label();
    if !label.is_empty() {
        return label;
    }
    let icons = d.props.get("icon").unwrap_or_default().split_whitespace();
    let mut names = icons.filter_map(|icon| icon.strip_prefix("fd:"));
    let symbol = names.find_map(|name| SYMBOLS.iter().find(|(known, _)| *known == name));
    symbol.map_or_else(|| d.props.name(), |(_, symbol)| *symbol)
}

fn arrow(d: &Drawing) -> i32 {
    if d.props.has("opens-menu") {
        d.px(16.0)
    } else {
        0
    }
}

pub fn size(d: &Drawing) -> [i32; 2] {
    if tool::is_tool(d.props) {
        return tool::size(d);
    }
    let [width, _] = d.text_size(label(d));
    let is_small = d.props.label().is_empty() || d.props.get("variant") == Some("plain");
    let (around, least) = if is_small { (6.0, 23.0) } else { (12.0, 75.0) };
    let width = (width + arrow(d) + 2 * d.px(around)).max(d.px(least));
    [width, d.height()]
}

pub fn draw(d: &mut Drawing) {
    if tool::is_tool(d.props) {
        return tool::draw(d);
    }
    let [width, height] = d.size;
    let is_plain = d.props.get("variant") == Some("plain");
    let mut state = d.state(0);
    if state != DISABLED && d.props.has("pressed") {
        state = PRESSED;
    }
    // The one that is pressed by Return, and the most important one
    let is_main = d.props.has("default") || d.props.get("variant") == Some("primary");
    if state == NORMAL && is_main && !is_plain {
        state = 5;
    }
    let back = match is_plain {
        true => tool::flat(d, 1, state),
        false => Some((Class::Button, (1, state))),
    };
    if let Some((class, part)) = back {
        d.part(class, part, [0, 0, width, height]);
    }
    let color = match is_plain {
        true => d.ink(),
        false => d.ink_on(Class::Button, (1, state)),
    };
    let arrow = arrow(d);
    let inside = d.px(3.0);
    let text = label(d);
    let line = [inside, 0, width - 2 * inside - arrow, height];
    d.text(text, color, Align::Center, line);
    if arrow > 0 {
        d.text(
            "▾",
            color,
            Align::Center,
            [width - inside - arrow, 0, arrow, height],
        );
    }
    d.focus([inside, inside, width - 2 * inside, height - 2 * inside]);
}

pub fn hit(d: &Drawing, x: i32, y: i32) -> Option<usize> {
    whole(d, x, y)
}
