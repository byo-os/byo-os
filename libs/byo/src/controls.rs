//! Control semantics shared by the controls daemon and in-process hosts.

/// Each nonempty line is either a value or a value and label. Labels can contain '='.
pub fn options(raw: &str) -> Vec<(&str, &str)> {
    raw.lines()
        .filter(|line| !line.is_empty())
        .map(|line| line.split_once('=').unwrap_or((line, line)))
        .collect()
}

pub fn chosen(kind: &str, options: &[(&str, &str)], value: &str) -> Option<usize> {
    options
        .iter()
        .position(|(v, _)| *v == value)
        .or_else(|| matches!(kind, "segmented" | "tabs").then_some(0))
}

/// Estimate if a phone needs a menu before native text measurement is available.
pub fn needs_menu(options: &[(&str, &str)]) -> bool {
    options
        .iter()
        .map(|(_, label)| label.chars().count() as f64 * 8.2 + 24.)
        .sum::<f64>()
        > 340.
}

pub fn stepped(
    value: f64,
    steps: f64,
    min: Option<f64>,
    max: Option<f64>,
    step: Option<f64>,
) -> Option<f64> {
    let step = step.filter(|s| *s > 0.).unwrap_or(1.);
    let min = min.unwrap_or(f64::MIN);
    let max = max.unwrap_or(f64::MAX).max(min);
    let new = (value + steps * step).clamp(min, max);
    (new.is_finite() && new != value).then_some(new)
}

/// Alert buttons in declaration order and the actions for Enter and Escape.
pub struct Alert<'a> {
    pub buttons: Vec<(&'a str, &'a str)>,
    pub primary: &'a str,
    pub escape: &'a str,
}

pub fn alert<'a>(raw: &'a str, danger: &str, default: &'a str, cancel: &'a str) -> Alert<'a> {
    let mut buttons = options(raw);
    if buttons.is_empty() {
        buttons.push(("ok", "OK"));
    }
    let cancel = if cancel.is_empty() { "cancel" } else { cancel };
    let escape = if buttons.len() == 1 {
        buttons[0].0
    } else {
        cancel
    };
    let primary = if buttons.iter().any(|(id, _)| *id == default) {
        default
    } else {
        buttons
            .iter()
            .find(|(id, _)| *id != cancel && !danger.split_whitespace().any(|d| d == *id))
            .map_or(escape, |(id, _)| *id)
    };
    Alert {
        buttons,
        primary,
        escape,
    }
}
