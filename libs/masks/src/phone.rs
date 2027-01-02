//! Phone numbers. They are written as in their country, or after a `+` and its code, without the 0 in front that most
//! countries have. Nobody knows all that there are, so none is ever refused.

use crate::mask::{Fitted, Mask, Out};
use crate::{Format, all};

/// The digit in front of all others for calls within the country, which isn't a part of the number
fn trunk(format: &Format) -> Option<char> {
    match &*format.country {
        // There, it is a part of it.
        "IT" => None,
        "RU" => Some('8'),
        _ => {
            let mut firsts = format.masks.iter().filter_map(Mask::first_fixed);
            firsts.find(|c| *c == '0')
        }
    }
}

/// The country whose code the digits start with. With several, the first one counts, such as the US for 1.
fn country(digits: &str) -> Option<&'static Format> {
    let is_it = |f: &&Format| !f.calling_code.is_empty() && digits.starts_with(&*f.calling_code);
    let mut best: Option<&Format> = None;
    for format in all().iter().filter(is_it) {
        if best.is_none_or(|b| b.calling_code.len() < format.calling_code.len()) {
            best = Some(format);
        }
    }
    best
}

fn digits(text: &str) -> String {
    text.chars()
        .filter_map(|c| c.to_digit(10))
        .filter_map(|d| char::from_digit(d, 10))
        .collect()
}

/// An extension, as in `030 1234 ext. 56` and `030 1234,56`: where it begins. There is a number before it.
fn extension(chars: &[char]) -> Option<usize> {
    let at = chars.iter().position(|c| ",;xXeE".contains(*c))?;
    let before = chars[..at].iter().filter(|c| c.is_numeric()).count();
    let rest: String = chars[at..].iter().collect::<String>().to_lowercase();
    let rest = rest.trim_end_matches(|c: char| c.is_numeric() || " ,;*#".contains(c));
    // Also while someone is still typing it
    let is_sign = ["", "x", "e", "ex", "ext", "ext."].contains(&rest);
    (before >= 3 && is_sign).then_some(at)
}

/// As many digits as a number can have
pub fn is_possible(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let text: String = chars[..extension(&chars).unwrap_or(chars.len())]
        .iter()
        .collect();
    let is_sign = |c: char| c.is_ascii_digit() || " +-()./*#".contains(c);
    text.chars().all(is_sign) && (3..=15).contains(&digits(&text).len())
}

/// Anything that could be a number
pub fn any(chars: &[char]) -> Option<Fitted> {
    if let Some(at) = extension(chars) {
        let mut all = any(&chars[..at])?.chars;
        // Numbers have no space at the end, so there is none yet if someone types it.
        let is_close = all.last().is_some_and(|(c, _)| *c != ' ');
        all.extend((chars[at].is_alphabetic() && is_close).then_some((' ', None)));
        all.extend(
            chars
                .iter()
                .enumerate()
                .skip(at)
                .map(|(i, c)| (*c, Some(i))),
        );
        return (chars.len() <= 60).then(|| of(all));
    }
    let mut out = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let plain = crate::mask::plain_digit(*c);
        match plain {
            ' ' if out.is_empty() => {}
            '0'..='9' | ' ' | '-' | '(' | ')' | '/' | '.' | '*' | '#' | '+' => {
                out.push((plain, Some(i)));
            }
            _ => return None,
        }
    }
    let count = out.iter().filter(|(c, _)| c.is_ascii_digit()).count();
    (count <= 20).then(|| of(out))
}

fn of(chars: Vec<Out>) -> Fitted {
    Fitted {
        filled: vec![true; chars.len()],
        is_complete: true,
        cost: 0,
        chars,
    }
}

/// One with a code of a country: `+55 (11) 96123-4567`
pub fn abroad(chars: &[char]) -> Option<Fitted> {
    let all = any(chars)?.chars;
    if extension(chars).is_some() {
        return Some(of(all));
    }
    let typed: Vec<Out> = all
        .iter()
        .copied()
        .filter(|(c, _)| c.is_ascii_digit())
        .collect();
    let start = chars.iter().position(|c| *c == '+');
    let text: String = typed.iter().map(|(c, _)| *c).collect();
    let Some(format) = country(&text) else {
        return Some(of(all));
    };
    let (code, rest) = typed.split_at(format.calling_code.len());
    let mut out = vec![('+', start)];
    out.extend(code);
    if rest.is_empty() {
        let has_space = all.last().is_some_and(|(c, _)| *c == ' ');
        out.extend(has_space.then_some((' ', Some(chars.len() - 1))));
        return Some(of(out));
    }
    out.push((' ', None));
    let fit = |trunk: Option<char>| {
        let digits: Vec<char> = trunk
            .into_iter()
            .chain(rest.iter().map(|(c, _)| *c))
            .collect();
        let fitted = format.masks.iter().filter_map(|m| m.fit(&digits, false));
        let fitted = fitted.filter(|f| f.cost == 0);
        Some((
            fitted.min_by_key(|f| !f.is_complete)?,
            usize::from(trunk.is_some()),
        ))
    };
    let without = fit(None);
    let with = trunk(format).and_then(|t| fit(Some(t)));
    let best = match (without, with) {
        (Some(a), Some(b)) if b.0.is_complete && !a.0.is_complete => Some(b),
        (a, b) => a.or(b),
    };
    let Some((fitted, skipped)) = best else {
        out.extend(rest);
        return Some(of(out));
    };
    let own = fitted.chars.iter().filter_map(|(c, from)| match from {
        Some(i) if *i < skipped => None,
        Some(i) => Some((*c, rest[i - skipped].1)),
        None => Some((*c, None)),
    });
    let own: Vec<Out> = own.collect();
    // What was around the digit that isn't there any more
    let is_sign = |(c, _): &&Out| matches!(c, ' ' | '-');
    let empty = own.iter().take_while(is_sign).count();
    out.extend(&own[empty..]);
    Some(of(out))
}

/// The form that programs keep, by E.164. An extension is after it, as in RFC 3966.
pub fn plain(format: &Format, text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    if let Some(at) = extension(&chars) {
        let (number, rest): (String, String) =
            (chars[..at].iter().collect(), chars[at..].iter().collect());
        let (number, rest) = (plain(format, &number), digits(&rest));
        return match rest.is_empty() {
            true => number,
            false => format!("{number};ext={rest}"),
        };
    }
    let own = digits(text);
    if text.trim_start().starts_with('+') {
        return format!("+{own}");
    }
    // Argentina has a 15 before mobile numbers at home, and a 9 before all of it from abroad.
    if format.country == "AR"
        && let Some((area, number)) = text.split_once(" 15-")
    {
        let area = digits(area);
        let area = area.strip_prefix('0').unwrap_or(&area);
        return format!("+549{area}{}", digits(number));
    }
    let code = &format.calling_code;
    match trunk(format).and_then(|t| own.strip_prefix(t)) {
        Some(rest) => format!("+{code}{rest}"),
        None if own.is_empty() => String::new(),
        None => format!("+{code}{own}"),
    }
}
