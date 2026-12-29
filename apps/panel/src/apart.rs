//! What a program draws around the windows is something else on a phone than on a monitor. If there are both, it has a part for all
//! monitors and one for each phone, and each of them is as if it were the only one. Here is who does what, and how the parts
//! get along as one program: the objects of all but the first have a prefix, which they themselves know nothing about.
//!
//! `byo-panel` and `byo-launcher` share this file. See `services/DEVICES.md`.

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};

use byo::emitter::Emitter;
use byo::parser::parse;
use byo::protocol::{Command, Prop};
pub use byo::screens::is_single;
use byo::tree::{ObjectState, ObjectTree, PropValue, map_to_props};

/// After the name of the screen in the prefix. Our own IDs don't have it.
const MARK: &str = "__";

const START: &[u8] = b"\x1b_B";
const END: &[u8] = b"\x1b\\";

fn text<'a>(object: &'a ObjectState, name: &str) -> &'a str {
    match object.props.get(name) {
        Some(PropValue::Str(value)) => value,
        _ => "",
    }
}

/// The main one first
fn screens(tree: &ObjectTree) -> Vec<&ObjectState> {
    let mut all = tree.objects_of_type("screen");
    let is_main = |s: &ObjectState| s.props.contains_key("main");
    all.sort_by(|a, b| (!is_main(a), &a.id).cmp(&(!is_main(b), &b.id)));
    all
}

fn phones(tree: &ObjectTree) -> Vec<&ObjectState> {
    let mut all = screens(tree);
    all.retain(|s| is_single(text(s, "device")));
    all
}

/// Which screens a part is for
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Role {
    pub is_phone: bool,
    /// That of a phone, or nothing if it is the only one. Monitors have a part together.
    pub screen: String,
    /// There are others that it isn't for.
    pub is_apart: bool,
}

impl Role {
    /// `own` is the screen of a part besides the first. The first one is for the monitors, or for a phone if there are none.
    pub fn new(tree: &ObjectTree, own: Option<&str>) -> Self {
        let phone = |screen: &str| Self {
            is_phone: true,
            screen: screen.to_owned(),
            is_apart: true,
        };
        if let Some(own) = own {
            return phone(own);
        }
        let all = screens(tree);
        if all.len() < 2 {
            let mut who = all.into_iter().chain(tree.objects_of_type("appearance"));
            return Self {
                is_phone: who.any(|o| is_single(text(o, "device"))),
                ..Self::default()
            };
        }
        let phones = phones(tree);
        match phones.first() {
            Some(first) if phones.len() == all.len() => phone(&first.id),
            _ => Self {
                is_apart: !phones.is_empty(),
                ..Self::default()
            },
        }
    }

    /// Like phones, web screens are separate, but have no shell of their own.
    pub fn is_web(&self, tree: &ObjectTree) -> bool {
        if !self.is_phone {
            return false;
        }
        if self.is_apart {
            return tree
                .get(&self.screen)
                .is_some_and(|s| text(s, "device") == "web");
        }
        screens(tree)
            .first()
            .is_some_and(|s| text(s, "device") == "web")
            || (tree.objects_of_type("screen").is_empty()
                && tree
                    .objects_of_type("appearance")
                    .iter()
                    .any(|s| text(s, "device") == "web"))
    }

    /// Whether what is on this screen is ours. What doesn't say where it is belongs to the monitors.
    pub fn has(&self, tree: &ObjectTree, screen: &str) -> bool {
        match (self.is_apart, self.is_phone) {
            (false, _) => true,
            (_, true) => self.screen == screen,
            _ => !phones(tree).iter().any(|p| p.id == screen),
        }
    }
}

/// The screens that need a part besides the first
pub fn others(tree: &ObjectTree) -> Vec<String> {
    let (all, phones) = (screens(tree).len(), phones(tree));
    let skip = match all {
        0 | 1 => all,
        all => usize::from(phones.len() == all),
    };
    phones.iter().skip(skip).map(|s| s.id.clone()).collect()
}

/// What the IDs of the part for a screen begin with
pub fn prefix(screen: &str) -> String {
    let key = screen.rsplit(':').next().unwrap_or(screen);
    format!("on-{key}{MARK}")
}

fn without(id: &str, prefix: &str) -> Option<String> {
    let own = id.rsplit(':').next().unwrap_or(id);
    own.strip_prefix(prefix).map(str::to_owned)
}

/// Whether a command is only for the part with this prefix. It has no prefix any more then.
pub fn is_for(command: &mut Command, prefix: &str) -> bool {
    let (id, props) = match command {
        Command::Event { id, props, .. } => (id, props),
        Command::Message { target, props, .. } => (target, props),
        _ => return false,
    };
    let Some(own) = without(id, prefix) else {
        return false;
    };
    *id = own.into();
    for prop in props {
        if let Prop::Value { key, value } = prop
            && matches!(&**key, "target" | "to")
            && let Some(own) = without(value, prefix)
        {
            *value = own.into();
        }
    }
    true
}

