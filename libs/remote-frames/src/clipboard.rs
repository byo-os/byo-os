//! What was copied here can be pasted there, and the other way around. The other side only hears of which types there are. The
//! data is sent once someone pastes.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::Write as _;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use byo::memory::{Stash, path_of};
use byo::mime::{self, TEXT};
use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::props::{get, has};

use crate::messages::{Clip, PART};

/// The types that are passed on, the best one first
const TYPES: [&str; 3] = ["image/png", "text/html", TEXT];

/// More isn't pasted.
const MOST_BYTES: usize = 32 * 1024 * 1024;

/// What is longer is given as a file.
const MOST_TEXT: usize = 64 * 1024;

/// So many files stay open for those who are about to read them.
const KEPT: usize = 4;

/// Someone here pastes something from there.
struct Pasting {
    /// Of their request
    seq: u64,
    kind: String,
    is_inline: bool,
    data: Vec<u8>,
}

pub struct Clips {
    /// What the orchestrator calls this program
    client: String,
    /// Whose clipboard it is, if not that of the compositor's own seat
    seat: Option<String>,
    /// What someone else has copied here: its ID and types
    here: Option<(String, Vec<String>)>,
    /// `here` is something that the other side hasn't heard of.
    is_new: bool,
    /// The number of what the other side has heard of last
    offered: u32,
    /// What it has copied, and whether that is on our clipboard
    there: Option<(u32, Vec<String>)>,
    shown: Option<String>,
    is_shown: bool,
    /// Questions of ours to whoever has copied something here, for the other side
    asked: HashMap<u64, u32>,
    pasting: HashMap<u32, Pasting>,
    next: u32,
    /// One program can have several of these.
    number: u32,
    files: VecDeque<File>,
}

/// What to say to the other side
pub type Say = Vec<Clip>;

impl Clips {
    pub fn new(client: &str, seat: Option<&str>) -> Self {
        Self {
            client: client.to_owned(),
            seat: seat.map(str::to_owned),
            here: None,
            is_new: false,
            offered: 0,
            there: None,
            shown: None,
            is_shown: false,
            asked: HashMap::new(),
            pasting: HashMap::new(),
            next: 0,
            number: 0,
            files: VecDeque::new(),
        }
    }

    /// For a program with several connections, each of which has another number. All of them have to hear of all commands.
    pub fn numbered(mut self, number: u32) -> Self {
        self.number = number;
        self
    }

    /// What the names of our objects start with
    fn prefix(&self) -> String {
        match self.number {
            0 => "copied-".to_owned(),
            number => format!("copied{number}-"),
        }
    }

