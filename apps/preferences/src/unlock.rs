//! What opens the lock screen besides the password. `byo-lock` has all of it, and the sheets to set it up, as only what someone enters
//! there can allow anything. Here are only the buttons for that.

use byo::{Command, Prop};
use byo_kit::form::{card_with_note, row};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::parts::button;

/// The kind of object that says what there is
pub const OBSERVED: &str = "locker";

/// The name of each for `byo-lock`, what people call it, and what there is to know before
const WAYS: [(&str, &str, &str); 5] = [
    ("pin", tr_later!("PIN"), tr_later!("4 to 16 digits")),
    (
        "pattern",
        // Translators: What someone draws with a finger to unlock the screen
        tr_later!("Pattern"),
        tr_later!("Less safe than a PIN"),
    ),
    ("fingerprint", tr_later!("Fingerprint"), ""),
    (
        "key",
        tr_later!("Security key"),
        tr_later!("Such as a YubiKey, connected with USB"),
    ),
    (
        "face",
        tr_later!("Face recognition"),
        tr_later!("Less safe than a PIN. A good photo of you may be enough."),
    ),
];

#[derive(Debug, Default)]
pub struct Unlock {
    place: Option<String>,
    props: Vec<Prop>,
}

/// The lines `name=value` of a prop
fn lines<'a>(props: &'a [Prop], name: &str) -> impl Iterator<Item = (&'a str, &'a str)> {
    let all = get(props, name).unwrap_or_default();
    all.lines().filter_map(|l| l.split_once('='))
}

impl Unlock {
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { id, props, .. } => {
                (self.place, self.props) = (Some(id.to_string()), props);
            }
            Command::Patch { props, .. } => {
                for prop in props {
                    self.props.retain(|p| p.key() != prop.key());
                    self.props.push(prop);
                }
            }
            Command::Destroy { .. } => *self = Self::default(),
            _ => {}
        }
    }

    /// The page is shown. Someone may have connected a reader since the last time.
    pub fn enter(&self, out: &SharedOut) {
        self.say("look", &[], out);
    }

    fn say(&self, what: &str, props: &[Prop], out: &SharedOut) {
        if let Some(place) = &self.place {
            out.batch(|em| em.message(what, place, props));
        }
    }

    pub fn draw(&self, page: &mut Page) {
        let states: Vec<_> = lines(&self.props, "ways").collect();
        if states.is_empty() {
            return;
        }
        let note = tr!(
            "Your password always works, too, and is needed to add any of these. After 5 wrong attempts, only the password works."
        );
        card_with_note("unlocking", tr!("Unlock with"), note, page, |page| {
            for (way, label, about) in WAYS {
                let state = states.iter().find(|s| s.0 == way).map_or("", |s| s.1);
                let about = match (way, state) {
                    ("fingerprint", "unavailable") => tr!("No fingerprint reader was found"),
                    ("face", "unavailable") => tr!("No camera was found"),
                    (_, "unavailable") => tr!("Passwords can’t be checked on this computer"),
                    _ => about,
                };
                let (label, about) = (tr_now!(label), tr_now!(about));
                let is_set = state == "set";
                row(&format!("unlock-{way}-r"), label, about, page, |page| {
                    let add = match (way, is_set) {
                        ("fingerprint" | "key", true) => tr!("Add…"),
                        (_, true) => tr!("Change…"),
                        _ => tr!("Set Up…"),
                    };
                    if state != "unavailable" {
                        button(&format!("unlock-set-{way}"), add, "default", page);
                    }
                    if is_set && way != "key" {
                        button(
                            &format!("unlock-off-{way}"),
                            tr!("Turn Off"),
                            "default",
                            page,
                        );
                    }
                });
                if way == "key" {
                    for (id, name) in lines(&self.props, "keys") {
                        row(&format!("unlock-key-{id}"), name, "", page, |page| {
                            button(&format!("unlock-gone-{id}"), tr!("Remove"), "default", page);
                        });
                    }
                }
            }
        });
    }

    /// Returns whether it was about this.
    pub fn event(&self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let Some((what, of)) = id
            .strip_prefix("unlock-")
            .filter(|_| kind == "press")
            .and_then(|id| id.split_once('-'))
        else {
            return false;
        };
        match what {
            "set" => {
                // The sheet hangs in our window, but is someone else's, so it needs the whole ID.
                let client = std::env::var("BYO_CLIENT").unwrap_or_default();
                let mut all = vec![val("way", of), val("parent", format!("{client}:settings"))];
                all.extend(get(props, "seat").map(|s| val("seat", s)));
                self.say("set-up", &all, out);
            }
            "off" => self.say("forget", &[val("way", of)], out),
            "gone" => self.say("forget", &[val("way", "key"), val("key", of)], out),
            _ => return false,
        }
        true
    }
}
