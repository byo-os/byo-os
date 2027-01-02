//! Commands that are being written, as a program would write a page.

use std::collections::HashMap;

use byo::Prop;
use byo::emitter::Emitter;

/// The class of all that is in a window with a toolbar at the top
pub const WINDOW: &str =
    "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip dir-auto";

/// The props of what is below that toolbar, which the buttons of the window are no longer on top of
pub fn below_toolbar() -> [Prop; 3] {
    [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ]
}

/// The props of what fills a window with its content next to each other (`row`) or below each other (`col`), and gets
/// these events
pub fn window(direction: &str, events: &str) -> [Prop; 3] {
    let class = format!(
        "relative w-full h-full flex-{direction} skin-window-content rounded-concentric overflow-clip dir-auto"
    );
    [
        val("class", class),
        val("events", events),
        flag("focusable"),
    ]
}

/// The props of what fills a sheet, and gets these events
pub fn sheet(events: &str) -> [Prop; 3] {
    [
        val("class", SHEET),
        val("events", events),
        flag("focusable"),
    ]
}

/// What is in a sheet or dialog that apps draw themselves: the heading, the text, and the buttons at the end. Nothing in it says
/// how long lines are if they go from top to bottom, so that is decided here.
pub const SHEET: &str = "w-full h-full flex-col gap-3 p-dialog skin-window-content skin-dialog rounded-concentric overflow-clip \
                         dir-auto flow-auto vertical-ui:h-[380px] vertical-ui:max-h-full";

/// The heading of a sheet. If the theme has windows instead, their title says it already, and this isn't there.
pub const SHEET_TITLE: &str =
    "text-base font-semibold text-fg truncate w-full shrink-0 skin-sheet-title";

/// The row of buttons at the end of a sheet, which the `dialog` of the controls daemon draws. Others use `dialog::Actions`.
pub const BUTTONS: &str = "w-full shrink-0 flex-row items-center justify-end gap-buttons";

/// A sheet that is as high as what is in it, so nobody has to know how high that is. See “Windows as high as their
/// content” in `services/windows/WINDOWS.md`. If there isn't enough space, the middle scrolls, and the heading and the buttons stay.
#[derive(Debug, Clone, Copy)]
pub struct Sheet<'a> {
    /// The window. What this draws has it at the start of its IDs, such as `{id}-body` and `{id}-title`.
    pub id: &'a str,
    pub title: &'a str,
    /// The `app-id`, if it needs one
    pub app: &'a str,
    pub parent: &'a str,
    pub width: u32,
    /// If a phone isn't wide enough, all of it is drawn smaller there, instead of being laid out again.
    pub is_fixed: bool,
    /// No other program may press anything in it.
    pub only_people: bool,
}

impl<'a> Sheet<'a> {
    /// A sheet `sheet` of the window `w`
    pub fn new(app: &'a str, title: &'a str, width: u32) -> Self {
        Self {
            id: "sheet",
            title,
            app,
            parent: "w",
            width,
            is_fixed: false,
            only_people: false,
        }
    }

    /// Only the window, with a view `{id}-body` that fills it. One part in that has to scroll, such as `middle`.
    pub fn window<I>(&self, page: &mut Page<I>, inside: impl FnOnce(&mut Page<I>)) {
        let mut window = vec![val("title", self.title)];
        window.extend((!self.app.is_empty()).then(|| val("app-id", self.app)));
        window.extend([
            val("parent", self.parent),
            val("width", self.width.to_string()),
        ]);
        flag_if(&mut window, "fixed", self.is_fixed);
        window.extend(["fit-height", "sheet", "modal"].map(flag));
        let mut body = sheet("keydown").to_vec();
        flag_if(&mut body, "only-people", self.only_people);
        page.put_with("app-window", self.id, &window, |page| {
            page.put_with("view", &format!("{}-body", self.id), &body, inside);
        });
    }