    /// Everything that comes from the orchestrator, which has to be asked for `clipboard` objects. Returns whether it was for
    /// this.
    pub fn command(&mut self, command: &Command, out: &SharedOut, say: &mut Say) -> bool {
        match command {
            Command::Upsert { kind, id, props } if kind == "clipboard" => {
                self.copied(id, props, out);
            }
            Command::Destroy { kind, id } if kind == "clipboard" => {
                if self.here.as_ref().is_some_and(|(here, _)| **here == **id) {
                    self.here = None;
                    self.is_new = true;
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if kind.as_str() == "paste" => {
                let target = targets.first().map(|t| t.to_string()).unwrap_or_default();
                let target = target.rsplit(':').next().unwrap_or_default();
                if !target.starts_with(&self.prefix()) {
                    return false;
                }
                self.paste(*seq, target, props, out, say);
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "paste" => {
                let Some(ask) = self.asked.remove(seq) else {
                    return false;
                };
                give(ask, read(props), say);
            }
            _ => return false,
        }
        true
    }

    fn copied(&mut self, id: &str, props: &[Prop], out: &SharedOut) {
        let (client, name) = id.split_once(':').unwrap_or((self.client.as_str(), id));
        let is_own = client == self.client && name.starts_with(&self.prefix());
        let seat = get(props, "seat");
        let is_ours = match (&self.seat, seat) {
            (Some(own), Some(seat)) => own == seat,
            (Some(_), None) => false,
            // Ours is the compositor's own, whatever that is called.
            (None, seat) => seat.is_none_or(|s| s.ends_with(":seat")),
        };
        if is_own || !is_ours || has(props, "primary") {
            return;
        }
        let offered: Vec<&str> = get(props, "types")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .collect();
        // Passwords stay here.
        let is_secret = has(props, "secret") || mime::is_secret(&offered);
        let types = TYPES
            .iter()
            .filter(|t| !is_secret && offered.iter().any(|o| mime::is_same(o, t)));
        self.here = Some((id.to_owned(), types.map(|t| (*t).to_owned()).collect()));
        self.is_new = true;
        self.hide(out);
    }

    /// Tell the other side what can be pasted from here, if that is something else now.
    pub fn offer(&mut self, say: &mut Say) {
        if !std::mem::take(&mut self.is_new) {
            return;
        }
        let types = self.here.as_ref().map(|(_, types)| types.clone());
        self.offered += 1;
        say.push(Clip::Offer {
            id: self.offered,
            types: types.unwrap_or_default(),
        });
    }

    /// There is someone new at the other side, who doesn't know anything yet.
    pub fn start_over(&mut self, out: &SharedOut) {
        self.is_new = self.here.is_some();
        self.asked.clear();
        self.there = None;
        self.hide(out);
        for pasting in std::mem::take(&mut self.pasting).into_values() {
            refuse(pasting.seq, "failed", out);
        }
    }

    /// Have what was copied there on our clipboard.
    pub fn show(&mut self, out: &SharedOut) {
        let Some((id, types)) = &self.there else {
            return;
        };
        if self.is_shown || types.is_empty() {
            return;
        }
        let name = format!("{}{id}", self.prefix());
        let mut props = vec![val("types", types.join(","))];
        props.extend(self.seat.as_ref().map(|s| val("seat", s.as_str())));
        let old = self.shown.replace(name.clone());
        out.batch(|em| {
            em.upsert("clipboard", &name, &props)?;
            match old.filter(|old| *old != name) {
                Some(old) => em.destroy("clipboard", &old),
                None => Ok(()),
            }
        });
        self.is_shown = true;
        self.here = None;
        self.is_new = false;
    }

    fn hide(&mut self, out: &SharedOut) {
        if let Some(old) = self.shown.take() {
            out.batch(|em| em.destroy("clipboard", &old));
        }
    }

    /// Someone here pastes what we have on the clipboard.
    fn paste(&mut self, seq: u64, target: &str, props: &[Prop], out: &SharedOut, say: &mut Say) {
        let prefix = self.prefix();
        let there = self.there.as_ref().filter(|(id, _)| {
            self.shown.as_deref() == Some(target) && target == format!("{prefix}{id}")
        });
        let Some((id, types)) = there else {
            return refuse(seq, "failed", out);
        };
        let Some(kind) = mime::choose(types, get(props, "type").unwrap_or("*/*")) else {
            return refuse(seq, "no-such-type", out);
        };
        self.next += 1;
        say.push(Clip::Ask {
            id: *id,
            ask: self.next,
            kind: kind.to_owned(),
        });
        let pasting = Pasting {
            seq,
            kind: kind.to_owned(),
            is_inline: has(props, "inline"),
            data: Vec::new(),
        };
        self.pasting.insert(self.next, pasting);
    }

    /// Something from the other side. Its clipboard is only on ours after [`Clips::show`].
    pub fn heard(&mut self, clip: Clip, out: &SharedOut, say: &mut Say) {
        match clip {
            Clip::Offer { id, types } => {
                let is_known = |t: &String| TYPES.contains(&&**t);
                let types: Vec<_> = types.into_iter().filter(is_known).collect();
                // What it had before can't be pasted any more.
                self.hide(out);
                self.there = Some((id, types));
                self.is_shown = false;
            }
            Clip::Ask { id, ask, kind } => {
                let here = self.here.as_ref().filter(|_| id == self.offered);
                let Some((owner, _)) = here.filter(|(_, types)| types.contains(&kind)) else {
                    return give(ask, None, say);
                };
                self.next += 1;
                let seq = u64::from(self.number) << 32 | u64::from(self.next);
                self.asked.insert(seq, ask);
                out.batch(|em| em.request("paste", seq, owner, &[val("type", kind)]));
            }
            Clip::Data {
                ask,
                is_last,
                is_right,
                data,
            } => {
                let Some(pasting) = self.pasting.get_mut(&ask) else {
                    return;
                };
                let is_right = is_right && pasting.data.len() + data.len() <= MOST_BYTES;
                pasting.data.extend(data);
                if is_last || !is_right {
                    let pasting = self.pasting.remove(&ask).expect("it was there");
                    self.answer(pasting, is_right, out);
                }
            }
        }
    }

    fn answer(&mut self, pasting: Pasting, is_right: bool, out: &SharedOut) {
        let Pasting {
            seq,
            kind,
            is_inline,
            data,
        } = pasting;
        if !is_right {
            return refuse(seq, "failed", out);
        }
        let mut props = vec![val("type", kind.as_str())];
        let is_short = data.len() <= MOST_TEXT && mime::is_text(&kind);
        match String::from_utf8(data) {
            Ok(text) if is_short => props.push(val("text", text)),
            Ok(text) if is_inline => props.push(val("data", BASE64.encode(text))),
            Err(e) if is_inline => props.push(val("data", BASE64.encode(e.as_bytes()))),
            data => {
                let data = data.map_or_else(|e| e.into_bytes(), String::into_bytes);
                let stash = Stash::new().and_then(|mut s| s.write_all(&data).map(|()| s));
                let Ok(file) = stash.and_then(Stash::into_file) else {
                    return refuse(seq, "failed", out);
                };
                props.push(val("path", path_of(&file)));
                self.files.push_back(file);
                if self.files.len() > KEPT {
                    self.files.pop_front();
                }
            }
        }
        out.batch(|em| em.response("paste", seq, &props));
    }
}

fn refuse(seq: u64, why: &str, out: &SharedOut) {
    out.batch(|em| em.response("paste", seq, &[val("error", why)]));
}

/// What the owner of the clipboard has answered
fn read(props: &[Prop]) -> Option<Vec<u8>> {
    let data = match (get(props, "text"), get(props, "data"), get(props, "path")) {
        (Some(text), ..) => text.as_bytes().to_vec(),
        (_, Some(data), _) => BASE64.decode(data).ok()?,
        (.., Some(path)) => byo::memory::read(path, MOST_BYTES as u64).ok()?,
        _ => return None,
    };
    (data.len() <= MOST_BYTES).then_some(data)
}

/// In parts, so that others get in between
fn give(ask: u32, data: Option<Vec<u8>>, say: &mut Say) {
    let is_right = data.is_some();
    let data = data.unwrap_or_default();
    let mut parts = data.chunks(PART).peekable();
    loop {
        let part = parts.next().unwrap_or_default();
        let is_last = parts.peek().is_none();
        say.push(Clip::Data {
            ask,
            is_last,
            is_right,
            data: part.to_vec(),
        });
        if is_last {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    /// Two sides, and what each of them writes
    struct Side<F: Fn() -> String> {
        clips: Clips,
        out: SharedOut,
        take: F,
    }

    fn side(client: &str) -> Side<impl Fn() -> String + use<>> {
        let (out, take) = test_out();
        let clips = Clips::new(client, None);
        Side { clips, out, take }
    }

    impl<F: Fn() -> String> Side<F> {
        fn hears(&mut self, text: &str) -> Say {
            let mut say = Vec::new();
            for command in parse(text).unwrap() {
                self.clips.command(&command, &self.out, &mut say);
            }
            say
        }

        fn gets(&mut self, clips: Say) -> Say {
            let mut say = Vec::new();
            for clip in clips {
                self.clips.heard(clip, &self.out, &mut say);
            }
            say
        }

        fn offers(&mut self) -> Say {
            let mut say = Vec::new();
            self.clips.offer(&mut say);
            say
        }
    }

    #[test]
    fn copied_here_and_pasted_there() {
        let (mut here, mut there) = (side("a"), side("b"));
        here.hears(
            "+clipboard notes:c1 seat=compositor:seat types='text/html,text/plain,application/x-y'",
        );
        let offer = here.offers();
        assert!(here.offers().is_empty(), "it is only said once");
        assert!(there.gets(offer).is_empty());
        assert_eq!((there.take)(), "", "not before it is needed");
        there.clips.show(&there.out);
        let out = (there.take)();
        assert!(out.contains("+clipboard copied-1") && out.contains("text/html,text/plain"));

        let asks = there.hears("?paste 4 b:copied-1 type='text/plain'");
        assert!(here.gets(asks).is_empty());
        let out = (here.take)();
        assert!(out.contains("?paste 1 notes:c1"), "{out}");
        let data = here.hears(".paste 1 type=text/plain text=Hello");
        there.gets(data);
        let out = (there.take)();
        assert!(
            out.contains(".paste 4 ") && out.contains("text=Hello"),
            "{out}"
        );
        // Something new here takes it away.
        there.hears("+clipboard mail:c2 types=text/plain");
        assert!((there.take)().contains("-clipboard copied-1"));
        assert_eq!(there.offers().len(), 1);
    }

    #[test]
    fn what_stays_here() {
        let mut here = side("a");
        for props in [
            "primary types=text/plain",
            "seat=players:bob types=text/plain",
        ] {
            here.hears(&format!("+clipboard x:c {props}"));
            assert!(here.offers().is_empty(), "{props}");
        }
        here.hears("+clipboard x:c secret types=text/plain");
        let nothing = Clip::Offer {
            id: 1,
            types: Vec::new(),
        };
        assert_eq!(here.offers(), [nothing]);
        // Whoever asks for it anyway doesn't get it.
        let ask = Clip::Ask {
            id: 1,
            ask: 5,
            kind: TEXT.into(),
        };
        let answer = here.gets(vec![ask]);
        assert!(matches!(
            &answer[..],
            [Clip::Data {
                is_right: false,
                ..
            }]
        ));
        assert_eq!((here.take)(), "");
    }

    #[test]
    fn large_ones_come_in_parts() {
        let mut say = Vec::new();
        give(1, Some(vec![7; PART * 2 + 1]), &mut say);
        assert_eq!(say.len(), 3);
        assert!(matches!(&say[2], Clip::Data { is_last: true, data, .. } if data.len() == 1));
        assert!(matches!(&say[0], Clip::Data { is_last: false, .. }));
        let mut there = side("b");
        there.gets(vec![Clip::Offer {
            id: 1,
            types: vec!["image/png".into()],
        }]);
        there.clips.show(&there.out);
        there.hears("?paste 0 copied-1 type='image/*'");
        (there.take)();
        there.gets(say);
        let out = (there.take)();
        assert!(out.contains(".paste 0 type=image/png path="), "{out}");
        // Nobody answers any more.
        there.hears("?paste 1 copied-1 type=image/png");
        there.clips.start_over(&there.out);
        assert!((there.take)().contains(".paste 1 error=failed"));
    }
}
