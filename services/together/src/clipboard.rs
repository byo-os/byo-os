//! What was copied on one device can be pasted on the others. Only that there is something, and of which types, is
//! sent. The data follows when someone pastes it. See `TOGETHER.md`.
//!
//! Each device offers what was copied on itself, as a `shared-clipboard`, and never what it has from others. So nothing
//! can go in circles.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::Prop;
use byo::mime;
use byo_kit::out::{base64, flag, val};
use byo_kit::props::{get, has, number};

use crate::cx::{Cx, Device, Feature, Work};

/// After that, nobody expects it any more.
const LIFE: u64 = 120_000;

/// Someone who copies ten times in a second has only copied the last one.
const PAUSE: u64 = 150;

/// What was copied within a second is as good as at once. All devices have to agree on which one counts then.
const AT_ONCE: u64 = 1000;

/// `byo-clipboard` takes over what a program had that has ended.
const HEIR: u64 = 2000;

/// How long `byo-clipboard` may take to keep what is there
const KEEPING: u64 = 2000;

/// Until the first part of the data
const FIRST: u64 = 3000;
/// Until each other one
const NEXT: u64 = 10_000;

/// How long data is kept for others who are getting it
const SERVING: u64 = 30_000;

const LARGEST: u64 = 100 * 1024 * 1024;
const FIRST_PART: usize = 256 * 1024;
/// `byo-devices` lets values of 1 MB through, and this is base64.
const PART: usize = 512 * 1024;

/// What is larger gets into shared memory here.
const INLINE: usize = 1024 * 1024;
/// If someone can't open that
const LARGEST_INLINE: usize = 32 * 1024 * 1024;

/// What is handed over before this computer sleeps
const LEAVING: usize = 64 * 1024;

const MOST_TYPES: usize = 32;
const MOST_AT_ONCE: usize = 8;

/// These name files on the computer that they are from.
const PATHS: [&str; 5] = [
    "text/uri-list",
    "x-special/gnome-copied-files",
    "x-special/mate-copied-files",
    "application/x-kde-cutselection",
    "application/x-kde4-urilist",
];

/// What was copied here
#[derive(Debug, Clone)]
struct Own {
    /// Our object, without our name
    id: String,
    /// The `clipboard` that it is about
    of: String,
    /// Its program has ended, and nobody has taken over yet. This is until when someone may.
    lost: Option<u64>,
    types: Vec<String>,
    at: u64,
    is_offered: bool,
}

/// What was copied on another device
#[derive(Debug, Clone, PartialEq)]
struct Remote {
    device: Device,
    object: String,
    types: Vec<String>,
    at: u64,
    /// Our `clipboard`
    shown: Option<String>,
    /// Text that was handed over, as the device sleeps now
    left: Option<String>,
    is_pasted: bool,
}

/// Someone here pastes from another device.
#[derive(Debug)]
struct Pasting {
    seq: u64,
    kind: String,
    is_inline: bool,
    device: Device,
    object: String,
    token: String,
    size: usize,
    data: Vec<u8>,
    /// What was asked there last
    asked: u64,
    until: u64,
}

/// Another device pastes from here.
#[derive(Debug)]
struct Serving {
    /// The request, until the first part is sent
    seq: Option<u64>,
    kind: String,
    /// What was asked here
    asked: u64,
    data: Vec<u8>,
    until: u64,
}

#[derive(Debug, Default)]
pub struct Clipboard {
    own: Option<Own>,
    remote: Option<Remote>,
    /// Before it is shown, `byo-clipboard` keeps what is there.
    coming: Option<(u64, u64, Remote)>,
    /// When something was copied last, and by whom. What is older doesn't count.
    newest: Option<(u64, Device)>,
    /// When what others offer was copied, as it doesn't become younger with a new connection
    times: HashMap<(Device, String), u64>,
    ages: HashMap<u64, (Device, String, u64)>,
    /// Which `clipboard` objects were seen, so that a change isn't taken for a new one
    seen: HashMap<String, u64>,
    pasting: Vec<Pasting>,
    /// Shared memory that is being written for someone
    stashing: Vec<(u64, u64, String)>,
    serving: HashMap<u64, Serving>,
    /// What was pasted last, as programs often ask twice
    last: Option<(String, String, Vec<u8>)>,
    /// Until when the computer waits with sleeping, and what was asked for that
    sleeping: Option<(u64, Option<u64>)>,
}

