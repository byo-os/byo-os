//! Live Captions: what people say in videos, calls and so on, as text at the bottom of the screen. `byo-dictation` hears what the
//! computer plays and turns it into text, always on this computer.

use std::time::{Duration, Instant};

use byo_kit::out::val;

use crate::draw::{Made, Mark, Overlay};
use crate::hub::Hub;

/// How long the last words stay once nobody says anything
const STAYS: Duration = Duration::from_secs(5);
/// How many letters are kept, and how many of them there are in two lines, in so many units of space
const MOST: usize = 110;
const LETTER: f64 = 15.0;
const WIDE: f64 = 860.0;
const HIGH: f64 = 92.0;

#[derive(Default)]
pub struct Captions {
    is_on: bool,
    /// What was said, and won't change any more
    done: String,
    /// What is being said, which still changes
    now: String,
    until: Option<Instant>,
}

/// The end of a text that needs as much space as that many Latin letters, without the first word if only a part of it would be there
fn end_of(text: &str, most: usize) -> &str {
    let mut left = most;
    let mut at = text.len();
    for (i, c) in text.char_indices().rev() {
        // Chinese, Japanese and Korean letters are about twice as wide.
        let width = if c >= '\u{1100}' { 2 } else { 1 };
        if left < width {
            break;
        }
        left -= width;
        at = i;
    }
    if at == 0 {
        return text;
    }
    let rest = &text[at..];
    // Languages without spaces have none to look for.
    let space = rest.find(' ').filter(|i| *i < 24);
    space.map_or(rest, |i| &rest[i + 1..])
}

impl Captions {
    pub fn objects(&mut self, hub: &Hub, made: &mut Made) {
        // What plays behind the lock isn't for whoever is in front of it.
        self.is_on = hub.is("live-captions") && !hub.is_locked;
        let props = self.is_on.then(|| vec![val("source", "computer")]);
        made.have("voice-listener", "captions", props, &hub.out);
        if !self.is_on {
            *self = Self::default();
        }
    }

    pub fn heard(&mut self, said: &str, is_partial: bool) {
        let said = byo_kit::plain::line(said, 2000);
        if !self.is_on || said.is_empty() {
            return;
        }
        self.until = Some(Instant::now() + STAYS);
        self.now = said;
        if !is_partial {
            let now = std::mem::take(&mut self.now);
            let all = format!("{} {now}", self.done);
            end_of(all.trim(), MOST).clone_into(&mut self.done);
        }
    }

    pub fn next(&self) -> Option<Instant> {
        self.until
    }

    pub fn wait(&mut self, now: Instant) {
        if self.until.is_some_and(|until| until <= now) {
            (self.until, self.done, self.now) = (None, String::new(), String::new());
        }
    }

    pub fn draw(&self, hub: &Hub, overlay: &mut Overlay) {
        let text = format!("{} {}", self.done, self.now);
        let text = text.trim();
        let screen = hub.screens.main().filter(|_| !text.is_empty());
        let mark = screen.map(|s| s.whole()).map(|s| {
            let width = f64::min(WIDE, s.width - 24.0);
            // On phones, there is less in a line.
            let most = ((width - 40.0) / LETTER * 2.0).max(20.0) as usize;
            // Above what the screen reader says, if that is there
            let up = if hub.is("reader-captions") {
                340.0
            } else {
                200.0
            };
            Mark {
                place: [
                    s.x + (s.width - width) / 2.0,
                    s.y + s.height - up,
                    width,
                    HIGH,
                ],
                class: "items-center justify-center px-5 rounded-xl bg-black/85 overflow-clip"
                    .to_owned(),
                text: end_of(text, most.min(MOST)).to_owned(),
                text_class: "text-2xl text-white text-center",
            }
        });
        overlay.set("live-captions", mark.into_iter().collect());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_lines_at_most() {
        assert_eq!(end_of("To be", 10), "To be");
        assert_eq!(end_of("To be or not to be", 9), "to be");
        assert_eq!(end_of("字幕字幕", 4), "字幕");
        let mut c = Captions {
            is_on: true,
            ..Captions::default()
        };
        c.heard("To be", true);
        c.heard("To be or not", true);
        assert_eq!((c.done.as_str(), c.now.as_str()), ("", "To be or not"));
        c.heard("To be or not to be.", false);
        assert_eq!(
            (c.done.as_str(), c.now.as_str()),
            ("To be or not to be.", "")
        );
        c.heard(&"word ".repeat(200), false);
        assert!(c.done.chars().count() <= MOST);
        c.wait(Instant::now() + STAYS);
        assert!(c.done.is_empty() && c.next().is_none());
    }
}
