//! What this says to the compositor: which screen it wants to have, and what the other computer does there. Everything that
//! depends on `SCREENS.md` is here.

use std::collections::BTreeMap;

use byo::Prop;
use byo::screens::{Screen, Screens};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;
use byo_remote_frames::messages::{Pointer, Size, ToHost, held};

/// The screen of a session
pub const SESSION: &str = "remote";

/// More keys at once can only be a mistake.
const MOST_KEYS: usize = 32;

/// Pictures of a screen that people here see, for the viewer with this number
pub fn copy_id(number: u64) -> String {
    format!("copy-{number}")
}

/// One more screen, which another device shows
pub fn extra_id(number: u64) -> String {
    format!("extra-{number}")
}

pub fn is_ours(id: &str) -> bool {
    id == SESSION || id.starts_with("copy-") || id.starts_with("extra-")
}

fn is_copy(id: &str) -> bool {
    id.starts_with("copy-")
}

fn size(name: &str, size: Size) -> [Prop; 4] {
    [
        val("name", name),
        val("width", size.width.to_string()),
        val("height", size.height.to_string()),
        val("scale", size.scale.to_string()),
    ]
}

/// A screen of our own. If the other side doesn't draw the pointer itself, it is in the pictures.
pub fn make(id: &str, name: &str, of: Size, has_pointer: bool, page: &mut Page) {
    let mut props = size(name, of).to_vec();
    flag_if(&mut props, "pointer", has_pointer);
    page.put("virtual-screen", id, &props);
}

pub fn resize(id: &str, name: &str, to: Size, page: &mut Page) {
    page.patch("virtual-screen", id, &size(name, to));
}

/// The pictures of one that people here see
pub fn copy(id: &str, of: &str, has_pointer: bool, page: &mut Page) {
    let mut props = vec![val("of", of)];
    flag_if(&mut props, "pointer", has_pointer);
    page.put("screen-copy", id, &props);
}

pub fn end(id: &str, page: &mut Page) {
    let kind = if is_copy(id) {
        "screen-copy"
    } else {
        "virtual-screen"
    };
    page.remove(kind, id);
}

/// The screen that the pictures of one of these show. `copied` is what a copy is of.
pub fn shown<'a>(screens: &'a Screens, id: &str, copied: Option<&str>) -> Option<&'a Screen> {
    if is_copy(id) {
        return screens.get(copied?);
    }
    let is_it = |of: &String| of.rsplit(':').next() == Some(id);
    screens.iter().find(|s| s.of.as_ref().is_some_and(is_it))
}

pub enum Heard {
    Pointer(Pointer),
    /// The screen is gone.
    Gone,
    Nothing,
}

/// What happens to one of these, except for its pictures
pub fn event(kind: &str, props: &[Prop]) -> Heard {
    match kind {
        "cursor" => {
            let name = get(props, "name").unwrap_or("default");
            let is_name =
                name.len() < 32 && name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
            let name = if is_name { name } else { "default" };
            Heard::Pointer(Pointer::Name(name.to_owned()))
        }
        "close" => Heard::Gone,
        _ => Heard::Nothing,
    }
}

/// The keys and the pointer of the other computer. They belong to the seat of whoever is at the compositor: there is one pointer
/// for both, so what it presses and what then gets the keys has to be the same as well.
pub struct Hands {
    /// What the pointer looks like
    pub pointer: Pointer,
    /// The `keyboard` for its keys
    keyboard: String,
    /// The compositor's own, which can be told what to do
    mouse: String,
    /// Where the screen is on the plane that has all of them
    corner: (f64, f64),
    size: (f64, f64),
    /// What is pressed: codes with their keys
    keys: BTreeMap<String, String>,
    buttons: Vec<&'static str>,
}

impl Hands {
    /// Everyone who is connected has their own, with this number.
    pub fn new(number: u64) -> Self {
        Self {
            pointer: Pointer::Name("default".into()),
            keyboard: format!("keys{number}"),
            mouse: "compositor:pointer".into(),
            corner: (0.0, 0.0),
            size: (f64::MAX, f64::MAX),
            keys: BTreeMap::new(),
            buttons: Vec::new(),
        }
    }

    /// Whether something is pressed
    pub fn is_holding(&self) -> bool {
        !self.keys.is_empty() || !self.buttons.is_empty()
    }

    /// The screen that they are on
    pub fn on(&mut self, screen: &Screen) {
        self.corner = (screen.place.x, screen.place.y);
        self.size = (screen.place.width, screen.place.height);
        if let Some((compositor, _)) = screen.id.split_once(':') {
            self.mouse = format!("{compositor}:pointer");
        }
    }

    pub fn start(&self, page: &mut Page) {
        page.put("keyboard", &self.keyboard, &[]);
    }

    /// Nobody has a finger on anything any more.
    pub fn stop(&mut self, page: &mut Page) {
        self.release(page);
        page.remove("keyboard", &self.keyboard);
    }