/// Types that make sense on another device
fn shareable(types: &str) -> Vec<String> {
    let is_fine = |t: &&str| {
        (1..=128).contains(&t.len())
            && t.chars().all(|c| c.is_ascii_graphic() || c == ' ')
            && !PATHS.contains(t)
    };
    let types = types.split(',').map(str::trim).filter(is_fine);
    types.take(MOST_TYPES).map(str::to_owned).collect()
}

fn text_of(types: &[String]) -> Option<&String> {
    types.iter().find(|t| mime::is_text(t))
}

impl Clipboard {
    fn is_newer(&self, at: u64, device: &str) -> bool {
        match &self.newest {
            None => true,
            Some((newest, _)) if at.abs_diff(*newest) > AT_ONCE => at > *newest,
            Some((_, by)) => device > by.as_str(),
        }
    }

    // -- What is copied here ----------------------------------------------------

    pub fn here(&mut self, changed: &[String], cx: &mut Cx) {
        for id in changed {
            if cx.is_ours(id) {
                continue;
            }
            match cx.objects.get(id) {
                Some(object) if object.kind == "clipboard" => {
                    let is_new = self.seen.insert(id.clone(), object.shown) != Some(object.shown);
                    let is_other =
                        object.has("primary") || object.get("seat").is_some_and(|s| s != cx.seat());
                    if is_new && !is_other {
                        let props = object.props.clone();
                        self.copied(id, &props, cx);
                    }
                }
                Some(_) => {}
                None if self.seen.remove(id).is_some() => self.gone(id, cx),
                None => {}
            }
        }
    }

    fn copied(&mut self, id: &str, props: &[Prop], cx: &mut Cx) {
        let all = get(props, "types").unwrap_or_default();
        if has(props, "again") {
            // `byo-clipboard` has it now, so nothing is new about it. If it was given back after something from
            // another device, it isn't offered any more.
            if let Some(own) = &mut self.own {
                own.of = id.to_owned();
                own.lost = None;
                own.types = shareable(all);
                self.offer(cx);
            }
            return;
        }
        self.newest = Some((cx.now, cx.me.clone()));
        self.coming = None;
        self.drop_remote(cx);
        self.withdraw(cx);
        let names: Vec<&str> = all.split(',').collect();
        let is_secret = has(props, "secret") || mime::is_secret(&names);
        let types = shareable(all);
        // What came from another device in some other way isn't passed on either.
        if is_secret || has(props, "remote") || types.is_empty() {
            return;
        }
        self.own = Some(Own {
            // A name that isn't used again after this has started anew
            id: format!("c{:x}-{}", cx.clock.max(0), cx.number()),
            of: id.to_owned(),
            lost: None,
            types,
            at: cx.now,
            is_offered: false,
        });
        cx.wake_at(cx.now + PAUSE);
    }

    fn gone(&mut self, id: &str, cx: &mut Cx) {
        if let Some(own) = self.own.as_mut().filter(|o| o.of == id) {
            own.lost = Some(cx.now + HEIR);
            cx.wake_at(cx.now + HEIR);
        }
    }

    fn offer(&mut self, cx: &mut Cx) {
        let is_on = cx.choices.has(Feature::Clipboard);
        let Some(own) = self.own.as_mut().filter(|o| is_on && !o.types.is_empty()) else {
            return self.withdraw(cx);
        };
        own.is_offered = true;
        let props = [val("types", own.types.join(","))];
        cx.here.put("shared-clipboard", &own.id, &props);
        cx.wake_at(own.at + LIFE);
    }

    fn withdraw(&mut self, cx: &mut Cx) {
        if let Some(own) = self.own.take().filter(|o| o.is_offered) {
            cx.here.remove("shared-clipboard", &own.id);
        }
    }

    // -- What is copied elsewhere -----------------------------------------------

