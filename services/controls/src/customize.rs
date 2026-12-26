//! The window to change what is in a toolbar. See `TOOLBARS.md`.
//!
//! It shows what is in the toolbar, and what else could be. Things are dragged from one to the other,
//! and the toolbar follows at once. Each can also be moved with the arrow keys, and put in or taken
//! out with Enter.

use std::io;

use byo::protocol::Prop;

use crate::bars::{Answer, Bars, COMMON, Em, Item, Out, frame, get, is_common};
use crate::state::{Daemon, number};

const WINDOW: &str = "bars_-window";
const DRAG: &str = "bars_-drag";

/// What is dragged can only be dropped here.
const TYPE: &str = "application/x-byo-toolbar-item";

/// How far the pointer moves until something is dragged
const FAR: f64 = 4.0;

const SIZE: (f64, f64) = (560.0, 400.0);

pub struct Dialog {
    /// Whose things they are
    pub bar: String,
    name: String,
    size: (f64, f64),
    /// The tiles that there are, to know which ones are gone
    drawn: Vec<String>,
    held: Option<Held>,
}

/// What someone has pressed, and maybe drags
struct Held {
    item: String,
    /// Where in the toolbar it is now
    at: Option<usize>,
    from: (f64, f64),
    /// What was in the toolbar before
    before: Vec<String>,
    is_dragged: bool,
}

/// The IDs of tiles. They are those of what is in them, so that they keep the focus if they are moved.
/// There can be several spaces.
fn ids(start: &str, names: &[String]) -> Vec<String> {
    let id = |(i, name): (usize, &String)| {
        let same = names[..i].iter().filter(|n| *n == name).count();
        format!("bars_-{start}{same}-{name}")
    };
    names.iter().enumerate().map(id).collect()
}

/// What something looks like here
struct Look {
    icons: Vec<String>,
    label: String,
}

fn look_of(bars: &Bars, daemon: &Daemon, bar: &str, name: &str) -> Look {
    let common = COMMON.iter().find(|c| c.0 == name);
    if let Some((_, label)) = common {
        let (icons, label) = (Vec::new(), (*label).to_owned());
        return Look { icons, label };
    }
    let item = bars.bars.get(bar).and_then(|b| b.item(name));
    let buttons = item.map(|i| bars.buttons_of(i)).unwrap_or_default();
    let prop = |id: &String, prop: &str| daemon.get(id)?.props.get(prop).cloned();
    let mut icons: Vec<_> = buttons.iter().filter_map(|b| prop(b, "icon")).collect();
    let get = |name| item.map_or("", |i: &Item| i.get(name));
    if !get("icon").is_empty() {
        icons = vec![get("icon").to_owned()];
    }
    let label = match get("label") {
        "" => name,
        label => label,
    };
    let label = label.to_owned();
    Look { icons, label }
}

fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
    let props = [Prop::val("content", content.to_owned()), class(look)];
    em.upsert("text", id, &props)
}

