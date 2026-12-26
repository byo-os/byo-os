//! The icon next to the title of a window that shows a file. It stands for the file, and can be
//! dragged to wherever a file is of use.

use std::collections::HashMap;
use std::io;

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::out::val;
use byo_kit::page::{Page, shorten};
use byo_kit::uri;

use crate::window::Point;
use crate::{Daemon, flag, point, prop};

/// How far one has to move it until it is dragged
const FAR: f64 = 4.0;

const TYPES: &str = "text/uri-list,x-special/gnome-copied-files,text/plain";

#[derive(Default)]
pub struct Proxies {
    /// The window whose icon is pressed, and where
    held: Option<(String, Point)>,
    /// The files that are dragged, by the ID of the `drag`
    dragged: HashMap<String, String>,
    next: u64,
}

impl Daemon {
    /// Something is done with the icon of a window. Returns whether it was handled.
    pub fn proxy_event(&mut self, kind: &EventKind, id: &str, props: &[Prop]) -> io::Result<bool> {
        let at = point(props);
        match kind {
            EventKind::PointerDown if prop(props, "button") == Some("0") => {
                self.proxies.held = Some((id.to_owned(), at));
                // The pointer may leave the icon before it has moved far enough.
                let part = format!("{}-proxy", self.windows[id].prefix);
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("capture", &part, &[] as &[Prop]))?;
            }
            EventKind::PointerUp => self.proxies.held = None,
            EventKind::PointerMove => {
                let Some((window, from)) = &self.proxies.held else {
                    return Ok(false);
                };
                if prop(props, "buttons") != Some("1") || window != id {
                    self.proxies.held = None;
                } else if (at.x - from.x).hypot(at.y - from.y) >= FAR {
                    self.proxies.held = None;
                    self.drag_file(id, prop(props, "seat").unwrap_or_default())?;
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn drag_file(&mut self, window: &str, seat: &str) -> io::Result<()> {
        let path = self.windows[window].path.clone();
        self.proxies.next += 1;
        let id = format!("file{}", self.proxies.next);
        let mut props = vec![
            val("types", TYPES),
            // The window still shows it, so it shouldn't be somewhere else then.
            val("actions", "copy"),
            val("x", "10"),
            val("y", "10"),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let name = path.rsplit('/').next().unwrap_or(&path).to_owned();
        let mut page = Page::new(());
        page.put_with("drag", &id, &props, |page| {
            let class = "flex-row items-center gap-2 px-2 py-1 rounded-lg bg-raised border \
                         border-line shadow-lg";
            page.view(&format!("{id}-box"), class, |page| {
                let icon = [val("path", path.as_str()), val("size", "18")];
                page.put("file-icon", &format!("{id}-icon"), &icon);
                let class = "text-sm text-fg whitespace-nowrap";
                page.text(&format!("{id}-name"), &shorten(&name, 30), class);
            });
        });
        self.proxies.dragged.insert(id, path);
        let commands = page.commands;
        Emitter::new(&mut self.out).frame(|em| em.raw(&commands))
    }

    /// Someone wants to have the file. `None` if there is no such `drag`.
    pub fn give_file(&self, target: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let id = target.split_once(':').map_or(target, |(_, id)| id);
        let path = self.proxies.dragged.get(id)?;
        let types: Vec<&str> = TYPES.split(',').collect();
        let wanted = prop(props, "type").unwrap_or("*/*");
        let Some(kind) = byo::mime::choose(&types, wanted) else {
            return Some(vec![val("error", "no-such-type")]);
        };
        let list = uri::of_paths(&[path]);
        let text = match kind {
            "text/uri-list" => list,
            "text/plain" => path.clone(),
            _ => format!("copy\n{}", list.trim_end()),
        };
        Some(vec![val("type", kind), val("text", text)])
    }

    /// A `drag` of ours was let go. With `is_done`, whoever has taken it doesn't need it any more.
    pub fn end_file(&mut self, id: &str, is_done: bool) -> io::Result<()> {
        let id = id.split_once(':').map_or(id, |(_, id)| id);
        if is_done && self.proxies.dragged.remove(id).is_some() {
            return Emitter::new(&mut self.out).frame(|em| em.destroy("drag", id));
        }
        Ok(())
    }

    /// `!dragend` and `!dragtarget`. `None` if it isn't about a `drag` of ours.
    pub fn drag_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        props: &[Prop],
    ) -> Option<io::Result<bool>> {
        let local = id.split_once(':').map_or(id, |(_, id)| id);
        self.proxies.dragged.contains_key(local).then(|| {
            // Without an action, nobody takes it.
            let is_done = kind.as_str() == "dragend"
                && (prop(props, "action").is_none() || flag(props, "cancelled"));
            self.end_file(local, is_done).map(|()| true)
        })
    }
}