    pub fn there(&mut self, device: &str, changed: &[String], cx: &mut Cx) {
        for id in changed {
            let object = cx.far(device, Feature::Clipboard).and_then(|f| f.get(id));
            match object.filter(|o| o.kind == "shared-clipboard").cloned() {
                Some(object) => {
                    let is_it = |r: &&mut Remote| r.device == device && r.object == *id;
                    let coming = self.coming.as_mut().map(|(_, _, remote)| remote);
                    if let Some(remote) = self.remote.as_mut().into_iter().chain(coming).find(is_it)
                    {
                        let left = object.get("leaving").filter(|t| t.len() <= LEAVING);
                        remote.left = left.map(str::to_owned).or(remote.left.take());
                        continue;
                    }
                    let asked = cx.ask_there(device, Feature::Clipboard, "age", id, &[]);
                    if let Some(seq) = asked {
                        let about = (device.to_owned(), id.clone(), cx.now);
                        self.ages.insert(seq, about);
                    }
                }
                None => {
                    let is_it = |r: &Remote| r.device == device && r.object == *id;
                    if self.remote.as_ref().is_some_and(is_it) {
                        self.drop_remote(cx);
                    }
                    if self.coming.as_ref().is_some_and(|(_, _, r)| is_it(r)) {
                        self.coming = None;
                    }
                }
            }
        }
    }

    fn aged(&mut self, about: (Device, String, u64), props: &[Prop], cx: &mut Cx) {
        let (device, id, asked) = about;
        let Some(age) = number(props, "seconds").filter(|s| *s >= 0.0) else {
            return;
        };
        let object = cx.far(&device, Feature::Clipboard).and_then(|f| f.get(&id));
        let Some(object) = object.cloned() else {
            return;
        };
        // The answer was on its way for about half of the time.
        let then = cx.now - (cx.now - asked) / 2;
        let at = then.saturating_sub((age * 1000.0).min(1e12) as u64);
        let at = *self.times.entry((device.clone(), id.clone())).or_insert(at);
        let types = shareable(object.text("types"));
        let is_fine = at + LIFE > cx.now
            && !types.is_empty()
            && !object.has("secret")
            && !mime::is_secret(&types)
            && self.is_newer(at, &device);
        if !is_fine {
            return;
        }
        self.newest = Some((at, device.clone()));
        self.withdraw(cx);
        let left = object.get("leaving").filter(|t| t.len() <= LEAVING);
        let remote = Remote {
            device,
            object: id,
            types,
            at,
            shown: None,
            left: left.map(str::to_owned),
            is_pasted: false,
        };
        // Whoever has copied something here destroys it when there is another one.
        let seq = cx.ask("keep", "clipboard:history", &[]);
        self.coming = Some((seq, cx.now + KEEPING, remote));
        cx.wake_at(cx.now + KEEPING);
    }

    fn show(&mut self, mut remote: Remote, cx: &mut Cx) {
        let id = format!("f{}", cx.number());
        let props = [
            val("types", remote.types.join(",")),
            val("seat", cx.seat()),
            val("from", cx.name(&remote.device)),
            flag("remote"),
        ];
        // The new one first, or `byo-clipboard` would give back what was there before the old one.
        cx.here.put("clipboard", &id, &props);
        self.drop_remote(cx);
        cx.wake_at(remote.at + LIFE);
        remote.shown = Some(id);
        self.remote = Some(remote);
    }

    /// `byo-clipboard` gives back what was there before then.
    fn drop_remote(&mut self, cx: &mut Cx) {
        if let Some(id) = self.remote.take().and_then(|r| r.shown) {
            cx.here.remove("clipboard", &id);
        }
        self.last = None;
    }

    // -- Pasting here -----------------------------------------------------------

    /// `?paste` for our `clipboard`
    fn paste(&mut self, seq: u64, id: &str, props: &[Prop], cx: &mut Cx) {
        let remote = self.remote.as_ref();
        let Some(remote) = remote.filter(|r| r.shown.as_deref() == Some(id)) else {
            return refuse(seq, "failed", cx);
        };
        let wanted = get(props, "type").unwrap_or(mime::TEXT);
        let Some(kind) = mime::choose(&remote.types, wanted).map(str::to_owned) else {
            return refuse(seq, "no-such-type", cx);
        };
        let mut pasting = Pasting {
            seq,
            kind,
            is_inline: has(props, "inline"),
            device: remote.device.clone(),
            object: remote.object.clone(),
            token: String::new(),
            size: 0,
            data: Vec::new(),
            asked: 0,
            until: cx.now + FIRST,
        };
        if let Some(left) = remote
            .left
            .as_ref()
            .filter(|_| mime::is_text(&pasting.kind))
        {
            pasting.data = left.clone().into_bytes();
            return self.pasted(pasting, cx);
        }
        if let Some((object, kind, data)) = &self.last
            && *object == pasting.object
            && *kind == pasting.kind
        {
            pasting.data.clone_from(data);
            return self.pasted(pasting, cx);
        }
        let ask = [val("type", pasting.kind.as_str())];
        let is_free = self.pasting.len() < MOST_AT_ONCE;
        let feature = Feature::Clipboard;
        let object = pasting.object.clone();
        let asked = is_free.then(|| cx.ask_there(&pasting.device, feature, "paste", &object, &ask));
        match asked.flatten() {
            Some(asked) => {
                pasting.asked = asked;
                cx.wake_at(pasting.until);
                self.pasting.push(pasting);
            }
            None => refuse(seq, "failed", cx),
        }
    }

