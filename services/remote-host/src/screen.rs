//! What this says to the compositor: which screen it wants to have, and what the other computer does there. Everything that
//! depends on `SCREENS.md` is here.

use byo::Prop;
use byo::screens::{Screen, Screens};
use byo_kit::out::val;
use byo_kit::page::{Page, flag_if};
use byo_remote_frames::messages::{Pointer, Size};
use byo_remote_objects::hands::pointer_of;

/// The screen of a session
pub const SESSION: &str = "remote";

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
        "cursor" => Heard::Pointer(pointer_of(props)),
        "close" => Heard::Gone,
        _ => Heard::Nothing,
    }
}
