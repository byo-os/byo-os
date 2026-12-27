//! The few pixels around the pointer, for `?pixels`. Whoever asks has to show them, and doesn't get anything else of
//! the screen.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, number};

use crate::geometry::Point;
use crate::picture::Shared;

/// More would be a picture of the screen.
const MOST: u32 = 33;

/// How one that is beyond the edge of the screen is written
const NONE: &str = "......";

/// How many there are in each direction, so that one is in the middle
pub fn size(props: &[Prop]) -> u32 {
    let size = number(props, "size").unwrap_or(1.0).max(1.0) as u32;
    size.min(MOST) | 1
}

/// What the compositor has to be asked for that
pub fn question(props: &[Prop]) -> Vec<Prop> {
    let size = size(props);
    let mut question = vec![val("around", format!("{size} {size}"))];
    for name in ["x", "y", "since", "last"] {
        question.extend(get(props, name).map(|value| val(name, value)));
    }
    question
}

/// Six digits for each, row by row. `shown` is the part of the square around `(x, y)` that is on the screen, as blue, green,
/// red and something else.
fn write(shown: &[u8], (width, height): (u32, u32), size: u32, (x, y): (i64, i64)) -> String {
    let half = i64::from(size / 2);
    // Where the first one is that there is
    let (skipped_x, skipped_y) = ((half - x).max(0), (half - y).max(0));
    let pixels = shown.as_chunks::<4>().0;
    let at = |i: i64| {
        let (column, row) = (i % i64::from(size), i / i64::from(size));
        let (column, row) = (column - skipped_x, row - skipped_y);
        let is_there = (0..i64::from(width)).contains(&column) && row >= 0 && row < height.into();
        let pixel = is_there.then(|| pixels.get((row * i64::from(width) + column) as usize));
        match pixel.flatten() {
            Some([b, g, r, _]) => format!("{r:02x}{g:02x}{b:02x}"),
            None => NONE.to_owned(),
        }
    };
    (0..i64::from(size * size)).map(at).collect()
}

/// What to say, from what the compositor has answered. `corner` is where all screens together begin.
pub fn answer(size: u32, corner: Point, props: &[Prop]) -> Vec<Prop> {
    let failed = |e: String| {
        tracing::warn!("no pixels: {e}");
        vec![val("error", get(props, "error").unwrap_or("failed"))]
    };
    let shared = match Shared::parse(props) {
        Ok(shared) => shared,
        Err(e) if get(props, "error") == Some("locked") => {
            tracing::debug!("no pixels: {e}");
            return vec![val("error", "locked")];
        }
        Err(e) => return failed(e),
    };
    let place = number(props, "x").zip(number(props, "y"));
    let Some((x, y)) = place else {
        return failed("it doesn't say where they are".into());
    };
    match shared.pixels() {
        Ok(shown) => {
            let from = |at: f64, start: f64| (at - (start * shared.scale).round()) as i64;
            let at = (from(x, corner.x), from(y, corner.y));
            let pixels = write(&shown, (shared.width, shared.height), size, at);
            vec![
                val("x", format!("{x:.0}")),
                val("y", format!("{y:.0}")),
                val("size", size.to_string()),
                val("scale", shared.scale.to_string()),
                val("time", shared.time),
                val("pixels", pixels),
            ]
        }
        Err(e) => failed(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn always_a_square_with_a_middle() {
        let of = |text: &str| size(&[val("size", text)]);
        assert_eq!((of("4"), of("17"), of("900"), of("-3")), (5, 17, 33, 1));
        let asked = question(&[val("size", "3"), val("y", "5"), val("what", "1")]);
        assert_eq!(asked, [val("around", "3 3"), val("y", "5")]);
    }

    #[test]
    fn nothing_beyond_the_edge() {
        // The left upper corner: only two by two are on the screen.
        let shown: Vec<u8> = (1..=4).flat_map(|i| [0, 0, i, 9]).collect();
        let text = write(&shown, (2, 2), 3, (0, 0));
        let pixels: Vec<&str> = (0..9).map(|i| &text[i * 6..i * 6 + 6]).collect();
        assert_eq!(
            pixels,
            [
                NONE, NONE, NONE, NONE, "010000", "020000", NONE, "030000", "040000"
            ]
        );
        // The other corner of a screen of 5 by 5
        let text = write(&shown, (2, 2), 3, (4, 4));
        assert_eq!(text[..12], *"010000020000");
        assert_eq!(text[12..18], *NONE);
        assert_eq!(text[42..], *"............");
    }
}
