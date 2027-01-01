//! Buttons that come out at the side of a row of a `list-view` when a finger moves it. See “Swiping rows” in
//! `LISTS.md`.
//!
//! The buttons are next to the row, not in it or behind it, and only exist while they can be seen. So a list
//! looks the same as without them, and rows don't need a background.

use std::io;
use std::time::Instant;

use byo::Prop;
use byo::emitter::Emitter;
use byo_kit::motion::{FIRM, Point, STARTS, Track, lands};

use super::{Lists, Out, along, local, px, text};
use crate::bars::Answer;
use crate::phone;

/// How much there can be next to a row, until the edge of its list
const BESIDE: f64 = 12.0;
/// How wide a button is, in pixels
const BUTTON: f64 = 74.0;

/// There is no space for more, and nobody would find them.
const MOST: usize = 3;

/// How much of a row someone has to move for the first one to be done at once
const LONG: f64 = 0.6;

/// How much more a finger has to go to the side than up or down
const STEEP: f64 = 1.5;

/// How long it takes until a row is where it belongs, and how long an app has to take one away, in milliseconds
const SETTLES: u64 = 350;
const WAITS: u64 = 1500;

/// Our parts begin like this, with the number of the button after it.
const PART: &str = "do";

/// What can be done with a row
#[derive(Debug, Clone, PartialEq)]
struct Action {
    name: String,
    label: String,
    icon: String,
    is_dangerous: bool,
}

/// `delete=Delete,sf:trash,danger`, one per line
fn read(actions: &str) -> Vec<Action> {
    let read = |line: &str| {
        let (name, rest) = line.trim().split_once('=')?;
        let mut parts = rest.split(',').map(str::trim);
        let mut action = Action {
            name: name.to_owned(),
            label: parts.next()?.to_owned(),
            icon: String::new(),
            is_dangerous: false,
        };
        for part in parts {
            match part {
                "danger" => action.is_dangerous = true,
                icon => action.icon = icon.to_owned(),
            }
        }
        Some(action)
    };
    actions.lines().filter_map(read).take(MOST).collect()
}

/// A finger on a row, of which it isn't clear yet what it does
struct Touch {
    pointer: String,
    item: String,
    from: (f64, f64),
    /// It is for something else, such as closing what is open.
    is_other: bool,
}

/// The row whose buttons one sees
struct Swipe {
    item: String,
    list: String,
    index: usize,
    /// Those at its end, and at its start
    ends: Vec<Action>,
    starts: Vec<Action>,
    width: f64,
    /// Where it was when the fingers came, how far they have moved it, and where it is
    base: f64,
    moved: f64,
    at: f64,
    track: Track,
    /// Who moves it now
    held_by: Option<String>,
    /// It goes back, and is forgotten then.
    is_closing: bool,
}

#[derive(Default)]
pub struct Swipes {
    touch: Option<Touch>,
    swipe: Option<Swipe>,
}

impl Swipes {
    /// Whether this row is moved
    pub fn is_about(&self, item: &str) -> bool {
        self.swipe.as_ref().is_some_and(|s| s.item == item)
    }

    pub fn is_in(&self, list: &str) -> bool {
        self.swipe.as_ref().is_some_and(|s| s.list == list)
    }
}

impl Swipe {
    /// Those that one sees if it is at `at`: at the end if it is moved to the left
    fn shown(&self, at: f64) -> &[Action] {
        if at < 0.0 { &self.ends } else { &self.starts }
    }

    /// How far it is moved if it stays open at this side
    fn open(&self, at: f64) -> f64 {
        (self.shown(at).len() as f64 * BUTTON).copysign(at)
    }

    /// Whether the first one is done if someone lets go now
    fn is_long(&self) -> bool {
        let far = (self.width * LONG).max(self.open(self.at).abs() + BUTTON / 2.0);
        !self.shown(self.at).is_empty() && self.at.abs() >= far.min(self.width * 0.9)
    }

    fn go(&mut self, moved: f64) {
        self.moved = moved;
        let at = (self.base + moved).clamp(-self.width, self.width);
        // Without buttons at that side, it only gives way a bit.
        self.at = match self.shown(at).is_empty() {
            true => byo_kit::motion::rubber(at, 20.0),
            false => at,
        };
    }
}

impl Lists {
    /// What the app wants for a row: what that says itself counts more than what its list says.
    fn actions(&self, item: &str, name: &str) -> Vec<Action> {
        let Some(item) = self.items.get(item) else {
            return Vec::new();
        };
        let list = self.lists.get(&item.list);
        let of_list = || list.and_then(|l| l.props.get(name)).map(String::as_str);
        let own = item.swipes.get(name).map(String::as_str);
        read(own.or_else(of_list).unwrap_or_default())
    }

