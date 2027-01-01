//! Who has pictures. Each source is a file of its own that only knows addresses and answers: it never asks anybody itself.
//!
//! Whoever adds one has to read its terms, and say in `WALLPAPERS.md` how they are met.

use byo_kit::tr;
use byo_kit::uri;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};

use crate::collection::Collection;
use crate::commons::Commons;
use crate::museums::{Chicago, Met};

/// All that is known about a picture. Who made it, its license and its page are always shown with it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Picture {
    /// The name of the source and a number there, such as `commons-123`. Files are called that, too.
    pub id: String,
    pub title: String,
    pub by: String,
    /// When a painting is from
    #[serde(default)]
    pub date: String,
    pub license: String,
    #[serde(default)]
    pub license_url: String,
    /// The page about it
    pub page: String,
    /// The file itself
    pub url: String,
    /// How large it is there at its largest. 0 if nobody has said.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    /// Nothing of a painting is cut off, so it can have a border.
    #[serde(default)]
    pub is_art: bool,
}

/// What we call something that has no name is kept in English, and only translated once people see it.
fn shown(text: &str) -> &str {
    match text {
        "Untitled" => tr!("Untitled"),
        "Unknown artist" => tr!("Unknown artist"),
        "Unknown author" => tr!("Unknown author"),
        "Public domain" => tr!("Public domain"),
        text => text,
    }
}

impl Picture {
    pub fn shown_title(&self) -> &str {
        shown(&self.title)
    }

    pub fn shown_by(&self) -> &str {
        shown(&self.by)
    }

    pub fn shown_license(&self) -> &str {
        shown(&self.license)
    }
}

/// Something in a list. Some lists only have numbers, and one has to ask for each.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub picture: Option<Picture>,
}

/// A part of a list, and where the next part begins
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Part {
    pub entries: Vec<Entry>,
    pub next: Option<String>,
}

/// Why there is no other picture
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Trouble {
    Offline,
    /// It wants to be asked later, maybe in so many seconds.
    Busy(Option<i64>),
    Refused,
    /// The answer makes no sense.
    Broken,
    /// Nothing there fits.
    Nothing,
}

pub trait Source: Sync {
    /// What the setting calls it
    fn name(&self) -> &'static str;
    fn label(&self) -> &'static str;
    /// The computer that people are told about
    fn host(&self) -> &'static str;
    /// All that is asked has a name that ends like this.
    fn family(&self) -> &'static str;
    /// Names and labels. The first one is what is shown if nobody has chosen another.
    fn topics(&self) -> &'static [(&'static str, &'static str)];
    /// Something that it wants to have with each request, besides the user agent
    fn header(&self) -> Option<String> {
        None
    }
    /// Where a list begins. If that is something else later, there is a new list.
    fn first(&self, topic: &str, today: Date) -> String;
    /// The address of a part of a list, for a screen of this size
    fn list(&self, topic: &str, from: &str, size: (u32, u32)) -> String;
    fn read_list(&self, topic: &str, from: &str, data: &[u8]) -> Result<Part, Trouble>;
    /// The address of a small version, to choose from
    fn small(&self, picture: &Picture) -> String;
    /// The address of what there is to know about something in a list that only had numbers
    fn details(&self, _id: &str) -> String {
        String::new()
    }
    /// `None` if it isn't for us
    fn read_details(&self, _data: &[u8]) -> Result<Option<Picture>, Trouble> {
        Ok(None)
    }
}

pub static ALL: [&dyn Source; 4] = [&Collection, &Commons, &Chicago, &Met];

pub fn find(name: &str) -> Option<&'static dyn Source> {
    ALL.iter().find(|s| s.name() == name).copied()
}

/// A topic that the source has
pub fn topic(source: &dyn Source, name: &str) -> &'static str {
    let all = source.topics();
    let found = all.iter().find(|t| t.0 == name);
    found.unwrap_or(&all[0]).0
}

/// How much wider than high photos are that can fill a screen without losing much
const WIDE: std::ops::RangeInclusive<f64> = 1.2..=2.6;
/// The same for paintings, which can have a border
const PAINTING: std::ops::RangeInclusive<f64> = 1.1..=2.6;
/// Paintings can be smaller than the screen, but not tiny.
const LEAST: u32 = 1200;

