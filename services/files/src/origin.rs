//! What is opened comes out of its icon, also a look into a file, which goes back there afterwards. So the
//! compositor is asked where that is on the screen. See "Where windows come from" in `WINDOWS.md`.

use std::path::PathBuf;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::place_in;

use crate::page::Page;
use crate::{Files, Object};

/// What waits for that
#[derive(Debug)]
pub enum Then {
    /// Someone wants to look into this file, in the view with that start of its IDs.
    Look(String, PathBuf),
    /// They have closed that.
    Close(String),
    /// They have opened a file in the view that has this ID.
    Open(String, PathBuf),
}

/// The ID of an icon, if there is one, and what it is asked for
pub type Question = (Option<String>, Then);

impl Files {
    pub fn ask_for_places(&mut self) {
        for (icon, then) in std::mem::take(&mut self.icons.questions) {
            let Some(icon) = icon else {
                self.go_on(then, None);
                continue;
            };
            let next = self.sequences.entry("measure").or_default();
            let seq = *next;
            *next += 1;
            self.measuring.insert(seq, then);
            self.out
                .batch(|em| em.request("measure", seq, &icon, &[] as &[Prop]));
        }
    }

    /// `.measure`
    pub fn place_found(&mut self, seq: u64, props: &[Prop]) {
        if let Some(then) = self.measuring.remove(&seq) {
            self.go_on(then, place_in(props));
        }
    }

    fn go_on(&mut self, then: Then, from: Option<String>) {
        match then {
            Then::Open(id, path) => {
                if !self.objects.contains_key(&id) {
                    return;
                }
                let mut props = vec![val("path", crate::place::text(&path))];
                props.extend(from.map(|f| val("from", f)));
                self.emit("open", &id, &props);
            }
            Then::Look(prefix, path) => self.with_view(&prefix, |view, folders, page| {
                view.look(&path, from.as_deref(), folders, page);
            }),
            Then::Close(prefix) => {
                let mut is_open = false;
                self.with_view(&prefix, |view, _, _| is_open = view.peek.is_some());
                if is_open {
                    // Someone looks at something else already.
                    return;
                }
                let window = format!("{prefix}-peek");
                let from = [val("from", from.unwrap_or_default())];
                // What it does at the end has to be known before.
                self.out.batch(|em| em.patch("app-window", &window, &from));
                self.out.batch(|em| em.destroy("app-window", &window));
            }
        }
    }

    fn with_view(
        &mut self,
        prefix: &str,
        f: impl FnOnce(&mut crate::view::View, &mut crate::folder::Folders, &mut Page),
    ) {
        let number = prefix.strip_prefix('v').and_then(|n| n.parse::<u64>().ok());
        let object = number.and_then(|n| self.numbers.get(&n));
        let mut page = Page::new(&mut self.icons);
        match object.and_then(|o| self.objects.get_mut(o)) {
            Some(Object::View(view)) => f(view, &mut self.folders, &mut page),
            Some(Object::Dialog(dialog)) => f(&mut dialog.view, &mut self.folders, &mut page),
            _ => {}
        }
        page.send(&self.out);
    }
}
