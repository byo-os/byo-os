//! What a widget was told, see `platforms/WIDGETS.md`

use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub struct Props<'a>(pub &'a BTreeMap<String, String>);

/// A line of `options`
#[derive(Clone, Debug, PartialEq)]
pub enum Line {
    Choice { value: String, label: String },
    Separator,
}

impl Line {
    pub fn value(&self) -> Option<&str> {
        match self {
            Self::Choice { value, .. } => Some(value),
            Self::Separator => None,
        }
    }
}

impl<'a> Props<'a> {
    pub fn get(&self, name: &str) -> Option<&'a str> {
        self.0.get(name).map(String::as_str)
    }

    pub fn text(&self, name: &str) -> &'a str {
        self.get(name).unwrap_or_default()
    }

    pub fn has(&self, name: &str) -> bool {
        self.get(name).is_some_and(|v| v != "false")
    }

    pub fn number(&self, name: &str) -> Option<f64> {
        self.get(name)?.parse().ok().filter(|n: &f64| n.is_finite())
    }

    pub fn options(&self) -> Vec<Line> {
        let lines = self.text("options").lines().filter(|l| !l.is_empty());
        let line = |line: &str| match line.split_once('=') {
            _ if line == "-" => Line::Separator,
            Some((value, label)) => Line::Choice {
                value: value.to_owned(),
                label: label.to_owned(),
            },
            None => Line::Choice {
                value: line.to_owned(),
                label: line.to_owned(),
            },
        };
        lines.map(line).collect()
    }
}

/// What arrows are called in a freedesktop icon theme, for apps that don't say that
fn arrow(name: &str) -> Option<&'static str> {
    match name {
        "sf:chevron.left" | "sf:arrow.left" => Some("go-previous"),
        "sf:chevron.right" | "sf:arrow.right" => Some("go-next"),
        _ => None,
    }
}

/// The names that a freedesktop icon theme can have, of all in the name of an `icon`, the best first. Symbols in the color of the text
/// are, as GNOME has those on its controls.
pub fn theme_icons(names: &str) -> Vec<String> {
    let all: Vec<&str> = names.split_whitespace().collect();
    let own = all.iter().filter_map(|n| n.strip_prefix("fd:"));
    let arrows = all.iter().filter_map(|n| -> Option<&str> { arrow(n) });
    let all: Vec<&str> = own.chain(arrows).collect();
    let symbolic = all.iter().map(|n| n.trim_end_matches("-symbolic"));
    let symbolic = symbolic.map(|n| format!("{n}-symbolic"));
    let others = all.iter().filter(|n| !n.ends_with("-symbolic"));
    symbolic.chain(others.map(|n| (*n).to_owned())).collect()
}

/// How many digits a number has after its point. More than 6 only come from how computers count.
pub fn decimals(number: f64) -> usize {
    let text = format!("{number:.6}");
    let digits = text.trim_end_matches('0');
    digits.split_once('.').map_or(0, |(_, d)| d.len())
}

/// A number with at most that many digits after its point
pub fn rounded(number: f64, decimals: usize) -> String {
    let factor = 10_f64.powi(decimals.min(9) as i32);
    let new = (number * factor).round() / factor;
    // Nobody wants to see `-0`.
    if new == 0.0 {
        "0".into()
    } else {
        new.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options() {
        let all = BTreeMap::from([("options".to_owned(), "a=A = 1\n-\nb=\nc".to_owned())]);
        let choice = |value: &str, label: &str| Line::Choice {
            value: value.into(),
            label: label.into(),
        };
        let wanted = [
            choice("a", "A = 1"),
            Line::Separator,
            choice("b", ""),
            choice("c", "c"),
        ];
        assert_eq!(Props(&all).options(), wanted);
    }

    #[test]
    fn flags_and_numbers() {
        let all = [
            ("on", "true"),
            ("off", "false"),
            ("n", "-0.5"),
            ("bad", "inf"),
        ];
        let all = all
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let props = Props(&all);
        assert!(props.has("on") && !props.has("off") && !props.has("none"));
        assert_eq!(props.number("n"), Some(-0.5));
        assert_eq!(props.number("bad"), None);
    }

    #[test]
    fn digits() {
        assert_eq!(
            (decimals(1.0), decimals(0.25), decimals(0.1 + 0.2)),
            (0, 2, 1)
        );
        assert_eq!(rounded(0.1 + 0.2, 1), "0.3");
        assert_eq!(rounded(-0.01, 0), "0");
        assert_eq!(rounded(12.0, 2), "12");
    }

    #[test]
    fn names_of_icons() {
        let names = theme_icons("sf:xmark fd:window-close fd:close");
        let wanted = [
            "window-close-symbolic",
            "close-symbolic",
            "window-close",
            "close",
        ];
        assert_eq!(names, wanted);
        assert_eq!(theme_icons("fd:a-symbolic"), ["a-symbolic"]);
        let first = theme_icons("fd:a-symbolic fd:b");
        assert_eq!(first, ["a-symbolic", "b-symbolic", "b"]);
        let back = theme_icons("sf:chevron.left");
        assert_eq!(back, ["go-previous-symbolic", "go-previous"]);
    }
}
