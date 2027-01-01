//! What all apps have in common that let people share something: the button in the toolbar, and the `share`
//! object that has `byo-share` ask who gets it. See `services/share/SHARE.md`.

use std::io::{self, Write as _};
use std::time::Duration;

use byo::Prop;

use crate::out::val;
use crate::page::{Page, Part, flag_if};
use crate::{tr_later, tr_now};

pub const ICON: &str = "sf:square.and.arrow.up fd:document-send";
pub const LABEL: &str = tr_later!("Share…");

/// The props of the button in a toolbar. It is always there, but disabled if there is nothing to share now.
pub fn props(can_share: bool) -> Vec<Prop> {
    let mut props = vec![
        val("name", "share"),
        val("label", tr_now!(LABEL)),
        val("icon", ICON),
    ];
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

/// How long data stays that was only made to be shared
const LENT: Duration = Duration::from_secs(30);

/// The props for data that isn't in a file, such as a picture. `byo-share` makes a file with that name of it as
/// soon as it hears of it.
pub fn data(data: &[u8], name: &str, kind: &str) -> io::Result<Vec<Prop>> {
    let mut file = byo::memory::anonymous()?;
    file.write_all(data)?;
    let path = byo::memory::path_of(&file);
    std::thread::spawn(move || {
        std::thread::sleep(LENT);
        drop(file);
    });
    Ok(vec![
        val("paths", path),
        val("name", name),
        val("type", kind),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_can_be_read() {
        let props = data(b"abc", "a.png", "image/png").unwrap();
        let path = crate::props::get(&props, "paths").unwrap();
        assert_eq!(byo::memory::read(path, 10).unwrap(), b"abc");
        assert_eq!(crate::props::get(&props, "name"), Some("a.png"));
    }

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
