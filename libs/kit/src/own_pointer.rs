//! A pointer that a program makes for whoever is here, next to the mouse: for what moves it on the screen, such as a trackpad or the
//! stick of a controller. So the mouse can be what holds that, and doesn't move itself. See “Several people” in
//! `system/compositor/INPUT.md`.

use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;

use crate::out::val;
use crate::props::get;

const SEAT: &str = "compositor:seat";
/// The IDs of pointers that programs have made
const MADE: std::ops::RangeInclusive<i64> = 2..=99;

/// Make one, or show it again after it was `disabled`.
pub fn show(em: &mut Emitter<impl Write>, id: &str) -> io::Result<()> {
    em.upsert("pointer", id, &[val("seat", SEAT), val("color", "#17171c")])
}

/// Put it somewhere on a screen, in logical pixels.
pub fn put(
    em: &mut Emitter<impl Write>,
    id: &str,
    (x, y): (f64, f64),
    screen: Option<&str>,
) -> io::Result<()> {
    let mut to = vec![val("x", format!("{x:.0}")), val("y", format!("{y:.0}"))];
    to.extend(screen.map(|id| val("screen", id)));
    em.message("point", id, &to)
}

/// Whether an event is from a pointer that a program has made. What moves one must not take it for a finger.
pub fn is_made(props: &[Prop]) -> bool {
    let is_touch = matches!(get(props, "pointer-type"), Some("touch" | "pen"));
    let id = get(props, "pointer-id").and_then(|id| id.parse().ok());
    !is_touch && id.is_some_and(|id| MADE.contains(&id))
}

/// The same, if it is one of whoever is here, and not of someone else, who has another seat
pub fn is_from_here(props: &[Prop]) -> bool {
    is_made(props) && get(props, "seat").is_none_or(|seat| seat == SEAT)
}
