//! Commands that are being written, as a program would write a page.

use byo::Prop;
use byo::emitter::Emitter;

use crate::out::{SharedOut, flag, val};

/// `icons` is whatever a program needs besides to draw something.
#[derive(Default)]
pub struct Page<I = ()> {
    pub commands: Vec<u8>,
    pub icons: I,
}

impl<I> Page<I> {
    pub fn new(icons: I) -> Self {
        let commands = Vec::new();
        Self { commands, icons }
    }

    pub fn send(self, out: &SharedOut) {
        if !self.commands.is_empty() {
            out.lock().send(&self.commands);
        }
    }

    /// Writing to memory doesn't fail.
    pub fn write(&mut self, f: impl FnOnce(&mut Emitter<&mut Vec<u8>>) -> std::io::Result<()>) {
        f(&mut Emitter::new(&mut self.commands)).expect("there is memory");
    }

    fn inside(&mut self, f: impl FnOnce(&mut Self)) {
        self.commands.extend(b" {");
        f(self);
        self.commands.extend(b"\n}");
    }

    pub fn put(&mut self, kind: &str, id: &str, props: &[Prop]) {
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

    pub fn patch(&mut self, kind: &str, id: &str, props: &[Prop]) {
        self.write(|em| em.patch(kind, id, props));
    }

    pub fn patch_with(&mut self, kind: &str, id: &str, children: impl FnOnce(&mut Self)) {
        self.patch(kind, id, &[]);
        self.inside(children);
    }

    pub fn remove(&mut self, kind: &str, id: &str) {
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
}

/// For flags that depend on something.
pub fn flag_if(props: &mut Vec<Prop>, name: &str, is_set: bool) {
    if is_set {
        props.push(flag(name));
    }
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
