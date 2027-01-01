//! The letters at the right edge of a `list-view` or `grid-view` in alphabetical order, along which a finger gets to
//! each of them at once. See “Letters at the side” in `LISTS.md`.
//!
//! The app says at which items they begin. So nothing here depends on which items there are.

use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;

use super::{List, Lists, Out, local, px, text};
use crate::bars::Answer;
use crate::phone;
use crate::state::number;
use byo_kit::tr;

/// How wide the letters are. The items have that much less.
pub(super) const SPACE: &str = "pe-5";
/// How high each of them is, in pixels
const CELL: f64 = 14.0;
/// How large the one next to a finger is
const LARGE: f64 = 56.0;
/// Longer ones aren't letters.
const LONGEST: usize = 3;

/// What there is at a place of the column
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Cell {
    /// One of the letters, by its number
    Letter(usize, String),
    /// Those between two others, for which there is no space
    Between(usize, usize),
}

/// The letter that someone is at
#[derive(Debug, Clone, Copy, PartialEq)]
struct Held {
    letter: usize,
    /// How far down in the column
    y: f64,
    /// It is a finger, which covers the letter.
    is_finger: bool,
}

#[derive(Default)]
pub(super) struct Letters {
    /// Which item each one begins at
    all: Vec<(usize, String)>,
    /// These items are headings, which keys go past.
    has_headings: bool,
    /// How high the space for them is, once that is known
    height: Option<f64>,
    /// A finger has been in the list.
    pub(super) is_touched: bool,
    /// What one sees now
    pub(super) shown: Vec<Cell>,
    held: Option<Held>,
}

/// `12 B`, one per line, in the order of the items
fn read(sections: &str) -> Vec<(usize, String)> {
    let mut all: Vec<(usize, String)> = Vec::new();
    for line in sections.lines() {
        let Some((start, label)) = line.trim().split_once(' ') else {
            continue;
        };
        let label: String = label.trim().chars().take(LONGEST).collect();
        let Ok(start) = start.parse::<usize>() else {
            continue;
        };
        if !label.is_empty() && all.last().is_none_or(|(before, _)| *before <= start) {
            all.push((start, label));
        }
    }
    all
}

/// What fits into `height`: all letters, or else some with dots between them, always with the first and the last
fn fit(all: &[(usize, String)], height: f64) -> Vec<Cell> {
    let places = (height / CELL).max(0.0) as usize;
    let letter = |i: usize| Cell::Letter(i, all[i].1.clone());
    if all.len() < 2 {
        return Vec::new();
    }
    if all.len() <= places {
        return (0..all.len()).map(letter).collect();
    }
    let count = places.div_ceil(2);
    if count < 2 {
        return Vec::new();
    }
    let mut cells = vec![letter(0)];
    let mut last = 0;
    for i in 1..count {
        let next = (i * (all.len() - 1) + (count - 1) / 2) / (count - 1);
        if next > last + 1 {
            cells.push(Cell::Between(last + 1, next - 1));
        }
        cells.push(letter(next));
        last = next;
    }
    cells
}

/// Which letter is at `y` in a column that is as high as `height`, in the middle of which the cells are
fn letter_at(cells: &[Cell], height: f64, y: f64) -> Option<usize> {
    let top = (height - cells.len() as f64 * CELL) / 2.0;
    let place = ((y - top) / CELL).min(cells.len() as f64 - 0.001).max(0.0);
    Some(match cells.get(place as usize)? {
        Cell::Letter(letter, _) => *letter,
        Cell::Between(first, last) => {
            let within = place.fract() * (last - first + 1) as f64;
            (first + within as usize).min(*last)
        }
    })
}

impl List {
    pub(super) fn read_letters(&mut self) {
        let sections = self.props.get("sections").map_or("", String::as_str);
        self.letters.all = read(sections);
        self.letters.has_headings = self.props.get("headings").is_some_and(|v| v != "false");
    }

    pub(super) fn has_letters(&self) -> bool {
        !self.letters.all.is_empty()
    }

    /// The list is higher or lower than before by so much. What covers its edges is the same.
    pub(super) fn stretch_letters(&mut self, by: f64) {
        self.letters.height = self.letters.height.map(|h| h + by).filter(|h| *h > 0.0);
    }