    /// All of it: the title, what scrolls, and the buttons, in the `dialog` `{id}-dialog`.
    pub fn draw<I>(
        &self,
        page: &mut Page<I>,
        content: impl FnOnce(&mut Page<I>),
        actions: Actions,
    ) {
        let id = format!("{}-dialog", self.id);
        self.window(page, |page| {
            Dialog::new(&id, self.title, actions).draw(page, content);
        });
    }
}

use crate::dialog::{Actions, Dialog};
use crate::out::{SharedOut, flag, val};
use crate::props::get;

/// The props that objects had when they were patched last, to only send what is different
#[derive(Debug, Default)]
pub struct Sent(HashMap<String, Vec<Prop>>);

impl Sent {
    pub fn patch<I>(&mut self, kind: &str, id: &str, props: &[Prop], page: &mut Page<I>) {
        if self.0.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.0.insert(id.to_owned(), props.to_vec());
        }
    }
}

/// What is at the end of a block
pub(crate) const END: &[u8] = b"\n}";

/// `icons` is whatever a program needs besides to draw something.
#[derive(Default)]
pub struct Page<I = ()> {
    pub commands: Vec<u8>,
    pub icons: I,
    /// Where the commands after the bar of a sidebar on a phone begin, see [`crate::split::phone_bar`]
    pub(crate) below_bar: Option<usize>,
    /// The types and IDs of everything that was put here
    made: Vec<(String, String)>,
    places: Places,
}

/// Where everything was put, only while testing
#[derive(Debug, Clone, Default, PartialEq)]
struct Places {
    /// What the next one goes into, and all around that
    around: Vec<String>,
    /// The last object, which gets what is in the block after it
    last: String,
    /// The type and ID of each, and what it is in
    all: Vec<(String, String, String)>,
}

impl Places {
    fn put(&mut self, kind: &str, id: &str) {
        self.patch(id);
        if cfg!(debug_assertions) {
            let around = self.around.last().cloned().unwrap_or_default();
            self.all.push((kind.to_owned(), id.to_owned(), around));
        }
    }

    fn patch(&mut self, id: &str) {
        if cfg!(debug_assertions) {
            id.clone_into(&mut self.last);
        }
    }

    /// Those of something that was drawn before, and is put into `place`.
    fn add(&mut self, other: &Places, place: &str) {
        for (kind, id, around) in &other.all {
            let around = if around.is_empty() { place } else { around };
            self.all.push((kind.clone(), id.clone(), around.to_owned()));
        }
    }

    /// An object is only in one place. If two have the same ID, such as a button in the toolbar and one on the page, it moves
    /// from one to the other, and nobody knows why it is gone. If it has another type there, it replaces the first one.
    fn check(&self) {
        let mut seen = std::collections::HashMap::new();
        for (kind, id, around) in &self.all {
            if kind == "state" {
                continue;
            }
            if let Some((other, before)) = seen.insert(id, (kind, around)) {
                assert_eq!(before, around, "{kind} {id} is in two places");
                assert_eq!(other, kind, "{id} has two types");
            }
        }
    }
}

impl<I> Page<I> {
    /// What is in another one comes next. Objects that are in both move on purpose, from where the first one has put them.
    pub fn then(&mut self, next: Page) {
        self.commands.extend(next.commands);
        self.made.extend(next.made);
    }

    pub fn new(icons: I) -> Self {
        Self {
            commands: Vec::new(),
            icons,
            below_bar: None,
            made: Vec::new(),
            places: Places::default(),
        }
    }

    pub fn send(self, out: &SharedOut) {
        if cfg!(debug_assertions) {
            self.places.check();
        }
        if !self.commands.is_empty() {
            out.lock().send(&self.commands);
        }
    }

    /// Writing to memory doesn't fail.
    pub fn write(&mut self, f: impl FnOnce(&mut Emitter<&mut Vec<u8>>) -> std::io::Result<()>) {
        f(&mut Emitter::new(&mut self.commands)).expect("there is memory");
    }

    pub(crate) fn inside(&mut self, f: impl FnOnce(&mut Self)) {
        self.commands.extend(b" {");
        self.places.around.push(self.places.last.clone());
        f(self);
        self.places.last = self.places.around.pop().unwrap_or_default();
        self.commands.extend(END);
    }