/// One thing. In the toolbar, those with icons have no text, as there.
fn draw_tile(
    em: &mut Em,
    id: &str,
    name: &str,
    look: &Look,
    is_inside: bool,
    is_faint: bool,
) -> io::Result<()> {
    let has_label = !is_inside || look.icons.is_empty();
    let (back, has_label) = match name {
        "flexible-space" if is_inside => ("w-16 border border-dashed border-line-strong", false),
        "space" if is_inside => ("w-7 border border-dashed border-line-strong", false),
        "separator" if is_inside => ("w-5 hover:bg-hover", false),
        _ => ("px-2.5 bg-control hover:bg-control-hover", has_label),
    };
    let faint = if is_faint { "opacity-40" } else { "" };
    let props = [
        class(format!(
            "h-9 shrink-0 flex-row items-center justify-center gap-1.5 rounded-lg {back} {faint}"
        )),
        Prop::val(
            "events",
            "pointerdown, pointermove, pointerup, lostpointercapture, dragover, keydown",
        ),
        Prop::val("cursor", "grab"),
        Prop::flag("focusable"),
    ];
    em.upsert_with("view", id, &props, |em| {
        for (i, icon) in look.icons.iter().take(4).enumerate() {
            let props = [
                Prop::val("name", icon.clone()),
                Prop::val("size", "20"),
                Prop::flag("accent"),
                class("pointer-events-none"),
            ];
            em.upsert("icon", &format!("{id}-i{i}"), &props)?;
        }
        if name == "separator" {
            let line = "w-px h-5 bg-line-strong pointer-events-none";
            em.upsert("view", &format!("{id}-line"), &[class(line)])?;
        }
        if name == "flexible-space" {
            let arrow = "text-sm text-fg-muted pointer-events-none";
            text(em, &format!("{id}-arrow"), "↔", arrow)?;
        }
        if has_label {
            let look_ = "text-sm text-fg whitespace-nowrap pointer-events-none";
            text(em, &format!("{id}-label"), &look.label, look_)?;
        }
        Ok(())
    })
}

