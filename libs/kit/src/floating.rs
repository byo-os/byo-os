//! Small panels next to something, such as what a word means. `byo-windows` draws the panel, decides where it is, and lets
//! people move it. See “Floating panels” in `services/windows/WINDOWS.md`.

use byo::Prop;

use crate::out::{flag, val};
use crate::props::{has, number};

/// The type of these objects
pub const KIND: &str = "floating-panel";

/// What such a panel has in it: one view, which can get smaller than what is in it if there isn't enough space
pub const CONTENT: &str = "dir-auto w-full min-h-0 flex-auto flex-col";

/// Something on the screen, such as a caret
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl Rect {
    /// From four numbers with spaces between them
    pub fn parse(text: &str) -> Option<Self> {
        let mut sides = text.split_whitespace().map(|n| n.parse::<f64>().ok());
        let mut side = || sides.next().flatten().filter(|n| n.is_finite());
        Some(Self {
            x: side()?,
            y: side()?,
            width: side()?.max(0.0),
            height: side()?.max(0.0),
        })
    }

    /// From the answer to `?measure`. `None` if one can't see it.
    pub fn measured(props: &[Prop]) -> Option<Self> {
        if has(props, "error") || has(props, "hidden") {
            return None;
        }
        Some(Self {
            x: number(props, "x")?,
            y: number(props, "y")?,
            width: number(props, "width").unwrap_or(0.0).max(0.0),
            height: number(props, "height").unwrap_or(0.0).max(0.0),
        })
    }

    /// The prop `anchor` of a panel
    pub fn prop(&self) -> Prop {
        let Self {
            x,
            y,
            width,
            height,
        } = self;
        val("anchor", format!("{x} {y} {width} {height}"))
    }
}

/// What a panel is like. Sizes are those of its content.
#[derive(Debug, Clone, Default)]
pub struct Floating<'a> {
    pub title: &'a str,
    pub width: f64,
    pub height: Option<f64>,
    /// If its content decides how high it is
    pub max_height: Option<f64>,
    /// What it is next to
    pub anchor: Option<Rect>,
    /// Where it is without that: `middle`, `top`, `bottom` or `top-right`. It is in the middle if this is empty.
    pub place: &'a str,
    /// A press next to it closes it, until someone has moved it.
    pub is_transient: bool,
}

impl Floating<'_> {
    pub fn props(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", self.title),
            val("width", self.width.to_string()),
        ];
        let heights = [("height", self.height), ("max-height", self.max_height)];
        for (name, height) in heights {
            props.extend(height.map(|h| val(name, h.to_string())));
        }
        props.extend(self.anchor.map(|a| a.prop()));
        if !self.place.is_empty() {
            props.push(val("place", self.place));
        }
        if self.is_transient {
            props.push(flag("transient"));
        }
        props
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_is_next_to() {
        let rect = Rect {
            x: 10.0,
            y: 20.5,
            width: 2.0,
            height: 18.0,
        };
        assert_eq!(rect.prop(), val("anchor", "10 20.5 2 18"));
        assert_eq!(Rect::parse("10 20.5 2 18"), Some(rect));
        assert_eq!(Rect::parse("10 20.5 2"), None);
        assert_eq!(Rect::parse("10 NaN 2 18"), None);
        // A caret has no width.
        let caret = [val("x", "10"), val("y", "20.5"), val("height", "18")];
        assert_eq!(Rect::measured(&caret), Some(Rect { width: 0.0, ..rect }));
        assert_eq!(Rect::measured(&[val("error", "unhandled")]), None);
    }

    #[test]
    fn what_it_says() {
        let panel = Floating {
            title: "Dictionary",
            width: 380.0,
            max_height: Some(340.0),
            is_transient: true,
            ..Floating::default()
        };
        let expected = [
            val("title", "Dictionary"),
            val("width", "380"),
            val("max-height", "340"),
            flag("transient"),
        ];
        assert_eq!(panel.props(), expected);
    }
}
