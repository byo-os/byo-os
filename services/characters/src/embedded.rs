//! In-process character service for a single character-view. The app supplies
//! the view ID and reserves a local prefix for its expansion. The adapter
//! forwards replies to the controller and renders the expanded page.
use crate::{
    data::DATA,
    request, text_of,
    used::Used,
    view::{Settings, Told, View},
};
use byo::{Command, EventKind, Prop, ResponseKind};
use byo_kit::{
    out::val,
    page::Page,
    props::{get, has},
};

const SERVICE: &str = "characters:characters";

pub struct Characters {
    id: String,
    prefix: String,
    view: Option<View>,
    settings: Vec<Prop>,
    used: Used,
    seq: u64,
}

fn append(out: &mut Vec<Command>, page: Page) {
    if !page.commands.is_empty() {
        out.extend(byo::parser::parse_bytes(page.commands.into()).expect("valid character view"));
    }
}

impl Characters {
    pub fn new(id: &str, prefix: &str, saved: &str) -> Self {
        Self {
            id: id.into(),
            prefix: prefix.into(),
            used: Used::read(saved),
            seq: 0,
            view: None,
            settings: vec![],
        }
    }

    pub fn announce(&self) -> Command {
        Command::Upsert {
            kind: "characters".into(),
            id: SERVICE.into(),
            props: vec![],
        }
    }

    fn tell(&mut self, told: Told, reply: &mut impl FnMut(Command)) {
        let Some(view) = &self.view else { return };
        let mut emit = |event: &'static str, props: Vec<Prop>| {
            self.seq += 1;
            reply(Command::Event {
                kind: EventKind::from_wire(event),
                seq: self.seq,
                id: self.id.clone().into(),
                props,
            });
        };
        let event = match told {
            Told::Shown => {
                emit("navigate", view.place());
                "select"
            }
            Told::Selected => "select",
            Told::Opened => "open",
            _ => return,
        };
        let about = view.about(&self.used);
        if !about.is_empty() {
            emit(event, about);
        }
    }

    /// Deliver input to the expanded grid or pass it through to the app.
    pub fn input(&mut self, command: Command, mut reply: impl FnMut(Command)) -> Vec<Command> {
        let mut out = vec![];
        if let Command::Event {
            kind, id, props, ..
        } = &command
            && let Some(part) = id
                .strip_prefix(&self.prefix)
                .and_then(|s| s.strip_prefix('-'))
            && let Some(view) = &mut self.view
        {
            let mut page = Page::new(());
            let mut told = vec![];
            view.event(kind.as_str(), part, props, &self.used, &mut page, &mut told);
            append(&mut out, page);
            for action in told {
                self.tell(action, &mut reply);
            }
        } else {
            reply(command);
        }
        out
    }

    /// Expand one command at its original position in an app batch.
    pub fn expand(&mut self, cmd: Command, out: &mut Vec<Command>, mut reply: impl FnMut(Command)) {
        let mut page = Page::new(());
        match cmd {
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } if targets.len() == 1 && targets[0] == SERVICE => {
                reply(Command::Response {
                    kind: ResponseKind::from_wire(kind.as_str()),
                    seq,
                    props: request(kind.as_str(), &props, &self.used),
                    body: None,
                });
            }
            Command::Destroy { kind, id } if kind == "character-view" && id == self.id.as_str() => {
                self.view = None;
                page.remove("view", &format!("{}-root", self.prefix));
            }
            Command::Upsert { kind, id, props }
                if kind == "character-view" && id == self.id.as_str() =>
            {
                self.settings = props;
                let settings = Settings::parse(&self.settings);
                if let Some(view) = &mut self.view {
                    let changed = view.set(settings, &self.used);
                    view.update(&self.used, &mut page);
                    if changed {
                        self.tell(Told::Shown, &mut reply);
                    }
                } else {
                    let mut view = View::new(self.prefix.clone(), settings, false, &self.used);
                    view.draw(&self.used, &mut page);
                    self.view = Some(view);
                    self.tell(Told::Shown, &mut reply);
                }
            }
            Command::Patch { kind, id, props }
                if kind == "character-view" && id == self.id.as_str() =>
            {
                for prop in props {
                    self.settings.retain(|p| p.key() != prop.key());
                    if !matches!(prop, Prop::Remove { .. }) {
                        self.settings.push(prop);
                    }
                }
                if let Some(view) = &mut self.view {
                    let changed = view.set(Settings::parse(&self.settings), &self.used);
                    view.update(&self.used, &mut page);
                    if changed {
                        self.tell(Told::Shown, &mut reply);
                    }
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if target == self.id.as_str() => {
                let Some(view) = &mut self.view else { return };
                match kind.as_str() {
                    "navigate" => {
                        view.show(
                            get(&props, "category"),
                            get(&props, "text").unwrap_or_default(),
                            &self.used,
                            &mut page,
                        );
                        self.tell(Told::Shown, &mut reply);
                    }
                    "reveal" => {
                        if let Some((item, _)) = text_of(&props).and_then(|s| DATA.item(&s)) {
                            let changed = view.reveal(item, &self.used, &mut page);
                            self.tell(
                                if changed { Told::Shown } else { Told::Selected },
                                &mut reply,
                            );
                        }
                    }
                    "focus" => page.focus(&format!("{}-grid", self.prefix), ""),
                    _ => {}
                }
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if target == SERVICE => {
                let Some(text) = get(&props, "text") else {
                    return;
                };
                match kind.as_str() {
                    "copy" => {
                        self.used.note(get(&props, "of").unwrap_or(text));
                        self.seq += 1;
                        page.put(
                            "clipboard",
                            &format!("{}-copy", self.prefix),
                            &[val("text", text), val("version", self.seq.to_string())],
                        );
                    }
                    "favor" => {
                        self.used.favor(text, !has(&props, "off"));
                        reply(Command::Patch {
                            kind: "characters".into(),
                            id: target,
                            props: vec![],
                        });
                    }
                    _ => return,
                }
                if let Some(view) = &mut self.view
                    && view.has_favorites()
                {
                    view.refresh(&self.used, &mut page);
                    self.tell(Told::Shown, &mut reply);
                }
                page.put("state", "settings", &[val("text", self.used.write())]);
            }
            _ => out.push(cmd),
        }
        append(out, page);
    }
}
