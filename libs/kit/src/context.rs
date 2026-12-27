//! The menu that the second button of the pointer opens for something in a window.

use byo::Prop;

use crate::out::val;
use crate::page::{Page, flag_if};
use crate::props::get;

/// What a menu has: what it does, what it is called, and whether that can be done now. A dash is a line.
pub type Item<'a> = (&'a str, &'a str, bool);

/// Open it where the `!pointerdown` was. The items are called `pop-` with their name, and the `popup` gets
/// `!close`, after which the app removes it.
pub fn open<I>(id: &str, event: &[Prop], items: &[Item], page: &mut Page<I>) {
    let names = [("x", "client-x"), ("y", "client-y"), ("seat", "seat")];
    let place = names.iter();
    let place = place.filter_map(|(to, from)| Some(val(to, get(event, from)?)));
    page.put_with("popup", id, &place.collect::<Vec<_>>(), |page| {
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