    pub fn put(&mut self, kind: &str, id: &str, props: &[Prop]) {
        self.made.push((kind.to_owned(), id.to_owned()));
        self.places.put(kind, id);
        self.write(|em| em.upsert(kind, id, props));
    }

    pub fn put_with(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        children: impl FnOnce(&mut Self),
    ) {
        self.put(kind, id, props);
        self.inside(children);
    }

    /// What belongs into a slot of the object that this is in
    pub fn slot(&mut self, name: &str, children: impl FnOnce(&mut Self)) {
        self.commands.extend(format!("\n::{name}").bytes());
        self.places.last = self.places.around.last().cloned().unwrap_or_default();
        self.inside(children);
    }

    pub fn patch(&mut self, kind: &str, id: &str, props: &[Prop]) {
        self.places.patch(id);
        self.write(|em| em.patch(kind, id, props));
    }

    pub fn patch_with(&mut self, kind: &str, id: &str, children: impl FnOnce(&mut Self)) {
        self.patch(kind, id, &[]);
        self.inside(children);
    }

    /// A window gets the size that `!configure` says, if it says one.
    pub fn resize(&mut self, window: &str, configure: &[Prop]) {
        if let (Some(width), Some(height)) = (get(configure, "width"), get(configure, "height")) {
            let size = [val("width", width), val("height", height)];
            self.patch("app-window", window, &size);
        }
    }

    /// Make a window fill the screen, or no longer if `is_full`.
    pub fn toggle_full(&mut self, window: &str, is_full: bool) {
        let message = match is_full {
            true => "unfullscreen",
            false => "fullscreen",
        };
        self.message(message, window, &[]);
    }

    pub fn remove(&mut self, kind: &str, id: &str) {
        self.places
            .all
            .retain(|(k, i, _)| (&**k, &**i) != (kind, id));
        self.write(|em| em.destroy(kind, id));
    }

