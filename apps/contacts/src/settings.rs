//! What can be set, in the domain `contacts`. `CONTACTS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};

pub const DOMAIN: &str = "contacts";

const NAMES: Control = Control::Select(&[("family", "Last name"), ("given", "First name")]);

/// Which ones there are is only known later.
const BOOKS: Control = Control::Select(&[("", "First address book")]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("sort", "family", "Sort by", "", NAMES),
        setting(
            "book",
            "",
            "Default address book",
            "For new contacts, if no address book is selected",
            BOOKS,
        ),
    ],
}];
