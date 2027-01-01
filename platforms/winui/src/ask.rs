//! What menus and dialogs have to decide before anything is shown

/// The letters that open the menus of a bar together with Alt: for each the first one of its name that no other has
pub fn letters<'a>(names: impl Iterator<Item = &'a str>) -> Vec<Option<char>> {
    let mut taken = Vec::new();
    names
        .map(|name| {
            let mut all = name.chars().filter(|c| c.is_alphanumeric());
            let letter = all.find_map(|c| {
                let c = c.to_uppercase().next()?;
                (!taken.contains(&c)).then_some(c)
            })?;
            taken.push(letter);
            Some(letter)
        })
        .collect()
}

/// Which buttons of an alert are where in a `ContentDialog`, as places in their list. It has three at the bottom, and the last one is the
/// way out.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Places {
    pub primary: Option<usize>,
    pub secondary: Option<usize>,
    pub close: Option<usize>,
    /// There is no space for these, so they are below the text.
    pub more: Vec<usize>,
}

/// `is_cancel` says for each button whether it is the way out. They are in the order of Windows already.
pub fn places(is_cancel: &[bool]) -> Places {
    let close = is_cancel.iter().position(|is| *is);
    let mut others = (0..is_cancel.len()).filter(|i| Some(*i) != close);
    Places {
        primary: others.next(),
        secondary: others.next(),
        close,
        more: others.collect(),
    }
}

/// `#rrggbb` or `#rrggbbaa`
pub fn color_of(text: &str) -> Option<[u8; 4]> {
    let digits = text.strip_prefix('#')?;
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let number = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some((number << 8 | 0xff).to_be_bytes()),
        8 => Some(number.to_be_bytes()),
        _ => None,
    }
}

/// The same as a text. Without `has_alpha`, nobody can see through it.
pub fn color_text([r, g, b, a]: [u8; 4], has_alpha: bool) -> String {
    match has_alpha && a != 0xff {
        true => format!("#{r:02x}{g:02x}{b:02x}{a:02x}"),
        false => format!("#{r:02x}{g:02x}{b:02x}"),
    }
}

/// The number in `$img(3)`
pub fn picture_of(icon: &str) -> Option<u64> {
    let number = icon.strip_prefix("$img(")?.strip_suffix(')')?;
    number.parse().ok()
}

/// A text of Windows without the letter that is underlined, which is in brackets in some languages
pub fn plain(text: &str) -> String {
    let text = match text.find("(&") {
        Some(at) => &text[..at],
        None => text,
    };
    text.replace('&', "").trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_of_windows() {
        for (said, expected) in [
            ("&Cancel", "Cancel"),
            ("キャンセル(&C)", "キャンセル"),
            ("OK", "OK"),
            ("", ""),
        ] {
            assert_eq!(plain(said), expected);
        }
    }

    #[test]
    fn pictures() {
        assert_eq!(picture_of("$img(3)"), Some(3));
        for other in ["sf:gear", "$img()", "$img(a:3)", "$img(3"] {
            assert_eq!(picture_of(other), None);
        }
    }

    #[test]
    fn each_menu_has_a_letter_of_its_own() {
        let all = ["File", "Format", "“Übung”", "F", "…"];
        let expected = [Some('F'), Some('O'), Some('Ü'), None, None];
        assert_eq!(letters(all.into_iter()), expected);
    }

    #[test]
    fn where_buttons_are() {
        let all = places(&[false, false, true]);
        assert_eq!(
            (all.primary, all.secondary, all.close),
            (Some(0), Some(1), Some(2))
        );
        // Escape must not press the only button if that isn’t the way out.
        let one = places(&[false]);
        assert_eq!((one.primary, one.close), (Some(0), None));
        assert_eq!(places(&[false, false, false, false, true]).more, [2, 3]);
        // A second way out is an ordinary button.
        let two = places(&[true, true]);
        assert_eq!((two.primary, two.close), (Some(1), Some(0)));
        assert_eq!(places(&[]), Places::default());
    }

    #[test]
    fn colors() {
        assert_eq!(color_of("#12345680"), Some([0x12, 0x34, 0x56, 0x80]));
        assert_eq!(color_of("#123456"), Some([0x12, 0x34, 0x56, 0xff]));
        for wrong in ["", "red", "#123", "#+12345", "#ééé"] {
            assert_eq!(color_of(wrong), None);
        }
        assert_eq!(color_text([1, 2, 3, 0x80], true), "#01020380");
        assert_eq!(color_text([1, 2, 3, 0xff], true), "#010203");
        assert_eq!(color_text([1, 2, 3, 0x80], false), "#010203");
    }
}
