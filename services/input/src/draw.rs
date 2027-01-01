//! What is shown at the caret: candidates, which way to type it is now, or that there is no dictionary.

use byo::Prop;
use byo::screens::Place;
use byo_kit::out::{clean, val};
use byo_kit::page::{Page, Part, cut};
use byo_kit::tr;

use crate::engine::Choices;
use crate::place::EDGE;

pub enum Content {
    Choices(Choices),
    /// What is typed with from now on: a character for it, and its name
    Source(&'static str, &'static str),
    /// Something that is missing, and whether one can do something about it
    Notice(String, bool),
}

pub struct Shown {
    /// Of the person that it is for
    pub number: u32,
    pub content: Content,
    pub lang: &'static str,
    /// Where it is, once that is known
    pub at: Option<(f64, f64)>,
    /// What the screen is that it is on, if that isn't the main one
    pub device: Option<&'static str>,
}

pub fn window_id(number: u32) -> String {
    format!("c{number}")
}

/// How many candidates are in the strip above a keyboard on the screen. The others are too far away for a finger.
const MOST: usize = 60;

/// Above the keys of a keyboard on the screen, where there is space for it
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strip {
    pub y: f64,
    pub height: f64,
    /// Where the screen begins, and how wide it is, if there are several
    pub across: Option<(f64, f64)>,
    /// What that is, if it isn't the main one
    pub device: Option<&'static str>,
}

/// Candidates next to each other, which a finger moves and presses. The keyboard is what is behind them.
pub fn strip(shown: &Shown, at: Strip) -> Part {
    Part::new("view", window_id(shown.number), |id, page| {
        let Strip { y, height, .. } = at;
        let (left, width) = match at.across {
            Some((x, width)) => (format!("left-[{x:.0}px]"), format!("w-[{width:.0}px]")),
            None => ("left-0".to_owned(), "w-full".to_owned()),
        };
        let class = format!(
            "absolute pointer-events-auto {left} top-[{y:.0}px] {width} h-[{height:.0}px] flex-row items-center \
             px-1 overflow-x-scroll"
        );
        // Without `events`, as it only scrolls.
        let mut props = vec![val("class", class)];
        props.extend(at.device.map(|d| val("device", d)));
        page.put_with("view", id, &props, |page| match &shown.content {
            Content::Choices(choices) => {
                let end = choices.shown().end.max(MOST).min(choices.items.len());
                for (index, item) in choices.items[..end].iter().enumerate() {
                    let row = format!("{id}-i{index}");
                    let back = match choices.current == Some(index) {
                        true => "bg-highlight",
                        false => "",
                    };
                    let class = format!(
                        "flex-row items-center justify-center px-3 min-w-10 h-9 rounded-control shrink-0 {back}"
                    );
                    let props = [val("class", class), val("events", "click")];
                    page.put_with("view", &row, &props, |page| {
                        let class = "text-lg text-fg whitespace-nowrap";
                        text(&format!("{row}-t"), &cut(&item.text, 40), class, shown.lang, page);
                    });
                }
            }
            content => draw_line(id, content, shown.lang, page),
        });
    })
}

pub fn choice_id(number: u32, index: usize) -> String {
    format!("c{number}-i{index}")
}

/// The person and the candidate that an ID is about
pub fn parse_id(id: &str) -> Option<(u32, Option<usize>)> {
    let mut parts = id.split('-');
    let number = parts.next()?.strip_prefix('c')?.parse().ok()?;
    let index = parts.next().and_then(|i| i.strip_prefix('i')?.parse().ok());
    Some((number, index))
}

/// Have what everything is in be as large as all screens together, or as the main one.
pub fn cover(all: Option<Place>, page: &mut Page) {
    let place = match all {
        Some(Place {
            x,
            y,
            width,
            height,
        }) => format!("left-[{x:.0}px] top-[{y:.0}px] w-[{width:.0}px] h-[{height:.0}px]"),
        None => "left-0 top-0 w-full h-full".to_owned(),
    };
    let class = format!("absolute {place} pointer-events-none");
    page.patch("view", "all", &[val("class", class)]);
}

pub fn frame(page: &mut Page) {
    let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
    let props = [
        // Only there to know how large the screen is
        val("order", "-1000"),
        val("class", class),
        val("events", "resize"),
    ];
    page.put("view", "screen", &props);
    // Menus are at 900000, and what is typed can be for a field in front of one.
    let props = [val("order", "950000"), val("class", class)];
    page.put_with("view", "all", &props, |_| ());
}

