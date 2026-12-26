//! Which keys open the history.

use byo_kit::keys::KeyStyle;

/// What people have chosen, or what is usual
pub fn open(chosen: &str, style: KeyStyle) -> String {
    match (chosen.trim(), style) {
        ("", KeyStyle::Mac) => "Ctrl+Meta+V".to_owned(),
        ("", KeyStyle::Pc) => "Meta+V".to_owned(),
        (keys, _) => keys.to_owned(),
    }
}

/// The same as people read it, only the first if there are several
pub fn shown(chosen: &str, style: KeyStyle) -> String {
    let keys = open(chosen, style);
    let first = keys.split(' ').next().unwrap_or_default();
    match style {
        // Ctrl stands for the Command key in what `show` gets, and here for itself.
        KeyStyle::Mac => style.show(&first.replace("Ctrl+", "Control+")),
        KeyStyle::Pc => first.replace("Meta+", "Super+"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_read() {
        assert_eq!(shown("", KeyStyle::Mac), "⌃⌘V");
        assert_eq!(shown("", KeyStyle::Pc), "Super+V");
        assert_eq!(shown("Meta+Shift+C F9", KeyStyle::Mac), "⇧⌘C");
    }
}
