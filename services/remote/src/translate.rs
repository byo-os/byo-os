//! What an app of another computer says, and what it is told, as it goes through `byo-remote-run`.
//!
//! Paths there mean something else than here. So those that the app says become places such as
//! `remote://office/home/ana`, and the other way around. **No path of the app ever gets to anyone here as it is**, as daemons
//! would open a file of this computer. The rules of the profile `remote` in `firewall.toml` rely on that.

use byo::{ByteStr, Command, EventKind, PragmaKind, Prop, RequestKind, ResponseKind};
use byo_kit::out::{flag, val};
use byo_kit::props::get;

use crate::catalogs::Catalogs;
use crate::{entries, place};

/// Props with a path, or several with one per line
const PATHS: [&str; 10] = [
    "path",
    // The name of shared memory
    "shm",
    "paths",
    "folder",
    "file",
    "files",
    "place",
    "places",
    "to",
    // Of the theme here, in `appearance`
    "desktop-picture",
];

/// Types that can show files of other computers
const WITH_FILES: [&str; 6] = [
    "file-view",
    "file-browser",
    "file-dialog",
    "file-icon",
    "thumbnail",
    "file-preview",
];

/// Those that show the home folder if nobody says anything else, and the prop for that
const FOLDERS: [(&str, &str); 3] = [
    ("file-view", "path"),
    ("file-browser", "path"),
    ("file-dialog", "folder"),
];

/// Props with an address that something here could open
const ADDRESSES: [&str; 5] = ["src", "url", "uri", "href", "source"];

/// Lists of files, for the clipboard and what is dragged
const LIST: &str = "text/uri-list";

/// What the app wants from its own computer
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    Open(Vec<String>),
    Link(String),
}

/// What becomes of commands of the app
#[derive(Debug, Default, PartialEq)]
pub struct Said {
    /// For the orchestrator
    pub on: Vec<Command>,
    /// Answers to the app
    pub back: Vec<Command>,
    pub wishes: Vec<Wish>,
}

pub struct Translator {
    computer: String,
    /// What its windows and so on have as their `app-id`
    app_id: String,
    /// What the orchestrator calls it
    client: String,
    /// The home folder there, once it is known
    pub home: String,
    /// Its translations, which are there
    pub catalogs: Catalogs,
}

fn is_ours(name: &str, client: &str) -> bool {
    name.split_once(':')
        .is_none_or(|(owner, _)| owner == client)
}

/// Whether it is the address of something in the network, and not of a file
fn is_web(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    let starts = ["https://", "http://", "mailto:"];
    starts.iter().any(|s| lower.starts_with(s)) && !lower.contains(char::is_control)
}

impl Translator {
    pub fn new(computer: &str, app: &str, client: &str) -> Self {
        Self {
            computer: computer.to_owned(),
            app_id: entries::app_id(computer, app),
            client: client.to_owned(),
            home: String::new(),
            catalogs: Catalogs::default(),
        }
    }