    pub fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        self.write(|em| em.message(kind, target, props));
    }

    /// Give the focus to something, for a seat if there is one.
    pub fn focus(&mut self, id: &str, seat: &str) {
        let seat = (!seat.is_empty()).then(|| val("seat", seat));
        self.message("focus", id, seat.as_slice());
    }

    pub fn view(&mut self, id: &str, class: &str, children: impl FnOnce(&mut Self)) {
        self.put_with("view", id, &[val("class", class)], children);
    }

    /// A view that scrolls up and down, with the scroll bars that people have. `outside` says where it
    /// is, how large and what is around it, `inside` how the view `id` lays out what is in it. The
    /// `scroll-view` is `{id}-scroll`. It has to be as high as `outside` says, or as its content.
    pub fn scroll(
        &mut self,
        id: &str,
        outside: &str,
        inside: &str,
        children: impl FnOnce(&mut Self),
    ) {
        // Nobody asks where it is, so it doesn't have to tell.
        let props = [val("class", outside), val("events", "none")];
        self.put_with("scroll-view", &format!("{id}-scroll"), &props, |page| {
            page.view(id, &scrolled(inside), children);
        });
    }

    /// The same for the part that scrolls in a window with `fit-height`. It is as high as there is space, so `outside`
    /// needs `flex-1`.
    pub fn scroll_fit(
        &mut self,
        id: &str,
        outside: &str,
        inside: &str,
        children: impl FnOnce(&mut Self),
    ) {
        let props = [val("class", outside), val("events", "none"), flag("fits")];
        self.put_with("scroll-view", &format!("{id}-scroll"), &props, |page| {
            page.view(id, &scrolled(inside), children);
        });
    }

    /// What scrolls in a sheet, between the heading and the buttons, if there isn't enough space for all of it. It goes over
    /// the padding of the sheet, so that its bar is at the edge, and what has the focus isn't cut off.
    pub fn middle(&mut self, id: &str, children: impl FnOnce(&mut Self)) {
        let outside = "flex-1 min-h-0 -mx-dialog -my-1";
        self.scroll_fit(id, outside, "flex-col gap-3 px-dialog py-1", children);
    }

    /// Give other classes to what `scroll` has made.
    pub fn patch_scroll(&mut self, id: &str, outside: &str, inside: &str) {
        let props = [val("class", outside)];
        self.patch("scroll-view", &format!("{id}-scroll"), &props);
        self.patch("view", id, &[val("class", scrolled(inside))]);
    }

    /// The sign for whether something with more in it is open, such as a folder in a tree. Themes have their own.
    pub fn row_sign(&mut self, id: &str, is_open: bool) {
        let open = if is_open { " skin-row-sign-open" } else { "" };
        let class = format!("relative shrink-0 pointer-events-none skin-row-sign{open}");
        self.view(id, &class, |page| {
            // Some themes have a box with a minus, or with a plus while it is closed.
            let mut line = |name: &str| {
                let middle = "absolute inset-0 flex-row items-center justify-center";
                page.view(&format!("{id}-{name}"), middle, |page| {
                    let class = format!("skin-row-sign-{name}");
                    page.view(&format!("{id}-{name}-line"), &class, |_| ());
                });
            };
            line("minus");
            if !is_open {
                line("plus");
            }
        });
    }

    /// The same as something to press at the start of a row, or as much space if there is nothing to open
    pub fn row_button(&mut self, id: &str, is_open: Option<bool>) {
        let class = "w-4 h-5 phone:w-8 phone:h-10 shrink-0 flex-row items-center justify-center";
        match is_open {
            Some(is_open) => self.press(id, class, |page| {
                page.row_sign(&format!("{id}-sign"), is_open);
            }),
            None => self.view(id, class, |_| ()),
        }
    }

    /// An icon that others say, which is names for an `icon`, or a picture such as `$img(…)`
    pub fn any_icon(&mut self, id: &str, icon: &str, size: f64, class: &str) {
        if icon.starts_with('$') {
            let class = format!("w-[{size}px] h-[{size}px] shrink-0 {class}");
            let props = [val("class", class), val("background-image", icon)];
            return self.put("view", id, &props);
        }
        let size = size.round().to_string();
        let mut props = vec![val("name", icon), val("size", size)];
        props.extend((!class.is_empty()).then(|| val("class", class)));
        self.put("icon", id, &props);
    }

    /// Something that does something if it is pressed.
    pub fn press(&mut self, id: &str, class: &str, children: impl FnOnce(&mut Self)) {
        let props = [
            val("class", class),
            val("events", "pointerdown"),
            val("cursor", "pointer"),
        ];
        self.put_with("view", id, &props, children);
    }

    pub fn text(&mut self, id: &str, content: &str, class: &str) {
        // Names can have anything in them.
        let content: String = content
            .chars()
            .map(|c| if c.is_control() { '\u{fffd}' } else { c })
            .collect();
        self.put("text", id, &[val("content", content), val("class", class)]);
    }

    /// Like [`Self::text`], for what takes a moment, such as “Loading…”, with a spinner in front of it. If all there is
    /// to see is that, it is an [`Empty::busy`](crate::empty::Empty::busy).
    pub fn busy(&mut self, id: &str, content: &str, class: &str) {
        // The view takes the place that the text would have.
        let is_look = |c: &&str| {
            ["text-", "font-", "truncate"]
                .iter()
                .any(|s| c.starts_with(s))
        };
        let (look, place): (Vec<_>, Vec<_>) = class.split_whitespace().partition(is_look);
        let middle = match look.contains(&"text-center") {
            true => "justify-center",
            false => "",
        };
        let place = format!("flex-row items-center gap-1.5 {middle} {}", place.join(" "));
        self.view(id, place.trim_end(), |page| {
            let small = [val("size", "sm"), val("class", "shrink-0")];
            page.put("spinner", &format!("{id}-spinner"), &small);
            let class = format!("min-w-0 {}", look.join(" "));
            page.text(&format!("{id}-text"), content, &class);
        });
    }
}

