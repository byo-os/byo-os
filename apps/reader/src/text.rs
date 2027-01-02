//! What someone can do with a text, in an article and in a book alike: copy it, look words up, have it read aloud, and change
//! what it looks like.

use std::time::Instant;

use byo::Prop;
use byo_kit::device;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if, shorten};
use byo_kit::props::{get, number};
use byo_kit::{tr, tr_now};

use super::{App, Win};
use crate::paper::{Mark, Spot};
use crate::reading::{Reading, Wish};
use crate::settings;

const POPUP: &str = "popup";
/// The word that is read aloud
const SPOKEN: &str = "bg-accent/25";
/// So much is read aloud at once, in characters.
const LONGEST_SPOKEN: usize = 100_000;

/// Something in a menu
#[derive(Debug, Clone, PartialEq)]
pub enum Row {
    Line,
    One {
        name: String,
        label: String,
        is_on: bool,
        /// `radio` or `checkbox`, if it can be chosen, and whether it is
        check: Option<(&'static str, bool)>,
    },
    Menu(&'static str, Vec<Row>),
}

impl Row {
    pub fn new(name: &str, label: &str) -> Self {
        Self::can(name, label, true)
    }

    pub fn can(name: &str, label: &str, is_on: bool) -> Self {
        Self::One {
            name: name.into(),
            label: label.into(),
            is_on,
            check: None,
        }
    }

    pub fn check(name: &str, label: &str, kind: &'static str, is_checked: bool) -> Self {
        Self::One {
            name: name.into(),
            label: label.into(),
            is_on: true,
            check: Some((kind, is_checked)),
        }
    }

    fn draw(&self, i: usize, page: &mut Page) {
        match self {
            Self::Line => page.put(
                "menu-item",
                &format!("pop-line-{i}"),
                &[val("type", "separator")],
            ),
            Self::One {
                name,
                label,
                is_on,
                check,
            } => {
                let mut props = vec![val("label", &**label)];
                flag_if(&mut props, "disabled", !is_on);
                if let Some((kind, is_checked)) = check {
                    props.push(val("type", *kind));
                    flag_if(&mut props, "checked", *is_checked);
                }
                page.put("menu-item", &format!("pop-{name}"), &props);
            }
            Self::Menu(label, rows) => {
                page.put_with(
                    "menu-item",
                    &format!("pop-menu-{i}"),
                    &[val("label", *label)],
                    |page| {
                        rows.iter()
                            .enumerate()
                            .for_each(|(k, row)| row.draw(100 * (i + 1) + k, page));
                    },
                );
            }
        }
    }
}

/// The menu that is open, or was the last one
pub struct Popup {
    pub win: Win,
    /// What was below the pointer in a book, see `book.rs`
    pub highlight: Option<usize>,
}

/// What is read aloud
pub struct Speaking {
    pub win: Win,
    /// Where each block begins in what we have sent, and the place that this is
    starts: Vec<(usize, Spot)>,
    text: Vec<char>,
    /// The word that it is at
    word: Option<(Spot, Spot)>,
    read: usize,
}

impl Speaking {
    fn spot(&self, at: usize) -> Spot {
        let i = self
            .starts
            .partition_point(|(start, _)| *start <= at)
            .saturating_sub(1);
        let (start, spot) = self.starts.get(i).copied().unwrap_or_default();
        Spot::new(spot.block, spot.at + at.saturating_sub(start))
    }

    pub fn mark(&self) -> Option<Mark> {
        self.word.map(|(from, to)| Mark {
            from,
            to,
            class: SPOKEN.into(),
        })
    }

    /// Whether it was read up to its end, and not stopped before
    fn is_done(&self) -> bool {
        self.read > 0
            && !self
                .text
                .iter()
                .skip(self.read)
                .any(|c| c.is_alphanumeric())
    }
}

impl App {
    fn reading(&self, win: Win) -> Option<&Reading> {
        match win {
            Win::Main => self.is_open.then_some(&self.article),
            Win::Book(number) => self
                .books
                .iter()
                .find(|b| b.number == number)
                .map(|b| &b.reading),
        }
    }

    /// Do something with a text, which may have something to say to the compositor.
    fn with_text<R>(
        &mut self,
        win: Win,
        f: impl FnOnce(&mut Reading, &mut Page) -> R,
    ) -> Option<R> {
        let reading = match win {
            Win::Main => self.is_open.then_some(&mut self.article),
            Win::Book(number) => {
                let book = self.books.iter_mut().find(|b| b.number == number);
                book.map(|b| &mut b.reading)
            }
        };
        let mut page = Page::new(());
        let result = f(reading?, &mut page);
        page.send(&self.out);
        Some(result)
    }

    fn window(win: Win) -> String {
        match win {
            Win::Main => "w".into(),
            Win::Book(number) => format!("b{number}"),
        }
    }

    /// Which text an ID is about, and what it is there
    fn part_of(id: &str) -> Option<(Win, &str)> {
        let (start, rest) = id.split_once('-')?;
        match start {
            "a" => Some((Win::Main, rest)),
            _ => Some((Win::Book(start.strip_prefix('b')?.parse().ok()?), rest)),
        }
    }

    /// Something that happens in a text or a menu. Returns whether it was handled, or nothing if it is about something else.
    pub fn text_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Option<bool> {
        if id == POPUP {
            if kind == "close" {
                self.page(|page| page.remove("popup", POPUP));
            }
            return Some(true);
        }
        if let Some(name) = id.strip_prefix("pop-") {
            let win = self.popup.as_ref()?.win;
            return Some(match (kind, win) {
                ("press" | "activate", Win::Main) => self.act(name, props),
                ("press" | "activate", Win::Book(number)) => self.act_in_book(number, name, props),
                _ => false,
            });
        }
        let (win, part) = Self::part_of(id)?;
        match (part, kind) {
            (_, "resize") => {
                let style = settings::style(&self.settings);
                let wish = self.with_text(win, |reading, page| {
                    reading.resized(id, props, &style, page)
                })??;
                self.wish(win, wish);
            }
            ("scroll", "scroll") => {
                self.with_text(win, |reading, _| reading.scrolled(props))?;
                self.went(win);
            }
            ("page", "scroll") => {
                let by = self.with_text(win, |reading, _| reading.wheel(props, Instant::now()))?;
                if by != 0 {
                    self.turn(win, by);
                }
            }
            ("page", _) => {
                let is_finger = device::is_finger(&Self::window(win), props);
                let captures =
                    self.with_text(win, |reading, _| reading.pointer(kind, props, is_finger))??;
                self.captures = captures;
                // The focus goes to the window, so that keys are for the text.
                return Some(kind != "pointerdown" || captures);
            }
            ("stage", "speaking") => self.spoken(props),
            ("stage", "spoken") => self.end_speaking(),
            _ => return None,
        }
        Some(true)
    }

    /// Ask the compositor for the next character that somebody waits for.
    pub fn ask_texts(&mut self) {
        let books = self.books.iter().map(|b| Win::Book(b.number));
        let all: Vec<_> = std::iter::once(Win::Main).chain(books).collect();
        for win in all {
            let seq = self.next + 1;
            let ask = self.with_text(win, |reading, _| {
                let ask = reading.next_ask(seq)?;
                Some((reading.paper.name("page"), ask))
            });
            if let Some(Some((view, ask))) = ask {
                self.next = seq;
                self.out
                    .batch(|em| em.request("text-hit", seq, &view, &ask));
            }
        }
    }

    pub fn text_answer(&mut self, seq: u64, props: &[Prop]) {
        let books = self.books.iter().map(|b| Win::Book(b.number));
        let all: Vec<_> = std::iter::once(Win::Main).chain(books).collect();
        for win in all {
            let wish = self.with_text(win, |reading, _| reading.answer(seq, props));
            if let Some(Some(wish)) = wish {
                return self.wish(win, wish);
            }
        }
    }

    pub fn wish(&mut self, win: Win, wish: Wish) {
        if wish == Wish::Nothing {
            return;
        }
        self.is_dirty = true;
        match (wish, win) {
            (Wish::Went, _) => self.went(win),
            (Wish::Link(link, event), Win::Main) => self.open_link(&link, &event),
            (Wish::Link(link, event), Win::Book(number)) => self.follow(number, &link, &event),
            (Wish::Press(spot, event), Win::Book(number)) => {
                self.pressed_in_book(number, spot, &event)
            }
            (Wish::Menu(event), _) => {
                let rows = self.text_menu(win);
                self.open_popup(win, rows, &event);
            }
            (Wish::Beyond(by), Win::Main) => {
                self.step_article(by);
            }
            (Wish::Beyond(by), Win::Book(number)) => self.step_part(number, by),
            _ => {}
        }
    }

    fn went(&mut self, win: Win) {
        if let Win::Book(number) = win {
            self.remember(number);
        }
        self.is_dirty = true;
    }

    /// The next page, or the one before
    pub fn turn(&mut self, win: Win, by: isize) {
        if let Some(wish) = self.with_text(win, |reading, page| reading.turn(by, page)) {
            self.wish(win, wish);
        }
    }

    // -- Menus ------------------------------------------------------------------------------

    /// Open a menu where an event was.
    pub fn open_popup(&mut self, win: Win, rows: Vec<Row>, event: &[Prop]) {
        self.popup = Some(Popup {
            win,
            highlight: None,
        });
        let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
        let mut place: Vec<_> = names
            .iter()
            .filter_map(|(to, from)| Some(val(to, get(event, from)?)))
            .collect();
        // Buttons only say which one was pressed.
        if get(event, "client-x").is_none() {
            place.push(val("at", get(event, "at").unwrap_or("bar-top").to_owned()));
        }
        self.page(|page| {
            page.put_with("popup", POPUP, &place, |page| {
                rows.iter()
                    .enumerate()
                    .for_each(|(i, row)| row.draw(i, page));
            });
        });
    }

    fn text_menu(&self, win: Win) -> Vec<Row> {
        let selected = self
            .reading(win)
            .map(|r| r.paper.selected_text())
            .unwrap_or_default();
        let has_some = !selected.trim().is_empty();
        let mut rows = vec![
            Row::can("copy", tr!("Copy"), has_some),
            Row::new("paragraph", tr!("Select Paragraph")),
        ];
        if self.tools.dictionary().is_some() && has_some {
            let label = tr!(
                "Look Up “{text}”",
                text = shorten(
                    &selected.split_whitespace().collect::<Vec<_>>().join(" "),
                    24
                )
            );
            rows.push(Row::new("look-up", &label));
        }
        if let Win::Book(_) = win {
            rows.push(Row::Line);
            let colors = crate::library::COLORS.iter();
            let colors = colors.map(|(name, label, _)| {
                Row::can(&format!("highlight-{name}"), tr_now!(label), has_some)
            });
            // Translators: Marks the selected text with a color
            rows.push(Row::Menu(tr!("Highlight"), colors.collect()));
            rows.push(Row::can("note", tr!("Add Note…"), has_some));
        }
        if self.tools.reader().is_some() {
            rows.push(Row::Line);
            rows.push(match self.tools.is_speaking() {
                true => Row::new("stop", tr!("Stop Speaking")),
                false => Row::new(
                    "speak",
                    if has_some {
                        tr!("Speak from Here")
                    } else {
                        tr!("Speak Text")
                    },
                ),
            });
        }
        rows
    }

    /// The menu for what texts look like
    fn look_menu(&self, is_book: bool) -> Vec<Row> {
        let can = |is_larger| settings::resized(&self.settings, is_larger).is_some();
        let theme = self.settings.get("theme");
        let mut rows = vec![
            Row::can("larger", tr!("Larger Text"), can(true)),
            Row::can("smaller", tr!("Smaller Text"), can(false)),
            Row::Line,
        ];
        let themes = settings::THEMES.iter();
        rows.extend(themes.map(|(name, label)| {
            Row::check(
                &format!("theme-{name}"),
                tr_now!(label),
                "radio",
                theme == *name,
            )
        }));
        let writing = self.settings.get("writing");
        rows.push(Row::Line);
        rows.extend(byo_kit::mirror::CHOICES.iter().map(|(name, label)| {
            Row::check(
                &format!("writing-{name}"),
                tr_now!(label),
                "radio",
                writing == *name,
            )
        }));
        if is_book {
            let is_paged = self.is_paged();
            rows.push(Row::Line);
            rows.push(Row::check("layout-pages", tr!("Pages"), "radio", is_paged));
            rows.push(Row::check(
                "layout-scroll",
                tr!("Continuous Scroll"),
                "radio",
                !is_paged,
            ));
        }
        rows.extend([Row::Line, Row::new("settings", tr!("Settings…"))]);
        rows
    }

    pub fn is_paged(&self) -> bool {
        self.settings.get("layout") != "scroll"
    }

    /// What can be done in all windows with a text. Returns nothing for anything else.
    pub fn act_on_text(&mut self, win: Win, name: &str, event: &[Prop]) -> Option<bool> {
        let seat = get(event, "seat").unwrap_or_default().to_owned();
        self.is_dirty = true;
        match name {
            "copy" => {
                let text = self.reading(win)?.paper.selected_text();
                if text.is_empty() {
                    return Some(false);
                }
                self.copy(text, &seat);
            }
            "select-all" => self.with_text(win, |reading, _| reading.paper.select_all())?,
            "paragraph" => self.with_text(win, |reading, _| {
                if let Some((from, _)) = reading.paper.selected() {
                    reading.paper.select_paragraph(from);
                }
            })?,
            "look-up" => self.look_up(win, &seat)?,
            "speak" => self.speak(win, &seat),
            "stop" => self.stop_speaking(),
            "larger" | "smaller" => {
                let size = settings::resized(&self.settings, name == "larger")?;
                self.settings.set("font-size", &size.to_string(), &self.out);
                self.setting_changed("font-size");
            }
            "look" => {
                let rows = self.look_menu(win != Win::Main);
                let id = match win {
                    Win::Main => "do-look".to_owned(),
                    Win::Book(number) => format!("b{number}-do-look"),
                };
                let at = [val("at", id), val("seat", seat)];
                self.open_popup(win, rows, &at);
            }
            "settings" => self.settings.show(&seat, &self.out),
            _ => {
                let (key, value) = name.split_once('-')?;
                let key = match key {
                    "theme" => "theme",
                    "layout" => "layout",
                    "writing" => "writing",
                    _ => return None,
                };
                self.settings.set(key, value, &self.out);
                self.setting_changed(key);
            }
        }
        Some(true)
    }

    fn look_up(&mut self, win: Win, seat: &str) -> Option<()> {
        let paper = &self.reading(win)?.paper;
        let (from, _) = paper.selected()?;
        let text = paper.selected_text();
        let at = format!(
            "{}:{}-text-{}-{}",
            self.client, paper.id, paper.number, from.block
        );
        let props = [
            val("text", text.trim()),
            val("at", at),
            val("index", from.at.to_string()),
            val("seat", seat),
        ];
        let dictionary = self.tools.dictionary()?;
        self.page(|page| page.message("look-up", dictionary, &props));
        Some(())
    }

    /// What is selected, for dictionaries and the like
    pub fn text_context(&self, target: &str) -> Vec<Prop> {
        let target = target.rsplit(':').next().unwrap_or_default();
        let win = match target {
            "body" => Win::Main,
            _ => match crate::book::number_of(target) {
                Some(number) => Win::Book(number),
                None => return vec![val("error", "unhandled")],
            },
        };
        match self
            .reading(win)
            .map(|r| r.paper.selected_text())
            .filter(|t| !t.is_empty())
        {
            Some(text) => vec![val("error", "read-only"), val("selected", text)],
            None => vec![val("error", "unhandled")],
        }
    }

    // -- Reading aloud ------------------------------------------------------------------------

    /// Read from what is selected, or else from what someone sees.
    pub fn speak(&mut self, win: Win, seat: &str) {
        let (Some(reading), Some(reader)) = (self.reading(win), self.tools.reader()) else {
            return;
        };
        let start = reading
            .paper
            .selected()
            .map_or(reading.spot, |(from, _)| from);
        let mut speaking = Speaking {
            win,
            starts: Vec::new(),
            text: Vec::new(),
            word: None,
            read: 0,
        };
        for (i, block) in reading.paper.blocks.iter().enumerate().skip(start.block) {
            let skipped = if i == start.block { start.at } else { 0 };
            speaking
                .starts
                .push((speaking.text.len(), Spot::new(i, skipped)));
            speaking.text.extend(block.text().chars().skip(skipped));
            speaking.text.push('\n');
            if speaking.text.len() > LONGEST_SPOKEN {
                break;
            }
        }
        let language = match win {
            Win::Book(number) => self.language(number),
            Win::Main => String::new(),
        };
        let mut props = vec![
            val("text", speaking.text.iter().collect::<String>()),
            val(
                "for",
                format!("{}:{}", self.client, reading.paper.name("stage")),
            ),
        ];
        props.extend((!language.is_empty()).then(|| val("language", language)));
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.message("speak", reader, &props));
        if self.speaking.replace(speaking).is_some() {
            self.ends_due += 1;
        }
    }

    pub fn stop_speaking(&mut self) {
        if self.speaking.take().is_some()
            && let Some(reader) = self.tools.reader()
        {
            self.page(|page| page.message("stop", reader, &[]));
            self.ends_due += 1;
        }
        self.is_dirty = true;
    }

    fn spoken(&mut self, props: &[Prop]) {
        let Some(speaking) = &mut self.speaking else {
            return;
        };
        let of = |name| number(props, name).unwrap_or(0.0) as usize;
        let (from, to) = (speaking.spot(of("from")), speaking.spot(of("to")));
        speaking.word = Some((from, to));
        speaking.read = of("to");
        let win = speaking.win;
        // The text goes along.
        let has_moved = self.with_text(win, |reading, page| {
            let (_, end) = reading.seen();
            let is_away = from >= end;
            if is_away {
                reading.go(from, page);
            }
            is_away
        });
        if has_moved == Some(true) {
            self.went(win);
        }
        self.is_dirty = true;
    }

    fn end_speaking(&mut self) {
        // It is about one that was stopped, or that another one has taken the place of.
        if self.ends_due > 0 {
            self.ends_due -= 1;
            return;
        }
        let Some(speaking) = self.speaking.take() else {
            return;
        };
        self.is_dirty = true;
        // A book goes on with what comes next.
        if let (true, Win::Book(number)) = (speaking.is_done(), speaking.win) {
            let blocks = self
                .reading(speaking.win)
                .map_or(0, |r| r.paper.blocks.len());
            let last = speaking.starts.last().map_or(0, |(_, spot)| spot.block + 1);
            if last < blocks {
                self.with_text(speaking.win, |reading, page| {
                    reading.go(Spot::new(last, 0), page)
                });
                self.speak(speaking.win, "");
            } else if self.has_next(number) {
                self.step_part(number, 1);
                self.speak(speaking.win, "");
            }
        }
    }

    /// The mark of the word that is read in a window
    pub fn spoken_mark(&self, win: Win) -> Option<Mark> {
        self.speaking.as_ref().filter(|s| s.win == win)?.mark()
    }
}

/// The props of the button in a toolbar for what texts look like
pub fn look_button() -> Vec<Prop> {
    vec![
        val("name", "look"),
        val("label", tr!("Text Appearance")),
        val("icon", "sf:textformat.size fd:preferences-desktop-font"),
        flag("always"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_it_is_read() {
        let speaking = Speaking {
            win: Win::Main,
            starts: vec![(0, Spot::new(3, 10)), (5, Spot::new(4, 0))],
            text: "abcd\nefg.\n".chars().collect(),
            word: None,
            read: 8,
        };
        assert_eq!(speaking.spot(2), Spot::new(3, 12));
        assert_eq!(speaking.spot(6), Spot::new(4, 1));
        assert!(speaking.is_done());
        assert!(
            !Speaking {
                read: 7,
                ..speaking
            }
            .is_done()
        );
    }
}
