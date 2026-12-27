//! What all apps have in common that let people share something: the button in the toolbar, and the `share`
//! object that has `byo-share` ask who gets it. See `services/share/SHARE.md`.

use byo::Prop;

use crate::out::val;
use crate::page::{Page, Part, flag_if};

pub const ICON: &str = "sf:square.and.arrow.up fd:document-send";
pub const LABEL: &str = "Share…";

/// The props of the button in a toolbar. It is always there, but disabled if there is nothing to share now.
pub fn props(can_share: bool) -> Vec<Prop> {
    let mut props = vec![val("name", "share"), val("label", LABEL), val("icon", ICON)];
    flag_if(&mut props, "disabled", !can_share);
    props
}

/// The button itself. It is the last one of those that do something with what is chosen, before the space and
/// the search field.
pub fn button(id: &str, can_share: bool) -> Part {
    let props = props(can_share);
    Part::new("button", id, |id, page| page.put("button", id, &props))
}

/// Ask who gets something, in a sheet of `window`. `what` are props of `share`, such as `paths`. The app has to
/// remove the object with `!done` or `!close`.
pub fn ask<I>(id: &str, window: &str, what: Vec<Prop>, seat: &str, page: &mut Page<I>) {
    let mut props = vec![val("parent", window)];
    props.extend(what);
    props.extend((!seat.is_empty()).then(|| val("seat", seat)));
    page.put("share", id, &props);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asking() {
        let mut page = Page::new(());
        ask("share", "w", vec![val("text", "a b")], "c:s", &mut page);
        ask("other", "w", vec![val("text", "a")], "", &mut page);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(
            out.contains("+share share parent=w text=\"a b\" seat=c:s"),
            "{out}"
        );
        assert!(out.contains("+share other parent=w text=a"), "{out}");
        assert!(props(false).len() > props(true).len());
    }
}
