//! What `sight.js` has measured in a page: how far it is scrolled, and where that is what someone has selected.
//!
//! It runs next to the page and not in it, but what it measures is still up to the page. So these are only numbers, which
//! have to make sense, and never text.

use serde_json::Value;

/// Nothing is further away than that, in pixels of CSS
const FAR: f64 = 1e8;

/// How far a page is scrolled. All is in pixels of CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Scroll {
    pub at: (f64, f64),
    pub content: (f64, f64),
    /// What one sees of that
    pub view: (f64, f64),
    /// The engine doesn't draw the bar.
    pub is_bare: bool,
}

/// One end of what is selected, as a line from top to bottom
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    pub x: f64,
    pub y: f64,
    pub height: f64,
    /// The letter there is one that is read from right to left.
    pub is_rtl: bool,
    /// It isn't scrolled away.
    pub is_seen: bool,
}

/// What is selected in a page, or where its caret is
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Marks {
    /// Where it began, and where the caret is
    pub ends: [Mark; 2],
    pub has_some: bool,
    /// The caret is before where it began.
    pub is_back: bool,
    pub can_edit: bool,
    pub is_secret: bool,
    pub is_all: bool,
    /// A finger has hold of it.
    pub is_held: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Sight {
    Opened,
    Closed,
    Scroll(Scroll),
    /// The number is that of what this answers, or 0. Without marks, nothing can be selected or typed there.
    Marks(u64, Option<Marks>),
}

fn numbers<const N: usize>(at: &Value) -> Option<[f64; N]> {
    let all = at.as_array()?.iter().map(Value::as_f64);
    let all: Vec<f64> = all.collect::<Option<_>>()?;
    let is_fine = all.iter().all(|n| n.is_finite() && n.abs() <= FAR);
    all.try_into().ok().filter(|_| is_fine)
}

impl Scroll {
    fn parse(says: &Value) -> Option<Self> {
        let [x, y, width, height, seen_width, seen_height] = numbers(&says["at"])?;
        let is_fine = [width, height, seen_width, seen_height]
            .iter()
            .all(|n| *n >= 0.0);
        is_fine.then_some(Self {
            at: (x, y),
            content: (width, height),
            view: (seen_width, seen_height),
            is_bare: says["ours"] == true,
        })
    }

    /// Whether there is more than one sees, from left to right and from top to bottom. Less than a pixel is only rounded.
    pub fn is_longer(&self) -> (bool, bool) {
        (
            self.content.0 >= self.view.0 + 1.0,
            self.content.1 >= self.view.1 + 1.0,
        )
    }
}

impl Marks {
    fn parse(says: &Value) -> Option<Self> {
        let at: [f64; 10] = numbers(&says["at"])?;
        let end = |at: &[f64]| Mark {
            x: at[0],
            y: at[1],
            height: at[2].clamp(0.0, 1000.0),
            is_rtl: at[3] != 0.0,
            is_seen: at[4] != 0.0,
        };
        let flags = says["flags"].as_array()?;
        let has = |name: &str| flags.iter().any(|f| f == name);
        Some(Self {
            ends: [end(&at[..5]), end(&at[5..])],
            has_some: has("some"),
            is_back: has("back"),
            can_edit: has("edits"),
            is_secret: has("secret"),
            is_all: has("all"),
            is_held: has("held"),
        })
    }

    /// What one reads first, and last
    pub fn in_order(&self) -> [Mark; 2] {
        let [anchor, head] = self.ends;
        match self.is_back {
            true => [head, anchor],
            false => [anchor, head],
        }
    }

    /// Whether something at a point is selected
    pub fn has(&self, (x, y): (f64, f64)) -> bool {
        let [first, last] = self.in_order();
        if !self.has_some
            || y < first.y.min(last.y)
            || y > (first.y + first.height).max(last.y + last.height)
        {
            return false;
        }
        let is_one_line = (first.y - last.y).abs() < first.height.max(last.height) / 2.0;
        if is_one_line {
            return x >= first.x.min(last.x) && x <= first.x.max(last.x);
        }
        // Nothing is selected before the first letter in its line, or after the last one.
        let is_before = y <= first.y + first.height && (x < first.x) != first.is_rtl;
        let is_after = y >= last.y && (x > last.x) != last.is_rtl;
        !is_before && !is_after
    }
}

impl Sight {
    pub fn parse(says: &Value) -> Option<Self> {
        match says["kind"].as_str()? {
            "scroll" => Scroll::parse(says).map(Self::Scroll),
            "marks" => Some(Self::Marks(says["n"].as_u64()?, Marks::parse(says))),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn marks(text: &str) -> Marks {
        match Sight::parse(&serde_json::from_str(text).unwrap()) {
            Some(Sight::Marks(_, Some(marks))) => marks,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn how_far_it_is_scrolled() {
        let parse = |at: Value| Sight::parse(&json!({ "kind": "scroll", "at": at }));
        let Some(Sight::Scroll(scroll)) = parse(json!([0, 40.5, 800, 3000, 800, 600])) else {
            panic!("nothing");
        };
        assert_eq!(scroll.at, (0.0, 40.5));
        assert_eq!(scroll.is_longer(), (false, true));
        for bad in [
            json!([0, 1, 2]),
            json!([0, 1, 2, 3, 4, "5"]),
            json!([0, 1, -2, 3, 4, 5]),
            json!([0, 1e300, 2, 3, 4, 5]),
            json!({}),
        ] {
            assert_eq!(parse(bad), None);
        }
        assert_eq!(Sight::parse(&json!({ "kind": "other" })), None);
        assert_eq!(Sight::parse(&json!([])), None);
    }

    #[test]
    fn where_something_is_selected() {
        let text =
            r#"{"kind":"marks","n":3,"at":[10,20,16,0,1, 50,20,16,0,1],"flags":["some","edits"]}"#;
        let one = marks(text);
        assert!(one.has_some && one.can_edit && !one.is_back && !one.is_secret);
        assert!(one.has((30.0, 25.0)) && !one.has((60.0, 25.0)) && !one.has((30.0, 50.0)));
        // From the third line back to the first one
        let text =
            r#"{"kind":"marks","n":3,"at":[50,60,16,0,1, 100,20,16,0,1],"flags":["some","back"]}"#;
        let more = marks(text);
        assert_eq!(more.in_order()[0].x, 100.0);
        assert!(more.has((10.0, 45.0)) && more.has((120.0, 25.0)) && more.has((20.0, 65.0)));
        assert!(!more.has((50.0, 25.0)) && !more.has((70.0, 65.0)));
        // Nothing is there, or it can't be right.
        let none = Sight::parse(&json!({ "kind": "marks", "n": 4 }));
        assert_eq!(none, Some(Sight::Marks(4, None)));
        assert_eq!(Sight::parse(&json!({ "kind": "marks", "n": -4 })), None);
    }
}
