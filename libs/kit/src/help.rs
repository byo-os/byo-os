//! Round buttons with a question mark, which open the page of our help that is about what is next to them. In a dialog, that is
//! [`Actions::help`](crate::dialog::Actions::help). See `help-button` in `services/controls/CONTROLS.md`.
//!
//! Without an `opener`, such as for an app on its own on another platform, nobody could open the page, so there is no button.

use byo::{Command, Prop};

use crate::opening::asked_by;
use crate::out::val;
use crate::page::{Page, Part};
use crate::props::get;

/// What to observe
pub const OPENER: &str = "opener";

/// Keep the `opener` that there is. Returns whether the command was about that.
pub fn hear(opener: &mut Option<String>, command: &Command) -> bool {
    match command {
        Command::Upsert { kind, id, .. } if kind == OPENER => *opener = Some(id.to_string()),
        Command::Destroy { kind, id } if kind == OPENER => {
            if opener.as_deref() == Some(&*id.to_string()) {
                *opener = None;
            }
        }
        _ => return false,
    }
    true
}

/// `address` is such as `help:notes#write-a-note`.
pub fn button<I>(id: &str, address: &str, page: &mut Page<I>) {
    page.put("help-button", id, &[val("url", address)]);
}

/// The button at the end of a page with settings or so
pub fn line<I>(id: &str, address: &str, page: &mut Page<I>) {
    page.view(
        &format!("{id}-line"),
        "w-full shrink-0 flex-row justify-end",
        |page| button(id, address, page),
    );
}

/// The same as a part, for those that draw what is different again
pub fn part(id: &str, address: &str) -> Part {
    Part::new("view", format!("{id}-line"), |_, page| {
        line(id, address, page);
    })
}

/// What `?open` of the opener needs, if `!press` is from such a button
pub fn wanted(props: &[Prop]) -> Option<Vec<Prop>> {
    let url = get(props, "url").filter(|url| url.starts_with("help:"))?;
    let mut wish = vec![val("url", url)];
    wish.extend(asked_by(props));
    Some(wish)
}

#[cfg(test)]
mod tests {
    use byo::parser::parse;

    use super::*;

    #[test]
    fn who_opens_it() {
        let mut opener = None;
        let mut say = |text: &str| {
            let heard = parse(text).unwrap().iter().all(|c| hear(&mut opener, c));
            (heard, opener.clone())
        };
        assert_eq!(
            say("+opener apps:opener"),
            (true, Some("apps:opener".into()))
        );
        assert!(!say("+window a:b").0);
        assert_eq!(say("-opener apps:opener"), (true, None));
    }

    #[test]
    fn only_pages_of_help() {
        let wish = wanted(&[val("url", "help:notes"), val("seat", "c:seat")]).unwrap();
        assert_eq!(wish, [val("url", "help:notes"), val("seat", "c:seat")]);
        assert_eq!(wanted(&[val("url", "https://example.org")]), None);
        assert_eq!(wanted(&[]), None);
    }
}