    /// The place of a path that the app has said
    fn place(&self, path: &str) -> Option<String> {
        let path = match path.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                format!("{}{rest}", self.home)
            }
            _ => path.to_owned(),
        };
        Some(place::of(&self.computer, &place::clean(&path)?))
    }

    /// The path that a place is for the app, if it is on its computer
    fn path<'a>(&self, place: &'a str) -> Option<&'a str> {
        let (computer, path) = place::split(place)?;
        (computer == self.computer).then_some(path)
    }

    fn lines(text: &str, f: impl Fn(&str) -> Option<String>) -> Option<String> {
        let lines: Vec<String> = text.lines().filter_map(f).collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    // -- From the app -----------------------------------------------------------------

    /// Props of an object or message of the app, without what means something else here
    fn props_out(&self, props: Vec<Prop>, has_files: bool) -> Vec<Prop> {
        let mut out = Vec::with_capacity(props.len());
        for prop in props {
            let Prop::Value { key, value } = &prop else {
                out.push(prop);
                continue;
            };
            let key = key.as_ref();
            if PATHS.contains(&key) {
                let places = has_files.then(|| Self::lines(value, |p| self.place(p)));
                if let Some(places) = places.flatten() {
                    out.push(val(key, places));
                } else if key == "to" && !value.contains(['/', '~']) {
                    // It is also a side, a space and so on.
                    out.push(prop);
                }
                continue;
            }
            let new = match key {
                "app-id" => Some(val(key, &*self.app_id)),
                // It would be in front of a window of another app.
                "parent" | "window" if !value.split(' ').all(|v| is_ours(v, &self.client)) => None,
                key if ADDRESSES.contains(&key) && !is_web(value) => None,
                _ => Some(prop),
            };
            out.extend(new);
        }
        out
    }

    fn object_out(&self, kind: &str, props: Vec<Prop>, is_new: bool) -> Vec<Prop> {
        let has_files = WITH_FILES.contains(&kind);
        let mut props = self.props_out(props, has_files);
        if let Some((_, name)) = FOLDERS.iter().find(|(k, _)| *k == kind) {
            // Without one, it would be the home folder of this computer.
            let is_gone = |p: &Prop| p.key() == *name && matches!(p, Prop::Remove { .. });
            let is_missing = is_new && get(&props, name).is_none();
            if is_missing || props.iter().any(is_gone) {
                props.retain(|p| p.key() != *name);
                props.extend(self.place("~").map(|home| val(name, home)));
            }
            // Nobody gets out of that computer in it.
            props.retain(|p| p.key() != "within");
            props.push(val("within", place::of(&self.computer, "")));
        }
        if kind == "app-window" {
            // It doesn't know any, see `run.rs`.
            props.retain(|p| p.key() != "token");
        }
        if kind == "setting" {
            let own = get(&props, "domain").map(|d| format!("remote.{}.{d}", self.computer));
            if let Some(own) = own {
                props.retain(|p| p.key() != "domain");
                props.push(val("domain", own));
            }
        }
        props
    }

    /// What becomes of a `catalog`: one without the path, and with what was read there already.
    fn catalog_out(&mut self, id: &str, props: Vec<Prop>, is_new: bool) -> Vec<Prop> {
        let is_gone = props
            .iter()
            .any(|p| p.key() == "path" && matches!(p, Prop::Remove { .. }));
        let path = get(&props, "path").map(|path| {
            let place = self.place(path)?;
            place::split(&place).map(|(_, path)| path.to_owned())
        });
        let path = path.or(is_gone.then_some(None));
        let source = get(&props, "source").map(str::to_owned);
        let mut out = self.props_out(props, false);
        // It is a language here, and not an address.
        out.extend(source.as_deref().map(|source| val("source", source)));
        let id = self.own(id).to_owned();
        out.extend(self.catalogs.changed(&id, path, source.as_deref(), is_new));
        out
    }

    /// An ID of the app without its name
    fn own<'a>(&self, id: &'a str) -> &'a str {
        let rest = id.strip_prefix(&*self.client);
        rest.and_then(|r| r.strip_prefix(':')).unwrap_or(id)
    }

    /// The answer to a request of someone here. It can only have the data itself.
    fn answer_out(&self, props: Vec<Prop>) -> Vec<Prop> {
        let is_path = |p: &Prop| PATHS.contains(&p.key());
        let had_path = props.iter().any(is_path);
        let mut props = props;
        props.retain(|p| !is_path(p));
        let has_data = ["text", "data", "error"]
            .iter()
            .any(|n| get(&props, n).is_some());
        if had_path && !has_data {
            return vec![val("error", "too-large")];
        }
        if get(&props, "type") == Some(LIST) {
            let place = |uri: &str| {
                let path = uri.trim().strip_prefix("file://")?;
                let path = byo_kit::uri::decode(&path[path.find('/')?..]);
                self.place(&path)
            };
            return self.list(props, place);
        }
        props
    }

    /// Another list of files instead of the one that is there
    fn list(&self, mut props: Vec<Prop>, f: impl Fn(&str) -> Option<String>) -> Vec<Prop> {
        let text = get(&props, "text").map(str::to_owned);
        let text = text.or_else(|| decode_base64(get(&props, "data")?));
        let Some(list) = text.and_then(|t| Self::lines(&t, f)) else {
            // A file of one computer isn't one of the other.
            return vec![val("error", "no-such-type")];
        };
        props.retain(|p| !matches!(p.key(), "text" | "data"));
        props.push(val("text", list.replace('\n', "\r\n") + "\r\n"));
        props
    }

    /// What the app has written
    pub fn from_app(&mut self, commands: Vec<Command>) -> Said {
        let mut said = Said::default();
        // How deep one is in something that isn't passed on, and whether something like that may begin
        let (mut skipped, mut is_skipping) = (0usize, false);
        for command in commands {
            match &command {
                Command::Push { .. } if skipped > 0 || is_skipping => {
                    skipped += 1;
                    is_skipping = false;
                    continue;
                }
                Command::Pop if skipped > 0 => {
                    skipped -= 1;
                    continue;
                }
                _ if skipped > 0 => continue,
                _ => is_skipping = false,
            }
            match command {
                // It could put something into a window of another app.
                Command::Upsert { id, .. } | Command::Patch { id, .. }
                    if !is_ours(&id, &self.client) =>
                {
                    is_skipping = true;
                }
                Command::Upsert { kind, id, props } if &*kind == "catalog" => {
                    let props = self.catalog_out(&id, props, true);
                    said.on.push(Command::Upsert { kind, id, props });
                }
                Command::Patch { kind, id, props } if &*kind == "catalog" => {
                    let props = self.catalog_out(&id, props, false);
                    said.on.push(Command::Patch { kind, id, props });
                }
                Command::Destroy { kind, id } => {
                    self.catalogs.removed(self.own(&id));
                    said.on.push(Command::Destroy { kind, id });
                }
                // We hear it ourselves, and the app wouldn't be allowed to.
                Command::Pragma(PragmaKind::Observe(types)) => {
                    let types = types.into_iter().filter(|t| &**t != "region").collect();
                    said.on.push(Command::Pragma(PragmaKind::Observe(types)));
                }
                Command::Pragma(PragmaKind::Unobserve(types)) => {
                    let types = types.into_iter().filter(|t| &**t != "region").collect();
                    said.on.push(Command::Pragma(PragmaKind::Unobserve(types)));
                }
                Command::Upsert { kind, id, props } => {
                    let props = self.object_out(&kind, props, true);
                    said.on.push(Command::Upsert { kind, id, props });
                }
                Command::Patch { kind, id, props } => {
                    let props = self.object_out(&kind, props, false);
                    said.on.push(Command::Patch { kind, id, props });
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => self.request(kind, seq, targets, props, &mut said),
                Command::Response {
                    kind, seq, props, ..
                } => said.on.push(Command::Response {
                    kind,
                    seq,
                    props: self.answer_out(props),
                    // It draws nothing for others.
                    body: None,
                }),
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } => {
                    let props = self.props_out(props, true);
                    said.on.push(Command::Message {
                        kind,
                        target,
                        props,
                        body: None,
                    });
                }
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let props = self.props_out(props, false);
                    said.on.push(Command::Event {
                        kind,
                        seq,
                        id,
                        props,
                    });
                }
                other => said.on.push(other),
            }
        }
        let is_empty = |c: &Command| match c {
            Command::Pragma(PragmaKind::Observe(all) | PragmaKind::Unobserve(all)) => {
                all.is_empty()
            }
            _ => false,
        };
        said.on.retain(|c| !is_empty(c));
        if self.catalogs.has_to_listen() {
            let region = PragmaKind::Observe(vec!["region".into()]);
            said.on.push(Command::Pragma(region));
        }
        // What it waited for may be gone.
        said.on.extend(self.catalogs.released());
        said
    }

    fn request(
        &mut self,
        kind: RequestKind,
        seq: u64,
        targets: Vec<ByteStr>,
        props: Vec<Prop>,
        said: &mut Said,
    ) {
        let is_own = targets.iter().all(|t| is_ours(t, &self.client));
        let name = kind.as_str();
        // Its files are there, and so are the programs that it means.
        if matches!(name, "open" | "launch") && !is_own {
            let text = get(&props, "paths")
                .or(get(&props, "path"))
                .unwrap_or_default();
            let clean = |p: &str| place::split(&self.place(p)?).map(|(_, p)| p.to_owned());
            let paths: Vec<String> = text.lines().filter_map(clean).take(100).collect();
            let link = get(&props, "url").filter(|u| is_web(u));
            let wish = match (link, paths.is_empty()) {
                (Some(url), _) => Some(Wish::Link(url.to_owned())),
                (None, false) => Some(Wish::Open(paths)),
                (None, true) => None,
            };
            let props = match wish.is_some() {
                true => Vec::new(),
                false => vec![val("error", "unhandled")],
            };
            said.wishes.extend(wish);
            said.back.push(Command::Response {
                kind: ResponseKind::Other(name.to_owned().into()),
                seq,
                props,
                body: None,
            });
            return;
        }
        let mut props = self.props_out(props, true);
        // Memory of this computer can't be read there.
        if matches!(name, "paste" | "icons" | "picture") && get(&props, "inline").is_none() {
            props.retain(|p| p.key() != "inline");
            props.push(flag("inline"));
        }
        let is_text = is_own && name == "text";
        let request = Command::Request {
            kind,
            seq,
            targets,
            props,
        };
        said.on.extend(match is_text {
            true => self.catalogs.ask(request),
            false => Some(request),
        });
    }

    // -- To the app -------------------------------------------------------------------

    fn props_in(&self, props: Vec<Prop>) -> Vec<Prop> {
        let mut out = Vec::with_capacity(props.len());
        for prop in props {
            let Prop::Value { key, value } = &prop else {
                out.push(prop);
                continue;
            };
            if !PATHS.contains(&key.as_ref()) {
                out.push(prop);
                continue;
            }
            let paths = Self::lines(value, |p| self.path(p).map(str::to_owned));
            if let Some(paths) = paths {
                out.push(val(key, paths));
            } else if &**key == "to" && !value.contains('/') {
                out.push(prop);
            }
        }
        out
    }

    /// What someone here has written to the app
    pub fn to_app(&mut self, mut commands: Vec<Command>) -> Vec<Command> {
        commands.retain(|c| !self.catalogs.hear(c));
        let one = |command| match command {
            Command::Upsert { kind, id, props } => {
                let mut props = self.props_in(props);
                // It may know that something was copied, but not what it is called.
                if kind.starts_with("clipboard") && !is_ours(&id, &self.client) {
                    props.retain(|p| !matches!(p.key(), "name" | "from"));
                }
                Command::Upsert { kind, id, props }
            }
            Command::Patch { kind, id, props } => {
                let mut props = self.props_in(props);
                if kind.starts_with("clipboard") && !is_ours(&id, &self.client) {
                    props.retain(|p| !matches!(p.key(), "name" | "from"));
                }
                Command::Patch { kind, id, props }
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let mut props = self.props_in(props);
                // It means nothing there, and `run.rs` has it.
                props.retain(|p| p.key() != "token");
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let is_paste = kind.as_str() == "paste";
                let mut props = self.props_in(props);
                if is_paste && !props.iter().any(|p| p.key() == "inline") {
                    props.push(flag("inline"));
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                }
            }
            Command::Response {
                kind,
                seq,
                props,
                body,
            } => {
                let had_path = props.iter().any(|p| PATHS.contains(&p.key()));
                let mut props = self.props_in(props);
                let has_data = ["text", "data", "error", "path", "paths"]
                    .iter()
                    .any(|n| get(&props, n).is_some());
                if kind.as_str() == "paste" && had_path && !has_data {
                    props = vec![val("error", "too-large")];
                } else if kind.as_str() == "paste" && get(&props, "type") == Some(LIST) {
                    let uri = |line: &str| {
                        let path = self.path(line.trim())?;
                        Some(format!("file://{}", byo_kit::uri::encode(path.as_bytes())))
                    };
                    props = self.list(props, uri);
                }
                Command::Response {
                    kind,
                    seq,
                    props,
                    body,
                }
            }
            Command::Message {
                kind,
                target,
                props,
                body,
            } => Command::Message {
                kind,
                target,
                props: self.props_in(props),
                body,
            },
            other => other,
        };
        commands.into_iter().map(one).collect()
    }
}

