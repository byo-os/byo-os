//! Small windows that agents make themselves, with the commands that any app uses. What someone does in one is a message
//! to the agent. They can only have harmless things: nothing that gets to files, other windows or passwords.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;
use std::time::{Duration, Instant};

use byo::{ByteStr, Command, Prop};
use byo_acp::compose::Message;
use byo_acp::mcp::{Outcome, text as said};
use byo_acp::news::Wish;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::{plain, tr};

use super::{Input, Work, own};

const MOST_WINDOWS: usize = 5;
const MOST_COMMANDS: usize = 2000;
const LONGEST: usize = 64 * 1024;
/// How often someone can press something
const PAUSE: Duration = Duration::from_millis(300);

const TYPES: [&str; 20] = [
    "view",
    "text",
    "scroll-view",
    "button",
    "button-group",
    "checkbox",
    "switch",
    "radio-group",
    "segmented",
    "select",
    "tabs",
    "slider",
    "stepper",
    "progress-bar",
    "text-field",
    "form-group",
    "form-row",
    "icon",
    "share-bar",
    "list-item",
];
const PROPS: [&str; 52] = [
    "class",
    "width",
    "height",
    "hidden",
    "direction",
    "background-color",
    "border-color",
    "opacity",
    "content",
    "spans",
    "label",
    "title",
    "detail",
    "hint",
    "value",
    "default-value",
    "checked",
    "default-checked",
    "options",
    "placeholder",
    "multiline",
    "min",
    "max",
    "step",
    "unit",
    "mark",
    "from",
    "ticks",
    "plain",
    "inline",
    "state",
    "total",
    "legend",
    "selectable",
    "disabled",
    "variant",
    "tone",
    "size",
    "sign",
    "icon",
    "icons",
    "name",
    "separators",
    "selected",
    "tooltip",
    "role",
    "aria-label",
    "autofocus",
    "notify",
    "data",
    "color",
    "fits",
];

#[derive(Default)]
pub struct Uis {
    all: BTreeMap<u32, Ui>,
    last: u32,
}

struct Ui {
    title: String,
    /// Types, labels, and whether a change is told at once, by their local IDs
    things: BTreeMap<String, Thing>,
    /// What people have entered
    values: BTreeMap<String, String>,
    pressed: Option<Instant>,
}

#[derive(Debug, Clone, Default, PartialEq)]
struct Thing {
    kind: String,
    label: String,
    tells: bool,
}

/// What an agent has written, with IDs of ours
#[derive(Debug, Default)]
struct Checked {
    /// Everything that belongs into the window
    inside: Vec<Command>,
    /// What is about something that is there already
    others: Vec<Command>,
    things: BTreeMap<String, Thing>,
    gone: BTreeSet<String>,
}

fn check_class(class: &str) -> String {
    // It stays in its window.
    let is_fine = |c: &&str| !c.split(':').any(|c| matches!(c, "fixed" | "anchored"));
    class
        .split_whitespace()
        .filter(is_fine)
        .collect::<Vec<_>>()
        .join(" ")
}

fn check_props(kind: &str, props: &[Prop], thing: &mut Thing) -> Result<Vec<Prop>, String> {
    let mut all = Vec::new();
    for prop in props {
        let key = prop.key();
        if !PROPS.contains(&key) {
            return Err(format!(
                "'{key}' can't be used here. These can: {}",
                PROPS.join(", ")
            ));
        }
        let is_name = matches!(key, "icon" | "icons") || (kind == "icon" && key == "name");
        match prop {
            Prop::Refer { .. } => return Err("Texts can't be references".into()),
            // Pictures and files of others
            Prop::Value { value, .. } if is_name && value.contains(['$', '/']) => {
                return Err("Icons have to be names such as sf:star".into());
            }
            Prop::Value { value, .. } if key == "class" => {
                all.push(val("class", check_class(value)))
            }
            Prop::Value { value, .. } if key == "label" => {
                thing.label = plain::line(value, 120);
                all.push(prop.clone());
            }
            Prop::Value { .. } | Prop::Boolean { .. } | Prop::Remove { .. } if key == "notify" => {
                thing.tells = !matches!(prop, Prop::Remove { .. });
            }
            _ => all.push(prop.clone()),
        }
    }
    Ok(all)
}

