//! What keys write. Windows only says that after the key itself, as an accent can come first. So a key that writes something waits for
//! its letter.

use byo_host_win32::keys;

/// What a key that is pressed will write
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Writes {
    Nothing,
    /// Windows won't say it, as others don't see the key.
    Now(String),
    /// Windows says it next. This is what it would be without an accent before it.
    Soon(String),
    /// It changes the next one.
    Dead,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key {
    /// The number that Windows has for it
    pub vk: u16,
    pub key: String,
    pub code: &'static str,
    pub repeat: bool,
}

/// Something for the engine
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Said {
    Key {
        key: String,
        code: &'static str,
        text: Option<String>,
        down: bool,
        repeat: bool,
    },
    /// Text without a key
    Text(String),
}

#[derive(Debug, Default)]
pub struct Typist {
    waiting: Option<(Key, Writes)>,
    /// The first half of a letter that takes two
    half: Option<u16>,
    /// Those that the engine knows to be down
    held: Vec<Key>,
    /// All was said about the last key, so a letter that still comes for it is known already.
    is_said: bool,
}

fn pressed(key: Key, text: Option<String>) -> Said {
    Said::Key {
        key: key.key,
        code: key.code,
        text,
        down: true,
        repeat: key.repeat,
    }
}

impl Typist {
    /// The one that waits won't get a letter any more.
    fn give_up(&mut self) -> Option<Said> {
        let (mut key, writes) = self.waiting.take()?;
        let text = match writes {
            Writes::Soon(text) | Writes::Now(text) => Some(text),
            Writes::Dead => {
                key.key = "Dead".to_owned();
                None
            }
            Writes::Nothing => None,
        };
        Some(pressed(key, text))
    }

    pub fn down(&mut self, key: Key, writes: Writes) -> Vec<Said> {
        let mut all: Vec<Said> = self.give_up().into_iter().collect();
        if !self.held.iter().any(|held| is_same(held, &key)) {
            self.held.push(key.clone());
        }
        self.is_said = matches!(writes, Writes::Nothing | Writes::Now(_));
        match writes {
            Writes::Nothing => all.push(pressed(key, None)),
            Writes::Now(text) => all.push(pressed(key, Some(text))),
            Writes::Soon(_) | Writes::Dead => self.waiting = Some((key, writes)),
        }
        all
    }

    pub fn up(&mut self, key: Key) -> Vec<Said> {
        self.is_said = false;
        let mut all: Vec<Said> = self.give_up().into_iter().collect();
        // Otherwise, it was pressed in another window.
        if let Some(at) = self.held.iter().position(|held| is_same(held, &key)) {
            let held = self.held.remove(at);
            all.push(Said::Key {
                key: held.key,
                code: held.code,
                text: None,
                down: false,
                repeat: false,
            });
        }
        all
    }

    /// Windows says what was written, in half letters if it takes two.
    pub fn letter(&mut self, unit: u16) -> Vec<Said> {
        if (0xd800..0xdc00).contains(&unit) {
            self.half = Some(unit);
            return Vec::new();
        }
        let units: Vec<u16> = self.half.take().into_iter().chain([unit]).collect();
        let text = String::from_utf16_lossy(&units);
        let Some(text) = keys::written(&text) else {
            return Vec::new();
        };
        match self.waiting.take() {
            Some((mut key, _)) => {
                key.key = text.to_owned();
                let vk = key.vk;
                let said = pressed(key, Some(text.to_owned()));
                // Its release has the same name.
                if let Some(held) = self.held.iter_mut().find(|held| held.vk == vk) {
                    held.key = text.to_owned();
                }
                vec![said]
            }
            None if self.is_said => Vec::new(),
            None => vec![Said::Text(text.to_owned())],
        }
    }

    /// An input method makes something of the last key, so it writes nothing itself.
    pub fn composes(&mut self) {
        if let Some((key, _)) = self.waiting.take() {
            self.held.retain(|held| !is_same(held, &key));
        }
        self.half = None;
        self.is_said = false;
    }

    /// The next letters are from something else than a key, such as an input method.
    pub fn others_write(&mut self) {
        self.is_said = false;
    }

    /// Another window has the focus. The engine lets go of its keys by itself.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

fn is_same(a: &Key, b: &Key) -> bool {
    a.vk == b.vk && a.code == b.code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(vk: u16, key: &str, code: &'static str) -> Key {
        Key {
            vk,
            key: key.to_owned(),
            code,
            repeat: false,
        }
    }

    fn said(key: &str, code: &'static str, text: Option<&str>, down: bool) -> Said {
        Said::Key {
            key: key.to_owned(),
            code,
            text: text.map(str::to_owned),
            down,
            repeat: false,
        }
    }

    fn e() -> Key {
        key(0x45, "e", "KeyE")
    }

    #[test]
    fn a_key_waits_for_its_letter() {
        let mut typist = Typist::default();
        assert!(typist.down(e(), Writes::Soon("e".into())).is_empty());
        let pressed = said("é", "KeyE", Some("é"), true);
        assert_eq!(typist.letter('é' as u16), [pressed]);
        assert_eq!(typist.up(e()), [said("é", "KeyE", None, false)]);
        assert!(typist.up(e()).is_empty());
    }

    #[test]
    fn without_a_letter_it_says_what_it_would_write() {
        let mut typist = Typist::default();
        typist.down(e(), Writes::Soon("e".into()));
        let all = [
            said("e", "KeyE", Some("e"), true),
            said("e", "KeyE", None, false),
        ];
        assert_eq!(typist.up(e()), all);
    }

    #[test]
    fn input_methods_take_a_key() {
        let mut typist = Typist::default();
        typist.down(e(), Writes::Soon("e".into()));
        typist.composes();
        assert!(typist.up(e()).is_empty());
    }

    #[test]
    fn accents_are_dead_keys() {
        let mut typist = Typist::default();
        let accent = key(0xba, "´", "Quote");
        assert!(typist.down(accent, Writes::Dead).is_empty());
        let dead = said("Dead", "Quote", None, true);
        assert_eq!(typist.down(e(), Writes::Soon("e".into())), [dead]);
        // The accent can't go above it, so there are two letters.
        let pressed = said("´", "KeyE", Some("´"), true);
        assert_eq!(typist.letter('´' as u16), [pressed]);
        assert_eq!(typist.letter('x' as u16), [Said::Text("x".into())]);
    }

    #[test]
    fn others_dont_wait() {
        let mut typist = Typist::default();
        let enter = key(0x0d, "Enter", "Enter");
        let all = typist.down(enter, Writes::Nothing);
        assert_eq!(all, [said("Enter", "Enter", None, true)]);
        let space = key(0x20, " ", "Space");
        let all = typist.down(space, Writes::Now(" ".into()));
        assert_eq!(all, [said(" ", "Space", Some(" "), true)]);
        assert!(typist.letter(0x0d).is_empty());
        // Windows says it nevertheless.
        assert!(typist.letter(0x20).is_empty());
        typist.others_write();
        assert_eq!(typist.letter(0x20), [Said::Text(" ".into())]);
    }

    #[test]
    fn letters_can_have_two_halves() {
        let mut typist = Typist::default();
        let mut units = [0; 2];
        '😀'.encode_utf16(&mut units);
        assert!(typist.letter(units[0]).is_empty());
        assert_eq!(typist.letter(units[1]), [Said::Text("😀".into())]);
    }
}
