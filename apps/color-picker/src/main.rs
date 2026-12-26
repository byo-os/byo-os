//! Colors, and how to write them.
//!
//! Choosing them is what `byo-pickers` does, see `PICKERS.md`. This is only a window around that.

mod draw;
mod notation;

use std::io;
use std::sync::mpsc;

use byo::{Command, Prop, mime};
use byo_kit::keys::is_shortcut;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::props::get;

use crate::notation::Color;

const APP: &str = "org.byo.ColorPicker";

const TEXT: [&str; 2] = ["text/plain;charset=utf-8", "text/plain"];

struct Colors {
    out: SharedOut,
    /// What others know us as
    client: String,
    is_open: bool,
    color: Color,
    /// Which notation was copied last
    copied: Option<&'static str>,
    /// The ID of what is on the clipboard, if it is ours, and the text
    clip: Option<(String, String)>,
    clips: u64,
    side: Parts,
}

fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

impl Colors {
    fn new(out: SharedOut, client: String) -> Self {
        out.batch(|em| {
            em.observe("clipboard")?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        Self {
            out,
            client,
            is_open: false,
            color: [0x33, 0x66, 0xcc, 255],
            copied: None,
            clip: None,
            clips: 0,
            side: Parts::default(),
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn open(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(|page| draw::window(self, page));
        self.draw();
    }

    fn draw(&mut self) {
        if self.is_open {
            let parts = draw::side(self);
            let mut page = Page::new(());
            self.side.update("side", parts, &mut page);
            page.send(&self.out);
        }
    }

    fn set(&mut self, color: Color) {
        if self.color != color {
            self.color = color;
            self.copied = None;
            self.draw();
        }
    }

    fn copy(&mut self, name: &str, seat: &str) -> bool {
        let known = draw::NOTATIONS.iter().find(|n| n.0 == name);
        let Some((name, _, write)) = known else {
            return false;
        };
        self.clips += 1;
        let id = format!("copy{}", self.clips);
        let mut props = vec![val("types", TEXT.join(","))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let old = self.clip.replace((id.clone(), write(self.color)));
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some((old, _)) = old {
                page.remove("clipboard", &old);
            }
        });
        self.copied = Some(*name);
        self.draw();
        true
    }

    fn paste(&self, target: &str, wanted: &str) -> Vec<Prop> {
        let clip = self.clip.as_ref().filter(|(id, _)| id == local(target));
        match (clip, mime::choose(&TEXT, wanted)) {
            (Some((_, text)), Some(kind)) => vec![val("type", kind), val("text", &**text)],
            (Some(_), None) => vec![val("error", "no-such-type")],
            _ => vec![val("error", "unhandled")],
        }
    }

    /// Someone else has copied something, so ours isn't there any more.
    fn copied_elsewhere(&mut self, id: &str) {
        let is_own = id
            .split_once(':')
            .is_none_or(|(client, _)| client == self.client);
        if is_own {
            return;
        }
        if let Some((old, _)) = self.clip.take() {
            self.page(|page| page.remove("clipboard", &old));
            self.copied = None;
            self.draw();
        }
    }

    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "close" => self.is_open = false,
            "share" => {
                let mut props = vec![val("parent", "w"), val("text", notation::hex(self.color))];
                props.extend((!seat.is_empty()).then(|| val("seat", seat)));
                self.page(|page| page.put("share", "share", &props));
            }
            _ => return self.copy(name, seat),
        }
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let mut items = draw::MENUS.iter().flat_map(|(_, items)| items.iter());
        let found = items.find(|(_, _, keys)| !keys.is_empty() && is_shortcut(keys, props));
        found.is_some_and(|(name, ..)| self.act(name, seat))
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            (_, "ping") => {}
            ("main", "open" | "activate") => self.open(),
            ("main", "quit") | ("w", "close") => self.is_open = false,
            ("w", "configure") => {
                if let (Some(width), Some(height)) = (get(props, "width"), get(props, "height")) {
                    let size = [val("width", width), val("height", height)];
                    self.page(|page| page.patch("app-window", "w", &size));
                }
            }
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("w", "activate") => self.page(|page| page.focus("body", seat)),
            ("body", "keydown") => return self.key(props, seat),
            ("color", "input" | "change") => {
                let Some(color) = get(props, "value").and_then(notation::parse) else {
                    return false;
                };
                self.set(color);
                if kind == "change" {
                    // For the next one, if this crashes
                    let props = [val("value", notation::hex(color))];
                    self.page(|page| page.put("state", "last", &props));
                }
            }
            _ => match (id.split_once('-'), kind) {
                (Some(("copy", name)), "press") => return self.copy(name, seat),
                (Some(("menu", name)), "activate") => return self.act(name, seat),
                _ => return false,
            },
        }
        true
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command) -> bool {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let is_handled = self.event(kind.as_str(), &id, &props);
                let answer = [val("handled", is_handled.to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.paste(&target, get(&props, "type").unwrap_or("*/*")),
                    _ => vec![val("error", "unhandled")],
                };
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                if !byo_kit::props::has(&props, "primary") {
                    self.copied_elsewhere(&id);
                }
            }
            Command::Upsert { kind, props, .. } if kind == "state" => {
                if let Some(color) = get(&props, "value").and_then(notation::parse) {
                    self.set(color);
                    let value = [val("value", notation::hex(color))];
                    self.page(|page| page.patch("color-picker", "color", &value));
                }
            }
            _ => {}
        }
        true
    }
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "color-picker".into());
    let (sender, inputs) = mpsc::channel();
    let mut colors = Colors::new(SharedOut::new(io::stdout()), client);
    colors.open();
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    for commands in inputs {
        if !commands.into_iter().all(|c| colors.update(c)) {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
