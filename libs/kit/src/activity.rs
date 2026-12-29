//! What someone does in a window, so that they can go on with it on another device. See “Continuing on another device” in
//! `services/together/TOGETHER.md`. Nothing of it is sent before someone asks for it there.

use std::path::Path;

use byo::Prop;

use crate::out::val;
use crate::page::Page;

/// The `activity` of one window. Private windows have none.
#[derive(Debug, Default)]
pub struct Activity {
    shown: Option<(String, Vec<Prop>)>,
}

impl Activity {
    /// Say what is done in `window` now, if that is something else than before. Nothing is said without any props.
    pub fn show<I>(&mut self, window: &str, about: Vec<Prop>, page: &mut Page<I>) {
        if about.is_empty() {
            return self.end(page);
        }
        let id = format!("doing-{window}");
        let mut props = vec![val("window", window)];
        props.extend(about);
        let now = Some((id, props));
        if self.shown != now {
            if let Some((id, props)) = &now {
                page.put("activity", id, props);
            }
            self.shown = now;
        }
    }

    /// The window is closed.
    pub fn end<I>(&mut self, page: &mut Page<I>) {
        if let Some((id, _)) = self.shown.take() {
            page.remove("activity", &id);
        }
    }
}

/// Someone has a file open.
pub fn document(path: &Path) -> Vec<Prop> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    vec![val("document", path.to_string_lossy()), val("title", name)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_only_said_once() {
        let mut activity = Activity::default();
        let mut said = |about: Vec<Prop>| {
            let mut page = Page::new(());
            activity.show("w", about, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let out = said(document(Path::new("/a/b.txt")));
        assert!(out.contains("+activity doing-w window=w"), "{out}");
        assert!(
            out.contains("title=b.txt") || out.contains("title=\"b.txt\""),
            "{out}"
        );
        assert_eq!(said(document(Path::new("/a/b.txt"))), "");
        assert!(said(Vec::new()).contains("-activity doing-w"));
        assert_eq!(said(Vec::new()), "");
    }
}