    /// The next part of the data, or why there is none
    fn part(&mut self, mut pasting: Pasting, props: &[Prop], cx: &mut Cx) {
        if let Some(error) = get(props, "error") {
            let known = ["no-such-type", "too-large"];
            let error = known.into_iter().find(|k| *k == error);
            return refuse(pasting.seq, error.unwrap_or("failed"), cx);
        }
        let data = get(props, "data").and_then(|d| BASE64.decode(d).ok());
        let Some(data) = data else {
            return refuse(pasting.seq, "failed", cx);
        };
        if pasting.data.is_empty() {
            let size = number(props, "size").unwrap_or(-1.0);
            if !(0.0..=LARGEST as f64).contains(&size) {
                return refuse(pasting.seq, "too-large", cx);
            }
            pasting.size = size as usize;
            pasting.token = get(props, "copy").unwrap_or_default().to_owned();
        }
        let is_stuck = data.is_empty() && pasting.size > 0;
        pasting.data.extend(data);
        if is_stuck || pasting.data.len() > pasting.size {
            return refuse(pasting.seq, "failed", cx);
        }
        if pasting.data.len() == pasting.size {
            return self.pasted(pasting, cx);
        }
        let ask = [
            val("copy", pasting.token.as_str()),
            val("at", pasting.data.len().to_string()),
        ];
        let (device, object) = (pasting.device.clone(), pasting.object.clone());
        match cx.ask_there(&device, Feature::Clipboard, "part", &object, &ask) {
            Some(asked) => {
                pasting.asked = asked;
                pasting.until = cx.now + NEXT;
                cx.wake_at(pasting.until);
                self.pasting.push(pasting);
            }
            None => refuse(pasting.seq, "failed", cx),
        }
    }

    /// All of it is there.
    fn pasted(&mut self, pasting: Pasting, cx: &mut Cx) {
        let Pasting {
            seq,
            kind,
            data,
            object,
            is_inline,
            ..
        } = pasting;
        if data.len() <= INLINE {
            self.last = Some((object.clone(), kind.clone(), data.clone()));
        }
        let limit = if is_inline { LARGEST_INLINE } else { INLINE };
        if data.len() > limit {
            if is_inline {
                return refuse(seq, "too-large", cx);
            }
            let stash = cx.number();
            self.stashing.push((stash, seq, kind));
            cx.work.push(Work::Stash(stash, data));
        } else {
            let text = std::str::from_utf8(&data).ok();
            let data = match text.filter(|_| mime::is_text(&kind)) {
                Some(text) => val("text", text),
                None => val("data", base64(&data)),
            };
            cx.answer("paste", seq, &[val("type", kind), data]);
        }
        // Only now it is worth remembering in the history, and for the computer that this runs in a window of.
        if let Some(remote) = self
            .remote
            .as_mut()
            .filter(|r| r.object == object && !r.is_pasted)
            && let Some(id) = &remote.shown
        {
            remote.is_pasted = true;
            cx.here.patch("clipboard", id, &[flag("pasted")]);
        }
    }

    pub fn stashed(&mut self, number: u64, path: Option<String>, cx: &mut Cx) {
        let Some(at) = self.stashing.iter().position(|s| s.0 == number) else {
            return;
        };
        let (_, seq, kind) = self.stashing.remove(at);
        match path {
            Some(path) => cx.answer("paste", seq, &[val("type", kind), val("path", path)]),
            None => refuse(seq, "failed", cx),
        }
    }

    // -- Pasting elsewhere ------------------------------------------------------

