//! What everything in this program shares, and how what someone asks for is drawn.

use std::any::Any;
use std::collections::HashMap;
use std::sync::mpsc::Sender;

use byo::{Command, Prop};
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::number;

use crate::saved::Saved;

pub enum Input {
    Commands(Vec<Command>),
    /// What a thread has done for the item with this number
    Done(u64, Box<dyn Any + Send>),
    End,
}

/// What to say about an event
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Answer {
    No,
    Yes,
    /// The pointer belongs to it until its button is released.
    Capture,
}

/// Something that an app has made. Its parts are called `p`, its number, a dash and a name.
pub trait Item {
    /// What it looks like. It is also asked if the props are others.
    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8>;

    /// That is on its way now.
    fn sent(&mut self, _: &mut Cx) {}

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer;

    /// Someone has answered what [`Cx::ask`] has asked.
    fn answered(&mut self, _tag: &str, _props: &[Prop], _: &mut Cx) {}

    /// Whether colors of the screen can be picked has changed.
    fn eyedropper(&mut self, _: &mut Cx) {}

    /// A message to the object itself
    fn message(&mut self, _kind: &str, _props: &[Prop], _: &mut Cx) {}

    /// A request to the object itself. It has to be answered, now or later.
    fn request(&mut self, kind: &str, seq: u64, _props: &[Prop], cx: &mut Cx) {
        cx.respond(kind, seq, &[val("error", "unhandled")]);
    }

    /// What a thread of [`Cx::work`] has said
    fn done(&mut self, _: Box<dyn Any + Send>, _: &mut Cx) {}

    /// The colors that people have saved are others now.
    fn colors_changed(&mut self, _: &mut Cx) {}

    /// Whether it can go. Only something that no app has made ends by itself.
    fn is_over(&self) -> bool {
        false
    }

    /// The object is gone, with all that is in it. What was made elsewhere isn't.
    fn end(&mut self, cx: &mut Cx);
}

/// Makes something with the number that it gets
pub type Begin = Box<dyn FnOnce(u64) -> Box<dyn Item>>;

pub struct Cx {
    pub out: SharedOut,
    pub saved: Saved,
    pub screen: (f64, f64),
    /// Who can say which color is somewhere on the screen
    pub eyedropper: Option<String>,
    /// What goes on after the object that began it is gone. It gets a number of its own.
    pub begun: Vec<Begin>,
    /// What was kept for objects before a crash
    pub restored: HashMap<String, Vec<Prop>>,
    /// Everyone has to hear about that.
    pub have_colors_changed: bool,
    requests: u64,
    asked: HashMap<u64, (u64, &'static str)>,
    sequences: HashMap<String, u64>,
    sender: Sender<Input>,
}

impl Cx {
    pub fn new(out: SharedOut, saved: Saved, sender: Sender<Input>) -> Self {
        Self {
            out,
            saved,
            screen: (1280.0, 800.0),
            eyedropper: None,
            begun: Vec::new(),
            restored: HashMap::new(),
            have_colors_changed: false,
            requests: 0,
            asked: HashMap::new(),
            sequences: HashMap::new(),
            sender,
        }
    }

    pub fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    /// Tell the app something about its object.
    pub fn emit(&mut self, kind: &str, object: &str, props: &[Prop]) {
        let next = self.sequences.entry(kind.to_owned()).or_default();
        let seq = *next;
        *next += 1;
        self.out.batch(|em| em.event(kind, seq, object, props));
    }

    /// The item with this number gets the answer, with the tag.
    pub fn ask(
        &mut self,
        kind: &str,
        target: &str,
        props: &[Prop],
        (number, tag): (u64, &'static str),
    ) {
        self.requests += 1;
        let seq = self.requests;
        self.asked.insert(seq, (number, tag));
        self.out.batch(|em| em.request(kind, seq, target, props));
    }

    pub fn asked(&mut self, seq: u64) -> Option<(u64, &'static str)> {
        self.asked.remove(&seq)
    }

    pub fn respond(&self, kind: &str, seq: u64, props: &[Prop]) {
        self.out.batch(|em| em.response(kind, seq, props));
    }

    /// Do something in a thread, and give what it returns to the item. It can say something before that, too.
    pub fn work<T: Any + Send>(
        &self,
        number: u64,
        f: impl FnOnce(&dyn Fn(Box<dyn Any + Send>)) -> T + Send + 'static,
    ) {
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            // Nobody listens any more if everything ends.
            let tell = |said| drop(sender.send(Input::Done(number, said)));
            let done = f(&tell);
            tell(Box::new(done));
        });
    }

    /// People have other colors now, in all windows.
    pub fn save_colors(&mut self) {
        self.saved.store();
        self.have_colors_changed = true;
    }
}

/// An object with parts, of which only those are sent that have changed.
pub struct Frame {
    kind: &'static str,
    id: String,
    props: Vec<Prop>,
    parts: Parts,
}

impl Frame {
    pub fn new(kind: &'static str, id: String) -> Self {
        Self {
            kind,
            id,
            props: Vec::new(),
            parts: Parts::default(),
        }
    }

    /// All of it, for those who haven't seen anything of it
    pub fn whole(&mut self, props: Vec<Prop>, parts: Vec<Part>) -> Vec<u8> {
        self.parts.clear();
        // Remember what was sent.
        self.parts
            .update_in(self.kind, &self.id, parts.clone(), &mut Page::new(()));
        let mut page = Page::new(());
        page.put_with(self.kind, &self.id, &props, |page| {
            parts.into_iter().for_each(|part| part.draw(page));
        });
        self.props = props;
        page.commands
    }

    pub fn update(&mut self, props: Vec<Prop>, parts: Vec<Part>, page: &mut Page) {
        if props != self.props {
            page.put(self.kind, &self.id, &props);
            self.props = props;
        }
        self.parts.update_in(self.kind, &self.id, parts, page);
    }
}

/// How high a window should be, as `!configure` says. A sheet has only so much space below the bar of its window.
pub fn height(props: &[Prop]) -> Option<f64> {
    let height = number(props, "height");
    let most = number(props, "max-height").filter(|m| *m > 0.0);
    height.map(|h| most.map_or(h, |m| h.min(m))).or(most)
}

/// The pictures of an item, by names that say what is on them. Those that weren't used the last time it was drawn go.
#[derive(Default)]
pub struct Pictures {
    all: HashMap<String, (Image, bool)>,
}

impl Pictures {
    /// Before drawing
    pub fn begin(&mut self) {
        self.all.values_mut().for_each(|(_, used)| *used = false);
    }

    /// The prop for the background of a view
    pub fn get(&mut self, out: &SharedOut, name: &str, make: impl FnOnce() -> Picture) -> Prop {
        if !self.all.contains_key(name) {
            let image = out.lock().upload(&make());
            self.all.insert(name.to_owned(), (image, true));
        }
        let entry = self.all.get_mut(name).expect("it was put there");
        entry.1 = true;
        entry.0.prop("background-image")
    }

    /// Once what was drawn is sent
    pub fn end(&mut self, out: &SharedOut) {
        let old = self.all.iter().filter(|(_, (_, used))| !used);
        let old: Vec<String> = old.map(|(name, _)| name.clone()).collect();
        for name in old {
            if let Some((image, _)) = self.all.remove(&name) {
                out.lock().forget(image);
            }
        }
    }

    pub fn clear(&mut self, out: &SharedOut) {
        self.begin();
        self.end(out);
    }
}