    /// The letters that there should be now
    pub(super) fn wanted_letters(&self) -> Vec<Cell> {
        let is_wanted = match self.props.get("letters").map(String::as_str) {
            Some("never") => false,
            Some("always") => true,
            _ => self.is_on_phone() || self.letters.is_touched,
        };
        // A table has its columns up to the edge.
        let is_long = self.size.1 > 0.0 && self.whole_height() > self.size.1;
        if !is_wanted || !is_long || !self.columns.is_empty() {
            return Vec::new();
        }
        fit(&self.letters.all, self.column_height())
    }

    /// With the space around the items
    pub(super) fn whole_height(&self) -> f64 {
        self.height() + self.space.top + self.space.bottom
    }

    fn column_height(&self) -> f64 {
        self.letters.height.unwrap_or(self.size.1)
    }

    fn letters_part(&self, name: &str) -> String {
        format!("{}-{name}", self.prefix)
    }

    /// The column, at the edge of the list. What is covered there, such as by the bar with which one goes home, has none.
    pub(super) fn draw_letters(&self, em: &mut Emitter<impl Write>) -> io::Result<()> {
        if self.letters.shown.is_empty() {
            return Ok(());
        }
        let look = "absolute end-0 top-0 bottom-0 w-5 py-safe flex flex-col pointer-events-none";
        let around = [Prop::val("class", look)];
        em.upsert_with("view", &self.letters_part("letters"), &around, |em| {
            let strip = [
                Prop::val(
                    "class",
                    "relative w-full flex-1 min-h-0 flex flex-col items-center justify-center \
                     pointer-events-auto",
                ),
                Prop::val(
                    "events",
                    "resize, pointerdown, pointermove, pointerup, pointercancel",
                ),
                Prop::val("touch-action", "none"),
                Prop::val("aria-label", tr!("Section index")),
            ];
            em.upsert_with("view", &self.letters_part("strip"), &strip, |em| {
                for (i, cell) in self.letters.shown.iter().enumerate() {
                    self.draw_cell(em, i, cell)?;
                }
                self.draw_large(em)
            })
        })
    }

    fn draw_cell(&self, em: &mut Emitter<impl Write>, i: usize, cell: &Cell) -> io::Result<()> {
        let look = "w-full h-[14px] shrink-0 flex items-center justify-center pointer-events-none";
        let id = self.letters_part(&format!("s{i}"));
        em.upsert_with("view", &id, &[Prop::val("class", look)], |em| match cell {
            Cell::Letter(_, label) => {
                let look = "text-[10px] font-semibold whitespace-nowrap text-accent";
                let label = [
                    Prop::val("content", label.clone()),
                    Prop::val("class", look),
                ];
                em.upsert("text", &format!("{id}-t"), &label)
            }
            Cell::Between(..) => {
                let look = [Prop::val("class", "w-[3px] h-[3px] rounded-full bg-accent")];
                em.upsert("view", &format!("{id}-d"), &look)
            }
        })
    }

    /// The letter next to a finger
    fn draw_large(&self, em: &mut Emitter<impl Write>) -> io::Result<()> {
        let Some(held) = self.letters.held.filter(|h| h.is_finger) else {
            return Ok(());
        };
        let Some((_, label)) = self.letters.all.get(held.letter) else {
            return Ok(());
        };
        let most = (self.column_height() - LARGE).max(0.0);
        let props = [
            Prop::val(
                "class",
                "absolute end-[44px] w-14 h-14 flex items-center justify-center \
                 pointer-events-none skin-keyboard-preview",
            ),
            px("top", (held.y - LARGE / 2.0).clamp(0.0, most)),
        ];
        let id = self.letters_part("large");
        em.upsert_with("view", &id, &props, |em| {
            let look = "text-3xl whitespace-nowrap text-fg";
            let label = [
                Prop::val("content", label.clone()),
                Prop::val("class", look),
            ];
            em.upsert("text", &format!("{id}-t"), &label)
        })
    }

