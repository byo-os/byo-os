//! The title in a toolbar, with the icon of the file that a window is about. See “Files in titles” in
//! `services/windows/WINDOWS.md`.

use std::path::Path;

use byo::Prop;

use crate::out::{flag, val};
use crate::page::Part;
use crate::tr;

/// The title in the toolbar of `window`, which takes the space that the buttons leave. While the window has a title
/// bar, that has all of it. Without `title`, it is the name of the file, and without both, there is only space.
pub fn item(window: &str, path: Option<&Path>, title: &str, note: &str) -> Part {
    if path.is_none() && title.is_empty() {
        return Part::new("toolbar-space", "space", |id, page| {
            page.put("toolbar-space", id, &[flag("flexible")]);
        });
    }
    Part::new("toolbar-item", "title", |id, page| {
        let place = [
            val("label", tr!("Title")),
            val("min-width", "90"),
            flag("flexible"),
            flag("always"),
        ];
        page.put_with("toolbar-item", id, &place, |page| {
            let mut props = vec![val("window", window)];
            props.extend(path.map(|p| val("path", p.to_string_lossy())));
            for (name, text) in [("title", title), ("note", note)] {
                props.extend((!text.is_empty()).then(|| val(name, text)));
            }
            page.put("document-title", "document", &props);
        });
    })
}

/// What the window says about the file. It says so as well if there is none any more.
pub fn path(path: Option<&Path>) -> Prop {
    val("path", path.unwrap_or(Path::new("")).to_string_lossy())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::Page;

    #[test]
    fn titles() {
        let draw = |path: Option<&str>, title: &str, note: &str| {
            let mut page = Page::new(());
            item("w", path.map(Path::new), title, note).draw(&mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let out = draw(Some("/a/b.png"), "", "3 of 4");
        assert!(out.contains("+toolbar-item title"), "{out}");
        assert!(out.contains("+document-title document window=w path="));
        assert!(out.contains("/a/b.png") && !out.contains("title="), "{out}");
        assert!(out.contains("note=\"3 of 4\""), "{out}");
        let out = draw(None, "Library", "");
        assert!(out.contains("title=Library") && !out.contains("path="));
        assert!(draw(None, "", "").contains("+toolbar-space space flexible"));
        assert_eq!(path(None), val("path", ""));
    }
}