    /// What other devices ask, and `?paste` here. Returns whether it is about something of ours.
    pub fn request(&mut self, kind: &str, seq: u64, id: &str, props: &[Prop], cx: &mut Cx) -> bool {
        if self
            .own
            .as_ref()
            .is_none_or(|o| o.id != id || !o.is_offered)
        {
            let is_ours = matches!(kind, "age" | "paste" | "part");
            if is_ours {
                match kind {
                    "paste" => self.paste(seq, id, props, cx),
                    kind => cx.answer(kind, seq, &[val("error", "failed")]),
                }
            }
            return is_ours;
        }
        match kind {
            "age" => {
                let at = self.own.as_ref().map_or(0, |o| o.at);
                let age = cx.now.saturating_sub(at) as f64 / 1000.0;
                cx.answer("age", seq, &[val("seconds", format!("{age:.3}"))]);
            }
            "paste" => self.serve(seq, props, cx),
            "part" => {
                let token = get(props, "copy").and_then(|t| t.parse().ok());
                let at = number(props, "at").map(|a| a as usize);
                let serving = token.and_then(|t: u64| self.serving.get_mut(&t));
                let part = serving.filter(|s| s.seq.is_none()).and_then(|serving| {
                    let rest = serving.data.get(at?..)?;
                    // It isn't needed any more after the last part.
                    let is_last = rest.len() <= PART;
                    serving.until = cx.now + if is_last { 0 } else { SERVING };
                    cx.wake_at(serving.until);
                    Some(base64(&rest[..rest.len().min(PART)]))
                });
                match part {
                    Some(part) => cx.answer("part", seq, &[val("data", part)]),
                    None => cx.answer("part", seq, &[val("error", "failed")]),
                }
            }
            _ => return false,
        }
        true
    }

    fn serve(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) {
        let own = self.own.as_ref().filter(|o| o.lost.is_none());
        let found = own.map(|own| (own.of.clone(), own.types.clone()));
        let Some((of, types)) = found else {
            return refuse(seq, "failed", cx);
        };
        let wanted = get(props, "type").unwrap_or_default();
        let Some(kind) = mime::choose(&types, wanted).map(str::to_owned) else {
            return refuse(seq, "no-such-type", cx);
        };
        if self.serving.len() >= MOST_AT_ONCE {
            return refuse(seq, "failed", cx);
        }
        let asked = cx.ask("paste", &of, &[val("type", kind.as_str())]);
        let serving = Serving {
            seq: Some(seq),
            kind,
            asked,
            data: Vec::new(),
            until: cx.now + SERVING,
        };
        self.serving.insert(cx.number(), serving);
    }

    /// What the program here has said that has the data
    fn served(&mut self, token: u64, props: &[Prop], cx: &mut Cx) {
        let error = match (get(props, "text"), get(props, "data"), get(props, "path")) {
            (Some(text), ..) => return self.send(token, Ok(text.as_bytes().to_vec()), cx),
            (_, Some(data), _) => match BASE64.decode(data) {
                Ok(data) => return self.send(token, Ok(data), cx),
                Err(_) => "failed",
            },
            (.., Some(path)) => {
                let path = path.to_owned();
                return cx.work.push(Work::Read(token, path, LARGEST));
            }
            _ if get(props, "error") == Some("too-large") => "too-large",
            _ if get(props, "error") == Some("no-such-type") => "no-such-type",
            _ => "failed",
        };
        self.send(token, Err(error), cx);
    }

    /// The data is there, so begin with sending it.
    pub fn send(&mut self, token: u64, data: Result<Vec<u8>, &'static str>, cx: &mut Cx) {
        let Some(mut serving) = self.serving.remove(&token) else {
            return;
        };
        let Some(seq) = serving.seq.take() else {
            return;
        };
        let data = match data {
            Ok(data) if data.len() as u64 <= LARGEST => data,
            Ok(_) => return refuse(seq, "too-large", cx),
            Err(error) => return refuse(seq, error, cx),
        };
        let first = &data[..data.len().min(FIRST_PART)];
        let mut props = vec![
            val("type", serving.kind.as_str()),
            val("size", data.len().to_string()),
            val("data", base64(first)),
        ];
        if first.len() < data.len() {
            props.push(val("copy", token.to_string()));
            serving.data = data;
            serving.until = cx.now + SERVING;
            cx.wake_at(serving.until);
            self.serving.insert(token, serving);
        }
        cx.answer("paste", seq, &props);
    }