impl Picture {
    /// Whether it can be behind everything on a screen with so many pixels
    pub fn fits(&self, (width, height): (u32, u32)) -> bool {
        if self.width == 0 || self.height == 0 {
            return self.is_art;
        }
        let ratio = f64::from(self.width) / f64::from(self.height);
        match self.is_art {
            true => self.width >= LEAST && PAINTING.contains(&ratio),
            false => self.width >= width && self.height >= height && WIDE.contains(&ratio),
        }
    }
}

/// The address of a page, if it is one that can be opened
pub fn link(url: &str) -> String {
    let url = match (url.strip_prefix("http://"), url.strip_prefix("//")) {
        (Some(rest), _) | (_, Some(rest)) => format!("https://{rest}"),
        _ => url.to_owned(),
    };
    let is_good = url.starts_with("https://") && !url.contains(|c: char| c.is_control());
    if is_good {
        uri::ascii(&url)
    } else {
        Default::default()
    }
}

/// One line of text from what can be HTML, without what is too long
pub fn plain(html: &str, most: usize) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(c) = rest.chars().next() {
        rest = &rest[c.len_utf8()..];
        match c {
            '<' => {
                rest = rest.split_once('>').map_or("", |(_, after)| after);
                // Words of different cells don't belong together.
                text.push(' ');
            }
            '&' => match rest.split_once(';').filter(|(name, _)| name.len() <= 8) {
                Some((name, after)) if entity(name).is_some() => {
                    text.extend(entity(name));
                    rest = after;
                }
                _ => text.push('&'),
            },
            c if c.is_control() => text.push(' '),
            c => text.push(c),
        }
    }
    let words: Vec<_> = text.split_whitespace().collect();
    let text = words.join(" ");
    // Tags can be right before a comma.
    let text = [" ,", " .", " ;", " )"]
        .iter()
        .fold(text, |t, odd| t.replace(odd, odd.trim_start()));
    byo_kit::page::cut(&text, most)
}

fn entity(name: &str) -> Option<char> {
    let number = |digits: &str, base| u32::from_str_radix(digits, base).ok();
    let found = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        _ => {
            let digits = name.strip_prefix('#')?;
            let code = match digits.strip_prefix(['x', 'X']) {
                Some(hex) => number(hex, 16),
                None => number(digits, 10),
            };
            char::from_u32(code?)?
        }
    };
    Some(if found.is_control() { ' ' } else { found })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_without_tags() {
        let html = "<a href=\"//commons.wikimedia.org/wiki/User:A\" title=\"x\">Ana &amp; Jo</a>, <b>Oslo</b>\n";
        assert_eq!(plain(html, 80), "Ana & Jo, Oslo");
        assert_eq!(
            plain("AT&T &#8211; &#x41;&nosuch; <", 80),
            "AT&T – A&nosuch;"
        );
        assert_eq!(plain("a &#10; b &#0;", 80), "a b");
        assert_eq!(plain("abcdef", 4), "abc…");
        assert_eq!(plain("é&", 9), "é&");
    }

    #[test]
    fn links() {
        assert_eq!(link("http://a.org/b"), "https://a.org/b");
        assert_eq!(link("//a.org/ü b"), "https://a.org/%C3%BC%20b");
        assert_eq!(link("javascript:x"), "");
        assert_eq!(link("https://a.org/\nx"), "");
    }

    #[test]
    fn what_fits() {
        let of = |width, height, is_art| Picture {
            width,
            height,
            is_art,
            ..Picture::default()
        };
        let screen = (1920, 1080);
        assert!(of(6000, 4000, false).fits(screen));
        // On its side, too small, and a panorama
        assert!(!of(4000, 6000, false).fits(screen));
        assert!(!of(1800, 1200, false).fits(screen));
        assert!(!of(13_000, 3000, false).fits(screen));
        assert!(of(1686, 1306, true).fits(screen));
        assert!(!of(1306, 1686, true).fits(screen));
        // Nobody has said how large it is.
        assert!(of(0, 0, true).fits(screen) && !of(0, 0, false).fits(screen));
    }

    #[test]
    fn names() {
        for source in ALL {
            assert_eq!(find(source.name()).unwrap().label(), source.label());
            assert_eq!(topic(source, "nothing"), source.topics()[0].0);
            assert!(source.host().ends_with(source.family()));
            let today = jiff::civil::date(2026, 12, 27);
            for (topic, _) in source.topics() {
                let url = source.list(topic, &source.first(topic, today), (3456, 2234));
                assert_eq!(byo_kit::web::host(&url).as_deref(), Some(source.host()));
                assert_eq!(uri::ascii(&url), url);
            }
        }
        assert!(find("off").is_none());
    }
}