/// At least as high as what one sees of it, so that things can be in the middle.
fn scrolled(class: &str) -> String {
    format!("w-full min-h-full self-start shrink-0 {class}")
}

/// For flags that depend on something.
pub fn flag_if(props: &mut Vec<Prop>, name: &str, is_set: bool) {
    if is_set {
        props.push(flag(name));
    }
}

/// Without the end, if it is too long.
pub fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_owned();
    }
    let start: String = text.chars().take(most - 1).collect();
    format!("{}…", start.trim_end())
}

/// Without the middle, if it is too long. The end often says more than what comes before.
pub fn shorten(name: &str, most: usize) -> String {
    let count = name.chars().count();
    if count <= most {
        return name.to_owned();
    }
    let end = most / 3;
    let start: String = name.chars().take(most - end - 1).collect();
    let end: String = name.chars().skip(count - end).collect();
    format!("{}…{end}", start.trim_end())
}

/// Objects of which some change from time to time. Only those are sent then.
#[derive(Default)]
pub struct Parts(Vec<Part>);

/// An object, with everything in it
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    kind: &'static str,
    id: String,
    commands: Vec<u8>,
    made: Vec<(String, String)>,
    places: Places,
}

impl Part {
    /// An object of a type, drawn by `f`, with everything in it.
    pub fn new(kind: &'static str, id: impl Into<String>, f: impl FnOnce(&str, &mut Page)) -> Self {
        let id = id.into();
        let mut page = Page::new(());
        f(&id, &mut page);
        Self {
            kind,
            id,
            commands: page.commands,
            made: page.made,
            places: page.places,
        }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    /// What something is waiting for, or how that went: [`Page::busy`] or [`Page::text`].
    pub fn note(id: impl Into<String>, content: &str, class: &str, is_busy: bool) -> Self {
        match is_busy {
            true => Self::new("view", id, |id, page| page.busy(id, content, class)),
            false => Self::new("text", id, |id, page| page.text(id, content, class)),
        }
    }

    /// Put it into another one.
    pub fn draw(self, page: &mut Page) {
        page.commands.extend(self.commands);
        page.made.extend(self.made);
        let place = page.places.around.last().cloned().unwrap_or_default();
        page.places.add(&self.places, &place);
    }
}

impl Parts {
    /// Have exactly these in the view `place`, which others may be in, too.
    pub fn update<I>(&mut self, place: &str, new: Vec<Part>, page: &mut Page<I>) {
        self.update_in("view", place, new, page);
    }

    /// The same for something else than a view.
    pub fn update_in<I>(&mut self, kind: &str, place: &str, new: Vec<Part>, page: &mut Page<I>) {
        if self.0 == new {
            return;
        }
        self.remove_old(&new, page);
        page.patch_with(kind, place, |page| {
            for part in &new {
                // All are mentioned, for the order.
                match self.0.contains(part) {
                    true => page.patch(part.kind, &part.id, &[]),
                    false => {
                        page.commands.extend(&part.commands);
                        page.places.add(&part.places, place);
                    }
                }
            }
        });
        self.0 = new;
    }

    /// Have exactly these at the top level.
    pub fn update_top<I>(&mut self, new: Vec<Part>, page: &mut Page<I>) {
        self.remove_old(&new, page);
        for part in new.iter().filter(|p| !self.0.contains(p)) {
            page.commands.extend(&part.commands);
            page.places.add(&part.places, "");
        }
        self.0 = new;
    }

    fn remove_old<I>(&self, new: &[Part], page: &mut Page<I>) {
        for old in &self.0 {
            let Some(new) = new.iter().find(|p| (p.kind, &p.id) == (old.kind, &old.id)) else {
                page.remove(old.kind, &old.id);
                continue;
            };
            // Those that are in others came after them.
            for (kind, id) in old.made.iter().rev().filter(|m| !new.made.contains(m)) {
                page.remove(kind, id);
            }
        }
    }

    pub fn has(&self, id: &str) -> bool {
        self.0.iter().any(|p| p.id == id)
    }