    // -- Answers and time -------------------------------------------------------

    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        if let Some(about) = self.ages.remove(&seq) {
            self.aged(about, props, cx);
        } else if self.coming.as_ref().is_some_and(|(s, ..)| *s == seq) {
            // Without `byo-clipboard`, nobody can give anything back later, but this works.
            if let Some((_, _, remote)) = self.coming.take() {
                self.show(remote, cx);
            }
        } else if let Some(at) = self.pasting.iter().position(|p| p.asked == seq) {
            let pasting = self.pasting.remove(at);
            self.part(pasting, props, cx);
        } else if self.sleeping.is_some_and(|(_, asked)| asked == Some(seq)) {
            if let (Some(own), Some(text)) = (&self.own, get(props, "text"))
                && own.is_offered
                && text.len() <= LEAVING
            {
                cx.here
                    .patch("shared-clipboard", &own.id, &[val("leaving", text)]);
            }
            // Some time to send it
            self.sleeping = Some((cx.now + 500, None));
            cx.wake_at(cx.now + 500);
        } else {
            let mut serving = self.serving.iter();
            let found = serving.find(|(_, s)| s.asked == seq && s.seq.is_some());
            match found.map(|(token, _)| *token) {
                Some(token) => self.served(token, props, cx),
                None => return false,
            }
        }
        true
    }

    pub fn closed(&mut self, device: &str, cx: &mut Cx) {
        self.ages.retain(|_, (d, ..)| d != device);
        let mut failed = Vec::new();
        self.pasting.retain(|p| {
            if p.device == device {
                failed.push(p.seq);
            }
            p.device != device
        });
        for seq in failed {
            refuse(seq, "failed", cx);
        }
    }

    /// Someone has turned it off or on.
    pub fn chosen(&mut self, cx: &mut Cx) {
        if !cx.choices.has(Feature::Clipboard) {
            self.coming = None;
            self.drop_remote(cx);
            self.withdraw(cx);
        }
    }

    /// The computer is about to sleep. If text was copied, others get it now, or it would be lost for them.
    pub fn sleeps(&mut self, cx: &mut Cx) {
        let is_fresh = |o: &&Own| cx.now < o.at + LIFE && o.lost.is_none();
        let own = self.own.as_ref().filter(is_fresh);
        let of = own.and_then(|o| Some((o.of.clone(), text_of(&o.types)?.clone())));
        let has_others = !cx.open(Feature::Clipboard).is_empty();
        let Some((of, kind)) = of.filter(|_| has_others) else {
            return cx.work.push(Work::MaySleep);
        };
        self.offer(cx);
        let asked = cx.ask("paste", &of, &[val("type", kind), flag("inline")]);
        self.sleeping = Some((cx.now + 2000, Some(asked)));
        cx.wake_at(cx.now + 2000);
    }

    pub fn tick(&mut self, cx: &mut Cx) {
        let now = cx.now;
        if self.sleeping.is_some_and(|(until, _)| until <= now) {
            self.sleeping = None;
            cx.work.push(Work::MaySleep);
        }
        if let Some(own) = &self.own {
            let is_lost = own.lost.is_some_and(|until| until <= now);
            if is_lost || own.at + LIFE <= now {
                self.withdraw(cx);
            } else if !own.is_offered && own.at + PAUSE <= now {
                self.offer(cx);
            }
        }
        if self
            .coming
            .as_ref()
            .is_some_and(|(_, until, _)| *until <= now)
            && let Some((_, _, remote)) = self.coming.take()
        {
            self.show(remote, cx);
        }
        if self.remote.as_ref().is_some_and(|r| r.at + LIFE <= now) {
            self.drop_remote(cx);
        }
        for pasting in self.pasting.extract_if(.., |p| p.until <= now) {
            refuse(pasting.seq, "failed", cx);
        }
        self.serving.retain(|_, s| s.until > now);
        self.times.retain(|_, at| *at + 2 * LIFE > now);
    }

    /// The object that others see, for tests
    #[cfg(test)]
    pub fn is_offering(&self) -> bool {
        self.own.as_ref().is_some_and(|o| o.is_offered)
    }
}

fn refuse(seq: u64, error: &str, cx: &mut Cx) {
    cx.answer("paste", seq, &[val("error", error)]);
}
