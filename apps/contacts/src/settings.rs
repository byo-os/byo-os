//! What can be set, in the domain `contacts`. `CONTACTS.md` has a list, too.

use byo_kit::settings::{Card, Control, setting};
use byo_kit::tr_later;

pub const DOMAIN: &str = "contacts";

const NAMES: Control = Control::Select(&[
    ("family", tr_later!("Last name")),
    ("given", tr_later!("First name")),
]);

/// Which ones there are is only known later.
const BOOKS: Control = Control::Select(&[("", tr_later!("First address book"))]);

pub static CARDS: [Card; 1] = [Card {
    title: "",
    settings: &[
        setting("sort", "family", tr_later!("Sort by"), "", NAMES),
        setting(
            "book",
            "",
            tr_later!("Default address book"),
            tr_later!("For new contacts, if no address book is selected"),
            BOOKS,
        ),
    ],
}];