/// `name` is that of the window.
fn check(
    text: &str,
    name: &str,
    known: &BTreeMap<String, Thing>,
    is_new: bool,
) -> Result<Checked, String> {
    if text.len() > LONGEST {
        return Err(format!("At most {LONGEST} bytes"));
    }
    let commands = byo::parser::parse(text).map_err(|e| format!("That isn't BYO syntax: {e}"))?;
    if commands.len() > MOST_COMMANDS {
        return Err(format!("At most {MOST_COMMANDS} commands"));
    }
    let mut checked = Checked {
        things: known.clone(),
        ..Checked::default()
    };
    let mut depth = 0;
    // Where what is in a block goes, which is where what has it went
    let mut is_inside = true;
    for command in commands {
        let id_of = |id: &ByteStr| match id.contains(':') || id.len() > 64 {
            true => Err(format!("'{id}' can't be an ID here")),
            false => Ok(ByteStr::from(match &**id {
                "_" => "_".to_owned(),
                id => format!("{name}-i-{id}"),
            })),
        };
        let fits = |kind: &ByteStr| match TYPES.contains(&&**kind) {
            true => Ok(()),
            false => Err(format!(
                "'{kind}' can't be used here. These can: {}",
                TYPES.join(", ")
            )),
        };
        let new = match command {
            Command::Upsert { kind, id, props } => {
                fits(&kind)?;
                let mut thing = Thing {
                    kind: kind.to_string(),
                    ..Thing::default()
                };
                let mut props = check_props(&kind, &props, &mut thing)?;
                match &*kind {
                    "text-field" => props.push(val("events", "input,change")),
                    "view" if &*id != "_" && thing.tells => props.push(val("events", "click")),
                    _ => {}
                }
                if depth == 0 {
                    is_inside = !known.contains_key(&*id);
                }
                if &*id != "_" {
                    checked.things.insert(id.to_string(), thing);
                }
                let id = id_of(&id)?;
                Command::Upsert { kind, id, props }
            }
            Command::Patch { kind, id, props } => {
                fits(&kind)?;
                let Some(thing) = checked.things.get_mut(&*id) else {
                    return Err(format!("There is no '{id}'"));
                };
                let props = check_props(&kind, &props, thing)?;
                if depth == 0 {
                    is_inside = false;
                }
                let id = id_of(&id)?;
                Command::Patch { kind, id, props }
            }
            Command::Destroy { kind, id } if !is_new => {
                if depth == 0 {
                    is_inside = false;
                }
                checked.things.remove(&*id);
                checked.gone.insert(id.to_string());
                let id = id_of(&id)?;
                Command::Destroy { kind, id }
            }
            Command::Push { slot } => {
                depth += 1;
                Command::Push { slot }
            }
            Command::Pop => {
                depth -= 1;
                if depth < 0 {
                    return Err("There is a '}' too many".into());
                }
                Command::Pop
            }
            _ => return Err("Only +, @, - and { } can be used here".into()),
        };
        match is_inside {
            true => checked.inside.push(new),
            false => checked.others.push(new),
        }
    }
    match depth {
        0 => Ok(checked),
        _ => Err("There is a '}' missing".into()),
    }
}

fn window(key: u64, number: u32) -> String {
    own(key, &format!("u{number}"))
}

/// The number of a window from what it is called to agents
fn number(name: &str) -> Option<u32> {
    name.strip_prefix('u')?.parse().ok()
}

impl Uis {
    fn send(&self, key: u64, number: u32, checked: &Checked, out: &SharedOut) {
        let body = format!("{}-body", window(key, number));
        out.batch(|em| {
            if !checked.inside.is_empty() {
                em.patch_with("scroll-view", &body, &[] as &[Prop], |em| {
                    em.commands(&checked.inside)
                })?;
            }
            em.commands(&checked.others)
        });
    }

    fn open(
        &mut self,
        key: u64,
        agent: &str,
        title: &str,
        [width, height]: [f64; 2],
        text: &str,
        out: &SharedOut,
    ) -> Result<u32, String> {
        if self.all.len() >= MOST_WINDOWS {
            return Err(format!(
                "At most {MOST_WINDOWS} windows at once. Close one first."
            ));
        }
        let number = self.last + 1;
        let id = window(key, number);
        let checked = check(text, &id, &BTreeMap::new(), true)?;
        self.last = number;
        let agent = plain::line(agent, 40);
        // Nobody may take it for a window of an app or the system.
        let whole = format!("{title} — {agent}");
        let window = [
            val("title", whole),
            val("app-id", "org.byo.Agents"),
            val("width", format!("{width}")),
            val("height", format!("{height}")),
        ];
        let mut page = Page::new(());
        page.put_with("app-window", &id, &window, |page| {
            // Windows have no background of their own.
            let class = "w-full h-full flex-col skin-window-content dir-auto rounded-b-concentric overflow-clip";
            let props = [val("class", class), flag("focusable")];
            page.put_with("view", &format!("{id}-frame"), &props, |page| {
                let class = "flex-1 min-h-0 w-full flex-col gap-3 p-dialog";
                page.put("scroll-view", &format!("{id}-body"), &[val("class", class)]);
                let note = tr!("Made by {agent}. What you enter here is sent to it.", agent);
                let class = "px-dialog py-2 text-xs text-fg-muted border-t border-line";
                page.view(&format!("{id}-foot"), class, |page| {
                    page.text(&format!("{id}-note"), &note, "text-xs text-fg-muted");
                });
            });
        });
        page.send(out);
        self.send(key, number, &checked, out);
        let ui = Ui {
            title: title.to_owned(),
            things: checked.things,
            values: BTreeMap::new(),
            pressed: None,
        };
        self.all.insert(number, ui);
        Ok(number)
    }