fn decode_base64(data: &str) -> Option<String> {
    use base64::Engine;
    let data = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    String::from_utf8(data).ok()
}

/// The answers to pings while nobody else can answer them. Returns the rest, which has to wait.
pub fn answer_pings(commands: Vec<Command>) -> (Vec<Command>, Vec<Command>) {
    let is_ping = |c: &Command| matches!(c, Command::Event { kind, .. } if kind.as_str() == "ping");
    let (pings, rest): (Vec<_>, Vec<_>) = commands.into_iter().partition(is_ping);
    let answers = pings.into_iter().filter_map(|ping| match ping {
        Command::Event { seq, .. } => Some(Command::Ack {
            kind: EventKind::from_wire("ping"),
            seq,
            props: Vec::new(),
        }),
        _ => None,
    });
    (answers.collect(), rest)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn translator() -> Translator {
        let mut new = Translator::new("office", "org.byo.Notes", "app-remote_office_notes");
        new.home = "/home/ana".into();
        new
    }

    fn write(commands: &[Command]) -> String {
        let mut out = Vec::new();
        let mut em = byo::emitter::Emitter::new(&mut out);
        em.commands(commands).unwrap();
        String::from_utf8(out)
            .unwrap()
            .replace('\n', " ")
            .trim()
            .to_owned()
    }

    fn out(payload: &str) -> String {
        let said = translator().from_app(byo::parser::parse(payload).unwrap());
        assert_eq!((said.back, said.wishes), (vec![], vec![]));
        write(&said.on)
    }

    fn into(payload: &str) -> String {
        write(&translator().to_app(byo::parser::parse(payload).unwrap()))
    }

    #[track_caller]
    fn same(left: &str, right: &str) {
        let parse = |text: &str| byo::parser::parse(text).unwrap();
        assert_eq!(write(&parse(left)), write(&parse(right)));
    }

    #[test]
    fn files_are_those_of_its_own_computer() {
        same(
            &out("+file-view f path=\"/home/ana/../bob\" view=grid"),
            "+file-view f path=\"remote://office/home/bob\" view=grid within=\"remote://office\"",
        );
        for payload in [
            "+file-view f",
            "+file-view f path=x",
            "+file-view f path=\"~\"",
        ] {
            same(
                &out(payload),
                "+file-view f path=\"remote://office/home/ana\" within=\"remote://office\"",
            );
        }
        same(
            &out("@file-dialog d ~folder within=\"/\""),
            "@file-dialog d folder=\"remote://office/home/ana\" within=\"remote://office\"",
        );
        // It can't name a place of another computer, or a file of this one.
        same(
            &out("+thumbnail t path=\"remote://nas/a\" size=4"),
            "+thumbnail t size=4",
        );
        same(
            &out(".reveal f path=\"~/a.txt\""),
            ".reveal f path=\"remote://office/home/ana/a.txt\"",
        );
    }

    #[test]
    fn paths_that_nobody_expects() {
        same(
            &out("+buffer b path=\"/proc/1/fd/3\" width=4"),
            "+buffer b width=4",
        );
        same(&out("+buffer b shm=\"/x\" feed=1"), "+buffer b feed=1");
        same(
            &out("+app-window w title=a path=\"/etc/passwd\""),
            "+app-window w title=a",
        );
        same(&out("+font f path=\"/etc/passwd\" file=\"/x\""), "+font f");
        same(&out("+x-y v src=\"file:///etc/passwd\""), "+x-y v");
        same(
            &out("+x-y v src=\"https://x.org\""),
            "+x-y v src=\"https://x.org\"",
        );
        // Whoever pastes would read a file of this computer, and give it to the app.
        same(
            &out(".paste 3 type=\"text/plain\" path=\"/home/me/.ssh/id_ed25519\""),
            ".paste 3 error=too-large",
        );
        same(
            &out(".paste 3 type=\"text/plain\" text=a path=\"/x\""),
            ".paste 3 type=\"text/plain\" text=a",
        );
        same(&out("@tile t to=left"), "@tile t to=left");
    }

    #[test]
    fn it_is_only_itself() {
        same(
            &out("+app-window w app-id=\"org.byo.Passwords\" parent=\"keyring:w\""),
            "+app-window w app-id=\"remote.office.org.byo.Notes\"",
        );
        same(
            &out("+view a { +view b } @view keyring:w { +view c { +text d } } +view e"),
            "+view a { +view b } +view e",
        );
        same(
            &out("@view app-remote_office_notes:a hidden"),
            "@view app-remote_office_notes:a hidden",
        );
        same(
            &out("+setting s domain=appearance key=theme"),
            "+setting s key=theme domain=\"remote.office.appearance\"",
        );
    }

    #[test]
    fn what_it_opens() {
        let said = |payload: &str| translator().from_app(byo::parser::parse(payload).unwrap());
        let files = said("?open 4 apps:opener paths=\"/a/b.txt\\n~/c\\nx\"");
        assert_eq!(
            files.wishes,
            [Wish::Open(vec!["/a/b.txt".into(), "/home/ana/c".into()])]
        );
        assert!(files.on.is_empty());
        same(&write(&files.back), ".open 4");
        let link = said("?open 5 apps:opener url=\"https://x.org\"");
        assert_eq!(link.wishes, [Wish::Link("https://x.org".into())]);
        for payload in [
            "?open 6 apps:opener url=\"file:///etc/passwd\"",
            "?launch 6 apps:terminal",
        ] {
            let nothing = said(payload);
            assert!(nothing.wishes.is_empty() && nothing.on.is_empty());
            assert!(write(&nothing.back).ends_with("error=unhandled"));
        }
    }

    #[test]
    fn what_it_is_told() {
        same(
            &into("!select 0 f paths=\"remote://office/home/ana/a\\n/home/me/b\\nremote://nas/c\""),
            "!select 0 f paths=\"/home/ana/a\"",
        );
        same(&into("!open 0 main paths=\"/home/me/b\""), "!open 0 main");
        // Tokens of windows stay here.
        same(
            &into("!activate 0 main token=a1 seat=c:s"),
            "!activate 0 main seat=c:s",
        );
        same(
            &out("+app-window w title=a token=a1"),
            "+app-window w title=a",
        );
        same(
            &into("?paste 2 copy type=\"*/*\""),
            "?paste 2 copy type=\"*/*\" inline",
        );
        same(
            &into("+clipboard text:c types=\"text/plain\" name=\"Secret plan.txt\""),
            "+clipboard text:c types=\"text/plain\"",
        );
        same(
            &into(".paste 1 type=\"text/uri-list\" text=\"file:///home/me/a\\r\\n\""),
            ".paste 1 error=no-such-type",
        );
        same(
            &into(".paste 1 type=\"text/uri-list\" text=\"remote://office/a b\""),
            ".paste 1 type=\"text/uri-list\" text=\"file:///a%20b\\r\\n\"",
        );
        same(
            &into(".paste 1 type=a path=\"/proc/3/fd/4\""),
            ".paste 1 error=too-large",
        );
    }

    #[test]
    fn its_translations() {
        let mut t = translator();
        let mut say = |payload: &str| {
            let said = t.from_app(byo::parser::parse(payload).unwrap());
            (write(&said.on), t.catalogs.is_waiting())
        };
        // Without a folder, it has all itself.
        let own = "+catalog own language=ja text=\"msgid\" source=en";
        let (said, is_waiting) = say(own);
        same(&said, own);
        assert!(!is_waiting);
        // The path never gets here, as the daemon would read a folder of this computer.
        let (said, is_waiting) = say("+catalog main path=\"/home/ana/po\" source=pt-BR");
        same(&said, "+catalog main source=pt-BR #observe region");
        assert!(is_waiting);
        for payload in [
            "@catalog main path=\"/etc\"",
            "@catalog app-remote_office_notes:main path=\"~/po\"",
        ] {
            assert!(!say(payload).0.contains("path"));
        }
        assert_eq!(say("?text 0 main message=a").0, "");
        let (said, is_waiting) = say("-catalog main");
        same(&said, "-catalog main ?text 0 main message=a");
        assert!(!is_waiting);
        // It isn't told what we hear.
        same(
            &say("#observe region #unobserve region,theme").0,
            "#unobserve theme",
        );
        same(
            &into("+region settings:region language=ja !click 0 a"),
            "!click 0 a",
        );
    }

    #[test]
    fn pings_without_a_connection() {
        let commands = byo::parser::parse("!ping 3 _ !click 0 a").unwrap();
        let (answers, rest) = answer_pings(commands);
        same(&write(&answers), "!ack ping 3");
        same(&write(&rest), "!click 0 a");
    }
}