/// How to make all objects of a tree once more
pub fn replay(tree: &ObjectTree) -> Vec<Command> {
    fn add(tree: &ObjectTree, id: &String, out: &mut Vec<Command>) {
        let Some(object) = tree.get(id) else {
            return;
        };
        let Some(kind) = object.kind.as_type() else {
            return;
        };
        out.push(Command::Upsert {
            kind: kind.into(),
            id: id.as_str().into(),
            props: map_to_props(&object.props),
        });
        if !object.children.is_empty() {
            out.push(Command::Push { slot: None });
            object.children.iter().for_each(|c| add(tree, c, out));
            out.push(Command::Pop);
        }
    }
    let mut out = Vec::new();
    tree.roots()
        .into_iter()
        .for_each(|r| add(tree, r, &mut out));
    out
}

/// The next number of each kind of event or request. All parts count together, as they are one program to others.
#[derive(Debug, Clone, Default)]
pub struct Counts(Arc<Mutex<HashMap<String, u64>>>);

impl Counts {
    pub fn next(&self, kind: &str) -> u64 {
        let mut all = self.0.lock().expect("nobody panics with it");
        let next = all.entry(kind.to_owned()).or_default();
        *next += 1;
        *next - 1
    }
}

/// Where a part writes to, which gives a prefix to its objects
pub struct Named<W> {
    to: Arc<Mutex<W>>,
    prefix: String,
    /// The IDs of what is there only once, for all parts
    common: &'static [&'static str],
    waits: Vec<u8>,
}

impl<W> Named<W> {
    /// Without a prefix, all goes on as it is.
    pub fn new(to: Arc<Mutex<W>>, prefix: String, common: &'static [&'static str]) -> Self {
        Self {
            to,
            prefix,
            common,
            waits: Vec::new(),
        }
    }

    fn named(&self, id: &str) -> String {
        let is_own = !id.is_empty() && id != "_" && !id.contains(':');
        match is_own && !self.common.contains(&id) {
            true => format!("{}{id}", self.prefix),
            false => id.to_owned(),
        }
    }

    fn name(&self, commands: &mut [Command]) {
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } | Command::Patch { kind, id, props } => {
                    *id = self.named(id).into();
                    if &**kind != "popup" {
                        continue;
                    }
                    // These say which of our objects a popup is about.
                    for prop in props {
                        if let Prop::Value { key, value } = prop
                            && matches!(&**key, "at" | "bar" | "menu")
                        {
                            let all = value.split_whitespace().map(|id| self.named(id));
                            *value = all.collect::<Vec<_>>().join(" ").into();
                        }
                    }
                }
                Command::Destroy { id, .. } | Command::Event { id, .. } => {
                    *id = self.named(id).into();
                }
                Command::Request { targets, .. } => {
                    for target in targets {
                        *target = self.named(target).into();
                    }
                }
                Command::Message { target, body, .. } => {
                    *target = self.named(target).into();
                    self.name(body.as_deref_mut().unwrap_or_default());
                }
                Command::Response { body, .. } => {
                    self.name(body.as_deref_mut().unwrap_or_default());
                }
                _ => {}
            }
        }
    }
}

impl<W: Write> Named<W> {
    /// Everything that waits is whole sequences.
    fn pass(&mut self) -> io::Result<()> {
        let data = std::mem::take(&mut self.waits);
        let to = self.to.clone();
        let mut to = to.lock().expect("nobody panics with it");
        if self.prefix.is_empty() {
            return to.write_all(&data);
        }
        let mut rest = &data[..];
        while !rest.is_empty() {
            let end = rest.windows(END.len()).position(|w| w == END);
            let (part, next) = rest.split_at(end.map_or(rest.len(), |at| at + END.len()));
            rest = next;
            let own = part.strip_prefix(START).and_then(|p| p.strip_suffix(END));
            let Some(own) = own else {
                to.write_all(part)?;
                continue;
            };
            match parse(&String::from_utf8_lossy(own)) {
                Ok(mut commands) => {
                    self.name(&mut commands);
                    Emitter::new(&mut *to).frame(|em| em.commands(&commands))?;
                }
                Err(e) => tracing::error!("can't parse what we have written: {e}"),
            }
        }
        Ok(())
    }
}

