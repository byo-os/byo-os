//! The menu that the second button of the pointer opens for something in a window.

use byo::Prop;

use crate::out::val;
use crate::page::{Page, flag_if};
use crate::props::get;

/// What a menu has: what it does, what it is called, and whether that can be done now. A dash is a line.
pub type Item<'a> = (&'a str, &'a str, bool);

/// Whether a `!pointerdown` of something around a list is the second button on one of its items, whose IDs start
/// with `start`. The list has chosen that one already.
pub fn is_wanted(event: &[Prop], start: &str) -> bool {
    let target = get(event, "target").unwrap_or_default();
    let local = target.rsplit(':').next().unwrap_or_default();
    get(event, "button") == Some("2") && local.starts_with(start)
}

/// Where an event was, for a `popup` that opens there
pub fn place(event: &[Prop]) -> Vec<Prop> {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let place = names.iter();
    let place = place.filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    place.collect()
}

/// Open one with other items, such as those of [`crate::menus::items`].
pub fn open_with<I>(id: &str, event: &[Prop], page: &mut Page<I>, f: impl FnOnce(&mut Page<I>)) {
    page.put_with("popup", id, &place(event), f);
}

/// Open it where the `!pointerdown` was. The items are called `pop-` with their name, and the `popup` gets
/// `!close`, after which the app removes it.
pub fn open<I>(id: &str, event: &[Prop], items: &[Item], page: &mut Page<I>) {
    open_with(id, event, page, |page| {
        for (i, (name, label, can)) in items.iter().enumerate() {
            if *name == "-" {
                let line = [val("type", "separator")];
                page.put("menu-item", &format!("pop-line-{i}"), &line);
                continue;
            }
            let mut props = vec![val("label", *label)];
            flag_if(&mut props, "disabled", !can);
            page.put("menu-item", &format!("pop-{name}"), &props);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_second_button_on_an_item() {
        let event = |button, target| [val("button", button), val("target", target)];
        assert!(is_wanted(&event("2", "app:item-3"), "item-"));
        assert!(!is_wanted(&event("0", "app:item-3"), "item-"));
        assert!(!is_wanted(&event("2", "app:list"), "item-"));
    }

    #[test]
    fn at_the_pointer() {
        let event = [val("client-x", "5"), val("client-y", "6")];
        let mut page = Page::new(());
        let items = [
            ("copy", "Copy", true),
            ("-", "", true),
            ("share", "Share…", false),
        ];
        open("popup", &event, &items, &mut page);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("+popup popup x=5 y=6"), "{out}");
        assert!(out.contains("+menu-item pop-copy label=Copy"), "{out}");
        assert_eq!(out.matches(" disabled").count(), 1, "{out}");
    }
}
