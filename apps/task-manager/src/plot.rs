//! Graphs of the last minutes, as a row of bars without a gap.
//!
//! Views have the colors of the theme by themselves, and only one of them comes and one goes with each new
//! value, as the others only move over. A picture would have to be drawn and sent anew each time.

use std::collections::HashMap;

use byo_kit::out::val;
use byo_kit::page::Page;

use crate::history::History;

/// The bars in the view `id`, which has to be there
#[derive(Debug)]
pub struct Plot {
    id: String,
    count: usize,
    scale: f64,
    /// The first one that is there, and the one after the last
    drawn: Option<(u64, u64)>,
}

/// The view that the bars go into
pub fn frame(id: &str, page: &mut Page) {
    let class = "absolute left-0 top-0 w-full h-full flex flex-row items-end";
    page.view(id, class, |_| ());
}

impl Plot {
    pub fn new(id: impl Into<String>, count: usize) -> Self {
        Self {
            id: id.into(),
            count,
            scale: 0.0,
            drawn: None,
        }
    }

    /// Have the last values there. `scale` is what is at the top.
    pub fn update(&mut self, history: &History, scale: f64, page: &mut Page) {
        let bars = history.tail(self.count);
        let Some(first) = bars.first().map(|(number, _)| *number) else {
            return;
        };
        let end = first + bars.len() as u64;
        let is_all = self.drawn.is_none() || self.scale != scale;
        let (old_first, old_end) = self.drawn.unwrap_or((first, first));
        if !is_all && old_end == end {
            return;
        }
        for number in old_first..first.min(old_end) {
            page.remove("view", &format!("{}-{number}", self.id));
        }
        page.patch_with("view", &self.id, |page| {
            for (number, value) in bars {
                if !is_all && number < old_end {
                    continue;
                }
                let id = format!("{}-{number}", self.id);
                let Some(value) = value else {
                    page.view(&id, "flex-1 min-w-0 h-full", |_| ());
                    continue;
                };
                let share = (value / scale).clamp(0.0, 1.0) * 100.0;
                let class = "flex-1 min-w-0 border-t-2 border-accent bg-accent/25";
                let props = [val("class", class), val("height", format!("{share:.1}%"))];
                page.put("view", &id, &props);
            }
        });
        self.drawn = Some((first, end));
        self.scale = scale;
    }
}

/// Texts that change often. Only those that are different are sent.
#[derive(Debug, Default)]
pub struct Texts(HashMap<String, String>);

impl Texts {
    pub fn set(&mut self, id: &str, content: &str, page: &mut Page) {
        if self.0.get(id).is_some_and(|old| old == content) {
            return;
        }
        page.patch("text", id, &[val("content", content)]);
        self.0.insert(id.to_owned(), content.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_new_bars_are_sent() {
        let mut history = History::new(3);
        history.push(Some(50.0));
        let mut plot = Plot::new("cpu", 3);
        let mut update = |history: &History, scale| {
            let mut page = Page::new(());
            plot.update(history, scale, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let out = update(&history, 100.0);
        assert_eq!(out.matches("+view").count(), 3, "{out}");
        assert!(
            out.contains("+view cpu-3 ") && out.contains("height=50.0%"),
            "{out}"
        );
        assert_eq!(update(&history, 100.0), "");
        history.push(Some(200.0));
        let out = update(&history, 100.0);
        assert!(out.contains("-view cpu-1\n"), "{out}");
        assert_eq!(out.matches("+view").count(), 1, "{out}");
        assert!(
            out.contains("+view cpu-4 ") && out.contains("height=100.0%"),
            "{out}"
        );
        let out = update(&history, 400.0);
        assert_eq!(out.matches("+view").count(), 3, "{out}");
        assert!(
            out.contains("height=12.5%") && !out.contains("-view cpu-2\n"),
            "{out}"
        );
        history.skip(5);
        let out = update(&history, 400.0);
        assert_eq!(out.matches("\n-view").count(), 3, "{out}");
    }
}