    /// Whether a row can be swiped at all
    pub(super) fn can_swipe(&self, item: &str) -> bool {
        let is_list = self.items.get(item).and_then(|i| self.lists.get(&i.list));
        is_list.is_some_and(|l| !l.is_grid())
            && ["swipe", "swipe-start"]
                .iter()
                .any(|name| !self.actions(item, name).is_empty())
    }

    /// Something happens to a row, or to one of its buttons. `None` if that isn't about swiping.
    pub fn on_swipe(
        &mut self,
        out: Out,
        kind: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<Answer>> {
        let Some((item, button)) = self.part_of(part) else {
            // Next to the rows
            let closes = kind == "pointerdown" && self.is_open();
            let is_in = |id: &String| self.swipes.is_in(id);
            if closes && self.parts.get(local(part)).is_some_and(is_in) {
                self.close(out)?;
                return Ok(Some(true.into()));
            }
            return Ok(None);
        };
        if let Some(button) = button {
            if kind == "click" {
                self.act(out, button, props)?;
            }
            return Ok(Some(true.into()));
        }
        let pointer = text(props, "pointer-id");
        let is_ours = |touch: &&mut Touch| touch.pointer == pointer;
        match kind {
            "pointerdown" if self.is_open() => {
                // Whatever is pressed, it only closes what is open. The row itself can be moved on.
                let is_same = self.swipes.swipe.as_ref().is_some_and(|s| s.item == item);
                self.swipes.touch = Some(Touch {
                    pointer: pointer.to_owned(),
                    item,
                    from: along(props),
                    is_other: !is_same,
                });
                if !is_same {
                    self.close(out)?;
                }
                Ok(Some(true.into()))
            }
            "pointerdown" => {
                let is_primary = matches!(text(props, "button"), "" | "0");
                let is_finger = phone::is_finger(self.is_on_phone(&item), props);
                let can = is_primary && is_finger && self.can_swipe(&item);
                self.swipes.touch = can.then(|| Touch {
                    pointer: pointer.to_owned(),
                    item,
                    from: along(props),
                    is_other: false,
                });
                Ok(None)
            }
            "pointermove" => {
                let to = along(props);
                if let Some(swipe) = &mut self.swipes.swipe
                    && swipe.held_by.as_deref() == Some(pointer)
                    && let Some(touch) = self.swipes.touch.as_mut().filter(is_ours)
                {
                    let moved = to.0 - touch.from.0;
                    swipe.go(moved);
                    swipe.track.add(Instant::now(), Point { x: moved, y: 0.0 });
                    self.show(out, None)?;
                    return Ok(Some(true.into()));
                }
                let Some(touch) = self.swipes.touch.as_mut().filter(is_ours) else {
                    return Ok(None);
                };
                let (x, y) = (to.0 - touch.from.0, to.1 - touch.from.1);
                if touch.is_other || x.abs().max(y.abs()) < STARTS {
                    return Ok(Some(true.into()));
                }
                if x.abs() < y.abs() * STEEP {
                    self.swipes.touch = None;
                    return Ok(None);
                }
                // What it took to find that out doesn't move the row.
                touch.from.0 += STARTS.copysign(x);
                let (item, x) = (touch.item.clone(), to.0 - touch.from.0);
                if !self.start(&mut *out, &item, pointer)? {
                    return Ok(None);
                }
                if let Some(swipe) = &mut self.swipes.swipe {
                    swipe.go(x);
                }
                self.show(out, None)?;
                Ok(Some(Answer {
                    handled: true,
                    captures: true,
                    action: None,
                }))
            }
            "pointerup" | "pointercancel" | "lostpointercapture" => {
                let touch = self.swipes.touch.take_if(|t| t.pointer == pointer);
                if self.is_held_by(pointer) {
                    self.let_go(out, kind == "pointerup", props)?;
                    return Ok(Some(true.into()));
                }
                let Some(_) = touch.filter(|_| self.swipes.swipe.is_some()) else {
                    return Ok(None);
                };
                // A tap on the open row closes it.
                self.close(out)?;
                Ok(Some(true.into()))
            }
            _ => Ok(None),
        }
    }

    /// Two fingers on a touchpad move something to the side over a list. Returns whether that swipes a row.
    pub fn on_swipe_scroll(&mut self, out: Out, id: &str, props: &[Prop]) -> io::Result<bool> {
        let who = format!("touchpad {}", text(props, "seat"));
        let number = |name| text(props, name).parse::<f64>().unwrap_or(0.0);
        match text(props, "phase") {
            "move" => {}
            "end" if self.is_held_by(&who) => {
                return self.let_go(out, true, props).map(|()| true);
            }
            _ => return Ok(false),
        }
        let (x, y) = (number("delta-x"), number("delta-y"));
        if !self.is_held_by(&who) {
            if x.abs() <= y.abs() * STEEP {
                // It scrolls, so the row isn't there any more.
                self.close(out)?;
                return Ok(false);
            }
            let Some(list) = self.lists.get(id).filter(|l| !l.is_grid()) else {
                return Ok(false);
            };
            let at = (number("y") + list.scroll - list.space.top) / list.item_height();
            let mut items = self.items.iter();
            let is_there = |i: &super::Item| i.list == id && at >= 0.0 && i.index == at as usize;
            let Some(item) = items.find(|(_, i)| is_there(i)).map(|(id, _)| id.clone()) else {
                return Ok(false);
            };
            // Away from the start, it is for whatever is around the list, unless this has something there.
            let is_same = self.swipes.swipe.as_ref().is_some_and(|s| s.item == item);
            let name = if x < 0.0 { "swipe" } else { "swipe-start" };
            if (!is_same && self.actions(&item, name).is_empty())
                || !self.start(&mut *out, &item, &who)?
            {
                return Ok(false);
            }
        }
        if let Some(swipe) = &mut self.swipes.swipe {
            swipe.go(swipe.moved + x);
            let moved = swipe.moved;
            swipe.track.add(Instant::now(), Point { x: moved, y: 0.0 });
        }
        self.show(out, None)?;
        Ok(true)
    }

    /// The row that a part of an expansion belongs to, and which of its buttons that is
    fn part_of(&self, part: &str) -> Option<(String, Option<usize>)> {
        let part = local(part);
        if let Some(item) = self.parts.get(part).filter(|i| self.items.contains_key(*i)) {
            return Some((item.clone(), None));
        }
        let swipe = self.swipes.swipe.as_ref()?;
        let prefix = &self.items.get(&swipe.item)?.prefix;
        let rest = part.strip_prefix(prefix.as_str())?.strip_prefix('-')?;
        let button = rest.strip_prefix(PART)?.parse().ok()?;
        Some((swipe.item.clone(), Some(button)))
    }

    fn is_open(&self) -> bool {
        self.swipes.swipe.as_ref().is_some_and(|s| !s.is_closing)
    }

    fn is_held_by(&self, who: &str) -> bool {
        let swipe = self.swipes.swipe.as_ref();
        swipe.is_some_and(|s| s.held_by.as_deref() == Some(who))
    }

    /// Someone begins to move a row. Returns whether it can be moved.
    fn start(&mut self, out: Out, item: &str, who: &str) -> io::Result<bool> {
        if let Some(swipe) = self.swipes.swipe.as_mut().filter(|s| s.item == item) {
            (swipe.base, swipe.moved) = (swipe.at, 0.0);
            swipe.track = Track::default();
            swipe.held_by = Some(who.to_owned());
            swipe.is_closing = false;
            return Ok(true);
        }
        if !self.can_swipe(item) {
            return Ok(false);
        }
        self.forget(&mut *out)?;
        let (ends, starts) = (
            self.actions(item, "swipe"),
            self.actions(item, "swipe-start"),
        );
        let Some(row) = self.items.get(item) else {
            return Ok(false);
        };
        let width = self.lists.get(&row.list).map_or(0.0, |l| l.size.0);
        if width <= 0.0 {
            return Ok(false);
        }
        self.swipes.swipe = Some(Swipe {
            item: item.to_owned(),
            list: row.list.clone(),
            index: row.index,
            ends,
            starts,
            width,
            base: 0.0,
            moved: 0.0,
            at: 0.0,
            track: Track::default(),
            held_by: Some(who.to_owned()),
            is_closing: false,
        });
        // It isn't pressed any more.
        if let Some(list) = self.lists.get_mut(&self.items[item].list) {
            (list.touched, list.pressed) = (None, None);
        }
        Ok(true)
    }

    /// The fingers are gone.
    fn let_go(&mut self, out: Out, is_done: bool, props: &[Prop]) -> io::Result<()> {
        let now = Instant::now();
        let Some(swipe) = &mut self.swipes.swipe else {
            return Ok(());
        };
        swipe.held_by = None;
        let speed = swipe.track.speed(now).x;
        if is_done && swipe.is_long() {
            return self.act(out, 0, props);
        }
        let open = swipe.open(swipe.at);
        let far = lands(swipe.at, speed);
        let stays = is_done && open != 0.0 && far / open >= 0.5;
        if stays {
            swipe.at = open;
            return self.show(out, Some(speed));
        }
        swipe.at = 0.0;
        swipe.is_closing = true;
        self.show(&mut *out, Some(speed))?;
        self.arm(out, SETTLES)
    }

    /// One of the buttons was pressed, or the first one was swiped far enough.
    fn act(&mut self, out: Out, button: usize, props: &[Prop]) -> io::Result<()> {
        let Some(swipe) = &mut self.swipes.swipe else {
            return Ok(());
        };
        let Some(action) = swipe.shown(swipe.at).get(button).cloned() else {
            return Ok(());
        };
        let mut press = vec![
            Prop::val("action", action.name),
            Prop::val("index", swipe.index.to_string()),
        ];
        press.extend(props.iter().filter(|p| p.key() == "seat").cloned());
        let list = swipe.list.clone();
        // What someone deletes is already gone, unless the app doesn't do it.
        let goes = action.is_dangerous && swipe.is_long();
        swipe.at = if goes {
            // Lists have a bit of space at their sides.
            (swipe.width + BESIDE).copysign(swipe.at)
        } else {
            0.0
        };
        swipe.is_closing = true;
        self.show(&mut *out, Some(0.0))?;
        self.arm(&mut *out, if goes { WAITS } else { SETTLES })?;
        self.event(out, "press", &list, &press)
    }

    /// Go back to where it belongs.
    pub fn close(&mut self, out: Out) -> io::Result<()> {
        let swipe = self.swipes.swipe.as_mut().filter(|s| !s.is_closing);
        let Some(swipe) = swipe.filter(|s| s.held_by.is_none()) else {
            return Ok(());
        };
        swipe.at = 0.0;
        swipe.is_closing = true;
        self.show(&mut *out, Some(0.0))?;
        self.arm(out, SETTLES)
    }

    fn arm(&self, out: Out, delay: u64) -> io::Result<()> {
        let Some(row) = self.swiped_row() else {
            return Ok(());
        };
        let delay = [Prop::val("delay", delay.to_string())];
        Emitter::new(out).frame(|em| em.upsert("timer", &format!("{}-swiped", row.prefix), &delay))
    }

    fn swiped_row(&self) -> Option<&super::Item> {
        self.items.get(&self.swipes.swipe.as_ref()?.item)
    }

    /// The timer of the row with this prefix. By now it is where it belongs, or the app wants to keep it.
    pub fn on_swiped(&mut self, out: Out, prefix: &str) -> io::Result<()> {
        if self.swiped_row().is_none_or(|row| row.prefix != prefix) {
            return Ok(());
        }
        let Some(swipe) = self.swipes.swipe.as_mut().filter(|s| s.is_closing) else {
            return Ok(());
        };
        if swipe.at == 0.0 {
            return self.forget(out);
        }
        swipe.at = 0.0;
        self.show(&mut *out, Some(0.0))?;
        self.arm(out, SETTLES)
    }

    /// Without the buttons, at once
    pub(super) fn forget(&mut self, out: Out) -> io::Result<()> {
        let kind = |row: &super::Item| self.lists.get(&row.list).map_or("view", super::List::row);
        let row = self.swiped_row().map(|row| (row.prefix.clone(), kind(row)));
        self.swipes.swipe = None;
        let Some((prefix, kind)) = row else {
            return Ok(());
        };
        let still = [Prop::remove("translate-start"), Prop::remove("transition")];
        Emitter::new(out).frame(|em| {
            em.patch(kind, &format!("{prefix}-root"), &still)?;
            em.destroy("view", &format!("{prefix}-swipes"))
        })
    }

    /// A row is drawn again. If it is another one of the app's things now, nothing about it is open.
    pub(super) fn swiped(&mut self, item: &str, index: usize) -> Option<Prop> {
        let swipe = self.swipes.swipe.as_ref().filter(|s| s.item == item)?;
        (swipe.index == index).then(|| px("translate-start", swipe.at))
    }

    /// Show where the row is, and its buttons next to it. With a speed, it goes there by itself.
    fn show(&self, out: Out, speed: Option<f64>) -> io::Result<()> {
        let (Some(swipe), Some(row)) = (&self.swipes.swipe, self.swiped_row()) else {
            return Ok(());
        };
        let Some(list) = self.lists.get(&swipe.list) else {
            return Ok(());
        };
        let part = |name: &str| format!("{}-{name}", row.prefix);
        let moves = |name: &str, speed: f64| match speed == 0.0 {
            true => format!("{name} {}", FIRM.name()),
            false => format!("{name} {} velocity({speed:.0})", FIRM.name()),
        };
        let transition = |name: &str, turn: f64| match speed {
            Some(speed) => Prop::val("transition", moves(name, speed * turn)),
            None => Prop::remove("transition"),
        };
        // While it goes back to its place, those of the side where it was stay.
        let from = if swipe.at == 0.0 {
            swipe.base + swipe.moved
        } else {
            swipe.at
        };
        let is_at_end = from < 0.0;
        let actions = swipe.shown(from);
        let is_long = swipe.is_long();
        let side = match is_at_end {
            true => "end-0 flex-row-reverse",
            false => "start-0 flex-row",
        };
        let mut props = vec![
            Prop::val(
                "class",
                format!("absolute flex overflow-clip skin-list-item {side}"),
            ),
            px("top", row.index as f64 * list.item_height()),
            px("height", list.item_height()),
            px("width", swipe.at.abs()),
        ];
        let grows = if is_at_end { -1.0 } else { 1.0 };
        props.extend(speed.map(|_| transition("width", grows)));
        let place = [
            px("translate-start", swipe.at),
            transition("translate-start", 1.0),
        ];
        Emitter::new(out).frame(|em| {
            em.patch(list.row(), &part("root"), &place)?;
            let content = format!("{}-content", list.prefix);
            em.patch_with("view", &content, &[] as &[Prop], |em| {
                em.upsert_with("view", &part("swipes"), &props, |em| {
                    for (i, action) in actions.iter().enumerate() {
                        // The first one takes all the space if it would be done now.
                        let width = match (i, is_long) {
                            (0, _) => "flex-1",
                            (_, true) => "w-0",
                            (_, false) => "flex-1",
                        };
                        let color = match (action.is_dangerous, i) {
                            (true, _) => "bg-danger",
                            (_, 0) => "bg-accent",
                            _ => "bg-control-pressed",
                        };
                        let label = match (action.is_dangerous, i) {
                            (true, _) => "text-on-danger",
                            (_, 0) => "text-on-accent",
                            _ => "text-fg",
                        };
                        let look = format!(
                            "h-full {width} min-w-0 flex flex-col items-center justify-center \
                             gap-[2px] overflow-clip transition-all duration-150 {color}"
                        );
                        let button = [
                            Prop::val("class", look),
                            Prop::val("events", "click, pointerdown"),
                            Prop::val("aria-label", action.label.clone()),
                        ];
                        em.upsert_with("view", &part(&format!("{PART}{i}")), &button, |em| {
                            if !action.icon.is_empty() {
                                let icon = [
                                    Prop::val("name", action.icon.clone()),
                                    Prop::val("size", "20"),
                                    Prop::val("class", "shrink-0 pointer-events-none"),
                                ];
                                em.upsert("icon", &part(&format!("{PART}{i}-icon")), &icon)?;
                            }
                            let label = [
                                Prop::val("content", action.label.clone()),
                                Prop::val(
                                    "class",
                                    format!(
                                        "text-xs whitespace-nowrap pointer-events-none {label}"
                                    ),
                                ),
                            ];
                            em.upsert("text", &part(&format!("{PART}{i}-label")), &label)
                        })?;
                    }
                    Ok(())
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn swipe(at: f64) -> Swipe {
        let ends = read("delete=Delete,sf:trash,danger\nflag=Flag,sf:flag");
        let mut swipe = Swipe {
            item: String::new(),
            list: String::new(),
            index: 0,
            ends,
            starts: Vec::new(),
            width: 390.0,
            base: 0.0,
            moved: 0.0,
            at: 0.0,
            track: Track::default(),
            held_by: None,
            is_closing: false,
        };
        swipe.go(at);
        swipe
    }

    #[test]
    fn what_apps_say() {
        let all = read("delete=Delete,sf:trash fd:user-trash,danger\n\nread=Mark as Read\nx");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].icon, "sf:trash fd:user-trash");
        assert!(all[0].is_dangerous && !all[1].is_dangerous);
        assert_eq!(all[1].label, "Mark as Read");
        assert_eq!(read("a=A\nb=B\nc=C\nd=D").len(), MOST);
    }

    #[test]
    fn how_far() {
        assert_eq!(swipe(-100.0).at, -100.0);
        assert_eq!(swipe(-100.0).open(-1.0), -148.0);
        assert!(!swipe(-200.0).is_long());
        assert!(swipe(-240.0).is_long());
        assert_eq!(swipe(-900.0).at, -390.0);
        // There is nothing at the other side.
        assert!(swipe(100.0).at < 20.0);
        assert!(!swipe(300.0).is_long());
    }
}