    /// Where they were is gone.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_scrolls_has_a_view_in_it() {
        let mut page = Page::new(());
        page.scroll("a", "flex-1 min-h-0", "flex-col", |page| {
            page.view("b", "x", |_| ());
        });
        assert_eq!(
            String::from_utf8(page.commands)
                .unwrap()
                .replace('\n', " ")
                .trim(),
            "+scroll-view a-scroll class=\"flex-1 min-h-0\" events=none { \
             +view a class=\"w-full min-h-full self-start shrink-0 flex-col\" { \
             +view b class=x { } } }"
        );
    }

    #[test]
    fn sheets_have_no_height() {
        let sheet = Sheet {
            only_people: true,
            ..Sheet::new("org.byo.Notes", "Export", 400)
        };
        let mut page = Page::new(());
        let actions = Actions::new().cancel("sheet-no", "Cancel");
        sheet.draw(&mut page, |page| page.text("a", "b", "c"), actions);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("width=400 fit-height sheet modal"), "{out}");
        assert!(out.contains("+view sheet-body ") && out.contains("only-people"));
        assert!(!out.contains(" height="), "{out}");
        assert!(out.contains("+dialog sheet-dialog title=Export"), "{out}");

        // The same in parts
        let text = |id: &str| Part::new("text", id, |id, page| page.text(id, "b", "c"));
        let dialog = Dialog::new("d", "Export", Actions::default());
        let mut parts = Parts::default();
        let mut page: Page = Page::new(());
        let all = vec![dialog.part(vec![text("a"), text("b")])];
        parts.update("sheet-body", all, &mut page);
        let mut page: Page = Page::new(());
        parts.update("sheet-body", vec![dialog.part(vec![text("b")])], &mut page);
        let out = String::from_utf8(page.commands).unwrap();
        assert!(out.contains("-text a"), "{out}");
        assert!(out.contains("+dialog d "), "{out}");
    }

    #[test]
    #[should_panic(expected = "button do-add is in two places")]
    fn a_button_is_only_in_one_place() {
        let button = || Part::new("button", "do-add", |id, page| page.put("button", id, &[]));
        let mut page: Page = Page::new(());
        Parts::default().update("bar", vec![button()], &mut page);
        // Drawn again in the same place
        Parts::default().update("bar", vec![button()], &mut page);
        page.places.check();
        page.patch_with("view", "page", |page| button().draw(page));
        page.places.check();
    }

    #[test]
    #[should_panic(expected = "level has two types")]
    fn an_id_is_only_for_one_thing() {
        let mut page: Page = Page::new(());
        page.put("form-group", "level", &[]);
        page.put("select", "level", &[]);
        page.places.check();
    }

    #[test]
    fn only_what_changes_is_sent() {
        let part =
            |id: &str, class: &str| Part::new("view", id, |id, page| page.view(id, class, |_| ()));
        let mut parts = Parts::default();
        let mut update = |new| {
            let mut page = Page::new(());
            parts.update("all", new, &mut page);
            String::from_utf8(page.commands).unwrap().replace('\n', " ")
        };
        let out = update(vec![part("a", "x"), part("b", "x")]);
        assert_eq!(
            out.trim(),
            "@view all { +view a class=x { } +view b class=x { } }"
        );
        assert_eq!(update(vec![part("a", "x"), part("b", "x")]), "");
        let out = update(vec![part("c", "x"), part("b", "y")]);
        assert_eq!(
            out.trim(),
            "-view a @view all { +view c class=x { } +view b class=y { } }"
        );
        let out = update(vec![part("b", "y"), part("c", "x")]);
        assert_eq!(out.trim(), "@view all { @view b @view c }");
        let part = |ids: &[&str]| {
            let draw = |id: &str, page: &mut Page| {
                page.view(id, "", |p| ids.iter().for_each(|i| p.text(i, "t", "")));
            };
            Part::new("view", "a", draw)
        };
        update(vec![part(&["x", "y"])]);
        assert!(update(vec![part(&["y", "z"])]).starts_with(" -text x"));
    }
}
