//! The menu of the system, and what it asks before it does something.

use std::fmt::Write;

use byo::Prop;
use byo_kit::live;
use byo_kit::opening::asked_by;
use byo_kit::{tr, tr_later, tr_now};

use crate::draw::quote;
use crate::{Object, Panel, is, prop, text};

/// Its number, which nothing else gets
pub const NUMBER: u32 = 0;
/// Instead of the ID of a menu, which would have a client in it
pub const ID: &str = "system";
/// The menu with its items, which others can show, too
pub const MENU: &str = "system-items";

/// An item: its name, what it says, and its keys. Without a name it is a line.
const ITEMS: [(&str, &str, &str); 14] = [
    ("about", tr_later!("About This Computer"), ""),
    ("", "", ""),
    ("install", "", ""),
    ("", "", ""),
    ("settings", tr_later!("Settings…"), ""),
    ("", "", ""),
    ("force", tr_later!("Force Quit…"), "Ctrl+Alt+Escape"),
    ("", "", ""),
    // Translators: Puts the computer to sleep
    ("sleep", tr_later!("Sleep"), ""),
    ("restart", tr_later!("Restart…"), ""),
    ("off", tr_later!("Shut Down…"), ""),
    ("", "", ""),
    ("lock", tr_later!("button", "Lock Screen"), ""),
    ("logout", tr_later!("Log Out…"), ""),
];

/// Whether something is there. If someone only tries the system, nobody has a password to come back with, and sleep could lose the
/// disc that it runs from.
pub fn is_offered(name: &str, is_live: bool) -> bool {
    match name {
        "install" => is_live,
        "sleep" | "lock" | "logout" => !is_live,
        _ => true,
    }
}

/// Something that ends everything: its name, a question, what else there is to say, a button,
/// and the command. Without one, it is up to the orchestrator.
struct End(
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
);
const ENDS: [End; 3] = [
    End(
        "restart",
        tr_later!("Restart the computer?"),
        tr_later!("All apps will close. Unsaved changes will be lost."),
        tr_later!("computer", "Restart"),
        "systemctl reboot",
    ),
    End(
        "off",
        tr_later!("Shut down the computer?"),
        tr_later!("All apps will close. Unsaved changes will be lost."),
        tr_later!("Shut Down"),
        "systemctl poweroff",
    ),
    End(
        "logout",
        tr_later!("Log out?"),
        tr_later!("All apps will close. Unsaved changes will be lost."),
        tr_later!("Log Out"),
        "",
    ),
];

/// The object for whoever else has a place for this menu, such as the menu of all apps
pub fn menu() -> String {
    let items = items();
    format!("\n+system-menu {ID} menu={MENU} {{ +menu {MENU} {{ {items} }} }}\n")
}

/// An item with the place that it has in the list
type Shown = (usize, &'static (&'static str, &'static str, &'static str));

/// The items that there are
fn shown(is_live: bool) -> Vec<Shown> {
    let mut all: Vec<Shown> = Vec::new();
    for (i, item) in ITEMS.iter().enumerate() {
        // A line is only between two items.
        let is_line = item.0.is_empty();
        let is_after_line = all.last().is_none_or(|(_, last): &Shown| last.0.is_empty());
        if is_offered(item.0, is_live) && !(is_line && is_after_line) {
            all.push((i, item));
        }
    }
    all.pop_if(|(_, last)| last.0.is_empty());
    all
}

fn items() -> String {
    let mut out = String::new();
    for (i, (name, label, keys)) in shown(live::is_live()) {
        let label = match *name {
            "install" => tr!("Install {system}…", system = live::system_name()),
            _ => tr_now!(label).to_owned(),
        };
        let _ = match *name {
            "" => writeln!(out, "+menu-item sys-line{i} type=separator"),
            name => {
                let keys = match *keys {
                    "" => String::new(),
                    keys => format!(" shortcut={}", quote(keys)),
                };
                writeln!(out, "+menu-item sys-{name} label={}{keys}", quote(&label))
            }
        };
    }
    out
}

/// One that can be ended
#[derive(Debug, Clone, PartialEq)]
struct Program {
    name: String,
    icon: String,
    /// The `application` object. Whoever has that knows how to end it.
    app: Option<String>,
    /// What ends it otherwise: numbers of processes, or the names of those of the orchestrator
    processes: Vec<(Option<u32>, String)>,
    is_hanging: bool,
}

impl Program {
    fn is(&self, other: &Self) -> bool {
        match (&self.app, &other.app) {
            (None, None) => self.processes.iter().any(|p| other.processes.contains(p)),
            (own, app) => own == app,
        }
    }
}