    /// Where to scroll for an item to be at the top, or as far up as it gets
    fn scroll_to_top(&self, index: usize) -> f64 {
        let index = index.min(self.count.saturating_sub(1));
        let top = (index / self.columns()) as f64 * self.item_height();
        // At the end, there is also as much space as something covers.
        let covered = (self.size.1 - self.column_height()).max(0.0);
        top.min((self.whole_height() + covered - self.size.1).max(0.0))
    }

    fn is_heading(&self, index: usize) -> bool {
        self.letters.has_headings
            && index < self.count
            && self.letters.all.iter().any(|(start, _)| *start == index)
    }

    /// Where a key really goes if `index` is a heading, and what should be seen then
    pub(super) fn past_heading(&self, index: usize, key: &str) -> (usize, usize) {
        let goes_up = matches!(key, "ArrowUp" | "PageUp") && index > 0;
        let index = match (self.is_heading(index), goes_up) {
            (false, _) => index,
            (true, true) => index - 1,
            (true, false) => (index + 1).min(self.count.saturating_sub(1)),
        };
        // With the heading above the first one
        let is_first = index > 0 && self.is_heading(index - 1);
        (index, index - usize::from(is_first))
    }

    /// The first item of the next letter that has any, or of the one before, and where to scroll for that
    pub(super) fn next_letter(&self, goes_down: bool) -> Option<(usize, f64)> {
        let seen = ((self.scroll - self.space.top).max(0.0) / self.item_height()) as usize;
        let at = self.current.unwrap_or(seen * self.columns());
        let starts = self
            .letters
            .all
            .iter()
            .enumerate()
            .filter(|(i, (start, _))| {
                let end = self.letters.all.get(i + 1).map_or(self.count, |n| n.0);
                *start < end.min(self.count)
            });
        let mut firsts = starts.map(|(_, (start, _))| {
            let first = self.past_heading(*start, "ArrowDown").0;
            (first, *start)
        });
        let (first, start) = match goes_down {
            true => firsts.find(|(first, _)| *first > at),
            false => firsts.take_while(|(first, _)| *first < at).last(),
        }?;
        Some((first, self.scroll_to_top(start)))
    }
}

impl Lists {
    /// Something happens to the letters of a list. `None` if it isn't about them.
    pub fn on_letters(
        &mut self,
        out: Out,
        kind: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<Answer>> {
        let Some(prefix) = local(part).strip_suffix("-strip") else {
            return Ok(None);
        };
        let Some(id) = self.parts.get(local(part)).cloned() else {
            return Ok(None);
        };
        let Some(list) = self.lists.get_mut(&id).filter(|l| l.prefix == prefix) else {
            return Ok(None);
        };
        let y = number(text(props, "y")).unwrap_or(0.0);
        match kind {
            "resize" => {
                list.letters.height = number(text(props, "height")).filter(|h| *h > 0.0);
                self.show_letters(out, &id)?;
            }
            "pointerdown" if matches!(text(props, "button"), "" | "0") => {
                let is_finger = phone::is_finger(list.is_on_phone(), props);
                self.close(&mut *out)?;
                self.go_to_letter(out, &id, y, is_finger)?;
                return Ok(Some(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                }));
            }
            "pointermove" => {
                let Some(held) = list.letters.held else {
                    return Ok(Some(false.into()));
                };
                self.go_to_letter(out, &id, y, held.is_finger)?;
            }
            "pointerup" | "pointercancel" | "lostpointercapture" => {
                if list.letters.held.take().is_some_and(|h| h.is_finger) {
                    let large = list.letters_part("large");
                    Emitter::new(out).frame(|em| em.destroy("view", &large))?;
                }
            }
            _ => return Ok(Some(false.into())),
        }
        Ok(Some(true.into()))
    }

