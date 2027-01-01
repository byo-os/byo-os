//! Several categories next to each other, which a finger scrolls sideways, as on the keyboards of phones. Characters go
//! from the top to the bottom, and then to the right.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;

use crate::categories;
use crate::data::Item;
use crate::used::Used;

/// The names of categories are above them, and there is some space between two.
const TITLE: f64 = 20.0;
const BETWEEN: f64 = 18.0;
const SIDES: f64 = 6.0;
/// So much further than one can see there are cells already.
const AHEAD: f64 = 240.0;

#[derive(Debug, Clone, PartialEq)]
struct Section {
    id: String,
    title: String,
    /// Where its characters begin among all of them
    start: usize,
    count: usize,
    /// Where it is, and how wide
    x: f64,
    width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    sections: Vec<Section>,
    size: f64,
    /// Of what one sees of it
    view: (f64, f64),
    scroll: f64,
}

/// Names of categories and what is in them, such as `recent, emoji-smileys+emoji-people`
fn read(list: &str, used: &Used) -> Vec<(String, String, Vec<Item>)> {
    let sections = list.split(',').map(str::trim).filter(|s| !s.is_empty());
    let section = |names: &str| {
        let mut names = names.split('+').map(str::trim);
        let first = names.next().unwrap_or_default().to_owned();
        let mut items = categories::items(&first, used);
        let title = categories::find(&first).map_or(String::new(), |c| c.label.to_string());
        let title = match first.as_str() {
            "emoji-smileys" => "Smileys and People".to_owned(),
            _ => title,
        };
        items.extend(names.flat_map(|n| categories::items(n, used)));
        (first, title, items)
    };
    sections.map(section).collect()
}

impl Sheet {
    /// All characters that are in it, too
    pub fn new(list: &str, size: f64, used: &Used) -> (Self, Vec<Item>) {
        let mut all = Vec::new();
        let mut sections = Vec::new();
        for (id, title, items) in read(list, used) {
            if items.is_empty() {
                continue;
            }
            sections.push(Section {
                id,
                title,
                start: all.len(),
                count: items.len(),
                x: 0.0,
                width: 0.0,
            });
            all.extend(items);
        }
        let mut sheet = Self {
            sections,
            size,
            view: (390.0, 4.0 * size + TITLE),
            scroll: 0.0,
        };
        sheet.place();
        (sheet, all)
    }

    /// As large as the one before it
    pub fn take_view(&mut self, old: &Self) {
        self.view = old.view;
        self.scroll = old.scroll;
        self.place();
    }

    fn rows(&self) -> usize {
        (((self.view.1 - TITLE) / self.size) as usize).max(1)
    }

    fn place(&mut self) {
        let rows = self.rows();
        let mut x = SIDES;
        for section in &mut self.sections {
            section.x = x;
            section.width = section.count.div_ceil(rows) as f64 * self.size;
            x += section.width + BETWEEN;
        }
    }

    pub fn width(&self) -> f64 {
        let last = self.sections.last();
        last.map_or(0.0, |s| s.x + s.width + SIDES)
    }

    /// Returns whether the characters are elsewhere now.
    pub fn resize(&mut self, width: f64, height: f64) -> bool {
        // Something around it is hidden.
        if width <= 0.0 || height <= 0.0 {
            return false;
        }
        let rows = self.rows();
        self.view = (width, height);
        self.place();
        rows != self.rows()
    }

    /// Returns whether it shows another category now.
    pub fn scrolled(&mut self, to: f64) -> bool {
        let old = self.section().map(|s| s.start);
        self.scroll = to;
        self.section().map(|s| s.start) != old
    }

    /// The one that is the first at the left, or where there is more of it than of the last one
    fn section(&self) -> Option<&Section> {
        let middle = self.scroll + self.view.0 * 0.3;
        let before = self.sections.iter().rev().find(|s| s.x <= middle);
        before.or(self.sections.first())
    }

    pub fn category(&self) -> &str {
        self.section().map_or("", |s| &s.id)
    }

    /// Where to scroll to, for a category
    pub fn place_of(&self, category: &str) -> Option<f64> {
        let section = self.sections.iter().find(|s| s.id == category)?;
        let most = (self.width() - self.view.0).max(0.0);
        Some((section.x - SIDES).min(most))
    }

    /// Which characters one needs now
    pub fn range(&self) -> (usize, usize) {
        let rows = self.rows();
        let (from, to) = (self.scroll - AHEAD, self.scroll + self.view.0 + AHEAD);
        let mut range = (usize::MAX, 0);
        for section in &self.sections {
            if section.x + section.width < from || section.x > to {
                continue;
            }
            let column = |x: f64| ((x - section.x) / self.size).max(0.0) as usize;
            let first = section.start + (column(from) * rows).min(section.count);
            let end = section.start + ((column(to) + 1) * rows).min(section.count);
            range = (range.0.min(first), range.1.max(end));
        }
        (range.0.min(range.1), range.1)
    }

    /// The classes for where a character is
    pub fn cell(&self, index: usize) -> String {
        let section = self.sections.iter().rev().find(|s| s.start <= index);
        let Some(section) = section else {
            return String::new();
        };
        let rows = self.rows();
        let (column, row) = (
            (index - section.start) / rows,
            (index - section.start) % rows,
        );
        let x = section.x + column as f64 * self.size;
        let y = TITLE + row as f64 * self.size;
        let size = self.size;
        format!("absolute left-[{x:.0}px] top-[{y:.0}px] w-[{size:.0}px] h-[{size:.0}px]")
    }

    pub fn content(&self) -> [Prop; 1] {
        let class = format!("relative h-full shrink-0 w-[{:.0}px]", self.width());
        [val("class", class)]
    }

    /// The names above the characters
    pub fn draw_titles(&self, prefix: &str, page: &mut Page) {
        for (i, section) in self.sections.iter().enumerate() {
            let place = format!("absolute left-[{:.0}px] top-0", section.x + 4.0);
            let class = "text-xs font-semibold text-fg-muted whitespace-nowrap";
            page.view(&format!("{prefix}-head{i}"), &place, |page| {
                page.text(&format!("{prefix}-title{i}"), &section.title, class);
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIST: &str = "recent, emoji-smileys+emoji-people, emoji-nature";

    #[test]
    fn from_the_top_to_the_bottom() {
        let (mut sheet, items) = Sheet::new(LIST, 40.0, &Used::default());
        // Nothing was used yet, so there is no such part.
        assert_eq!(sheet.category(), "emoji-smileys");
        sheet.resize(400.0, 4.0 * 40.0 + TITLE);
        assert!(sheet.cell(0).contains("left-[6px] top-[20px]"));
        assert!(sheet.cell(3).contains("left-[6px] top-[140px]"));
        assert!(sheet.cell(4).contains("left-[46px] top-[20px]"));
        let (first, end) = sheet.range();
        assert_eq!(first, 0);
        assert!(end >= 40 && end < 100, "{end}");
        // The next category begins in a column of its own.
        let nature = sheet.place_of("emoji-nature").unwrap();
        assert!(sheet.scrolled(nature));
        assert_eq!(sheet.category(), "emoji-nature");
        let (first, end) = sheet.range();
        assert!(first > 100 && end <= items.len());
        // More space, other columns
        assert!(sheet.resize(400.0, 5.0 * 40.0 + TITLE));
        assert!(sheet.cell(4).contains("left-[6px] top-[180px]"));
        assert!(!sheet.resize(0.0, 0.0));
    }
}
