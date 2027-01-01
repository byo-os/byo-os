//! Choosing colors and pictures, drawing on pictures and documents, printing, and reading codes, for all apps. See `PICKERS.md`.

mod annotate;
mod chooser;
mod color;
mod colors;
mod crayons;
mod crop;
mod cx;
mod images;
mod impose;
mod ink;
mod letters;
mod link;
mod marks;
mod paint;
mod palettes;
mod panel;
mod paper;
mod pdf;
mod piece;
mod pieces;
mod pixels;
mod platform;
mod print;
mod printers;
mod saved;
mod scan;
mod sheets;
mod stamps;
mod tone;
mod windows;

use std::collections::HashMap;
use std::sync::mpsc::{self, Sender};

use byo::pipes::Io;
use byo::protocol::RequestKind;
use byo::{Command, Prop};
use byo_kit::native;
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::annotate::Annotate;
use crate::colors::{Dialog, Modal, Picker, Well};
use crate::cx::{Answer, Cx, Input, Item};
use crate::images::ImagePicker;
use crate::piece::Piece;
use crate::print::Print;
use crate::saved::Saved;
use crate::scan::Scanner;

const TYPES: [&str; 12] = [
    "color-well",
    "color-picker",
    "color-dialog",
    "color-slider",
    "color-wheel",
    "color-spectrum",
    "color-crayons",
    "color-swatches",
    "image-picker",
    "annotation-view",
    "print-dialog",
    "code-scanner",
];

/// Messages and requests that these take, besides what everyone gets
const HANDLED: [&str; 10] = [
    "color-well?focus",
    "color-well?open",
    "color-slider?focus",
    "color-wheel?focus",
    "color-spectrum?focus",
    "color-crayons?focus",
    "color-swatches?focus",
    "annotation-view?focus",
    "annotation-view?do",
    "annotation-view?save",
];

/// Files that people may want to choose, for a file dialog
fn pictures() -> String {
    format!(
        "{}:*.png *.jpg *.jpeg *.webp *.gif *.bmp *.tif *.tiff *.svg *.heic *.heif **.avif;{}:*",
        tr!("Images"),
        tr!("All files")
    )
}

/// The same for a view of files
const PATTERNS: &str =
    "*.png *.jpg *.jpeg *.webp *.gif *.bmp *.tif *.tiff *.svg *.heic *.heif *.avif";

