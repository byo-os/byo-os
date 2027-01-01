//! The window to change what is in a toolbar. See `TOOLBARS.md`.
//!
//! It shows what else there is, as it would look in the toolbar. While it is open, things can be
//! dragged from it into the toolbar itself, to another place there, and back. Each can also be moved
//! with the arrow keys, and put in or taken out with Enter.

use std::collections::HashMap;
use std::io;

use byo::protocol::Prop;

use crate::bars::{Answer, Bars, COMMON, Em, Item, Out, frame, get, is_common};
use crate::state::{Daemon, number};
use crate::toolbar;
use byo_kit::{tr, tr_now};

const WINDOW: &str = "bars_-window";
const DRAG: &str = "bars_-drag";

/// What is dragged can only be dropped here.
const TYPE: &str = "application/x-byo-toolbar-item";

/// How far the pointer moves until something is dragged
const FAR: f64 = 4.0;

const SIZE: (f64, f64) = (568.0, 308.0);

const EVENTS: &str = "pointerdown,pointermove,pointerup,lostpointercapture,keydown";

pub struct Dialog {
    /// Whose things they are
    pub bar: String,
    name: String,
    size: (f64, f64),
    /// The tiles that there are, to know which ones are gone
    drawn: Vec<String>,
    /// What is on top of the things in the toolbar, so that they are dragged and not pressed
    covers: Vec<String>,
    held: Option<Held>,
}

impl Dialog {
    /// Where in the toolbar the thing is that someone drags
    pub fn held_at(&self) -> Option<usize> {
        self.held.as_ref().filter(|h| h.is_dragged)?.at
    }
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

/// What something looks like
struct Look {
    label: String,
    /// The buttons that it is
    buttons: Vec<HashMap<String, String>>,
    /// The group that these are in
    group: Option<HashMap<String, String>>,
    /// What to show for other things
    icon: String,
    sample: String,
    is_field: bool,
}

fn look_of(bars: &Bars, daemon: &Daemon, bar: &str, name: &str) -> Look {
    let item = bars.bars.get(bar).and_then(|b| b.item(name));
    let get = |name| item.map_or("", |i: &Item| i.get(name)).to_owned();
    let common = COMMON.iter().find(|c| c.0 == name);
    let props = |id: &String| Some(daemon.get(id)?.props.clone());
    let buttons = item.map(|i| bars.buttons_of(i)).unwrap_or_default();
    let label = match (common, get("label")) {
        (Some((_, label)), _) => tr_now!(label).to_owned(),
        (_, label) if label.is_empty() => name.to_owned(),
        (_, label) => label,
    };
    let group = item.filter(|i| i.kind == "button-group");
    Look {
        buttons: buttons.iter().filter_map(props).collect(),
        group: group.and_then(|g| props(&g.id)),
        icon: get("icon"),
        sample: Some(get("sample"))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| label.clone()),
        is_field: item.is_some_and(|i| i.is("field")),
        label,
    }
}

fn class(class: impl Into<String>) -> Prop {
    Prop::val("class", class.into())
}

fn text(em: &mut Em, id: &str, content: &str, look: &str) -> io::Result<()> {
    let props = [Prop::val("content", content.to_owned()), class(look)];
    em.upsert("text", id, &props)
}

/// Something as it is in the toolbar, but only to look at
fn draw_sample(em: &mut Em, id: &str, name: &str, look: &Look) -> io::Result<()> {
    if !look.buttons.is_empty() {
        return toolbar::draw_sample(em, id, look.group.as_ref(), &look.buttons);
    }
    let dashed = "h-tool rounded-lg border border-dashed border-line-strong";
    let back = match name {
        "flexible-space" => return em.upsert("view", id, &[class(format!("w-20 {dashed}"))]),
        "space" => return em.upsert("view", id, &[class(format!("w-6 {dashed}"))]),
        "separator" => return em.upsert("view", id, &[class("w-px h-6 bg-line-strong")]),
        _ if look.is_field => "w-32 px-2.5 rounded-control bg-raised border border-line",
        _ => "",
    };
    let back = class(format!(
        "h-tool shrink-0 flex-row items-center gap-1.5 {back}"
    ));
    em.upsert_with("view", id, &[back], |em| {
        if !look.icon.is_empty() && !look.is_field {
            let icon = [
                Prop::val("name", look.icon.clone()),
                Prop::val("size", "20"),
                Prop::flag("accent"),
            ];
            em.upsert("icon", &format!("{id}-i"), &icon)?;
        }
        let color = match look.is_field {
            true => "text-fg-muted",
            false => "font-medium text-fg",
        };
        let look_ = format!("text-sm whitespace-nowrap {color}");
        text(em, &format!("{id}-t"), &look.sample, &look_)
    })
}