    fn update(&mut self, key: u64, number: u32, text: &str, out: &SharedOut) -> Result<(), String> {
        let gone = "This window isn't open any more. The user may have closed it.";
        let ui = self.all.get_mut(&number).ok_or(gone)?;
        let checked = check(text, &window(key, number), &ui.things, false)?;
        ui.things.clone_from(&checked.things);
        for id in &checked.gone {
            ui.values.remove(id);
        }
        self.send(key, number, &checked, out);
        Ok(())
    }

    fn close(&mut self, key: u64, number: u32, out: &SharedOut) -> Option<Ui> {
        let ui = self.all.remove(&number)?;
        out.batch(|em| em.destroy("app-window", &window(key, number)));
        Some(ui)
    }

    pub fn close_all(&mut self, key: u64, out: &SharedOut) {
        for number in self.all.keys().copied().collect::<Vec<_>>() {
            self.close(key, number, out);
        }
    }

    /// `name` is that of an object, without the number of the session. Returns what has to be told to the agent.
    pub fn event(
        &mut self,
        key: u64,
        kind: &str,
        name: &str,
        props: &[Prop],
        out: &SharedOut,
    ) -> Option<Wish> {
        let (of, rest) = name.split_once('-').unwrap_or((name, ""));
        let number = number(of)?;
        if rest.is_empty() {
            match kind {
                "configure" => {
                    let mut page = Page::new(());
                    page.resize(&window(key, number), props);
                    page.send(out);
                }
                "close" => drop(self.close(key, number, out)),
                _ => {}
            }
            return None;
        }
        let ui = self.all.get_mut(&number)?;
        let id = rest.strip_prefix("i-")?;
        let thing = ui.things.get(id)?.clone();
        if let "input" | "change" = kind {
            let value = match (get(props, "value"), get(props, "checked")) {
                (Some(value), _) | (None, Some(value)) => value.to_owned(),
                (None, None) => has(props, "checked").to_string(),
            };
            ui.values
                .insert(id.to_owned(), plain::lines(&value, 10_000));
        }
        let is_done = match kind {
            "press" | "click" => true,
            "change" => thing.tells || has(props, "entered"),
            _ => false,
        };
        let is_soon = ui.pressed.is_some_and(|p| p.elapsed() < PAUSE);
        if !is_done || is_soon {
            return None;
        }
        ui.pressed = Some(Instant::now());
        let message = Message {
            text: ui.tell(number, kind, id, &thing),
            with: Vec::new(),
        };
        Some(Wish::Send(key, message))
    }
}

impl Ui {
    /// What someone has done, as their message to the agent, which they can see, too
    fn tell(&self, number: u32, kind: &str, id: &str, thing: &Thing) -> String {
        let name = if thing.label.is_empty() {
            id
        } else {
            &thing.label
        };
        let title = &self.title;
        let mut out = match kind {
            "press" | "click" => tr!("I pressed “{name}” in “{title}”.", name, title),
            _ => tr!("I changed “{name}” in “{title}”.", name, title),
        };
        // For the agent, which only knows these
        let _ = write!(out, " (u{number}, {id})");
        for (id, value) in &self.values {
            let name = self
                .things
                .get(id)
                .map(|t| t.label.as_str())
                .filter(|l| !l.is_empty());
            let name = name.map_or(String::new(), |label| format!(" ({label})"));
            let _ = write!(out, "\n{id}{name}: {value}");
        }
        out
    }
}

pub fn show(work: &Work, input: &Input) -> Outcome {
    let title = plain::line(input.must("title")?, 80);
    let text = input.must("content")?.to_owned();
    let side = |name, usual: f64, most: f64| {
        input
            .number(name)
            .unwrap_or(usual)
            .clamp(160.0, most)
            .round()
    };
    let size = [side("width", 420.0, 1200.0), side("height", 360.0, 900.0)];
    let key = work.key;
    work.with(move |engine, tools| {
        let agent = engine.names_of(key).map_or_else(String::new, |(agent, _)| agent);
        let uis = &mut tools.stages.entry(key).or_default().uis;
        let number = uis.open(key, &agent, &title, size, &text, &tools.out)?;
        said(format!(
            "The window u{number} is open. What the user presses or submits in it comes as their next message, so end your turn if you need that."
        ))
    })
}

