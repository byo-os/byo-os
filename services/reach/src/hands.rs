//! What comes out of an input session, as messages to the compositor. It has one pointer, which is the same as that of people
//! here, and we have a keyboard of our own.

use std::collections::BTreeMap;

use byo::Prop;
use byo::screens::Place;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;

use crate::codes;
use crate::receiver::Act;
use crate::side::Track;
use crate::wire::{bit, mods};

pub const KEYS: &str = "keys";
const BUTTONS: [&str; 5] = ["left", "middle", "right", "back", "forward"];

#[derive(Debug)]
pub struct Hands {
    pointer: String,
    window_manager: &'static str,
    /// One side has keys as on a Mac, and the other one doesn't.
    is_swapped: bool,
    /// Only if the pointer has come in over an edge
    track: Option<Track>,
    buttons: u8,
    /// By the code that was pressed, so that the same is let go of if anything changes in between
    keys: BTreeMap<&'static str, (&'static str, String)>,
}

fn swapped_key(key: &str) -> &str {
    match key {
        "Control" => "Meta",
        "Meta" => "Control",
        other => other,
    }
}

fn swapped_mods(held: u8) -> u8 {
    let mut new = held & !(mods::CTRL | mods::META);
    if held & mods::CTRL != 0 {
        new |= mods::META;
    }
    if held & mods::META != 0 {
        new |= mods::CTRL;
    }
    new
}

impl Hands {
    /// `pointer` is the one of the compositor. The seat is the compositor's, as there is one pointer for both.
    pub fn start(pointer: &str, is_swapped: bool, track: Option<Track>, page: &mut Page) -> Self {
        // `remote` says that nobody here has pressed them, so they can't answer what only people may.
        page.put("keyboard", KEYS, &[flag("remote")]);
        let hands = Self {
            pointer: pointer.to_owned(),
            window_manager: "windows:manager",
            is_swapped,
            track,
            buttons: 0,
            keys: BTreeMap::new(),
        };
        hands.point(page);
        hands
    }

    /// Nobody has a finger on anything any more.
    pub fn stop(&mut self, page: &mut Page) {
        for code in self.keys.keys().copied().collect::<Vec<_>>() {
            self.key_up(code, page);
        }
        for button in 0..BUTTONS.len() as u8 {
            if self.buttons & bit(button) != 0 {
                self.button("release", button, page);
            }
        }
        page.remove("keyboard", KEYS);
    }

    pub fn set_screens(&mut self, screens: Vec<Place>) {
        if let Some(track) = &mut self.track {
            track.set_screens(screens);
        }
    }

    pub fn set_pointer(&mut self, pointer: &str) {
        pointer.clone_into(&mut self.pointer);
    }

    pub fn set_swapped(&mut self, is_swapped: bool) {
        self.is_swapped = is_swapped;
    }

    fn point(&self, page: &mut Page) {
        if let Some(track) = &self.track {
            let (x, y) = track.at;
            let to = [
                val("x", format!("{x:.2}")),
                val("y", format!("{y:.2}")),
                flag("remote"),
            ];
            page.message("point", &self.pointer, &to);
        }
    }

    fn button(&mut self, kind: &str, button: u8, page: &mut Page) {
        let Some(name) = BUTTONS.get(usize::from(button)) else {
            return;
        };
        match kind {
            "press" => self.buttons |= bit(button),
            _ => self.buttons &= !bit(button),
        }
        page.message(kind, &self.pointer, &[val("button", *name), flag("remote")]);
    }

    fn key_up(&mut self, code: &'static str, page: &mut Page) {
        if let Some((code, key)) = self.keys.remove(code) {
            page.message("keyup", KEYS, &[val("key", key), val("code", code)]);
        }
    }

    /// Returns where the pointer was pushed out, if it was.
    pub fn act(&mut self, act: &Act, now: u64, page: &mut Page) -> Option<f64> {
        match act {
            Act::Move(x, y) => {
                let is_held = self.buttons != 0;
                let Some(track) = &mut self.track else {
                    let by = [
                        val("dx", format!("{x:.3}")),
                        val("dy", format!("{y:.3}")),
                        flag("remote"),
                    ];
                    page.message("point", &self.pointer, &by);
                    return None;
                };
                let out = track.go(*x, *y, is_held, now);
                self.point(page);
                return out;
            }
            Act::Press(button) => self.button("press", *button, page),
            Act::Release(button) => self.button("release", *button, page),
            Act::Scroll(x, y) => {
                let by = [
                    val("dx", format!("{x:.3}")),
                    val("dy", format!("{y:.3}")),
                    flag("remote"),
                ];
                page.message("scroll", &self.pointer, &by);
            }
            Act::ScrollStart | Act::ScrollEnd => {
                let phase = match act {
                    Act::ScrollStart => "start",
                    _ => "end",
                };
                let none = [
                    val("dx", "0"),
                    val("dy", "0"),
                    val("phase", phase),
                    flag("remote"),
                ];
                page.message("scroll", &self.pointer, &none);
            }
            Act::KeyDown {
                code,
                key,
                text,
                mods: held,
                is_repeat,
            } => {
                let (now_code, now_key, held) = match self.is_swapped {
                    true => (codes::swapped(*code), swapped_key(key), swapped_mods(*held)),
                    false => (*code, key.as_str(), *held),
                };
                let mut props = vec![val("key", now_key), val("code", now_code)];
                props.extend(pieces(text).map(|text| val("text", text)));
                if *is_repeat {
                    props.push(flag("repeat"));
                }
                props.extend(flags(held));
                self.keys.insert(*code, (now_code, now_key.to_owned()));
                page.message("keydown", KEYS, &props);
            }
            Act::KeyUp { code } => self.key_up(*code, page),
            Act::Text(text) => {
                if let Some(text) = pieces(text) {
                    // Something that a key inserts, even if there is none for it
                    let key = val("key", "Unidentified");
                    page.message("keydown", KEYS, &[key.clone(), val("text", text)]);
                    page.message("keyup", KEYS, &[key]);
                }
            }
            Act::Desk(desk) => page.message(desk.name(), self.window_manager, &[]),
        }
        None
    }
}

