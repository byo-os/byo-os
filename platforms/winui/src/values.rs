//! What controls show and what people do with them, without any of XAML, so that it can be tested anywhere.

/// What one can choose, and what is chosen. XAML says so for both what people and what we have done, maybe later, so only what is new
/// here is an event.
#[derive(Debug, Default)]
pub struct Choices {
    /// For each line. A separator has none.
    values: Vec<Option<String>>,
    chosen: Option<String>,
}

impl Choices {
    pub fn set(&mut self, values: Vec<Option<String>>, chosen: Option<&str>) {
        self.values = values;
        self.chosen = chosen.map(str::to_owned);
    }

    /// The line that is chosen
    pub fn index(&self) -> Option<usize> {
        let chosen = self.chosen.as_ref()?;
        self.values.iter().position(|v| v.as_ref() == Some(chosen))
    }

    /// A control says that this line is chosen. Returns the value if that is new.
    pub fn choose(&mut self, line: usize) -> Option<String> {
        let value = self.values.get(line)?.clone()?;
        if self.chosen.as_ref() == Some(&value) {
            return None;
        }
        self.chosen = Some(value.clone());
        Some(value)
    }
}

/// The value of a slider, which changes a lot while someone drags it, and counts once they are done
#[derive(Debug, Default)]
pub struct Drag {
    value: f64,
    is_held: bool,
    /// We change it now.
    is_ours: bool,
    /// Nobody has heard yet that this is the value that counts.
    is_open: bool,
}

impl Drag {
    /// The daemon says another value. Returns whether to show it, as it waits while someone drags. Until `set`, whatever the control
    /// does is because of that.
    pub fn begin(&mut self) -> bool {
        self.is_ours = !self.is_held;
        self.is_ours
    }

    /// The control shows this value, as we wanted.
    pub fn set(&mut self, value: f64) {
        self.value = value;
        self.is_open = false;
        self.is_ours = false;
    }

    /// The control has another value. Returns whether someone did that.
    pub fn moved(&mut self, value: f64) -> bool {
        if self.is_ours || self.value == value {
            return false;
        }
        self.value = value;
        self.is_open = true;
        true
    }

    pub fn hold(&mut self) {
        self.is_held = true;
    }

    pub fn release(&mut self) {
        self.is_held = false;
    }

    /// The value that counts from now on, if someone has changed it and doesn't hold it any more
    pub fn settle(&mut self) -> Option<f64> {
        let is_done = self.is_open && !self.is_held;
        self.is_open &= !is_done;
        is_done.then_some(self.value)
    }
}

/// A number that goes up and down in steps
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    pub value: f64,
    pub step: f64,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl Default for Steps {
    fn default() -> Self {
        Self {
            value: 0.0,
            step: 1.0,
            min: None,
            max: None,
        }
    }
}

impl Steps {
    /// The value after one more step, if there is another one
    pub fn next(&self, is_up: bool) -> Option<f64> {
        let by = if is_up { self.step } else { -self.step };
        let next = (self.value + by)
            .max(self.min.unwrap_or(f64::NEG_INFINITY))
            .min(self.max.unwrap_or(f64::INFINITY));
        // 0.1 + 0.2 isn't quite 0.3.
        let next = (next * 1e9).round() / 1e9;
        ((next - self.value).abs() > 1e-9).then_some(next)
    }
}

/// How far apart `count` lines are that are spread evenly
pub fn between_ticks(min: f64, max: f64, count: f64) -> Option<f64> {
    (count >= 2.0 && max > min).then(|| (max - min) / (count.floor() - 1.0))
}

/// Whether a finger that has gone this far from where it was put down only scrolls. Sliders keep those that go along them.
pub fn is_scrolling([x, y]: [f32; 2], slop: f32, is_slider: bool) -> bool {
    x.hypot(y) > slop && !(is_slider && x.abs() >= y.abs())
}

/// What is behind a row of a sidebar, as `NavigationViewItem` has it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Back {
    Nothing,
    /// `SubtleFillColorTertiary`
    Faint,
    /// `SubtleFillColorSecondary`
    Clear,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Row {
    /// One can choose it, or close what is below it.
    pub is_useful: bool,
    pub is_selected: bool,
    /// Something is dragged onto it.
    pub is_highlighted: bool,
    pub is_hovered: bool,
}

impl Row {
    pub fn back(self) -> Back {
        match self {
            Self {
                is_highlighted: true,
                ..
            } => Back::Clear,
            Self {
                is_useful: false, ..
            } => Back::Nothing,
            Self {
                is_selected: true,
                is_hovered: true,
                ..
            } => Back::Faint,
            Self {
                is_selected,
                is_hovered,
                ..
            } if is_selected || is_hovered => Back::Clear,
            _ => Back::Nothing,
        }
    }
}

/// How far a value is on the way from the least to the most
pub fn way_to([min, max]: [f64; 2], value: f64) -> f64 {
    match max > min {
        true => ((value - min) / (max - min)).clamp(0.0, 1.0),
        false => 0.0,
    }
}

/// How much of a slider is before the part that is filled, in it, and after it, if that goes from `from` to the value
pub fn filled(range: [f64; 2], from: f64, value: f64) -> [f64; 3] {
    let (from, value) = (way_to(range, from), way_to(range, value));
    let (start, end) = (from.min(value), from.max(value));
    [start, end - start, 1.0 - end]
}

