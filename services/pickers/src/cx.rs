//! What everything in this program shares, and how what someone asks for is drawn.

use std::any::Any;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::Sender;

use byo::screens::Screens;
use byo::{Command, Prop};
use byo_cameras::source::{self, Backend};
use byo_kit::icons::Picture;
use byo_kit::native::Native;
use byo_kit::out::{Image, SharedOut, val};
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::number;

use crate::panel::Panel;
use crate::platform::{self, PlatformPanel};
use crate::saved::Saved;
use crate::tone::Tone;
use crate::windows::Windows;

pub enum Input {
    Commands(Vec<Command>),
    /// What a thread has done for the item with this number
    Done(u64, Box<dyn Any + Send>),
    /// A camera may have come or gone.
    Cameras,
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

/// What the app should hear about
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told {
    Nothing,
    /// The color is another one, but may still change.
    Input,
    Change,
}

/// Someone has chosen a color in something. Others with the same group follow.
#[derive(Debug, Clone)]
pub struct Step {
    pub from: u64,
    pub group: String,
    pub tone: Tone,
    pub told: Told,
    /// The item that the panel belongs to, if it was chosen there. That tells the app.
    pub owner: Option<u64>,
}

/// What the panel of an app is about now. Each app has one, however many colors it has.
#[derive(Debug, Clone, PartialEq)]
pub struct Owner {
    /// The number of the item
    pub number: u64,
    pub object: String,
    pub group: String,
    pub title: String,
    pub has_alpha: bool,
    /// The window that the panel stays in front of
    pub window: Option<String>,
    /// A `color-dialog` is over if something else gets the panel.
    pub is_dialog: bool,
}

impl Owner {
    pub fn client(&self) -> &str {
        self.object.split_once(':').map_or("", |(client, _)| client)
    }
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

    /// People read another language now, or write numbers in another way.
    fn language_changed(&mut self, _: &mut Cx) {}

    /// What a thread of [`Cx::work`] has said
    fn done(&mut self, _: Box<dyn Any + Send>, _: &mut Cx) {}

    /// Other devices have other printers now.
    fn printers_changed(&mut self, _: &mut Cx) {}

    /// A message to one of its parts
    fn part_message(&mut self, _kind: &str, _part: &str, _props: &[Prop], _: &mut Cx) {}

    /// A camera may have come or gone.
    fn cameras_changed(&mut self, _: &mut Cx) {}

    /// Someone may have turned the device.
    fn screens_changed(&mut self, _: &mut Cx) {}

    /// The colors that people have saved are others now.
    fn colors_changed(&mut self, _: &mut Cx) {}

    /// Something with the same group may have another color.
    fn follow(&mut self, _: &Step, _: &mut Cx) {}

    /// Those that show the same color have the same one.
    fn group(&self) -> Option<&str> {
        None
    }

    /// The panel belongs to something else now, see [`Cx::panels`].
    fn owner_changed(&mut self, _: &mut Cx) {}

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
    /// What was chosen, for others in the same group
    pub steps: Vec<Step>,
    /// The color of each group, for what joins it
    pub groups: HashMap<String, Tone>,
    /// What the panel of each app belongs to. If there is nothing, it closes.
    pub panels: HashMap<String, Owner>,
    pub have_new_owners: bool,
    /// The apps that have one, also if it is about to close
    pub have_panels: HashSet<String>,
    pub windows: Windows,
    /// What the platform has itself
    pub native: Native,
    /// Printers of other devices, by the object that `byo-together` has made: their name, with that of the device
    pub shared_printers: BTreeMap<String, String>,
    /// Where pictures of cameras come from
    pub cameras: Arc<Vec<Box<dyn Backend>>>,
    pub screens: Screens,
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
            steps: Vec::new(),
            groups: HashMap::new(),
            panels: HashMap::new(),
            have_new_owners: false,
            have_panels: HashSet::new(),
            windows: Windows::default(),
            native: Native::default(),
            shared_printers: BTreeMap::new(),
            cameras: Arc::new(source::all()),
            screens: Screens::default(),
            requests: 0,
            asked: HashMap::new(),
            sequences: HashMap::new(),
            sender,
        }
    }

    pub fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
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

    /// For a thread that says something from time to time. The item gets it.
    pub fn teller<T: Any + Send>(&self, number: u64) -> impl Fn(T) + Send + 'static + use<T> {
        let sender = self.sender.clone();
        move |said| drop(sender.send(Input::Done(number, Box::new(said))))
    }

    /// Something gets the panel of its app, which comes up if it isn't there yet.
    pub fn own(&mut self, owner: Owner) {
        let client = owner.client().to_owned();
        let (number, has_alpha) = (owner.number, owner.has_alpha);
        let old = self.panels.insert(client.clone(), owner);
        if let Some(old) = old.filter(|o| o.is_dialog && o.number != number) {
            self.emit("close", &old.object, &[]);
        }
        if self.have_panels.insert(client.clone()) {
            let is_native = platform::has(&self.native, has_alpha);
            let begin = move |number| -> Box<dyn Item> {
                match is_native {
                    true => Box::new(PlatformPanel::new(number, client)),
                    false => Box::new(Panel::new(number, client)),
                }
            };
            self.begun.push(Box::new(begin));
        }
        self.have_new_owners = true;
    }

    pub fn owns(&self, number: u64) -> bool {
        self.panels.values().any(|o| o.number == number)
    }

    /// It doesn't need the panel any more, so that closes.
    pub fn disown(&mut self, number: u64) {
        if self.owns(number) {
            self.panels.retain(|_, o| o.number != number);
            self.have_new_owners = true;
        }
    }

    /// A window of an app is gone, and so is the panel that was in front of it.
    pub fn window_closed(&mut self, window: &str) {
        let is_about_it = |o: &&Owner| o.window.as_deref() == Some(window);
        let owners: Vec<Owner> = self.panels.values().filter(is_about_it).cloned().collect();
        owners.iter().for_each(|owner| self.dismiss(owner));
    }

    /// The panel is closed, but not by the app.
    pub fn dismiss(&mut self, owner: &Owner) {
        self.disown(owner.number);
        if owner.is_dialog {
            self.emit("close", &owner.object, &[]);
        }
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