fn flags(held: u8) -> impl Iterator<Item = Prop> {
    let held = mods::NAMES
        .into_iter()
        .filter(move |(bit, _)| held & bit != 0);
    held.map(|(_, name)| flag(name))
}

/// Text without what a terminal could take for commands. New lines are only one if there is something after them: a last one
/// would send what someone only wanted to write.
fn pieces(text: &str) -> Option<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let is_good = |c: &char| !c.is_control() || matches!(c, '\n' | '\t');
    let text: String = text
        .trim_end_matches('\n')
        .chars()
        .filter(is_good)
        .collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::side::Side;
    use crate::wire::Desk;

    fn does(hands: &mut Hands, act: &Act) -> String {
        let mut page = Page::new(());
        hands.act(act, 0, &mut page);
        String::from_utf8(page.commands).unwrap().trim().to_owned()
    }

    fn down(code: &'static str, key: &str, mods: u8) -> Act {
        Act::KeyDown {
            code,
            key: key.into(),
            text: String::new(),
            mods,
            is_repeat: false,
        }
    }

    #[test]
    fn what_is_done() {
        let mut page = Page::new(());
        let mut hands = Hands::start("c:pointer", false, None, &mut page);
        let all = [
            (
                Act::Move(1.5, -2.0),
                ".point c:pointer dx=1.500 dy=-2.000 remote",
            ),
            (Act::Press(2), ".press c:pointer button=right remote"),
            (Act::Release(2), ".release c:pointer button=right remote"),
            (
                Act::ScrollEnd,
                ".scroll c:pointer dx=0 dy=0 phase=end remote",
            ),
            (Act::Desk(Desk::Windows), ".show-windows windows:manager"),
            (
                down("KeyC", "C", mods::SHIFT | mods::CTRL),
                ".keydown keys key=C code=KeyC mod-shift mod-ctrl",
            ),
        ];
        for (act, wanted) in all {
            assert_eq!(does(&mut hands, &act), wanted);
        }
        hands.act(&Act::Press(0), 0, &mut page);
        let mut page = Page::new(());
        hands.stop(&mut page);
        let out = String::from_utf8(page.commands).unwrap();
        for wanted in [
            ".keyup keys key=C code=KeyC",
            "button=left",
            "-keyboard keys",
        ] {
            assert!(out.contains(wanted), "{out}");
        }
    }

    #[test]
    fn command_is_control_elsewhere() {
        let mut hands = Hands::start("c:pointer", true, None, &mut Page::new(()));
        assert_eq!(
            does(&mut hands, &down("MetaLeft", "Meta", mods::META)),
            ".keydown keys key=Control code=ControlLeft mod-ctrl"
        );
        // The same one is let go of, whatever has changed.
        hands.set_swapped(false);
        let up = Act::KeyUp { code: "MetaLeft" };
        assert_eq!(
            does(&mut hands, &up),
            ".keyup keys key=Control code=ControlLeft"
        );
    }

    #[test]
    fn text_is_only_text() {
        let mut hands = Hands::start("c:pointer", false, None, &mut Page::new(()));
        assert_eq!(does(&mut hands, &Act::Text("\x1b\n\n".into())), "");
        let out = does(&mut hands, &Act::Text("ls\x1b[A\u{9b}\r\nrm\n".into()));
        assert_eq!(out.matches(".keydown").count(), 1);
        assert!(!out.contains('\x1b') && !out.contains('\u{9b}'), "{out:?}");
        assert!(out.contains("ls[A") && out.contains("rm"));
    }

    #[test]
    fn a_pointer_from_an_edge_is_in_one_place() {
        let screen = Place::new(100.0, 0.0, 1000.0, 800.0);
        let track = Track::enter(vec![screen], Side::Left, 300.0);
        let mut page = Page::new(());
        let mut hands = Hands::start("c:pointer", false, track, &mut page);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains(".point c:pointer x=102.00 y=300.00"), "{out}");
        let out = does(&mut hands, &Act::Move(8.0, 0.0));
        assert_eq!(out, ".point c:pointer x=110.00 y=300.00 remote");
        let mut page = Page::new(());
        assert_eq!(hands.act(&Act::Move(-90.0, 0.0), 0, &mut page), Some(300.0));
    }
}