#[derive(Default)]
pub struct System {
    /// The question that is asked
    asked: Option<usize>,
    /// What the list has
    programs: Option<Vec<Program>>,
    chosen: Option<usize>,
}

/// What is asked before something ends: the question, what else there is to say, and the button
pub fn question(name: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let end = ENDS.iter().find(|e| e.0 == name)?;
    Some((tr_now!(end.1), text_of(end), tr_now!(end.3)))
}

/// What else there is to say
fn text_of(end: &End) -> &'static str {
    match live::is_live() {
        true => tr!("All files and settings of this session will be lost."),
        false => tr_now!(end.2),
    }
}

/// Escape goes back, Enter does it.
const BODY: &str = "events=keydown focusable autofocus
    class=\"w-full h-full flex flex-col p-5 gap-2 skin-window-content dir-auto rounded-b-concentric\"";

impl<W: std::io::Write> Panel<W> {
    fn lock(&mut self) {
        let locker = self.tree.objects_of_type("locker").into_iter().next();
        if let Some(id) = locker.map(|l| l.id.clone()) {
            self.batch(|em| em.message("lock", &id, &[]));
        }
    }

    /// `by` is the event for it, which says who and where that was.
    pub(crate) fn choose_system(&mut self, name: &str, by: &[Prop]) {
        let seat = prop(by, "seat");
        match name {
            "about" => self.show_app("about", "org.byo.About", by),
            "install" => self.show_app("installer", "org.byo.Installer", by),
            "settings" => self.show_app("preferences", "org.byo.Preferences", by),
            "force" => self.open_programs(seat),
            "sleep" => self.run("systemctl suspend"),
            "lock" => self.lock(),
            _ => {
                let Some(i) = ENDS.iter().position(|e| e.0 == name) else {
                    return;
                };
                let (question, more, button) = question(name).unwrap_or_default();
                self.system.asked = Some(i);
                let commands = format!(
                    "+app-window ask unlisted title={button} width=400 height=150 fixed {{
                        +view ask-body {BODY} {{
                            +dialog ask-dialog fills question actions={actions} {{
                                +text ask-q content={} class=\"text-base font-semibold text-fg\"
                                +text ask-m content={} class=\"text-sm text-fg-muted\"
                                +view ask-space class=flex-1
                                ::cancel {{ +button ask-no label={cancel} }}
                                ::confirm {{ +button ask-yes label={button} variant=primary }}
                            }}
                        }}
                    }}",
                    quote(question),
                    quote(more),
                    button = quote(button),
                    cancel = quote(tr!("Cancel")),
                    actions = quote(&format!("cancel={}\nconfirm={button}", tr!("Cancel"))),
                );
                self.show(&commands, "ask", seat);
            }
        }
    }

    /// Do it, after someone has said so.
    pub(crate) fn end(&mut self, name: &str) {
        match ENDS.iter().find(|e| e.0 == name).map(|e| e.4) {
            Some("") => self.request("end", &[]),
            Some(command) => self.run(command),
            None => {}
        }
    }

    fn show(&mut self, commands: &str, window: &str, seat: Option<&str>) {
        self.batch(|em| {
            em.raw(commands.as_bytes())?;
            let seat = seat.map(|s| Prop::val("seat", s));
            em.message("activate", window, seat.as_slice())
        });
    }

    fn request(&mut self, kind: &str, props: &[Prop]) {
        self.ask(kind, "orchestrator:session", props);
    }

    pub fn ask(&mut self, kind: &str, target: &str, props: &[Prop]) {
        let seq = self.next_request();
        self.request_as(seq, kind, target, props);
    }

    pub fn next_request(&self) -> u64 {
        self.seqs.next("?")
    }

    pub fn request_as(&mut self, seq: u64, kind: &str, target: &str, props: &[Prop]) {
        self.batch(|em| em.request(kind, seq, target, props));
    }

    /// Something that doesn't use the protocol
    fn run(&mut self, command: &str) {
        self.request(
            "start",
            &[Prop::val("command", command), Prop::flag("foreign")],
        );
    }

    /// All tasks, in Task Manager
    pub fn show_tasks(&mut self, by: &[Prop]) {
        let apps = self.tree.objects_of_type("application");
        let app = apps
            .iter()
            .find(|a| text(a, "app-id") == "org.byo.TaskManager");
        if let Some(app) = app.map(|a| a.id.clone()) {
            let mut props = vec![Prop::val("action", "tasks")];
            props.extend(asked_by(by));
            self.ask("launch", &app, &props);
        }
    }

    /// One of our apps: its window if there is one already, or else a new one. `name` is that of the program without `byo-`.
    fn show_app(&mut self, name: &str, app_id: &str, by: &[Prop]) {
        let apps = self.tree.objects_of_type("application");
        let app = apps.iter().find(|a| text(a, "app-id") == app_id);
        if let Some(app) = app.map(|a| a.id.clone()) {
            return self.ask("launch", &app, &asked_by(by));
        }
        // Nothing here knows apps, so it is started without that.
        let windows = self.tree.objects_of_type("window-info");
        let mut targets = windows.iter().map(|w| text(w, "window"));
        let client = format!("app-{name}:");
        match targets.find(|w| w.starts_with(&client)).map(str::to_owned) {
            Some(window) => self.show("", &window, prop(by, "seat")),
            None => {
                let command = Prop::val("command", format!("byo-{name}"));
                let name = Prop::val("name", name.to_owned());
                self.request("start", &[command, name]);
            }
        }
    }

    fn close_window(&mut self, id: &str) {
        self.batch(|em| em.destroy("app-window", id));
    }

    /// The programs that have windows, those that hang first
    fn programs(&self) -> Vec<Program> {
        let processes = self.tree.objects_of_type("process");
        let hanging = processes.iter().filter(|p| is(p, "not-responding"));
        let hanging: Vec<&str> = hanging.map(|p| p.id.as_str()).collect();
        let mut all: Vec<Program> = Vec::new();
        for window in self.all("window-info") {
            let client = text(window, "window").split(':').next().unwrap_or_default();
            let process = format!("orchestrator:{client}");
            // Not our own
            let is_app = client.contains("app-") || is(window, "pid");
            if !is_app || is(window, "parent") || text(window, "title").is_empty() {
                continue;
            }
            let app = self.app_of(window);
            let name = app.map(|a| text(a, "name")).filter(|n| !n.is_empty());
            let pid = text(window, "pid").parse().ok().filter(|p| *p > 1);
            let program = Program {
                name: name.unwrap_or(text(window, "title")).to_owned(),
                icon: text(app.unwrap_or(window), "icon").to_owned(),
                app: app.map(|a| a.id.clone()),
                is_hanging: hanging.contains(&process.as_str()),
                processes: vec![(pid, process)],
            };
            match all.iter_mut().find(|p| p.is(&program)) {
                Some(same) => {
                    same.is_hanging |= program.is_hanging;
                    let new = program.processes.into_iter();
                    let new: Vec<_> = new.filter(|p| !same.processes.contains(p)).collect();
                    same.processes.extend(new);
                }
                None => all.push(program),
            }
        }
        // Those without windows
        for app in self.tree.objects_of_type("application") {
            let is_there = all.iter().any(|p| p.app.as_ref() == Some(&app.id));
            if is(app, "running") && !is(app, "hidden") && !is_there {
                all.push(Program {
                    name: text(app, "name").to_owned(),
                    icon: text(app, "icon").to_owned(),
                    app: Some(app.id.clone()),
                    processes: Vec::new(),
                    is_hanging: false,
                });
            }
        }
        all.sort_by_key(|p| (!p.is_hanging, p.name.to_lowercase()));
        all
    }

    /// The app that a window belongs to
    pub fn app_of(&self, window: &Object) -> Option<&Object> {
        byo_kit::apps::find(self.tree.objects_of_type("application"), window)
    }

    fn open_programs(&mut self, seat: Option<&str>) {
        self.system.programs = Some(Vec::new());
        self.system.chosen = None;
        let commands = format!(
            "+app-window force unlisted title={title} width=380 height=400 min-width=300 min-height=260 {{
                +view force-body {BODY} {{
                    +text force-m class=\"text-sm text-fg-muted\"
                        content={more}
                    +scroll-view force-scroll class=\"flex-1 min-h-0 rounded-xl border border-line bg-field inside-fg-on-field\" events=none {{
                        +view force-list class=\"w-full min-h-full self-start shrink-0 flex flex-col p-1\"
                    }}
                    +view force-row class=\"flex flex-row justify-end\" {{
                        +button force-do label={title} variant=primary disabled
                    }}
                }}
            }}",
            title = quote(tr!("Force Quit")),
            more = quote(tr!(
                "If an app isn’t responding, select it and choose Force Quit."
            )),
        );
        self.show(&commands, "force", seat);
        self.draw_programs(true);
    }

    /// If the list is there, and something in it has changed
    pub(crate) fn draw_programs(&mut self, is_new: bool) {
        let Some(old) = &self.system.programs else {
            return;
        };
        let new = self.programs();
        if *old == new && !is_new {
            return;
        }
        let chosen = self.system.chosen.take().and_then(|i| old.get(i));
        let chosen = chosen.and_then(|c| new.iter().position(|p| p.is(c)));
        self.system.chosen = chosen;
        let gone = old.len();
        let mut out = String::new();
        for i in new.len()..gone {
            let _ = writeln!(out, "-view app{i}");
        }
        let _ = write!(out, "@view force-list {{");
        for (i, program) in new.iter().enumerate() {
            let back = if Some(i) == chosen {
                "skin-list-selected"
            } else {
                ""
            };
            let (label, color) = match program.is_hanging {
                true => (
                    tr!("{app} (not responding)", app = program.name),
                    "text-danger",
                ),
                false => (
                    program.name.clone(),
                    byo_kit::lists::label(Some(i) == chosen),
                ),
            };
            let label = quote(&label);
            let icon = crate::draw::any_icon(&format!("app{i}-i"), &program.icon, 20, "shrink-0");
            let _ = writeln!(
                out,
                "+view app{i} events=\"click, dblclick\"
                    class=\"w-full h-8 shrink-0 px-2 rounded-concentric-item flex flex-row items-center gap-2 {back}\" {{
                    {icon}
                    +text app{i}-t content={label} class=\"text-sm whitespace-nowrap {color}\"
                }}"
            );
        }
        let is_off = if chosen.is_some() {
            "~disabled"
        } else {
            "disabled"
        };
        let _ = write!(out, "}} @button force-do {is_off}");
        self.system.programs = Some(new);
        self.batch(|em| em.raw(out.as_bytes()));
    }

    fn force(&mut self) {
        let programs = self.system.programs.as_ref();
        let Some(program) = programs.zip(self.system.chosen).and_then(|(p, i)| p.get(i)) else {
            return;
        };
        let program = program.clone();
        if let Some(app) = program.app {
            return self.ask("quit", &app, &[Prop::flag("force")]);
        }
        for (pid, process) in program.processes {
            match pid {
                // Apps of Wayland and X11, which the orchestrator doesn't know
                Some(pid) => self.run(&format!("kill -9 {pid}")),
                None => {
                    let props = [Prop::val("process", process), Prop::flag("force")];
                    self.request("end", &props);
                }
            }
        }
    }

    /// What happens in our windows. Returns whether it was about them.
    pub(crate) fn system_event(&mut self, kind: &str, view: &str, key: &str) -> bool {
        match (kind, view, key) {
            ("close", "ask", _) | ("click", "ask-no", _) | ("keydown", "ask-body", "Escape") => {
                self.system.asked = None;
                self.close_window("ask");
            }
            ("click", "ask-yes", _) | ("keydown", "ask-body", "Enter") => {
                self.close_window("ask");
                if let Some(i) = self.system.asked.take() {
                    self.end(ENDS[i].0);
                }
            }
            ("close", "force", _) | ("keydown", "force-body", "Escape") => {
                // There can still be a question about shutting down.
                (self.system.programs, self.system.chosen) = Default::default();
                self.close_window("force");
            }
            ("click", "force-do", _) | ("keydown", "force-body", "Enter") => self.force(),
            ("keydown", "force-body", "ArrowDown" | "ArrowUp") => {
                let count = self.system.programs.as_ref().map_or(0, Vec::len);
                let last = count.saturating_sub(1);
                self.system.chosen = Some(match (self.system.chosen, key) {
                    (Some(i), "ArrowUp") => i.saturating_sub(1),
                    (Some(i), _) => (i + 1).min(last),
                    (None, _) => 0,
                });
                self.draw_programs(true);
            }
            ("click", _, _) => {
                let i = view.strip_prefix("app").and_then(|i| i.parse().ok());
                let Some(i) = i else {
                    return false;
                };
                self.system.chosen = Some(i);
                self.draw_programs(true);
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_there_is_to_choose() {
        let names = |is_live| {
            let all = shown(is_live).into_iter().map(|(_, i)| i.0);
            all.collect::<Vec<_>>().join(",")
        };
        let usual = "about,,settings,,force,,sleep,restart,off,,lock,logout";
        assert_eq!(names(false), usual);
        assert_eq!(names(true), "about,,install,,settings,,force,,restart,off");
    }
}