    pub fn release(&mut self, page: &mut Page) {
        for (code, key) in std::mem::take(&mut self.keys) {
            page.message(
                "keyup",
                &self.keyboard,
                &[val("key", key), val("code", code)],
            );
        }
        for button in std::mem::take(&mut self.buttons) {
            page.message("release", &self.mouse, &[val("button", button)]);
        }
    }

    pub fn act(&mut self, message: &ToHost, page: &mut Page) {
        match message {
            ToHost::Key {
                is_down,
                is_repeat,
                held,
                key,
                code,
                text,
            } => {
                if key.is_empty() {
                    return;
                }
                let mut props = vec![val("key", key.as_str()), val("code", code.as_str())];
                if !text.is_empty() && *is_down {
                    props.push(val("text", text.as_str()));
                }
                if *is_repeat {
                    props.push(flag("repeat"));
                }
                for (bit, name) in held::NAMES {
                    if held & bit != 0 {
                        props.push(flag(name));
                    }
                }
                if !is_down {
                    self.keys.remove(code);
                    return page.message("keyup", &self.keyboard, &props);
                }
                if self.keys.len() < MOST_KEYS {
                    self.keys.insert(code.clone(), key.clone());
                }
                page.message("keydown", &self.keyboard, &props);
            }
            ToHost::Text(text) => {
                // Something that a key inserts, even if there is none for it
                let key = val("key", "Unidentified");
                page.message(
                    "keydown",
                    &self.keyboard,
                    &[key.clone(), val("text", text.as_str())],
                );
                page.message("keyup", &self.keyboard, &[key]);
            }
            ToHost::Point { x, y } => {
                // Not onto another screen, which the other computer doesn't see
                let at = |at: f32, corner: f64, size: f64| {
                    let last = (size - 1.0).max(0.0);
                    (corner + f64::from(at).clamp(0.0, last)).to_string()
                };
                let (x, y) = (
                    at(*x, self.corner.0, self.size.0),
                    at(*y, self.corner.1, self.size.1),
                );
                page.message("point", &self.mouse, &[val("x", x), val("y", y)]);
            }
            ToHost::Button {
                button, is_down, ..
            } => {
                let names = ["left", "middle", "right", "back", "forward"];
                let Some(name) = names.get(usize::from(*button)).copied() else {
                    return;
                };
                self.buttons.retain(|b| *b != name);
                if *is_down {
                    self.buttons.push(name);
                }
                let kind = if *is_down { "press" } else { "release" };
                page.message(kind, &self.mouse, &[val("button", name)]);
            }
            ToHost::Scroll { x, y, .. } => {
                // Events say how far the content moves, and this wants to know how far one looks.
                let by = |by: f32| (-by).to_string();
                page.message(
                    "scroll",
                    &self.mouse,
                    &[val("dx", by(*x)), val("dy", by(*y))],
                );
            }
            ToHost::Release => self.release(page),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::screens::Place;

    fn does(hands: &mut Hands, message: ToHost) -> String {
        let mut page = Page::new(());
        hands.act(&message, &mut page);
        String::from_utf8(page.commands).unwrap()
    }

    fn key(key: &str, is_down: bool) -> ToHost {
        ToHost::Key {
            is_down,
            is_repeat: false,
            held: held::CTRL,
            key: key.into(),
            code: "KeyA".into(),
            text: String::new(),
        }
    }

    #[test]
    fn pointers_stay_on_their_screen() {
        let mut hands = Hands::new(1);
        hands.on(&Screen {
            id: "gpu:s2".into(),
            place: Place::new(-1000.0, 20.0, 1000.0, 700.0),
            ..Screen::default()
        });
        let to = |x, y| ToHost::Point { x, y };
        let out = does(&mut hands, to(10.0, 5.0));
        assert_eq!(out.trim(), ".point gpu:pointer x=-990 y=25");
        let out = does(&mut hands, to(5000.0, -5.0));
        assert_eq!(out.trim(), ".point gpu:pointer x=-1 y=20");
        let down = ToHost::Scroll {
            x: 0.0,
            y: -20.0,
            held: 0,
        };
        assert!(does(&mut hands, down).contains("dy=20"));
    }

    #[test]
    fn what_is_held_is_let_go() {
        let mut hands = Hands::new(1);
        let out = does(&mut hands, key("a", true));
        assert!(
            out.contains(".keydown keys1 key=a code=KeyA mod-ctrl"),
            "{out}"
        );
        does(
            &mut hands,
            ToHost::Button {
                button: 2,
                is_down: true,
                held: 0,
            },
        );
        let out = does(&mut hands, ToHost::Release);
        assert!(out.contains(".keyup keys1 key=a code=KeyA"), "{out}");
        assert!(out.contains("button=right"), "{out}");
        assert_eq!(does(&mut hands, ToHost::Release), "");
    }

    #[test]
    fn only_names_of_pointers() {
        let shape = |props: &[Prop]| match event("cursor", props) {
            Heard::Pointer(Pointer::Name(name)) => name,
            _ => panic!("a name"),
        };
        assert_eq!(shape(&[val("name", "ns-resize")]), "ns-resize");
        assert_eq!(shape(&[val("name", "$buf(a:b)")]), "default");
    }
}
