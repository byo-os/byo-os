//! What is on the shelf, and what happens to it.
//!
//! Most things are only *held*: their `drag` goes on, and its picture is in a `hold` object of ours. The compositor
//! doesn't tell whoever let someone drag them. Others are *kept*: we have taken a copy, and make a `drag` of our own.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use byo::mime::{self, TEXT};
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, trn};

use crate::draw;
use crate::kept::{FILES, Kept, Taken, list_in, types_of, wanted};
use crate::settings::{self, Settings, Shows};

/// How far something that is pressed has to move until it is dragged
const FAR: f64 = 4.0;

/// How long the shelf stays after a drag has ended somewhere else. What was dropped on it arrives after that.
const LINGERS: Duration = Duration::from_millis(700);

/// How long someone can take to give us their data
const SLOW: Duration = Duration::from_secs(10);

/// How long someone can take to get what we have given them
const TAKING: Duration = Duration::from_secs(60);

/// How often the glow goes somewhere else while something is dragged
const DRIFTS: Duration = Duration::from_secs(3);

pub enum What {
    /// The `drag` of someone else, by its ID
    Held(String),
    Kept(Kept),
}

pub struct Item {
    pub number: u64,
    pub name: String,
    pub types: Vec<String>,
    pub what: What,
    /// Someone drags it now.
    pub is_away: bool,
    /// Its data isn't there yet.
    pub is_loading: bool,
}

/// What someone has pressed
#[derive(Debug, Clone, Copy, PartialEq)]
enum On {
    Item(u64),
    All,
}

struct Press {
    on: On,
    at: (f64, f64),
}

/// A `drag` of ours
struct Own {
    on: On,
    items: Vec<u64>,
    /// It was dropped, and nobody waits for it any longer than that.
    until: Option<Instant>,
}

/// What an answer to `?paste` is for
enum Asked {
    /// A copy of an item, in this type
    Copy {
        item: u64,
        kind: String,
        is_inline: bool,
    },
    /// The files of one item, for all of them together: the number of the request, and which one it is
    Files(u64, usize),
}

/// Someone wants the files of several items.
struct Merge {
    lists: Vec<Option<String>>,
    until: Instant,
}

/// A copy that isn't complete
struct Copying {
    item: u64,
    drag: String,
    until: Instant,
}

pub struct Shelf {
    out: SharedOut,
    client: String,
    pub settings: Settings,
    pub items: Vec<Item>,
    pub screen: (f64, f64),
    /// Someone wants to have it there although there is nothing on it.
    pub is_pinned: bool,
    /// Something is dragged that could be put on it.
    pub is_dragging: bool,
    is_revealed: bool,
    hides_at: Option<Instant>,
    /// Something is right over it.
    pub is_over: bool,
    has_motion: bool,
    /// Where the glow is
    pub is_other_side: bool,
    drifts_at: Option<Instant>,
    is_open: bool,
    parts: draw::All,
    pressed: Option<Press>,
    drags: HashMap<String, Own>,
    copying: Vec<Copying>,
    merges: HashMap<u64, Merge>,
    asked: HashMap<u64, Asked>,
    /// For items, drags and requests
    next: u64,
    now: Instant,
}

/// An ID without the client
fn local(id: &str) -> &str {
    id.split_once(':').map_or(id, |(_, local)| local)
}

/// What to call something that has no name
fn kind_of(types: &[String]) -> &'static str {
    let has = |wanted| mime::choose(types, wanted).is_some();
    if has(FILES) {
        tr!("Files")
    } else if has("image/*") {
        tr!("Image")
    } else if has("application/x-color") {
        tr!("Color")
    } else if has("text/vcard") {
        tr!("Contact")
    } else if has(TEXT) || has("text/*") {
        tr!("Text")
    } else {
        // Translators: Something on the shelf, if nobody knows what kind of thing it is
        tr!("Item")
    }
}