/// One thing that isn't in the toolbar, with what it is called
fn draw_tile(em: &mut Em, id: &str, name: &str, look: &Look) -> io::Result<()> {
    let back = "relative shrink-0 min-w-16 flex-col items-center gap-1 px-2 py-1.5";
    em.upsert_with("view", id, &[class(back)], |em| {
        let place = "h-9 flex-row items-center justify-center";
        em.upsert_with("view", &format!("{id}-look"), &[class(place)], |em| {
            draw_sample(em, &format!("{id}-s"), name, look)
        })?;
        let label = "text-xs text-fg-muted whitespace-nowrap";
        text(em, &format!("{id}-label"), &look.label, label)?;
        draw_cover(
            em,
            &format!("{id}-grab"),
            "inset-0 rounded-lg hover:bg-hover",
        )
    })
}

/// What gets the events of something, so that it doesn't do what it usually does
fn draw_cover(em: &mut Em, id: &str, look: &str) -> io::Result<()> {
    let props = [
        class(format!("absolute {look}")),
        Prop::val("events", EVENTS),
        Prop::val("cursor", "grab"),
        Prop::flag("focusable"),
    ];
    em.upsert("view", id, &props)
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
        self.close_dialog(out, daemon)?;
        self.dialog = Some(Dialog {
            bar: id.to_owned(),
            name,
            size: SIZE,
            drawn: Vec::new(),
            covers: Vec::new(),
            held: None,
        });
        let mut window = vec![
            Prop::val("title", tr!("Customize Toolbar")),
            Prop::val("width", SIZE.0.to_string()),
            Prop::val("height", SIZE.1.to_string()),
            Prop::val("min-width", "400"),
            Prop::val("min-height", "240"),
        ];
        if let Some(parent) = parent {
            // It isn't modal, as one can drag things in the toolbar itself.
            window.extend([Prop::val("parent", parent), Prop::flag("sheet")]);
        }
        window.extend(get(props, "seat").map(|s| Prop::val("seat", s.to_owned())));
        frame(out, |em| em.upsert("app-window", WINDOW, &window))?;
        self.arrange(out, daemon, id)?;
        self.draw_dialog(out, daemon)
    }

    pub fn close_dialog(&mut self, out: Out, daemon: &mut Daemon) -> io::Result<()> {
        let Some(dialog) = self.dialog.take() else {
            return Ok(());
        };
        frame(out, |em| {
            if dialog.held.is_some_and(|h| h.is_dragged) {
                em.destroy("drag", DRAG)?;
            }
            // Those of a toolbar that is gone are, too.
            if self.bars.contains_key(&dialog.bar) {
                let mut covers = dialog.covers.iter();
                covers.try_for_each(|id| em.destroy("view", id))?;
            }
            em.destroy("app-window", WINDOW)
        })?;
        self.arrange(out, daemon, &dialog.bar)
    }

    /// Put something on top of each thing in the toolbar to drag it with.
    pub fn draw_covers(&mut self, out: Out) -> io::Result<()> {
        let Some(dialog) = &self.dialog else {
            return Ok(());
        };
        let Some(bar) = self.bars.get(&dialog.bar) else {
            return Ok(());
        };
        let inside = self.inside(dialog);
        let views = bar.views(&inside, self.custom(&dialog.name).is_some());
        let ids = ids("in", &inside).into_iter();
        let covers = ids.zip(views).zip(&inside);
        let covers: Vec<_> = covers
            .filter_map(|((id, view), name)| Some((format!("{id}-on"), view?, name)))
            .collect();
        let drawn: Vec<String> = covers.iter().map(|c| c.0.clone()).collect();
        frame(out, |em| {
            let mut gone = dialog.covers.iter().filter(|c| !drawn.contains(c));
            gone.try_for_each(|id| em.destroy("view", id))?;
            for (id, view, name) in &covers {
                let look = match (name.as_str(), bar.item(name).map(|i| i.kind.as_str())) {
                    // It is only a line.
                    ("separator", _) => {
                        "left-[-8px] right-[-8px] top-[-6px] bottom-[-6px] rounded-md hover:bg-hover"
                    }
                    (_, Some("button" | "button-group")) => "inset-0 rounded-full",
                    _ => "inset-0 rounded-lg hover:bg-hover",
                };
                em.patch_with("view", view, &[], |em| draw_cover(em, id, look))?;
            }
            Ok(())
        })?;
        if let Some(dialog) = &mut self.dialog {
            dialog.covers = drawn;
        }
        Ok(())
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
        // Those that don't fit in the toolbar can still be moved or taken out.
        let bar = self.bars.get(&dialog.bar);
        let is_over = |name: &String| bar.is_some_and(|b| b.over.contains(name));
        let look = |name: &str| look_of(self, daemon, &dialog.bar, name);
        let over = ids("in", &inside).into_iter().zip(&inside);
        let over: Vec<_> = over.filter(|(_, name)| is_over(name)).collect();
        let more: Vec<_> = ids("out", &outside).into_iter().zip(&outside).collect();
        let mut drawn: Vec<String> = [&over, &more]
            .into_iter()
            .flatten()
            .map(|t| t.0.clone())
            .collect();
        if !over.is_empty() {
            drawn.push("bars_-over".to_owned());
        }
        frame(out, |em| {
            let mut gone = dialog.drawn.iter().filter(|d| !drawn.contains(d));
            gone.try_for_each(|id| em.destroy("view", id))?;
            em.patch_with("app-window", WINDOW, &[], |em| {
                let body = "w-full h-full flex-col gap-3 p-dialog skin-window-content dir-auto skin-dialog rounded-concentric \
                            overflow-clip";
                let body = [
                    class(body),
                    Prop::val("events", "keydown,dragover"),
                    Prop::flag("focusable"),
                ];
                let (usual, done) = (tr!("Restore Defaults"), tr!("Done"));
                let actions = format!("also={usual}\nconfirm={done}");
                // It is one of our own, but still expanded like those of apps.
                let around = [
                    Prop::val("title", tr!("Customize Toolbar")),
                    Prop::val("actions", actions),
                    Prop::flag("title-in-bar"),
                    Prop::flag("fills"),
                ];
                em.upsert_with("view", "bars_-body", &body, |em| {
                    em.upsert_with("dialog", "bars_-dialog", &around, |em| {
                    let hint =
                        tr!("Drag items into the toolbar to add them, or out of it to remove them.");
                    text(em, "bars_-hint", hint, "text-sm text-fg-muted")?;
                    // Lines that are only as high as what is in them
                    let lines = [class("w-full flex-row flex-wrap items-center gap-1")];
                    em.upsert_with(
                        "view",
                        "bars_-more",
                        &[class("w-full flex-1 min-h-0 flex-row items-start")],
                        |em| {
                            em.upsert_with("view", "bars_-lines", &lines, |em| {
                                let mut more = more.iter();
                                more.try_for_each(|(id, name)| draw_tile(em, id, name, &look(name)))
                            })
                        },
                    )?;
                    if !over.is_empty() {
                        let look_ = "w-full shrink-0 flex-col gap-1 pt-2 border-t border-line";
                        em.upsert_with("view", "bars_-over", &[class(look_)], |em| {
                            let hint = tr!("Hidden because the toolbar is too narrow");
                            text(em, "bars_-over-t", hint, "text-xs text-fg-muted")?;
                            em.upsert_with("view", "bars_-over-lines", &lines, |em| {
                                let mut over = over.iter();
                                over.try_for_each(|(id, name)| draw_tile(em, id, name, &look(name)))
                            })
                        })?;
                    }
                    let mut usual = vec![Prop::val("label", tr!("Restore Defaults"))];
                    if self.custom(&dialog.name).is_none() {
                        usual.push(Prop::flag("disabled"));
                    }
                    em.slot_push("also")?;
                    em.upsert("button", "bars_-usual", &usual)?;
                    em.pop()?;
                    let done = [Prop::val("label", tr!("Done")), Prop::val("variant", "primary")];
                    em.slot_push("confirm")?;
                    em.upsert("button", "bars_-done", &done)?;
                    em.pop()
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
            let part = part.strip_suffix("-on").or(part.strip_suffix("-grab"));
            let ids = ids(start, names);
            ids.iter().position(|id| id.strip_prefix("bars_-") == part)
        };
        let (at_in, at_out) = (index("in", &inside), index("out", &outside));
        let item = match (at_in, at_out) {
            (Some(n), _) => inside.get(n),
            (_, Some(n)) => outside.get(n),
            _ => None,
        };
        let point = (number_at("client-x"), number_at("client-y"));
        match (kind, part) {
            ("close", "window") | ("press", "done") => self.close_dialog(out, daemon)?,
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
                let look = look_of(self, daemon, &bar, &item);
                // The pointer is in the middle of it.
                let half = sample_width(&look, &item) / 2.0;
                let mut drag = vec![
                    Prop::val("types", TYPE),
                    Prop::val("actions", "move"),
                    Prop::val("hold", "none"),
                    Prop::val("x", (-half).to_string()),
                    Prop::val("y", "-16"),
                ];
                for name in ["seat", "pointer-id"] {
                    drag.extend(get(props, name).map(|v| Prop::val(name, v.to_owned())));
                }
                frame(out, |em| {
                    em.upsert_with("drag", DRAG, &drag, |em| {
                        draw_sample(em, "bars_-dragged", &item, &look)
                    })
                })?;
                self.arrange(out, daemon, &bar)?;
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
            // Anywhere in the window is out of the toolbar.
            ("dragover", _) => {
                let held = self.dialog.as_ref().and_then(|d| d.held.as_ref());
                let Some(held) = held.filter(|h| h.is_dragged && is_ours(props)) else {
                    return Ok(false.into());
                };
                if self.is_always(&bar, &held.item) {
                    return Ok(false.into());
                }
                self.place(out, daemon, None, false)?;
                return Ok(moved());
            }
            ("drop", _) => self.drop_held(out, daemon)?,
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
                        self.close_dialog(out, daemon)?;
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
                        None
                    }
                    _ => return Ok(false.into()),
                };
                let mut id = to.map(|to| format!("{}-on", ids("in", &all).swap_remove(to)));
                // The next one is at the same place in the window.
                if let (Some(n), Some(dialog)) = (at_out, &self.dialog) {
                    let ids = ids("out", &self.outside(dialog, &all));
                    let next = ids.get(n).or(ids.last());
                    id = next.map(|id| format!("{id}-grab"));
                }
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

    fn drop_held(&mut self, out: Out, daemon: &mut Daemon) -> io::Result<()> {
        let at = self.dialog.as_ref().and_then(|d| d.held.as_ref()?.at);
        self.place(out, daemon, at, true)?;
        let Some(dialog) = &mut self.dialog else {
            return Ok(());
        };
        dialog.held = None;
        let bar = dialog.bar.clone();
        frame(out, |em| em.destroy("drag", DRAG))?;
        self.arrange(out, daemon, &bar)?;
        self.draw_dialog(out, daemon)
    }

    /// Something is dragged over the toolbar itself.
    pub fn on_bar(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Answer> {
        let dialog = self.dialog.as_ref().filter(|d| d.bar == id);
        let held = dialog.and_then(|d| Some((d, d.held.as_ref()?)));
        let Some((dialog, held)) = held.filter(|(_, h)| h.is_dragged && is_ours(props)) else {
            return Ok(false.into());
        };
        match kind {
            "dragover" => {
                let shown = self.inside(dialog);
                let is_custom = self.custom(&dialog.name).is_some();
                let x = get(props, "x").and_then(number).unwrap_or(0.0);
                let to = match part {
                    "row" => self.bars[id].place_at(x, &shown, held.at, is_custom),
                    // Next to all of them
                    _ => held.at.unwrap_or(shown.len()),
                };
                self.place(out, daemon, Some(to), false)?;
                return Ok(moved());
            }
            "drop" => self.drop_held(out, daemon)?,
            _ => {}
        }
        Ok(true.into())
    }
}

fn is_ours(props: &[Prop]) -> bool {
    get(props, "types").is_some_and(|t| t.contains(TYPE))
}

fn moved() -> Answer {
    Answer {
        handled: true,
        captures: false,
        action: Some("move"),
    }
}

/// About how wide something is
fn sample_width(look: &Look, name: &str) -> f64 {
    let text = |text: &str| 7.0 * text.chars().count() as f64;
    let button = |props: &HashMap<String, String>| match props.get("icon") {
        Some(_) if look.group.is_some() => 40.0,
        Some(_) => 32.0,
        None => 24.0 + props.get("label").map_or(0.0, |l| text(l)),
    };
    match name {
        "flexible-space" => 80.0,
        "space" => 24.0,
        "separator" => 1.0,
        _ if look.is_field => 128.0,
        _ if !look.buttons.is_empty() => look.buttons.iter().map(button).sum(),
        _ => text(&look.sample) + if look.icon.is_empty() { 0.0 } else { 26.0 },
    }
}
