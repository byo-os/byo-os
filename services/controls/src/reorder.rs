//! Rows of a `form-group` that people can put into another order, by dragging their grips or with keys. See `CONTROLS.md`.
//!
//! The group says in `order` which rows these are. While one is dragged, the others make space for it. Once it is there, the
//! order of all changes at once, before the app has heard of it, so nothing jumps.

use byo_kit::tr;
use std::io;

use byo::protocol::Prop;
use byo_kit::order::{FAR, nearest, put, shifts};

use crate::bars::{Answer, Em, Out};
use crate::forms::{class, frame};
use crate::rows::{Piece, Rows};
use crate::state::Daemon;

/// What one drags a row with
pub const GRIP: &str = "grip";
const GRIP_LOOK: &str =
    "absolute end-0 top-0 bottom-0 w-7 flex items-center justify-center rounded";
/// How others go out of the way, and how long what was let go takes to its place, with some more
const MOVES: &str = "translate-y 160ms ease-out";
const SETTLES: u64 = 190;
/// How high a row is until we know it
const TALL: f64 = 48.0;
/// What the pointer does, for the group, while something in it is pressed
const WATCH: &str = "pointerdown,pointermove,pointerup,pointercancel,lostpointercapture";

/// A row that someone has pressed, and maybe drags
pub struct Held {
    group: String,
    /// The rows that can change places, and how high they are, each with those that belong to it
    names: Vec<String>,
    lengths: Vec<f64>,
    from: usize,
    to: usize,
    /// Where the pointer was in the group, and how far the row is from its place
    start: f64,
    by: f64,
    is_moving: bool,
    /// It was let go, and is on the way to its place.
    settles: bool,
    seat: Option<String>,
}

impl Held {
    pub fn is_in(&self, group: &str) -> bool {
        self.group == group
    }
}

fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(&**value),
        _ => None,
    })
}

fn px(value: f64) -> String {
    format!("{:.1}", value + 0.0)
}

impl Piece {
    /// Whether it changes places, by itself or with another
    fn is_moved(&self) -> bool {
        self.is("movable") || !self.get("with").is_empty()
    }

    fn order(&self) -> Vec<String> {
        let lines = self.get("order").lines();
        lines.filter(|l| !l.is_empty()).map(str::to_owned).collect()
    }

    /// What the rows of a group are in has to hear of the pointer if they can be moved.
    pub fn group_events(&self) -> Option<Prop> {
        (self.is_group && self.props.contains_key("order"))
            .then(|| Prop::val("events", "pointerdown"))
    }

    pub fn row_events(&self) -> Option<Prop> {
        self.is_moved().then(|| Prop::val("events", "resize"))
    }

    fn name(&self) -> &str {
        match self.get("label") {
            "" => self.get("aria-label"),
            label => label,
        }
    }

    pub fn draw_grip(&self, em: &mut Em) -> io::Result<()> {
        if !self.is("movable") {
            return Ok(());
        }
        let props = [
            class(GRIP_LOOK),
            Prop::val("cursor", "grab"),
            Prop::val("focusable", "controls"),
            Prop::val("events", "keydown,focus,blur"),
            Prop::val("aria-label", tr!("Reorder {name}", name = self.name())),
            // A finger on it drags the row, and doesn't scroll what is around that.
            Prop::val("touch-action", "none"),
        ];
        em.upsert_with("view", &self.part(GRIP), &props, |em| {
            // Not an icon, as those have colors, and this should be as quiet as the lines between rows.
            let look = [class("flex flex-col gap-[3px] pointer-events-none")];
            em.upsert_with("view", &self.part("grip-lines"), &look, |em| {
                (0..3).try_for_each(|i| {
                    let look = class("w-3.5 h-[1.5px] rounded-full skin-form-grip");
                    em.upsert("view", &self.part(&format!("grip-line-{i}")), &[look])
                })
            })
        })
    }
}