fn text(id: &str, content: &str, class: &str, lang: &str, page: &mut Page) {
    let mut props = vec![
        val("content", clean(content, 200).replace('\n', " ")),
        val("class", class),
    ];
    if !lang.is_empty() {
        props.push(val("lang", lang));
    }
    page.put("text", id, &props);
}

pub fn window(shown: &Shown) -> Part {
    Part::new("view", window_id(shown.number), |id, page| {
        // Nobody sees it until we know how large it is.
        let look = if shown.at.is_some() {
            "opacity-100"
        } else {
            "opacity-0"
        };
        let (x, y) = shown.at.unwrap_or((EDGE, EDGE));
        let class = format!(
            "absolute pointer-events-auto left-[{x:.0}px] top-[{y:.0}px] flex-col p-1 rounded-menu bg-raised \
             border border-line shadow-lg overflow-clip {look}"
        );
        let mut props: Vec<Prop> = vec![
            val("class", class),
            // Nothing below it should get those.
            val("events", "resize, pointerdown, scroll"),
        ];
        props.extend(shown.device.map(|d| val("device", d)));
        page.put_with("view", id, &props, |page| match &shown.content {
            Content::Choices(choices) => draw_choices(id, choices, shown.lang, page),
            content => draw_line(id, content, shown.lang, page),
        });
    })
}

/// What isn't about candidates
fn draw_line(id: &str, content: &Content, lang: &str, page: &mut Page) {
    let row = format!("{id}-row");
    match content {
        Content::Source(mark, name) => {
            page.view(&row, "flex-row items-center gap-2 px-2 py-1", |page| {
                let class = "text-lg text-fg whitespace-nowrap";
                text(&format!("{id}-mark"), mark, class, lang, page);
                let class = "text-sm text-fg-muted whitespace-nowrap";
                page.text(&format!("{id}-name"), name, class);
            });
        }
        Content::Notice(what, can_fetch) => {
            page.view(&row, "flex-row items-center gap-3 px-2 py-1", |page| {
                page.text(&format!("{id}-what"), what, "text-sm text-fg max-w-[320px]");
                if *can_fetch {
                    let props = [val("label", tr!("Download")), val("size", "sm")];
                    page.put("button", &format!("{id}-fetch"), &props);
                }
            });
        }
        Content::Choices(_) => {}
    }
}

fn draw_choices(id: &str, choices: &Choices, lang: &str, page: &mut Page) {
    let (at, pages) = choices.page();
    let class = match choices.is_vertical {
        true => "flex-col min-w-[140px]",
        false => "flex-row items-center",
    };
    page.view(&format!("{id}-list"), class, |page| {
        for (place, index) in choices.shown().enumerate() {
            let item = &choices.items[index];
            let row = format!("{id}-i{index}");
            let back = match choices.current == Some(index) {
                true => "bg-highlight",
                false => "",
            };
            let class = format!(
                "flex-row items-center gap-1.5 px-2 h-item rounded-concentric-item shrink-0 {back}"
            );
            let props = [val("class", class), val("events", "click")];
            page.put_with("view", &row, &props, |page| {
                let number = (place + 1).to_string();
                page.text(&format!("{row}-n"), &number, "text-xs text-fg-faint");
                let class = "text-base text-fg whitespace-nowrap";
                text(&format!("{row}-t"), &cut(&item.text, 40), class, lang, page);
                if let Some(note) = item.note.as_ref().filter(|_| choices.is_vertical) {
                    page.view(&format!("{row}-space"), "grow min-w-4", |_| ());
                    let class = "text-xs text-fg-muted whitespace-nowrap";
                    text(&format!("{row}-note"), &cut(note, 40), class, lang, page);
                }
            });
        }
    });
    if pages > 1 {
        let class = match choices.is_vertical {
            true => "flex-row justify-end px-2 pt-1 mt-1 border-t border-line-faint",
            false => "flex-row justify-end px-2 pt-0.5",
        };
        page.view(&format!("{id}-foot"), class, |page| {
            let count = format!("{} / {pages}", at + 1);
            page.text(&format!("{id}-page"), &count, "text-xs text-fg-faint");
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids() {
        assert_eq!(parse_id("c2-i14"), Some((2, Some(14))));
        assert_eq!(parse_id("c2"), Some((2, None)));
        assert_eq!(parse_id("c2-fetch"), Some((2, None)));
        assert_eq!(parse_id("screen"), None);
    }
}