impl Bars {
    /// Open the window for a toolbar, or bring it to the front.
    pub fn customize(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        id: &str,
        props: &[Prop],
    ) -> io::Result<()> {
        let Some(bar) = self.bars.get(id) else {
            return Ok(());
        };
        let name = bar.get("name").to_owned();
        if name.is_empty() {
            return Ok(());
        }
        // IDs in props belong to whoever says them.
        let client = id.split_once(':').map_or("", |i| i.0);
        let parent = match bar.get("window") {
            "" => None,
            window if window.contains(':') => Some(window.to_owned()),
            window => Some(format!("{client}:{window}")),
        };
        self.close_dialog(out)?;
        self.dialog = Some(Dialog {
            bar: id.to_owned(),
            name,
            size: SIZE,
            drawn: Vec::new(),
            held: None,
        });
        let mut window = vec![
            Prop::val("title", "Customize toolbar"),
            Prop::val("width", SIZE.0.to_string()),
            Prop::val("height", SIZE.1.to_string()),
            Prop::val("min-width", "400"),
            Prop::val("min-height", "320"),
        ];
        if let Some(parent) = parent {
            window.extend([Prop::val("parent", parent), Prop::flag("modal")]);
        }
        window.extend(get(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
        frame(out, |em| em.upsert("app-window", WINDOW, &window))?;
        self.draw_dialog(out, daemon)
    }

    pub fn close_dialog(&mut self, out: Out) -> io::Result<()> {
        match self.dialog.take() {
            Some(dialog) => frame(out, |em| {
                if dialog.held.is_some_and(|h| h.is_dragged) {
                    em.destroy("drag", DRAG)?;
                }
                em.destroy("app-window", WINDOW)
            }),
            None => Ok(()),
        }
    }

    fn inside(&self, dialog: &Dialog) -> Vec<String> {
        let bar = self.bars.get(&dialog.bar);
        bar.map(|b| b.shown(self.custom(&dialog.name)))
            .unwrap_or_default()
    }

    /// What else could be in it
    fn outside(&self, dialog: &Dialog, inside: &[String]) -> Vec<String> {
        let items = self.bars.get(&dialog.bar).map(|b| b.items.as_slice());
        let names = items.unwrap_or_default().iter().map(|i| i.name());
        let names = names.filter(|n| !is_common(n) && !inside.iter().any(|i| i == n));
        let common = COMMON.iter().map(|c| c.0);
        names.chain(common).map(str::to_owned).collect()
    }

    pub fn draw_dialog(&mut self, out: Out, daemon: &Daemon) -> io::Result<()> {
        let Some(dialog) = &self.dialog else {
            return Ok(());
        };
        let inside = self.inside(dialog);
        let outside = self.outside(dialog, &inside);
        let held = dialog.held.as_ref().filter(|h| h.is_dragged);
        let look = |name: &str| look_of(self, daemon, &dialog.bar, name);
        let (ids_in, ids_out) = (ids("in", &inside), ids("out", &outside));
        let drawn = [ids_in.clone(), ids_out.clone()].concat();
        frame(out, |em| {
            let mut gone = dialog.drawn.iter().filter(|d| !drawn.contains(d));
            gone.try_for_each(|id| em.destroy("view", id))?;
            em.patch_with("app-window", WINDOW, &[], |em| {
                let body = "w-full h-full flex-col gap-2 p-4 bg-surface rounded-b-concentric \
                            overflow-clip";
                let body = [
                    class(body),
                    Prop::val("events", "keydown"),
                    Prop::flag("focusable"),
                ];
                em.upsert_with("view", "bars_-body", &body, |em| {
                    let caption = "text-xs font-semibold text-fg-muted";
                    text(em, "bars_-t1", "In the toolbar", caption)?;
                    let boxed = |look: &str| {
                        [
                            class(format!("w-full flex-row items-start p-3 rounded-xl {look}")),
                            Prop::val("events", "dragover"),
                        ]
                    };
                    let look_in = boxed("min-h-[62px] shrink-0 bg-raised border border-line");
                    // Lines that are only as high as what is in them
                    let lines = [class("w-full flex-row flex-wrap items-center gap-2")];
                    em.upsert_with("view", "bars_-inside", &look_in, |em| {
                        em.upsert_with("view", "bars_-lines1", &lines, |em| {
                            for (n, name) in inside.iter().enumerate() {
                                let is_held = held.is_some_and(|h| h.at == Some(n));
                                draw_tile(em, &ids_in[n], name, &look(name), true, is_held)?;
                            }
                            Ok(())
                        })
                    })?;
                    text(em, "bars_-t2", "More", &format!("{caption} pt-2"))?;
                    let look_out = boxed("flex-1 min-h-0 bg-control/30");
                    em.upsert_with("view", "bars_-outside", &look_out, |em| {
                        em.upsert_with("view", "bars_-lines2", &lines, |em| {
                            for (n, name) in outside.iter().enumerate() {
                                draw_tile(em, &ids_out[n], name, &look(name), false, false)?;
                            }
                            Ok(())
                        })
                    })?;
                    let foot = "w-full shrink-0 flex-row items-center gap-2 pt-2";
                    em.upsert_with("view", "bars_-foot", &[class(foot)], |em| {
                        let hint = "Drag things into the toolbar, out of it, or to another place.";
                        let look = "flex-1 min-w-0 truncate text-xs text-fg-muted";
                        text(em, "bars_-hint", hint, look)?;
                        let mut usual = vec![Prop::val("label", "Use default")];
                        if self.custom(&dialog.name).is_none() {
                            usual.push(Prop::flag("disabled"));
                        }
                        em.upsert("button", "bars_-usual", &usual)?;
                        let done = [Prop::val("label", "Done"), Prop::val("variant", "primary")];
                        em.upsert("button", "bars_-done", &done)
                    })
                })
            })
        })?;
        if let Some(dialog) = &mut self.dialog {
            dialog.drawn = drawn;
        }
        Ok(())
    }

    /// Whether the app wants something to be there always
    fn is_always(&self, bar: &str, name: &str) -> bool {
        let item = self.bars.get(bar).and_then(|b| b.item(name));
        item.is_some_and(|i| i.is("always"))
    }

    /// Put what is held somewhere, or out of the toolbar.
    fn place(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        to: Option<usize>,
        is_saved: bool,
    ) -> io::Result<()> {
        let Some(dialog) = &self.dialog else {
            return Ok(());
        };
        let mut inside = self.inside(dialog);
        let name = dialog.name.clone();
        let Some(held) = self.dialog.as_mut().and_then(|d| d.held.as_mut()) else {
            return Ok(());
        };
        if to == held.at && !is_saved {
            return Ok(());
        }
        if let Some(at) = held.at.filter(|at| *at < inside.len()) {
            inside.remove(at);
        }
        let to = to.map(|to| to.min(inside.len()));
        if let Some(to) = to {
            inside.insert(to, held.item.clone());
        }
        held.at = to;
        self.change(out, daemon, &name, Some(inside), is_saved)?;
        self.draw_dialog(out, daemon)
    }

    pub fn on_dialog(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let Some(dialog) = &self.dialog else {
            return Ok(false.into());
        };
        let (bar, name) = (dialog.bar.clone(), dialog.name.clone());
        let inside = self.inside(dialog);
        let outside = self.outside(dialog, &inside);
        let number_at = |name: &str| get(props, name).and_then(number).unwrap_or(0.0);
        let index = |start: &str, names: &[String]| {
            let ids = ids(start, names);
            ids.iter()
                .position(|id| id.strip_prefix("bars_-") == Some(part))
        };
        let (at_in, at_out) = (index("in", &inside), index("out", &outside));
        let item = match (at_in, at_out) {
            (Some(n), _) => inside.get(n),
            (_, Some(n)) => outside.get(n),
            _ => None,
        };
        let point = (number_at("client-x"), number_at("client-y"));
        match (kind, part) {
            ("close", "window") | ("press", "done") => self.close_dialog(out)?,
            ("activate", "window") => {
                let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
                frame(out, |em| em.message("focus", "bars_-body", seat.as_slice()))?;
            }
            ("press", "usual") => {
                self.change(out, daemon, &name, None, true)?;
                self.draw_dialog(out, daemon)?;
            }
            ("configure", "window") => {
                let size = (number_at("width"), number_at("height"));
                if size.0 > 0.0
                    && size.1 > 0.0
                    && size != self.dialog.as_ref().map_or(size, |d| d.size)
                {
                    self.dialog.as_mut().expect("it is open").size = size;
                    let size = [
                        Prop::val("width", size.0.to_string()),
                        Prop::val("height", size.1.to_string()),
                    ];
                    frame(out, |em| em.patch("app-window", WINDOW, &size))?;
                }
            }
            ("pointerdown", _) if get(props, "button").unwrap_or("0") == "0" => {
                let Some(item) = item.cloned() else {
                    return Ok(false.into());
                };
                self.dialog.as_mut().expect("it is open").held = Some(Held {
                    item,
                    at: at_in,
                    from: point,
                    before: inside,
                    is_dragged: false,
                });
                return Ok(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                });
            }
            ("pointermove", _) => {
                let held = self.dialog.as_mut().and_then(|d| d.held.as_mut());
                let Some(held) = held.filter(|h| !h.is_dragged) else {
                    return Ok(true.into());
                };
                if (point.0 - held.from.0).hypot(point.1 - held.from.1) < FAR {
                    return Ok(true.into());
                }
                held.is_dragged = true;
                let item = held.item.clone();
                let mut drag = vec![
                    Prop::val("types", TYPE),
                    Prop::val("actions", "move"),
                    Prop::val("x", (-number_at("x")).to_string()),
                    Prop::val("y", (-number_at("y")).to_string()),
                ];
                for name in ["seat", "pointer-id"] {
                    drag.extend(get(props, name).map(|v| Prop::val(name, v.to_owned())));
                }
                let look = look_of(self, daemon, &bar, &item);
                frame(out, |em| {
                    em.upsert_with("drag", DRAG, &drag, |em| {
                        draw_tile(em, "bars_-dragged", &item, &look, at_in.is_some(), false)
                    })
                })?;
                self.draw_dialog(out, daemon)?;
            }
            ("pointerup" | "lostpointercapture", _) => {
                let dialog = self.dialog.as_mut().expect("it is open");
                // A drag goes on without it.
                if dialog.held.as_ref().is_some_and(|h| !h.is_dragged) {
                    let held = dialog.held.take();
                    if let Some(held) = held.filter(|h| h.at.is_none() && kind == "pointerup") {
                        let all = [inside, vec![held.item]].concat();
                        self.change(out, daemon, &name, Some(all), true)?;
                        self.draw_dialog(out, daemon)?;
                    }
                }
            }
            ("dragover", _) => {
                let held = self.dialog.as_ref().and_then(|d| d.held.as_ref());
                let is_it = get(props, "types").is_some_and(|t| t.contains(TYPE));
                let Some(held) = held.filter(|h| is_it && h.is_dragged) else {
                    return Ok(false.into());
                };
                let to = match (at_in, part) {
                    (Some(n), _) if held.at == Some(n) => held.at,
                    (Some(n), _) => {
                        // Beyond the middle of another one, it goes to its other side.
                        let middle =
                            tile_width(&look_of(self, daemon, &bar, &inside[n]), &inside[n]);
                        let is_after = number_at("x") > middle / 2.0;
                        let before = held.at.is_some_and(|at| at < n);
                        Some(n + usize::from(is_after) - usize::from(before))
                    }
                    // Next to all of them
                    (_, "inside") if held.at.is_some() => held.at,
                    (_, "inside") => Some(inside.len()),
                    _ if self.is_always(&bar, &held.item) => return Ok(false.into()),
                    _ => None,
                };
                self.place(out, daemon, to, false)?;
                return Ok(Answer {
                    handled: true,
                    captures: false,
                    action: Some("move"),
                });
            }
            ("drop", _) => {
                let at = self.dialog.as_ref().and_then(|d| d.held.as_ref()?.at);
                self.place(out, daemon, at, true)?;
                self.dialog.as_mut().expect("it is open").held = None;
                frame(out, |em| em.destroy("drag", DRAG))?;
                self.draw_dialog(out, daemon)?;
            }
            ("dragend", "drag") if get(props, "action").is_none() => {
                let held = self.dialog.as_mut().and_then(|d| d.held.take());
                if let Some(held) = held {
                    self.change(out, daemon, &name, Some(held.before), true)?;
                }
                frame(out, |em| em.destroy("drag", DRAG))?;
                self.draw_dialog(out, daemon)?;
            }
            ("keydown", _) => {
                let key = get(props, "key").unwrap_or_default();
                let mut all = inside.clone();
                let to = match (key, at_in, at_out) {
                    ("Escape", ..) => {
                        self.close_dialog(out)?;
                        return Ok(true.into());
                    }
                    ("ArrowLeft", Some(n), _) if n > 0 => {
                        all.swap(n, n - 1);
                        Some(n - 1)
                    }
                    ("ArrowRight", Some(n), _) if n + 1 < all.len() => {
                        all.swap(n, n + 1);
                        Some(n + 1)
                    }
                    ("Enter" | " " | "Delete" | "Backspace", Some(n), _)
                        if !self.is_always(&bar, &all[n]) =>
                    {
                        all.remove(n);
                        n.checked_sub(1).or((!all.is_empty()).then_some(0))
                    }
                    ("Enter" | " ", _, Some(n)) => {
                        all.push(outside[n].clone());
                        Some(all.len() - 1)
                    }
                    _ => return Ok(false.into()),
                };
                let id = to.map(|to| ids("in", &all).swap_remove(to));
                self.change(out, daemon, &name, Some(all), true)?;
                self.draw_dialog(out, daemon)?;
                if let Some(id) = id {
                    let seat = get(props, "seat").map(|s| Prop::val("seat", s.to_owned()));
                    frame(out, |em| em.message("focus", &id, seat.as_slice()))?;
                }
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }
}

/// About how wide a tile in the toolbar is
fn tile_width(look: &Look, name: &str) -> f64 {
    match (name, look.icons.len().min(4)) {
        ("flexible-space", _) => 64.0,
        ("space", _) => 28.0,
        ("separator", _) => 20.0,
        (_, 0) => 20.0 + 7.0 * look.label.chars().count() as f64,
        (_, icons) => 14.0 + 26.0 * icons as f64,
    }
}