impl Shelf {
    pub fn new(out: SharedOut, client: String) -> Self {
        Self {
            out,
            client,
            settings: Settings::default(),
            items: Vec::new(),
            screen: (1280.0, 800.0),
            is_pinned: false,
            is_dragging: false,
            is_revealed: false,
            hides_at: None,
            is_over: false,
            has_motion: true,
            is_other_side: false,
            drifts_at: None,
            is_open: false,
            parts: draw::All::default(),
            pressed: None,
            drags: HashMap::new(),
            copying: Vec::new(),
            merges: HashMap::new(),
            asked: HashMap::new(),
            next: 0,
            now: Instant::now(),
        }
    }

    pub fn start(&self) {
        self.out.batch(|em| {
            em.observe_many(&["appearance"])?;
            settings::wishes().try_for_each(|(id, props)| em.upsert("setting", &id, &props))
        });
        byo_kit::formats::observe(&self.out);
        self.page(draw::frame);
        self.listen();
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Have the compositor say when something is dragged, and have the shortcut.
    fn listen(&self) {
        let edge = if self.settings.is_left() {
            "left"
        } else {
            "right"
        };
        self.page(|page| {
            page.put("drag-watcher", "watcher", &[val("edge", edge)]);
            let keys = self.settings.shortcut.trim();
            let mut props = vec![val("keys", keys)];
            props.extend(keys.is_empty().then(|| flag("disabled")));
            page.put("shortcut", "toggle", &props);
        });
    }

    /// Whether an object is ours, as others see it
    fn is_own(&self, id: &str) -> bool {
        id.split_once(':')
            .is_none_or(|(client, _)| client == self.client)
    }

    fn item(&mut self, number: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.number == number)
    }

    // -- Showing it -----------------------------------------------------------

    fn is_wanted(&self) -> bool {
        let is_shown = self.is_pinned || self.is_revealed || self.hides_at.is_some();
        is_shown || !self.items.is_empty()
    }

    /// Whether all that is there can be dragged at once
    pub fn has_all(&self) -> bool {
        let is_file = |i: &Item| !i.is_loading && mime::choose(&i.types, FILES).is_some();
        self.items.len() > 1 && self.items.iter().all(is_file)
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        if self.is_wanted() != self.is_open {
            self.is_open = !self.is_open;
            self.parts = draw::All::default();
            match self.is_open {
                true => draw::open(self, &mut page),
                false => page.remove("view", "place"),
            }
        }
        if self.is_open {
            let mut parts = std::mem::take(&mut self.parts);
            draw::all(self, &mut parts, &mut page);
            self.parts = parts;
        }
        page.send(&self.out);
    }

    /// Put it where it belongs now, if it is there.
    fn move_there(&mut self) {
        if self.is_open {
            self.page(|page| draw::place(self, page));
        }
    }

    fn set_over(&mut self, is_over: bool) {
        if self.is_over != is_over {
            self.is_over = is_over;
            self.move_there();
        }
    }

    fn toggle(&mut self) {
        // What is on it doesn't go away.
        self.is_pinned = !self.is_pinned && self.items.is_empty();
        self.draw();
    }

    // -- What is dragged elsewhere --------------------------------------------

    /// `!dragwatch`
    fn watch(&mut self, props: &[Prop]) {
        let drag = get(props, "drag").unwrap_or_default();
        let shows = self.settings.shows;
        match get(props, "what") {
            Some("end") => {
                if self.is_revealed {
                    self.hides_at = Some(self.now + LINGERS);
                }
                (self.is_dragging, self.is_revealed) = (false, false);
                self.drifts_at = None;
                self.set_over(false);
            }
            // Some only make sense where they are from.
            _ if self.is_own(drag) || get(props, "hold") == Some("none") => return,
            Some("start") => {
                self.is_dragging = true;
                self.is_revealed = shows == Shows::Always;
            }
            Some("shake" | "edge") => self.is_revealed |= shows != Shows::Never,
            _ => return,
        }
        if self.is_dragging && self.is_wanted() && self.has_motion && self.drifts_at.is_none() {
            self.drifts_at = Some(self.now);
        }
        self.draw();
    }