/// The ID that another object of the same client has
fn sibling(id: &str, name: &str) -> String {
    match id.split_once(':') {
        Some((client, _)) => format!("{client}:{name}"),
        None => name.to_owned(),
    }
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

impl Rows {
    /// The name in the `order` that says where a row is: its own, or that of the row it belongs to
    fn lead<'a>(&'a self, id: &'a str) -> &'a str {
        match self.pieces.get(id).map_or("", |p| p.get("with")) {
            "" => local(id),
            with => with,
        }
    }

    /// Where a row is in its group, and how far from there. Those that aren't in the `order` come first.
    pub fn place(&self, id: &str) -> Vec<Prop> {
        let group = self.pieces.get(id).map_or("", |p| p.get("in"));
        let Some(order) = self.pieces.get(group).filter(|g| g.is_group) else {
            return Vec::new();
        };
        if !order.props.contains_key("order") {
            return Vec::new();
        }
        let lead = self.lead(id);
        let at = order.order().iter().position(|n| n == lead);
        // What belongs to a row comes after it.
        let at = at.map_or(0, |at| 2 * at + 2 + usize::from(lead != local(id)));
        let mut props = vec![Prop::val("order", at.to_string())];
        let held = self.held.as_ref().filter(|h| h.group == group);
        let held = held.filter(|h| h.is_moving);
        let index = held.and_then(|h| Some((h, h.names.iter().position(|n| n == lead)?)));
        let Some((held, index)) = index else {
            // It is there at once.
            props.push(Prop::remove("translate-y"));
            props.push(Prop::remove("transition"));
            props.push(Prop::remove("z"));
            return props;
        };
        let is_held = index == held.from;
        let shift = match is_held {
            true => held.by,
            false => shifts(&held.lengths, held.from, held.to)[index],
        };
        props.push(Prop::val("translate-y", px(shift)));
        props.push(match is_held && !held.settles {
            true => Prop::remove("transition"),
            false => Prop::val("transition", MOVES),
        });
        props.push(match is_held {
            true => Prop::val("z", "1"),
            false => Prop::remove("z"),
        });
        props
    }

    /// Whether a row is the one that is dragged, or belongs to it
    pub fn is_held(&self, id: &str) -> bool {
        let group = self.pieces.get(id).map_or("", |p| p.get("in"));
        let held = self.held.as_ref();
        held.is_some_and(|h| h.is_moving && h.group == group && h.names[h.from] == self.lead(id))
    }

    /// Put all rows of a group where they are now.
    pub fn arrange(&self, em: &mut Em, group: &str) -> io::Result<()> {
        let mut rows: Vec<_> = self.pieces.iter().collect();
        rows.retain(|(_, p)| !p.is_group && p.get("in") == group);
        rows.sort_by_key(|(id, _)| id.as_str());
        for (id, piece) in rows {
            let mut props = vec![class(piece.root_look(self.is_held(id)))];
            props.extend(self.place(id));
            em.patch("view", &piece.part("root"), &props)?;
        }
        Ok(())
    }

    /// The rows of a group that can change places, and their heights with what belongs to them
    fn blocks(&self, group: &str) -> (Vec<String>, Vec<f64>) {
        let order = self.pieces.get(group).map(Piece::order).unwrap_or_default();
        let height = |id: &str| {
            let piece = self.pieces.get(id).filter(|p| !p.is("hidden"));
            piece.map(|_| self.heights.get(id).copied().unwrap_or(TALL))
        };
        let block = |name: String| {
            let id = sibling(group, &name);
            let own = height(&id).filter(|_| self.pieces[&id].is("movable"))?;
            let with = self
                .pieces
                .iter()
                .filter(|(_, p)| !p.is_group && p.get("in") == group && p.get("with") == name);
            let with: f64 = with.filter_map(|(id, _)| height(id)).sum();
            Some((name, own + with))
        };
        order.into_iter().filter_map(block).unzip()
    }

    /// The part of one of our rows or groups that an object is
    pub fn owner_of(&self, part: &str) -> Option<(String, &'static str)> {
        let part = local(part);
        ["root", "rows", GRIP].into_iter().find_map(|name| {
            let prefix = part.strip_suffix(name)?.strip_suffix('-')?;
            Some((self.prefixes.get(prefix)?.clone(), name))
        })
    }

    /// The row that someone wants to drag who presses this part, and whether it is its grip
    pub fn pressed_row(&self, target: &str) -> Option<(String, bool)> {
        let target = local(target);
        let parts = ["grip", "what", "texts", "label", "note", "icon", "row"];
        parts.into_iter().find_map(|name| {
            let prefix = target.strip_suffix(name)?.strip_suffix('-')?;
            let id = self.prefixes.get(prefix)?;
            let row = self.pieces.get(id).filter(|p| p.is("movable"))?;
            (!row.is_group).then(|| (id.clone(), name == GRIP))
        })
    }

    fn at(&self, row: &str) -> Option<Held> {
        let group = self.pieces.get(row)?.get("in").to_owned();
        let (names, lengths) = self.blocks(&group);
        let from = names.iter().position(|n| n == local(row))?;
        Some(Held {
            group,
            names,
            lengths,
            from,
            to: from,
            start: 0.0,
            by: 0.0,
            is_moving: false,
            settles: false,
            seat: None,
        })
    }

    /// `can_drag` is the row that was pressed, if there is nothing else that this could mean.
    pub fn on_event(
        &mut self,
        out: Out,
        daemon: &mut Daemon,
        kind: &str,
        (id, part): &(String, &'static str),
        props: &[Prop],
        can_drag: Option<&str>,
    ) -> io::Result<Answer> {
        let y = || get(props, "y").and_then(|y| y.parse::<f64>().ok());
        let seat = get(props, "seat").map(str::to_owned);
        match (kind, *part) {
            ("resize", "root") => {
                if let Some(height) = get(props, "height").and_then(|h| h.parse().ok()) {
                    self.heights.insert(id.clone(), height);
                }
            }
            ("pointerdown", "rows") => {
                let row = can_drag.filter(|_| get(props, "button").unwrap_or("0") == "0");
                let held = row.filter(|_| self.held.is_none());
                let Some(mut held) = held.and_then(|row| self.at(row)) else {
                    return Ok(false.into());
                };
                held.start = y().unwrap_or(0.0);
                held.seat = seat;
                self.held = Some(held);
                self.watch(out, id, true)?;
                return Ok(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                });
            }
            ("pointermove", "rows") => {
                if let Some(y) = y() {
                    self.drag(out, id, y)?;
                }
            }
            ("pointerup" | "pointercancel" | "lostpointercapture", "rows") => {
                self.let_go(out, id, kind == "pointerup")?;
            }
            ("focus" | "blur", GRIP) => {
                let ring = if kind == "focus" && !byo_kit::props::has(props, "directional") {
                    "skin-focus-ring"
                } else {
                    ""
                };
                let part = self.pieces.get(id).map(|p| p.part(GRIP));
                let look = [class(format!("{GRIP_LOOK} {ring}"))];
                if let Some(part) = part {
                    frame(out, |em| em.patch("view", &part, &look))?;
                }
            }
            ("keydown", GRIP) => {
                let Some(mut held) = self.at(id).filter(|_| self.held.is_none()) else {
                    return Ok(false.into());
                };
                let last = held.names.len() - 1;
                held.to = match get(props, "key").unwrap_or_default() {
                    "ArrowUp" => held.from.saturating_sub(1),
                    "ArrowDown" => last.min(held.from + 1),
                    "Home" => 0,
                    "End" => last,
                    _ => return Ok(false.into()),
                };
                held.seat = seat;
                self.finish(out, daemon, held)?;
            }
            _ => return Ok(false.into()),
        }
        Ok(true.into())
    }

    fn watch(&self, out: Out, group: &str, is_on: bool) -> io::Result<()> {
        let Some(part) = self.pieces.get(group).map(|p| p.part("rows")) else {
            return Ok(());
        };
        let events = if is_on { WATCH } else { "pointerdown" };
        frame(out, |em| {
            em.patch("view", &part, &[Prop::val("events", events)])
        })
    }

    fn drag(&mut self, out: Out, group: &str, y: f64) -> io::Result<()> {
        let held = self.held.as_mut();
        let Some(held) = held.filter(|h| h.group == group && !h.settles) else {
            return Ok(());
        };
        let by = y - held.start;
        if !held.is_moving && by.abs() < FAR {
            return Ok(());
        }
        let before: f64 = held.lengths[..held.from].iter().sum();
        let after: f64 = held.lengths[held.from + 1..].iter().sum();
        held.is_moving = true;
        held.by = by.clamp(-before, after);
        let to = nearest(&held.lengths, held.from, held.by, 0..held.lengths.len());
        let goes_on = std::mem::replace(&mut held.to, to) != to;
        // The next one is seen as well, so one can go on in something that scrolls.
        let next = match to > held.from {
            true => to + 1,
            false => to.saturating_sub(1),
        };
        let next = held.names.get(next).or(held.names.last());
        let next = next.map(|n| sibling(group, n)).filter(|_| goes_on);
        let next = next.and_then(|id| self.pieces.get(&id));
        frame(out, |em| {
            self.arrange(em, group)?;
            next.map_or(Ok(()), |next| em.message("reveal", &next.part("root"), &[]))
        })
    }

    fn let_go(&mut self, mut out: Out, group: &str, is_there: bool) -> io::Result<()> {
        let held = self.held.as_mut();
        let Some(held) = held.filter(|h| h.group == group && !h.settles) else {
            return Ok(());
        };
        if !held.is_moving {
            self.held = None;
            return self.watch(out, group, false);
        }
        if !is_there {
            held.to = held.from;
        }
        held.settles = true;
        held.by = shifts(&held.lengths, held.from, held.to)[held.from];
        self.watch(&mut out, group, false)?;
        let timer = self.pieces.get(group).map(|p| p.part("dropped"));
        frame(out, |em| {
            self.arrange(em, group)?;
            timer.map_or(Ok(()), |timer| {
                let delay = [Prop::val("delay", SETTLES.to_string())];
                em.upsert("timer", &timer, &delay)
            })
        })
    }

    /// What was let go is in its place now. `timer` is the start of the ID of the timer.
    pub fn on_dropped(&mut self, out: Out, daemon: &mut Daemon, timer: &str) -> io::Result<()> {
        let group = self.prefixes.get(local(timer));
        let is_it = |h: &Held| Some(&h.group) == group && h.settles;
        match self.held.take_if(|h| is_it(h)) {
            Some(held) => self.finish(out, daemon, held),
            None => Ok(()),
        }
    }

    /// Change the order, and tell the app.
    fn finish(&mut self, out: Out, daemon: &mut Daemon, held: Held) -> io::Result<()> {
        let Some(group) = self.pieces.get_mut(&held.group) else {
            return Ok(());
        };
        let mut order = group.order();
        let item = &held.names[held.from];
        put(&mut order, item, &held.names[held.to], held.to > held.from);
        group.props.insert("order".to_owned(), order.join("\n"));
        // The others aren't anything that the app keeps.
        order.retain(|n| held.names.contains(n));
        let order = order.join("\n");
        frame(out, |em| {
            self.arrange(em, &held.group)?;
            if held.to == held.from {
                return Ok(());
            }
            let mut props = vec![Prop::val("order", order), Prop::val("item", item.clone())];
            props.extend(held.seat.map(|seat| Prop::val("seat", seat)));
            em.event("reorder", daemon.next_seq("reorder"), &held.group, &props)
        })
    }
}
