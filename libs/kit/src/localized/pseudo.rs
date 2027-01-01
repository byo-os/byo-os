//! Languages that nobody speaks, to see what an app looks like in others without one: what isn't translated has no accents, and what
//! is too narrow doesn't fit, as everything is longer.

/// English with accents, such as `[Ðéļéţé··]`
pub const ACCENTS: &str = "en-XA";
/// The same from right to left
pub const MIRRORED: &str = "ar-XB";

pub fn is_one(language: &str) -> bool {
    [ACCENTS, MIRRORED].contains(&language)
}

pub fn pretend(language: &str, message: &str) -> Option<String> {
    let is_mirrored = match language {
        ACCENTS => false,
        MIRRORED => true,
        _ => return None,
    };
    let mut out = String::from("[");
    // RLO would also turn what is put in, so that there is only a mark at the start.
    if is_mirrored {
        out.insert(0, '\u{200f}');
    }
    let (mut depth, mut letters) = (0, 0);
    for c in message.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ => {}
        }
        // What is inside of a choice stays in English.
        let is_text = depth == 0;
        letters += usize::from(is_text && c.is_alphabetic());
        out.push(if is_text { accent(c) } else { c });
    }
    // Most languages need more space than English, above all for short words.
    let more = match letters {
        0 => 0,
        1..=10 => letters.div_ceil(2),
        _ => letters.div_ceil(3),
    };
    out.extend(std::iter::repeat_n('·', more));
    out.push(']');
    if is_mirrored {
        out.push('\u{200f}');
    }
    Some(out)
}

fn accent(c: char) -> char {
    const FROM: &str = "aceghiklnorstuyzACDEGHIKLNORSTUYZ";
    const TO: &str = "áçéĝĥîķļñöŕšţûýžÅÇÐÉĜĤÎĶĻÑÖŔŠŢÛÝŽ";
    let found = FROM.chars().position(|f| f == c);
    found.and_then(|i| TO.chars().nth(i)).unwrap_or(c)
}