fn wanted(input: &Input) -> Result<u32, String> {
    number(input.must("id")?)
        .ok_or_else(|| "'id' has to be what show_ui has said, such as u1".into())
}

pub fn update(work: &Work, input: &Input) -> Outcome {
    let (number, text) = (wanted(input)?, input.must("commands")?.to_owned());
    let key = work.key;
    work.with(move |_, tools| {
        let uis = &mut tools.stages.entry(key).or_default().uis;
        uis.update(key, number, &text, &tools.out)?;
        said("Done.")
    })
}

pub fn close(work: &Work, input: &Input) -> Outcome {
    let (number, key) = (wanted(input)?, work.key);
    work.with(move |_, tools| {
        let uis = &mut tools.stages.entry(key).or_default().uis;
        match uis.close(key, number, &tools.out) {
            Some(_) => said("Closed."),
            None => said("It was closed already."),
        }
    })
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;

    fn fails(text: &str) -> String {
        check(text, "t1-u1", &BTreeMap::new(), true).unwrap_err()
    }

    #[test]
    fn what_cant_be_in_it() {
        assert!(fails("+app-window w").contains("app-window"));
        assert!(fails("+view v background-image='$view(x:y)'").contains("background-image"));
        assert!(fails("+button b icon='$img(1)'").contains("sf:star"));
        assert!(fails("+icon i name='/home/ana/a.png'").contains("sf:star"));
        assert!(fails("+text-field f purpose=password").contains("purpose"));
        assert!(fails("+view v only-people").contains("only-people"));
        assert!(fails("+view other:v").contains("ID"));
        assert!(fails("#claim view").contains("Only"));
        assert!(fails(".focus other:v").contains("Only"));
        assert!(fails("@view v class=a").contains("no 'v'"));
        assert!(fails("+text t content=$t(x)").contains("references"));
        assert!(fails("+view v {").contains("syntax") || fails("+view v {").contains("missing"));
        assert!(
            check(
                "+view _ class='fixed p-2 md:fixed'",
                "a",
                &BTreeMap::new(),
                true
            )
            .is_ok()
        );
        assert_eq!(check_class("fixed p-2 md:fixed"), "p-2");
    }

    #[test]
    fn what_people_do_is_told() {
        let (out, take) = test_out();
        let mut uis = Uis::default();
        let content = "+text-field name label=Name +switch on label=On notify +view row { +button ok label=OK }";
        let number = uis
            .open(4, "Claude", "Your name", [420.0, 300.0], content, &out)
            .unwrap();
        let shown = take();
        assert!(shown.contains("title=\"Your name — Claude\""), "{shown}");
        assert!(shown.contains("@scroll-view t4-u1-body {"), "{shown}");
        assert!(shown.contains("+button t4-u1-i-ok label=OK"), "{shown}");
        assert!(!shown.contains("notify"));

        let value = [val("value", "Ada\u{1b}")];
        assert_eq!(uis.event(4, "input", "u1-i-name", &value, &out), None);
        let Some(Wish::Send(4, message)) = uis.event(4, "press", "u1-i-ok", &[], &out) else {
            panic!("nothing was told");
        };
        assert!(message.text.contains("“OK”") && message.text.contains("(u1, ok)"));
        assert!(
            message.text.ends_with("\nname (Name): Ada"),
            "{}",
            message.text
        );
        // Pressed twice
        assert_eq!(uis.event(4, "press", "u1-i-ok", &[], &out), None);
        uis.all.get_mut(&number).unwrap().pressed = None;
        let wish = uis.event(4, "change", "u1-i-on", &[val("checked", "true")], &out);
        assert!(matches!(wish, Some(Wish::Send(_, m)) if m.text.contains("on (On): true")));
        assert_eq!(uis.event(4, "press", "u1-i-other", &[], &out), None);

        take();
        uis.update(
            4,
            1,
            "@button ok disabled +text more content=Hi -switch on",
            &out,
        )
        .unwrap();
        let shown = take();
        assert!(shown.contains("@scroll-view t4-u1-body {"), "{shown}");
        assert!(shown.contains("@button t4-u1-i-ok disabled"), "{shown}");
        assert!(shown.contains("-switch t4-u1-i-on"), "{shown}");
        assert!(uis.update(4, 1, "@switch on label=x", &out).is_err());
        uis.event(4, "close", "u1", &[], &out);
        assert!(take().contains("-app-window t4-u1"));
        assert!(uis.update(4, 1, "+text a", &out).is_err());
    }
}