    fn go_to_letter(&mut self, out: Out, id: &str, y: f64, is_finger: bool) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        let letter = letter_at(&list.letters.shown, list.column_height(), y);
        let Some(letter) = letter else {
            return Ok(());
        };
        let old = list.letters.held.replace(Held {
            letter,
            y,
            is_finger,
        });
        if is_finger {
            let strip = list.letters_part("strip");
            Emitter::new(&mut *out).frame(|em| {
                em.patch_with("view", &strip, &[] as &[Prop], |em| list.draw_large(em))
            })?;
        }
        if old.is_some_and(|o| o.letter == letter) {
            return Ok(());
        }
        let to = list.scroll_to_top(list.letters.all[letter].0);
        self.scroll(&mut *out, id, Some(to))?;
        self.refresh(out, id)
    }

    /// Show other letters if there should be others now, or if there is space for more.
    pub(super) fn show_letters(&mut self, out: Out, id: &str) -> io::Result<()> {
        let Some(list) = self.lists.get_mut(id) else {
            return Ok(());
        };
        let new = list.wanted_letters();
        if new == list.letters.shown {
            return Ok(());
        }
        let old = std::mem::replace(&mut list.letters.shown, new);
        let new = &list.letters.shown;
        let root = list.letters_part("root");
        if new.is_empty() {
            list.letters.held = None;
        }
        let list = &*list;
        Emitter::new(out).frame(|em| {
            if new.is_empty() {
                em.patch("view", &root, &[list.root_look()])?;
                return em.destroy("view", &list.letters_part("letters"));
            }
            em.patch_with("view", &root, &[list.root_look()], |em| {
                list.draw_letters(em)
            })?;
            for i in new.len()..old.len() {
                em.destroy("view", &list.letters_part(&format!("s{i}")))?;
            }
            // What was a letter can be a dot now.
            for (i, (old, new)) in old.iter().zip(new).enumerate() {
                let id = list.letters_part(&format!("s{i}"));
                match (old, new) {
                    (Cell::Letter(..), Cell::Between(..)) => {
                        em.destroy("text", &format!("{id}-t"))?;
                    }
                    (Cell::Between(..), Cell::Letter(..)) => {
                        em.destroy("view", &format!("{id}-d"))?;
                    }
                    _ => {}
                }
            }
            Ok(())
        })
    }

    /// Where a finger has been, there may be another one soon.
    pub(super) fn note_finger(&mut self, id: &str, props: &[Prop]) {
        let is_touch = phone::is_finger(false, props);
        if let Some(list) = self.lists.get_mut(id).filter(|_| is_touch) {
            list.letters.is_touched = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alphabet() -> Vec<(usize, String)> {
        ('A'..='Z')
            .enumerate()
            .map(|(i, c)| (i * 10, c.to_string()))
            .collect()
    }

    #[test]
    fn what_apps_say() {
        let all = read("0 #\n1 A\n\n7 B\nx C\n3 D\n7 ㄱ");
        let labels: Vec<&str> = all.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(labels, ["#", "A", "B", "ㄱ"]);
        assert_eq!(all[2].0, 7);
    }

    #[test]
    fn some_become_dots() {
        let all = alphabet();
        assert_eq!(fit(&all, 26.0 * CELL).len(), 26);
        for height in [43.0, 100.0, 163.0, 200.0, 299.0, 363.0] {
            let cells = fit(&all, height);
            assert!(cells.len() as f64 * CELL <= height, "{height}");
            assert_eq!(cells[0], Cell::Letter(0, "A".into()));
            assert_eq!(cells.last(), Some(&Cell::Letter(25, "Z".into())));
            // None is left out, and none is there twice.
            let mut next = 0;
            for cell in &cells {
                let (first, last) = match cell {
                    Cell::Letter(i, _) => (*i, *i),
                    Cell::Between(first, last) => (*first, *last),
                };
                assert_eq!(first, next);
                next = last + 1;
            }
            assert_eq!(next, 26);
        }
        assert!(fit(&all, 20.0).is_empty());
        assert!(fit(&all[..1], 500.0).is_empty());
    }

    #[test]
    fn a_finger_gets_to_all_of_them() {
        let all = alphabet();
        let cells = fit(&all, 150.0);
        let mut found: Vec<usize> = (0..1500)
            .filter_map(|y| letter_at(&cells, 150.0, f64::from(y) / 10.0))
            .collect();
        assert!(found.is_sorted());
        found.dedup();
        assert_eq!(found.len(), 26);
        // Above and below, it is the first and the last one.
        assert_eq!(letter_at(&cells, 150.0, -40.0), Some(0));
        assert_eq!(letter_at(&cells, 150.0, 900.0), Some(25));
        assert_eq!(letter_at(&[], 150.0, 10.0), None);
    }
}