/// `x y width height` in the content of a window, in the pixels of all of the window. `above` is the height of what is above the
/// content, which has pixels already.
pub fn in_pixels(rect: [f32; 4], scale: f32, above: i32) -> [f32; 4] {
    let [x, y, width, height] = rect.map(|v| v * scale);
    [x, y + above as f32, width, height]
}

/// The other way around, for a point
pub fn in_content([x, y]: [f32; 2], scale: f32, above: i32) -> (f32, f32) {
    (x / scale, (y - above as f32) / scale)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn choices(chosen: Option<&str>) -> Choices {
        let values = ["a", "-", "b"].map(|v| (v != "-").then(|| v.to_owned()));
        let mut choices = Choices::default();
        choices.set(values.into(), chosen);
        choices
    }

    #[test]
    fn only_new_choices_are_events() {
        let mut all = choices(Some("a"));
        assert_eq!(all.index(), Some(0));
        assert_eq!(all.choose(0), None);
        assert_eq!(all.choose(1), None);
        assert_eq!(all.choose(9), None);
        assert_eq!(all.choose(2).as_deref(), Some("b"));
        assert_eq!(all.choose(2), None);
        assert_eq!(all.index(), Some(2));
    }

    #[test]
    fn nothing_has_to_be_chosen() {
        assert_eq!(choices(None).index(), None);
        assert_eq!(choices(Some("gone")).index(), None);
        assert_eq!(choices(None).choose(0).as_deref(), Some("a"));
    }

    #[test]
    fn a_slider_counts_once_it_is_released() {
        let mut drag = Drag::default();
        assert!(drag.begin());
        assert!(!drag.moved(4.0));
        drag.set(5.0);
        assert!(!drag.moved(5.0));
        drag.hold();
        assert!(drag.moved(6.0));
        assert_eq!(drag.settle(), None);
        assert!(!drag.begin());
        assert!(drag.moved(7.0));
        drag.release();
        assert_eq!(drag.settle(), Some(7.0));
        assert_eq!(drag.settle(), None);
        assert!(drag.begin());
    }

    #[test]
    fn a_slider_can_move_before_it_is_held() {
        let mut drag = Drag::default();
        assert!(drag.moved(1.0));
        drag.hold();
        assert_eq!(drag.settle(), None);
        drag.release();
        assert_eq!(drag.settle(), Some(1.0));
        // A screen reader doesn't hold anything.
        assert!(drag.moved(3.0));
        assert_eq!(drag.settle(), Some(3.0));
    }

    #[test]
    fn steps_end_at_the_limits() {
        let steps = Steps {
            value: 0.2,
            step: 0.1,
            min: Some(0.15),
            max: Some(0.3),
        };
        assert_eq!(steps.next(true), Some(0.3));
        assert_eq!(steps.next(false), Some(0.15));
        let end = Steps {
            value: 0.3,
            ..steps
        };
        assert_eq!(end.next(true), None);
        assert_eq!(Steps::default().next(false), Some(-1.0));
    }

    #[test]
    fn ticks_are_at_both_ends() {
        assert_eq!(between_ticks(0.0, 10.0, 3.0), Some(5.0));
        assert_eq!(between_ticks(0.0, 10.0, 1.0), None);
        assert_eq!(between_ticks(4.0, 4.0, 3.0), None);
    }

    #[test]
    fn fingers_scroll_across_sliders() {
        assert!(!is_scrolling([3.0, 3.0], 10.0, false));
        assert!(is_scrolling([20.0, 3.0], 10.0, false));
        assert!(!is_scrolling([20.0, 3.0], 10.0, true));
        assert!(is_scrolling([3.0, -20.0], 10.0, true));
    }

    #[test]
    fn rows_show_what_they_are() {
        let row = Row {
            is_useful: true,
            ..Default::default()
        };
        assert_eq!(row.back(), Back::Nothing);
        let hovered = Row {
            is_hovered: true,
            ..row
        };
        assert_eq!(hovered.back(), Back::Clear);
        let both = Row {
            is_selected: true,
            ..hovered
        };
        assert_eq!(both.back(), Back::Faint);
        let heading = Row {
            is_useful: false,
            ..both
        };
        assert_eq!(heading.back(), Back::Nothing);
    }

    #[test]
    fn knows_where_things_are_in_the_window() {
        let [x, y, width, height] = in_pixels([10.0, 20.0, 30.0, 40.0], 1.5, 48);
        assert_eq!([x, y, width, height], [15.0, 78.0, 45.0, 60.0]);
        assert_eq!(in_content([x, y], 1.5, 48), (10.0, 20.0));
        // On the title bar
        assert!(in_content([0.0, 10.0], 1.0, 32).1 < 0.0);
    }

    #[test]
    fn fills_a_slider_from_anywhere() {
        assert_eq!(filled([-10.0, 10.0], 0.0, 5.0), [0.5, 0.25, 0.25]);
        assert_eq!(filled([-10.0, 10.0], 0.0, -5.0), [0.25, 0.25, 0.5]);
        assert_eq!(filled([0.0, 1.0], 0.5, 0.5), [0.5, 0.0, 0.5]);
        // Out of its range, and without one
        assert_eq!(filled([0.0, 1.0], -3.0, 9.0), [0.0, 1.0, 0.0]);
        assert_eq!(way_to([1.0, 1.0], 1.0), 0.0);
    }
}