    /// What we would do with something that is over the shelf
    fn action_for(&self, props: &[Prop]) -> Option<&'static str> {
        let drag = get(props, "drag").filter(|d| !self.is_own(d))?;
        // It may be one of those that are here already. That changes nothing.
        let is_held = |i: &Item| matches!(&i.what, What::Held(id) if id == drag);
        if self.items.iter().any(is_held) {
            return Some("hold");
        }
        match get(props, "hold") {
            None => Some("hold"),
            Some("copy") => {
                let actions = get(props, "actions").unwrap_or("copy");
                let can_copy = actions.split(',').any(|a| a.trim() == "copy");
                // Nobody should keep what is secret.
                (can_copy && !has(props, "secret")).then_some("copy")
            }
            Some(_) => None,
        }
    }

    fn dropped(&mut self, props: &[Prop]) {
        self.set_over(false);
        let Some(drag) = get(props, "drag").map(str::to_owned) else {
            return;
        };
        let types = types_of(props);
        let name = match get(props, "name") {
            Some(name) if !name.trim().is_empty() && !has(props, "secret") => name.to_owned(),
            _ => kind_of(&types).to_owned(),
        };
        let is_held = get(props, "action") == Some("hold");
        let number = self.number();
        self.items.push(Item {
            number,
            name,
            types: types.clone(),
            what: match is_held {
                true => What::Held(drag.clone()),
                false => What::Kept(Kept::default()),
            },
            is_away: false,
            is_loading: !is_held,
        });
        self.is_pinned = false;
        if !is_held {
            for kind in wanted(&types) {
                self.ask_for(number, &drag, kind, false);
            }
            let until = self.now + SLOW;
            self.copying.push(Copying {
                item: number,
                drag,
                until,
            });
            self.finish_copies();
        }
        self.draw();
    }

    // -- Copies ---------------------------------------------------------------

    fn ask_for(&mut self, item: u64, drag: &str, kind: String, is_inline: bool) {
        let seq = self.number();
        let mut props = vec![val("type", &*kind)];
        props.extend(is_inline.then(|| flag("inline")));
        let asked = Asked::Copy {
            item,
            kind,
            is_inline,
        };
        self.asked.insert(seq, asked);
        self.out.batch(|em| em.request("paste", seq, drag, &props));
    }

    fn answer(&mut self, seq: u64, props: &[Prop]) {
        match self.asked.remove(&seq) {
            Some(Asked::Copy {
                item,
                kind,
                is_inline,
            }) => {
                let drag = self.copying.iter().find(|c| c.item == item);
                let drag = drag.map(|c| c.drag.clone());
                let Some(What::Kept(kept)) = self.item(item).map(|i| &mut i.what) else {
                    // Someone has let go of it already.
                    return self.finish_copies();
                };
                if kept.take(&kind, props) == Taken::Elsewhere
                    && !is_inline
                    && let Some(drag) = drag
                {
                    self.ask_for(item, &drag, kind, true);
                }
                self.finish_copies();
            }
            Some(Asked::Files(request, index)) => {
                let Some(merge) = self.merges.get_mut(&request) else {
                    return;
                };
                match list_in(props) {
                    Some(list) => merge.lists[index] = Some(list),
                    // A part of them would look like all of them.
                    None => return self.fail(request),
                }
                self.finish_merge(request);
            }
            None => {}
        }
    }

    /// Tell those whose data we have, or won't get any more.
    fn finish_copies(&mut self) {
        let is_waiting = |asked: &HashMap<u64, Asked>, number: u64| {
            let mut asked = asked.values();
            asked.any(|a| matches!(a, Asked::Copy { item, .. } if *item == number))
        };
        let (asked, now) = (&self.asked, self.now);
        let is_done = |c: &mut Copying| c.until <= now || !is_waiting(asked, c.item);
        let done: Vec<Copying> = self.copying.extract_if(.., is_done).collect();
        if done.is_empty() {
            return;
        }
        for Copying { item, drag, .. } in done {
            self.asked
                .retain(|_, a| !matches!(a, Asked::Copy { item: i, .. } if *i == item));
            let mut is_there = false;
            if let Some(found) = self.item(item) {
                let is_nameless = found.name == kind_of(&found.types);
                if let What::Kept(kept) = &mut found.what {
                    kept.sort(&found.types);
                    found.types = kept.types();
                    is_there = !kept.is_empty();
                    if let Some(known) = name_of(kept).filter(|_| is_nameless) {
                        found.name = known;
                    }
                }
                found.is_loading = false;
            }
            let action = is_there.then(|| val("action", "copy"));
            self.page(|page| page.message("dropped", &drag, action.as_slice()));
            if !is_there {
                self.items.retain(|i| i.number != item);
            }
        }
        self.draw();
    }

    // -- What someone takes from it -------------------------------------------

    fn press_event(&mut self, on: On, kind: &str, props: &[Prop]) -> bool {
        let side = |name| number(props, name).unwrap_or(0.0);
        let at = (side("client-x"), side("client-y"));
        match kind {
            "pointerdown" => {
                let is_primary = matches!(get(props, "button"), None | Some("0"));
                let is_ready = match on {
                    On::Item(item) => self.item(item).is_some_and(|i| !i.is_loading),
                    On::All => true,
                };
                self.pressed = (is_primary && is_ready).then_some(Press { on, at });
            }
            "pointermove" | "pointerleave" => {
                let Some(press) = self.pressed.as_ref().filter(|p| p.on == on) else {
                    return false;
                };
                let is_far = (at.0 - press.at.0).hypot(at.1 - press.at.1) >= FAR;
                // Something that leaves doesn't say which buttons are down. It would have been released on it.
                if kind == "pointermove" && !has(props, "buttons") {
                    self.pressed = None;
                } else if is_far || kind == "pointerleave" {
                    self.pressed = None;
                    self.carry(on, props);
                }
            }
            "pointerup" => self.pressed = None,
            _ => return false,
        }
        true
    }

    /// It follows the pointer from now on.
    fn carry(&mut self, on: On, props: &[Prop]) {
        if let On::Item(number) = on
            && let Some(item) = self.item(number)
        {
            item.is_away = true;
            if matches!(item.what, What::Held(_)) {
                self.page(|page| page.message("carry", &format!("h{number}"), &[]));
                return self.draw();
            }
        }
        let items: Vec<u64> = match on {
            On::Item(number) => vec![number],
            On::All => self.items.iter().map(|i| i.number).collect(),
        };
        let id = format!("d{}", self.number());
        let shown = self.items.iter().find(|i| items.contains(&i.number));
        let Some(shown) = shown else {
            return;
        };
        let (types, name) = match on {
            On::Item(_) => (shown.types.join(","), shown.name.clone()),
            On::All => (
                FILES.to_owned(),
                trn!("{count} item", "{count} items", items.len()),
            ),
        };
        let mut drag = vec![
            val("types", types),
            // The original isn't here, so it can't be moved.
            val("actions", "copy"),
            val("x", "10"),
            val("y", "10"),
        ];
        if on != On::All {
            drag.push(val("name", &*name));
        }
        drag.extend(get(props, "seat").map(|seat| val("seat", seat)));
        self.page(|page| draw::dragged(&id, &drag, &name, shown, on == On::All, page));
        let own = Own {
            on,
            items,
            until: None,
        };
        self.drags.insert(id, own);
        self.draw();
    }

    /// `!dragend` for a `hold`: what became of the `drag` in it
    fn held_ended(&mut self, number: u64, props: &[Prop]) {
        if has(props, "gone") || get(props, "action").is_some() {
            return self.remove(number);
        }
        if let Some(item) = self.item(number) {
            item.is_away = false;
            self.draw();
        }
    }

    /// `!dragend` for a `drag` of ours
    fn own_ended(&mut self, id: &str, props: &[Prop]) {
        if get(props, "action").is_none_or(str::is_empty) {
            return self.finish(id, false);
        }
        let until = self.now + TAKING;
        if let Some(own) = self.drags.get_mut(id) {
            own.until = Some(until);
        }
    }

    /// Someone has it, or doesn't want it. In this case, it is there again.
    fn finish(&mut self, id: &str, is_taken: bool) {
        let Some(own) = self.drags.remove(id) else {
            return;
        };
        self.page(|page| page.remove("drag", id));
        for number in own.items {
            if is_taken {
                self.remove(number);
            } else if own.on != On::All
                && let Some(item) = self.item(number)
            {
                item.is_away = false;
            }
        }
        self.draw();
    }

    /// Let go of something. If it was only held, its source thinks that nobody took it.
    fn remove(&mut self, number: u64) {
        self.items.retain(|i| i.number != number);
        self.draw();
    }

    fn clear(&mut self) {
        self.items.clear();
        self.is_pinned = false;
        self.draw();
    }

    // -- What others want of our own drags --------------------------------------

    /// Returns nothing if they have to wait.
    fn give(&mut self, seq: u64, id: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let error = |name: &str| Some(vec![val("error", name)]);
        let Some(own) = self.drags.get(id) else {
            return error("unhandled");
        };
        if let On::Item(number) = own.on {
            let item = self.items.iter().find(|i| i.number == number);
            return match item.map(|i| &i.what) {
                Some(What::Kept(kept)) => Some(kept.give(props)),
                _ => error("failed"),
            };
        }
        if mime::choose(&[FILES], get(props, "type").unwrap_or("*/*")).is_none() {
            return error("no-such-type");
        }
        let mut lists = Vec::new();
        let mut missing = Vec::new();
        for (index, number) in own.items.iter().enumerate() {
            let item = self.items.iter().find(|i| i.number == *number);
            match item.map(|i| &i.what) {
                Some(What::Kept(kept)) => lists.push(kept.text(FILES)),
                Some(What::Held(drag)) => {
                    missing.push((index, drag.clone()));
                    lists.push(None);
                }
                None => return error("failed"),
            }
        }
        let until = self.now + SLOW;
        self.merges.insert(seq, Merge { lists, until });
        for (index, drag) in missing {
            let asked = self.number();
            self.asked.insert(asked, Asked::Files(seq, index));
            let wanted = [val("type", FILES)];
            self.out
                .batch(|em| em.request("paste", asked, &drag, &wanted));
        }
        self.finish_merge(seq);
        None
    }

    fn finish_merge(&mut self, seq: u64) {
        let is_done = |m: &Merge| m.lists.iter().all(Option::is_some);
        if !self.merges.get(&seq).is_some_and(is_done) {
            return;
        }
        let Some(merge) = self.merges.remove(&seq) else {
            return;
        };
        let lists: Vec<String> = merge.lists.into_iter().flatten().collect();
        let lines = lists.iter().flat_map(|l| l.lines()).map(str::trim);
        let lines = lines.filter(|l| !l.is_empty() && !l.starts_with('#'));
        let list: String = lines.map(|l| format!("{l}\r\n")).collect();
        let answer = [val("type", FILES), val("text", list)];
        self.out.batch(|em| em.response("paste", seq, &answer));
    }

    fn fail(&mut self, seq: u64) {
        if self.merges.remove(&seq).is_some() {
            let answer = [val("error", "failed")];
            self.out.batch(|em| em.response("paste", seq, &answer));
        }
    }

    // -- Commands -------------------------------------------------------------

    /// The props of the answer
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Vec<Prop> {
        let handled = |is: bool| vec![val("handled", is.to_string())];
        let id = local(id);
        let number_in = |start: &str| id.strip_prefix(start)?.parse::<u64>().ok();
        match (id, kind) {
            (_, "ping") => {}
            ("screen", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                self.screen = (side("width"), side("height"));
                self.move_there();
            }
            ("watcher", "dragwatch") => self.watch(props),
            ("toggle", "activate") => self.toggle(),
            ("shelf", "dragover") => {
                let action = self.action_for(props);
                self.set_over(action.is_some());
                let mut answer = handled(action.is_some());
                answer.extend(action.map(|a| val("action", a)));
                return answer;
            }
            ("shelf", "dragleave") => self.set_over(false),
            ("shelf", "drop") => self.dropped(props),
            // What is below it shouldn't get that.
            ("shelf", "pointerdown") => {}
            ("clear", "press") => self.clear(),
            ("hide", "press") => {
                self.is_pinned = false;
                self.draw();
            }
            ("every", _) => return handled(self.press_event(On::All, kind, props)),
            (_, "change") => {
                let Some(name) = id.strip_prefix("set-") else {
                    return handled(false);
                };
                self.settings
                    .set(name, get(props, "value").unwrap_or_default());
                self.listen();
                self.move_there();
            }
            (_, "dragend") => match number_in("h") {
                Some(number) => self.held_ended(number, props),
                None => self.own_ended(id, props),
            },
            (_, "dragtarget") => {}
            (_, "press") => match number_in("x") {
                Some(number) => self.remove(number),
                None => return handled(false),
            },
            _ => {
                let Some(number) = number_in("h") else {
                    return handled(false);
                };
                return handled(self.press_event(On::Item(number), kind, props));
            }
        }
        handled(true)
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let answer = self.event(kind.as_str(), &id, &props);
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let answer = match kind.as_str() {
                    "paste" => self.give(seq, local(&target), &props),
                    _ => Some(vec![val("error", "unhandled")]),
                };
                if let Some(answer) = answer {
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
            }
            Command::Response { seq, props, .. } => self.answer(seq, &props),
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "dropped" => {
                let is_taken = get(&props, "action").is_some_and(|a| !a.is_empty());
                self.finish(local(&target), is_taken);
            }
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.has_motion = !has(&props, "reduced-motion");
                self.settings.set_hint(get(&props, "dock-side"));
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if let Some(prop) = props.iter().find(|p| p.key() == "reduced-motion") {
                    self.has_motion = matches!(prop, Prop::Remove { .. });
                }
                if props.iter().any(|p| p.key() == "dock-side") {
                    self.settings.set_hint(get(&props, "dock-side"));
                }
            }
            _ => {}
        }
    }

    pub fn input(&mut self, commands: Vec<Command>, now: Instant) {
        self.now = now;
        let is_new = byo_kit::formats::is_new(&commands);
        commands.into_iter().for_each(|c| self.command(c));
        if is_new {
            self.draw();
        }
    }

    /// Do what it is time for. Returns how long to wait until there is more.
    pub fn wait(&mut self, now: Instant) -> Duration {
        self.now = now;
        if self.hides_at.is_some_and(|at| at <= now) {
            self.hides_at = None;
            self.draw();
        }
        if self.drifts_at.is_some_and(|at| at <= now) {
            self.is_other_side = !self.is_other_side;
            self.drifts_at = Some(now + DRIFTS);
            self.move_there();
        }
        if self.copying.iter().any(|c| c.until <= now) {
            self.finish_copies();
        }
        let late = self.merges.iter().filter(|(_, m)| m.until <= now);
        let late: Vec<u64> = late.map(|(seq, _)| *seq).collect();
        late.into_iter().for_each(|seq| self.fail(seq));
        let late = self.drags.iter();
        let late = late.filter(|(_, d)| d.until.is_some_and(|until| until <= now));
        let late: Vec<String> = late.map(|(id, _)| id.clone()).collect();
        late.iter().for_each(|id| self.finish(id, false));

        let times = self.hides_at.into_iter().chain(self.drifts_at);
        let times = times.chain(self.copying.iter().map(|c| c.until));
        let times = times.chain(self.merges.values().map(|m| m.until));
        let times = times.chain(self.drags.values().filter_map(|d| d.until));
        let next = times.min().map(|at| at.saturating_duration_since(now));
        next.unwrap_or(Duration::from_secs(3600))
    }
}

/// What a copy is called, by what is in it
fn name_of(kept: &Kept) -> Option<String> {
    let paths = kept.paths();
    match &paths[..] {
        [] => {}
        [path] => return Some(path.file_name()?.to_string_lossy().into_owned()),
        all => return Some(trn!("{count} file", "{count} files", all.len())),
    }
    let text = kept.text(TEXT)?;
    let line = text.lines().map(str::trim).find(|l| !l.is_empty())?;
    Some(cut(line, 60))
}