/// An ID that an app has written in a prop of an object. Without a client, it is one of its own.
fn whole(id: &str, object: &str) -> String {
    match (id.contains(':'), object.split_once(':')) {
        (false, Some((client, _))) => format!("{client}:{id}"),
        _ => id.to_owned(),
    }
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

struct Pickers {
    cx: Cx,
    items: HashMap<u64, Box<dyn Item>>,
    /// By the object that an app has made
    numbers: HashMap<String, u64>,
    next: u64,
}

impl Pickers {
    fn new(out: SharedOut, saved: Saved, sender: Sender<Input>) -> Self {
        Self {
            cx: Cx::new(out, saved, sender),
            items: HashMap::new(),
            numbers: HashMap::new(),
            next: 0,
        }
    }

    fn start(&self) {
        self.cx.out.batch(|em| {
            em.claim_many(&TYPES)?;
            em.handle_many(&HANDLED)?;
            em.observe_many(&["capture-tool", "window-info", "shared-printer", "screen"])?;
            em.observe_many(&[native::TYPE, "appearance"])
        });
        byo_kit::formats::observe(&self.cx.out);
        // Only there to know how large the screen is
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        let screen = [
            val("order", "-1000"),
            val("class", class),
            val("events", "resize"),
        ];
        self.cx.page(|page| page.put("view", "screen", &screen));
    }

    fn make(&self, props: &[Prop], number: u64, object: &str) -> Option<Box<dyn Item>> {
        let kind = get(props, "kind").unwrap_or_default();
        Some(match kind {
            "color-well" => Box::new(Well::new(number, object)),
            "color-picker" => Box::new(Picker::new(number, object, &self.cx)),
            "color-dialog" if has(props, "modal") => Box::new(Modal::new(number, object, &self.cx)),
            "color-dialog" => Box::new(Dialog::new(number, object)),
            _ if piece::TYPES.contains(&kind) => Box::new(Piece::new(number, object)),
            "image-picker" => Box::new(ImagePicker::new(number, object)),
            "annotation-view" => Box::new(Annotate::new(number, object)),
            "print-dialog" => Box::new(Print::new(number, object)),
            "code-scanner" => Box::new(Scanner::new(number, object)),
            _ => return None,
        })
    }

    fn expand(&mut self, seq: u64, object: &str, props: &[Prop]) {
        let mut number = self.numbers.get(object).copied();
        if number.is_none() {
            self.next += 1;
            if let Some(item) = self.make(props, self.next, object) {
                self.items.insert(self.next, item);
                self.numbers.insert(object.to_owned(), self.next);
                number = Some(self.next);
            }
        }
        let Self { cx, items, .. } = self;
        let item = number.and_then(|n| items.get_mut(&n));
        let Some(item) = item else {
            cx.out.batch(|em| em.expanded_with(seq, |_| Ok(())));
            return;
        };
        let commands = item.expand(props, cx);
        cx.out
            .batch(|em| em.expanded_with(seq, |em| em.raw(&commands)));
        item.sent(cx);
    }

    /// Something was said about a printer of another device. Its ID is one of a line of options, so it can't be just anything.
    fn shared_printer(&mut self, id: &str, props: Option<&[Prop]>) {
        let Self { cx, items, .. } = self;
        let text = |props: &[Prop], name| {
            let text = get(props, name).unwrap_or_default().chars();
            text.filter(|c| !c.is_control())
                .take(80)
                .collect::<String>()
        };
        let old = match props {
            Some(props) => {
                let name = text(props, "name");
                let label = match text(props, "from-device") {
                    device if device.is_empty() => name,
                    device => format!("{name} — {device}"),
                };
                cx.shared_printers.insert(id.to_owned(), label)
            }
            None => cx.shared_printers.remove(id),
        };
        if old.as_ref() != cx.shared_printers.get(id) {
            items.values_mut().for_each(|i| i.printers_changed(cx));
        }
    }

    /// Something is open longer than what can pick colors of the screen has been there.
    fn eyedropper(&mut self) {
        let Self { cx, items, .. } = self;
        items.values_mut().for_each(|item| item.eyedropper(cx));
    }

    fn remove(&mut self, object: &str) {
        let number = self.numbers.remove(object);
        if let Some(mut item) = number.and_then(|n| self.items.remove(&n)) {
            item.end(&mut self.cx);
            let group = item.group().unwrap_or_default();
            if !self.items.values().any(|i| i.group() == Some(group)) {
                self.cx.groups.remove(group);
            }
        }
    }

    /// The item that a part belongs to, and what that is called there
    fn part<'a>(&mut self, id: &'a str) -> Option<(&mut Box<dyn Item>, &mut Cx, &'a str)> {
        let (number, part) = id.strip_prefix('p')?.split_once('-')?;
        let item = self.items.get_mut(&number.parse().ok()?)?;
        Some((item, &mut self.cx, part))
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Answer {
        let id = local(id);
        match (id, kind) {
            // Whether this still runs
            (_, "ping") => return Answer::Yes,
            ("screen", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.cx.screen = (side("width"), side("height"));
                return Answer::No;
            }
            _ => {}
        }
        match self.part(id) {
            Some((item, cx, part)) => item.event(kind, part, props, cx),
            None => Answer::No,
        }
    }

    fn command(&mut self, command: Command) {
        self.cx.native.learn(&command);
        if self.cx.screens.apply(&command) {
            let Self { cx, items, .. } = self;
            return items.values_mut().for_each(|i| i.screens_changed(cx));
        }
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                if kind == RequestKind::Expand {
                    return self.expand(seq, &target, &props);
                }
                let number = self.numbers.get(&target);
                match number.and_then(|n| self.items.get_mut(n)) {
                    Some(item) => item.request(kind.as_str(), seq, &props, &mut self.cx),
                    None => {
                        let answer = [val("error", "unhandled")];
                        self.cx.respond(kind.as_str(), seq, &answer);
                    }
                }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props);
                let mut said = vec![val("handled", (answer != Answer::No).to_string())];
                if answer == Answer::Capture {
                    said.push(val("capture", "true"));
                }
                self.cx.out.batch(|em| em.ack(kind.as_str(), seq, &said));
            }
            Command::Response { seq, props, .. } => {
                if let Some((number, tag)) = self.cx.asked(seq)
                    && let Some(item) = self.items.get_mut(&number)
                {
                    item.answered(tag, &props, &mut self.cx);
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } => {
                let number = self.numbers.get(&*target);
                if let Some(item) = number.and_then(|n| self.items.get_mut(n)) {
                    item.message(kind.as_str(), &props, &mut self.cx);
                } else if let Some((item, cx, part)) = self.part(local(&target)) {
                    item.part_message(kind.as_str(), part, &props, cx);
                }
            }
            Command::Upsert { kind, props, .. } if kind == "state" => {
                // From before a crash
                if let Some(object) = get(&props, "for") {
                    self.cx.restored.insert(object.to_owned(), props);
                }
            }
            Command::Upsert { kind, id, props } if kind == "capture-tool" => {
                // Only a newer one can say what color something has.
                self.cx.eyedropper = has(&props, "colors").then(|| id.to_string());
                self.eyedropper();
            }
            Command::Destroy { kind, id } if kind == "capture-tool" => {
                if self.cx.eyedropper.as_deref() == Some(&*id) {
                    self.cx.eyedropper = None;
                    self.eyedropper();
                }
            }
            Command::Upsert { kind, id, props } if kind == "shared-printer" => {
                self.shared_printer(&id, Some(&props));
            }
            Command::Destroy { kind, id } if kind == "shared-printer" => {
                self.shared_printer(&id, None);
            }
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                if kind == "window-info" =>
            {
                self.cx.windows.heard(&id, &props);
            }
            Command::Destroy { kind, id } if kind == "window-info" => {
                if let Some(window) = self.cx.windows.removed(&id) {
                    self.cx.window_closed(&window);
                }
            }
            Command::Destroy { kind, id } if TYPES.iter().any(|t| kind == **t) => {
                self.remove(&id);
            }
            _ => {}
        }
    }

    fn input(&mut self, input: Input) {
        match input {
            Input::Commands(commands) => {
                if byo_kit::formats::is_new(&commands) {
                    let Self { cx, items, .. } = self;
                    items.values_mut().for_each(|i| i.language_changed(cx));
                }
                commands.into_iter().for_each(|c| self.command(c));
            }
            Input::Done(number, done) => {
                if let Some(item) = self.items.get_mut(&number) {
                    item.done(done, &mut self.cx);
                }
            }
            Input::Cameras => {
                let Self { cx, items, .. } = self;
                items.values_mut().for_each(|i| i.cameras_changed(cx));
            }
            Input::End => {}
        }
        // A panel can have another one come in its place.
        while self.cx.have_new_owners || !self.cx.begun.is_empty() {
            for begin in std::mem::take(&mut self.cx.begun) {
                self.next += 1;
                let mut item = begin(self.next);
                item.sent(&mut self.cx);
                self.items.insert(self.next, item);
            }
            if std::mem::take(&mut self.cx.have_new_owners) {
                for item in self.items.values_mut() {
                    item.owner_changed(&mut self.cx);
                }
            }
        }
        for step in std::mem::take(&mut self.cx.steps) {
            for (_, item) in self.items.iter_mut().filter(|(n, _)| **n != step.from) {
                item.follow(&step, &mut self.cx);
            }
        }
        self.items.retain(|_, item| !item.is_over());
        if std::mem::take(&mut self.cx.have_colors_changed) {
            for item in self.items.values_mut() {
                item.colors_changed(&mut self.cx);
            }
        }
    }
}

/// Until the input ends
pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let saved = Saved::load(saved::folder().join("colors.txt"));
    let (sender, inputs) = mpsc::channel();
    let mut pickers = Pickers::new(SharedOut::new(io.output), saved, sender.clone());
    pickers.start();
    std::thread::spawn(pixels::tidy);
    let changes = sender.clone();
    byo_cameras::source::watch(move || changes.send(Input::Cameras).is_ok());
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    for input in inputs {
        if matches!(input, Input::End) {
            break;
        }
        pickers.input(input);
    }
    0
}

#[cfg(test)]
mod tests;
