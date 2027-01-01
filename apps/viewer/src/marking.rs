//! What people draw on pages, and saving that.

use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::{get, has, number};
use byo_kit::tr;
use byo_kit::types;

use super::{
    Saving, Then, Viewer, Window, files_with, format_of, is_same_file, name_of, view_of, write_over,
};
use crate::dialogs::{After, Dialog, Question};
use crate::marks::Marks;

impl Viewer {
    pub(super) fn mark_up(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.can_mark) else {
            return false;
        };
        let is_turned = window.document.turn != 0;
        let change = |window: &mut Window| {
            window.is_marking = !window.is_marking;
            window.selected = None;
            window.document.turn = 0;
        };
        if is_turned {
            self.change(n, change);
            return true;
        }
        self.settle(n);
        if let Some(window) = self.windows.get_mut(&n) {
            change(window);
        }
        self.draw(n);
        true
    }

    pub(super) fn undo(&mut self, n: u64, is_undo: bool) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| !w.is_saving) else {
            return false;
        };
        let page = match is_undo {
            true => window.marks.undo(),
            false => window.marks.redo(),
        };
        let Some(page) = page else {
            return false;
        };
        self.keep(n, page);
        self.draw(n);
        true
    }

    /// Something that the view of a page does with its marks
    pub(super) fn tell_marks(&mut self, n: u64, name: &str) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| w.can().draw) else {
            return false;
        };
        let page = match (name, window.selected) {
            (_, Some(page)) => page,
            ("sign", None) => window.page() as u32 + 1,
            ("fill", None) => {
                window.pen.is_filled = !window.pen.is_filled;
                self.draw(n);
                return true;
            }
            _ => return false,
        };
        let view = view_of(n, window, page);
        self.page(|page| page.message("do", &view, &[val("name", name)]));
        true
    }

    /// The pen is another one, and so is the mark that is selected.
    pub(super) fn set_pen(&mut self, n: u64, name: &str, value: &str) {
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        match name {
            "color" => window.pen.set_color(value),
            _ => value.clone_into(&mut window.pen.width),
        }
        let view = window.selected.map(|page| view_of(n, window, page));
        self.draw_with(n, |page| {
            if let Some(view) = view {
                page.message("do", &view, &[val("name", name), val("value", value)]);
            }
        });
    }

    /// What the view of a page says
    pub(super) fn marks_event(&mut self, n: u64, kind: &str, rest: &str, props: &[Prop]) -> bool {
        let Some(window) = self.windows.get_mut(&n) else {
            return false;
        };
        let place = rest.split_once('-');
        let place = place.and_then(|(r, i)| Some((r.parse::<u64>().ok()?, i.parse::<u32>().ok()?)));
        let Some((_, index)) = place.filter(|(round, _)| *round == window.round) else {
            return false;
        };
        let page = index + 1;
        match kind {
            "load" => {
                if let Some(data) = get(props, "data") {
                    window.marks.found(page, data);
                }
            }
            "change" => {
                let Some(data) = get(props, "data") else {
                    return false;
                };
                window.marks.change(page, data, has(props, "unfinished"));
                self.keep(n, page);
                self.draw(n);
            }
            "select" => {
                let old = window.selected;
                let new = has(props, "selected").then_some(page);
                if new.is_none() && old != Some(page) {
                    return true;
                }
                window.selected = new;
                // Only one at a time, whichever page it is on
                let other = old.filter(|o| *o != page);
                let other = other.map(|page| view_of(n, window, page));
                self.draw_with(n, |page| {
                    if let Some(view) = other {
                        page.message("do", &view, &[val("name", "deselect")]);
                    }
                });
            }
            "tool" => {
                get(props, "value")
                    .unwrap_or_default()
                    .clone_into(&mut window.pen.tool);
                self.draw(n);
            }
            _ => return false,
        }
        true
    }

    /// What was drawn survives a crash of ours.
    pub(super) fn keep(&self, n: u64, page: u32) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let props = [
            val("path", window.path().to_string_lossy()),
            val("page", page.to_string()),
            val("data", window.marks.get(page).unwrap_or_default()),
        ];
        self.page(|out| out.put("state", &format!("kept{n}-{page}"), &props));
    }

    /// Nothing of it would be lost any more.
    pub(super) fn drop_kept(&self, n: u64) {
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        self.page(|out| {
            for page in window.marks.pages() {
                out.remove("state", &format!("kept{n}-{page}"));
            }
        });
    }

    pub(super) fn forget_marks(&mut self, n: u64) {
        self.drop_kept(n);
        if let Some(window) = self.windows.get_mut(&n) {
            window.marks = Marks::default();
            window.selected = None;
            window.is_saving = false;
        }
    }

    /// Marks from before a crash, on one page. Their windows come back with them.
    pub(super) fn restore(&mut self, id: &str, props: &[Prop]) {
        let place = id
            .strip_prefix("kept")
            .and_then(|rest| rest.split_once('-'));
        let old = place.and_then(|(n, _)| n.parse::<u64>().ok());
        let page = number(props, "page").map(|p| p as u32);
        let (Some(old), Some(page), Some(path), Some(data)) =
            (old, page, get(props, "path"), get(props, "data"))
        else {
            return self.page(|page| page.remove("state", id));
        };
        let path = PathBuf::from(path);
        // All pages of a window have the same path, and one that was opened with it again will do.
        let found = self.windows.iter().find(|(_, w)| w.path() == path);
        let n = found.map(|(n, _)| *n).unwrap_or_else(|| {
            let n = match self.windows.contains_key(&old) {
                true => self.next + 1,
                false => old,
            };
            self.next = self.next.max(n);
            let (files, at) = files_with(path);
            self.open_as(n, files, at);
            n
        });
        if n != old {
            self.page(|page| page.remove("state", id));
        }
        if let Some(window) = self.windows.get_mut(&n) {
            window.is_marking = true;
            window.marks.restore(page, data);
        }
        // There is something to look at now.
        if std::mem::take(&mut self.is_asking) {
            self.page(|page| page.remove("file-dialog", "ask0"));
        }
        self.keep(n, page);
        self.draw(n);
    }

    /// Do something that ends what is there, but ask first if marks would be lost.
    pub(super) fn leave(&mut self, n: u64, after: After) {
        let round = self.windows.get(&n).map(|w| w.round);
        let mut saving = self.saving.values_mut();
        if let Some(saving) = saving.find(|s| s.n == n && Some(s.round) == round)
            && matches!(saving.then, Then::Go(_))
        {
            // They are just being saved.
            saving.then = Then::Go(after);
            return;
        }
        match self.windows.get(&n).is_some_and(|w| w.marks.is_changed()) {
            true => self.open_dialog(n, Dialog::Ask(Question::Unsaved(after))),
            false => self.go_on(n, after),
        }
    }

    pub(super) fn go_on(&mut self, n: u64, after: After) {
        match after {
            After::Nothing => self.draw(n),
            After::Show(at) => self.show(n, at),
            After::Close => {
                self.close(n);
                if self.is_quitting {
                    self.quit();
                }
            }
        }
    }

    /// Save into the file, or a copy if it is of a kind that can't be written.
    pub(super) fn save(&mut self, n: u64, after: After) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| !w.marks.is_empty()) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.document.is_paper || format_of(&path).is_some() {
            true => self.write_marks(n, Some(path), Then::Go(after)),
            false => self.save_copy(n, after),
        }
    }

    pub(super) fn save_copy(&mut self, n: u64, after: After) -> bool {
        let is_there = self.windows.get(&n).is_some_and(|w| w.can_mark);
        if is_there {
            self.open_dialog(n, Dialog::SaveMarks(after));
        }
        is_there
    }

    /// A copy of the file as it is, as nobody has drawn on it
    pub(super) fn copy_file(&mut self, n: u64, to: &Path) {
        let Some(path) = self.windows.get(&n).map(|w| w.path().to_owned()) else {
            return;
        };
        let kind = |path: &Path| types::by_name(&name_of(path));
        if kind(&path) != kind(to) {
            let why = tr!(
                "The copy must be the same type of file as “{name}”.",
                name = name_of(&path)
            );
            return self.fail(n, tr!("Couldn’t save the copy"), &why);
        }
        if is_same_file(&path, to) {
            return;
        }
        if let Err(e) = write_over(&path, to) {
            self.fail(n, tr!("Couldn’t save the copy"), &e.to_string());
        }
    }

    /// Have the marks written into a file. Without a path, it is one for a moment.
    pub(super) fn write_marks(&mut self, n: u64, to: Option<PathBuf>, then: Then) -> bool {
        let Some(window) = self.windows.get_mut(&n).filter(|w| !w.is_saving) else {
            return false;
        };
        window.is_saving = true;
        let round = window.round;
        // The first page is always there.
        let view = view_of(n, window, 1);
        let mut props = vec![val("data", window.marks.all())];
        props.extend(to.map(|to| val("to", to.to_string_lossy())));
        // Nothing can be drawn that wouldn't be in the file.
        self.draw(n);
        self.requests += 1;
        let seq = self.requests;
        self.saving.insert(seq, Saving { n, round, then });
        self.out.batch(|em| em.request("save", seq, &view, &props));
        true
    }

    pub(super) fn written(&mut self, seq: u64, props: &[Prop]) {
        let Some(Saving { n, round, then }) = self.saving.remove(&seq) else {
            return;
        };
        let Some(window) = self.windows.get_mut(&n).filter(|w| w.round == round) else {
            return;
        };
        window.is_saving = false;
        let path = match (get(props, "path"), get(props, "error")) {
            (Some(path), None) => PathBuf::from(path),
            (_, error) => {
                let why = match error {
                    None | Some("unhandled") => tr!("The markup service isn’t running."),
                    Some(why) => why,
                };
                self.draw(n);
                return self.fail(n, tr!("Couldn’t save the file"), why);
            }
        };
        let is_over = is_same_file(&path, window.path());
        match then {
            Then::Go(after) => {
                match is_over {
                    true => self.has_changed(n),
                    false => {
                        self.drop_kept(n);
                        if let Some(window) = self.windows.get_mut(&n) {
                            window.marks.saved();
                        }
                    }
                }
                self.go_on(n, after);
            }
            Then::Print => {
                self.draw(n);
                self.open_print(n, &path);
            }
            Then::Share(seat) => {
                self.draw(n);
                self.open_share(n, &path, &seat);
            }
            Then::Crop => {
                self.draw(n);
                self.open_crop(n, &path);
            }
        }
    }

    /// The file that is shown is another one now, which has all marks.
    pub(super) fn has_changed(&mut self, n: u64) {
        self.forget_marks(n);
        if let Some(window) = self.windows.get_mut(&n) {
            let path = window.path().to_owned();
            *window.versions.entry(path).or_default() += 1;
        }
    }

    pub(super) fn print(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.can_mark) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_print(n, &path),
            // What one sees is what is printed.
            false => return self.write_marks(n, None, Then::Print),
        }
        true
    }

    pub(super) fn open_print(&mut self, n: u64, path: &Path) {
        self.open_dialog(n, Dialog::Print);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let is_paper = window.document.is_paper;
        let props = [
            val("parent", format!("w{n}")),
            val("title", name_of(window.path())),
            val("page", (window.page() + 1).to_string()),
            val(
                if is_paper { "path" } else { "paths" },
                path.to_string_lossy(),
            ),
        ];
        self.page(|page| page.put("print-dialog", &format!("print{n}"), &props));
    }

    pub(super) fn share(&mut self, n: u64, seat: &str) -> bool {
        let Some(window) = self.windows.get(&n) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_share(n, &path, seat),
            // What one sees is what others get.
            false => return self.write_marks(n, None, Then::Share(seat.to_owned())),
        }
        true
    }

    /// `path` has a name that means nothing if it is only there for this.
    pub(super) fn open_share(&mut self, n: u64, path: &Path, seat: &str) {
        self.open_dialog(n, Dialog::Share);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let name = window
            .path()
            .with_extension(path.extension().unwrap_or_default());
        let mut props = vec![
            val("parent", format!("w{n}")),
            val("paths", path.to_string_lossy()),
            val("name", name_of(&name)),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", &format!("share{n}"), &props));
    }

    pub(super) fn crop(&mut self, n: u64) -> bool {
        let Some(window) = self.windows.get(&n).filter(|w| w.is_picture()) else {
            return false;
        };
        let path = window.path().to_owned();
        match window.marks.is_empty() {
            true => self.open_crop(n, &path),
            false => return self.write_marks(n, None, Then::Crop),
        }
        true
    }

    pub(super) fn open_crop(&mut self, n: u64, path: &Path) {
        self.open_dialog(n, Dialog::Crop);
        let Some(window) = self.windows.get(&n) else {
            return;
        };
        let props = [
            val("parent", format!("w{n}")),
            val("title", tr!("Crop")),
            val("accept", tr!("Crop")),
            val("path", path.to_string_lossy()),
            val("format", format_of(window.path()).unwrap_or("png")),
        ];
        self.page(|page| page.put("image-picker", &format!("crop{n}"), &props));
    }

    /// The picker has made a new picture.
    pub(super) fn cropped(&mut self, n: u64, picture: PathBuf) {
        let path = self.windows.get(&n).map(Window::path);
        match path.is_some_and(|p| format_of(p).is_some()) {
            true => self.open_dialog(n, Dialog::Ask(Question::Crop(picture))),
            false => self.open_dialog(n, Dialog::SaveCrop(picture)),
        }
    }

    pub(super) fn save_crop(&mut self, n: u64, picture: &Path, to: &Path) {
        if let Err(e) = write_over(picture, to) {
            return self.fail(n, tr!("Couldn’t save the image"), &e.to_string());
        }
        let _ = std::fs::remove_file(picture);
        let Some(window) = self.windows.get_mut(&n) else {
            return;
        };
        if !is_same_file(to, window.path()) {
            return self.open(vec![to.to_owned()]);
        }
        window.is_marking = false;
        self.has_changed(n);
        self.draw(n);
    }
}