impl<W: Write> Write for Named<W> {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.waits.extend_from_slice(data);
        if self.waits.ends_with(END) {
            self.pass()?;
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.to.lock().expect("nobody panics with it").flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(commands: &str) -> ObjectTree {
        let mut tree = ObjectTree::new();
        tree.apply(&parse(commands).unwrap(), str::to_owned, |_, _| ());
        tree
    }

    #[test]
    fn who_does_what() {
        let of = |commands: &str| {
            let tree = tree(commands);
            let role = Role::new(&tree, None);
            (role.is_phone, role.screen, role.is_apart, others(&tree))
        };
        let none = String::new;
        assert_eq!(of(""), (false, none(), false, vec![]));
        assert_eq!(of("+screen c:a main"), (false, none(), false, vec![]));
        let only = (true, none(), false, vec![]);
        assert_eq!(of("+appearance s:a device=phone"), only);
        assert_eq!(of("+screen c:a main device=phone"), only);
        // Several monitors, whatever they are called
        let same = (false, none(), false, vec![]);
        assert_eq!(of("+screen c:a main +screen c:b device=tablet"), same);
        // The device of the main one doesn't count for the others.
        let both = (false, none(), true, vec!["c:p".to_owned()]);
        let phone = "+appearance s:a device=phone +screen c:p main device=phone +screen c:b";
        assert_eq!(of(phone), both);
        assert_eq!(of("+screen c:p device=watch +screen c:b main"), both);
        let two = "+screen c:p main device=phone +screen c:o device=phone";
        assert_eq!(of(two), (true, "c:p".into(), true, vec!["c:o".to_owned()]));

        let tree = tree(phone);
        let (desktop, phone) = (Role::new(&tree, None), Role::new(&tree, Some("c:p")));
        assert!(desktop.has(&tree, "c:b") && desktop.has(&tree, "") && !desktop.has(&tree, "c:p"));
        assert!(phone.has(&tree, "c:p") && !phone.has(&tree, "c:b") && !phone.has(&tree, ""));
    }

    #[test]
    fn web_has_no_panel_or_dock_even_next_to_a_monitor() {
        let all = tree("+screen c:web main device=web +screen c:desk");
        assert_eq!(others(&all), ["c:web"]);
        let desk = Role::new(&all, None);
        assert!(!desk.is_web(&all) && !desk.has(&all, "c:web"));
        assert!(Role::new(&all, Some("c:web")).is_web(&all));
        let only = tree("+screen c:web main device=web");
        assert!(Role::new(&only, None).is_web(&only));
    }

    #[test]
    fn objects_get_a_prefix() {
        let to = Arc::new(Mutex::new(Vec::new()));
        let mut named = Named::new(to.clone(), prefix("c:dp-1"), &["shared"]);
        let mut em = Emitter::new(&mut named);
        em.kitty_gfx_frame(b"i=1;x").unwrap();
        let text = "+view a class=\"x\" { +text _ content=a +view b at=1 } -view c
            +popup m at=a menu=shared bar=\"a b\" window=w:x
            !close 3 o:n ?measure 0 a .focus a seat=c:s .set shared value=1 .activate w:x !ack click 2";
        em.frame(|em| em.raw(text.as_bytes())).unwrap();
        let out = String::from_utf8(to.lock().unwrap().clone()).unwrap();
        let out = out.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(out.starts_with("\x1b_Gi=1;x\x1b\\\x1b_B"), "{out}");
        for part in [
            "+view on-dp-1__a class=x { +text _ content=a +view on-dp-1__b at=1 } -view on-dp-1__c",
            "+popup on-dp-1__m at=on-dp-1__a menu=shared bar=\"on-dp-1__a on-dp-1__b\" window=w:x",
            "!close 3 o:n ?measure 0 on-dp-1__a .focus on-dp-1__a seat=c:s",
            ".set shared value=1 .activate w:x !ack click 2",
        ] {
            assert!(out.contains(part), "no {part} in {out}");
        }
    }

    #[test]
    fn events_find_their_part() {
        let mut commands = parse(
            "!pointerdown 0 panel:on-dp-1__bar target=panel:on-dp-1__x
             !click 1 bar !click 2 on-dp-11__bar",
        )
        .unwrap();
        let own = prefix("c:dp-1");
        let is_own: Vec<bool> = commands.iter_mut().map(|c| is_for(c, &own)).collect();
        assert_eq!(is_own, [true, false, false]);
        let expected = parse("!pointerdown 0 bar target=x").unwrap();
        assert_eq!(commands[0], expected[0]);
    }

    #[test]
    fn a_tree_can_be_made_again() {
        let old = tree("+a x:a n=1 { +b x:b flag +b x:c { +b x:d } } +a x:e");
        let mut new = ObjectTree::new();
        new.apply(&replay(&old), str::to_owned, |_, _| ());
        assert_eq!(new.len(), 5);
        for object in old.values() {
            let same: &ObjectState = new.get(&object.id).unwrap();
            assert_eq!(same.props, object.props);
            assert_eq!(
                (&same.children, &same.parent),
                (&object.children, &object.parent)
            );
        }
    }

    #[test]
    fn all_parts_count_together() {
        let counts = Counts::default();
        let other = counts.clone();
        assert_eq!(
            (counts.next("a"), other.next("a"), other.next("b")),
            (0, 1, 0)
        );
    }
}
