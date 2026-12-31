//! What the orchestrator starts for one app: made of the configuration of our desktop, so that nothing about a program is written
//! down twice.

use std::path::Path;

use toml::{Table, Value};

use crate::Result;
use crate::apps::App;
use crate::build::Look;
use crate::common::Common;
use crate::platforms::{Platform, Programs};

pub const SYSTEM: &str = "system/orchestrator/config/system.toml";
pub const HOST: &str = "compositor";
const PROCESS: &str = "process";

/// The variable that says to a host which look it should have
const LOOK: &str = "BYO_LOOK";

/// How the orchestrator calls whoever has started it, see `threads.rs` there
const PARENT: &str = "-";

/// A process of our desktop
pub struct Daemon {
    pub name: String,
    /// The crate
    pub package: String,
    pub program: String,
    table: Table,
}

/// The configuration of our desktop
pub struct System {
    pub daemons: Vec<Daemon>,
    /// All but the processes, such as what they may do
    rest: Table,
}

impl System {
    pub fn read(root: &Path) -> Result<Self> {
        Self::of(crate::parse(&root.join(SYSTEM))?)
    }

    fn of(mut rest: Table) -> Result<Self> {
        let Some(Value::Array(all)) = rest.remove(PROCESS) else {
            return Err(format!("There are no processes in {SYSTEM}."));
        };
        let daemons = all.into_iter().map(|one| {
            let wrong = || format!("A process in {SYSTEM} can’t be understood: {one}");
            let table = one.as_table().cloned().ok_or_else(wrong)?;
            Daemon::of(table).ok_or_else(wrong)
        });
        Ok(Self {
            daemons: daemons.collect::<Result<_>>()?,
            rest,
        })
    }

    pub fn daemon(&self, name: &str) -> Result<&Daemon> {
        let found = self.daemons.iter().find(|d| d.name == name);
        found.ok_or_else(|| format!("There is no service “{name}” in {SYSTEM}."))
    }
}

impl Daemon {
    fn of(mut table: Table) -> Option<Self> {
        let name = table.get("name")?.as_str()?.to_owned();
        let words = shlex::split(table.get("command")?.as_str()?)?;
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        // In the desktop, cargo starts most of them.
        let (package, program, args) = match &words[..] {
            ["cargo", "run", "-p", package, rest @ ..] => {
                let (program, rest) = match rest {
                    ["--bin", program, rest @ ..] => (program, rest),
                    _ => (package, rest),
                };
                (package, program, rest.strip_prefix(&["--"]).unwrap_or(rest))
            }
            [program, args @ ..] => (program, program, args),
            [] => return None,
        };
        let (package, program) = ((*package).to_owned(), (*program).to_owned());
        let own = table.get("args").and_then(Value::as_array).cloned();
        let args = args.iter().map(|a| Value::from(*a));
        let args: Vec<Value> = args.chain(own.unwrap_or_default()).collect();
        table.insert("command".into(), program.clone().into());
        table.insert("args".into(), args.into());
        Some(Self {
            name,
            package,
            program,
            table,
        })
    }

    pub fn rules(&self) -> impl Iterator<Item = &str> {
        let rules = self.table.get("rules").and_then(Value::as_array);
        rules.into_iter().flatten().filter_map(Value::as_str)
    }
}

/// What to call an app, so that the rules for it are found. `byo-apps` would do the same.
pub fn client(app: &App) -> String {
    format!("app-{}", app.program)
}

/// The configuration for one app. `services` are names of processes.
pub fn make(
    system: &System,
    common: &Common,
    platform: &Platform,
    app: &App,
    services: &[String],
    look: Look,
) -> Table {
    let mut processes = vec![host(platform, look)];
    // In the same order as in the desktop
    let daemons = system.daemons.iter();
    for daemon in daemons.filter(|d| services.contains(&d.name)) {
        let mut table = daemon.table.clone();
        if let Some(more) = common.args.get(&daemon.name)
            && let Some(Value::Array(args)) = table.get_mut("args")
        {
            args.extend(more.iter().map(|a| Value::from(&**a)));
        }
        processes.push(table);
    }
    let mut own = Table::new();
    own.insert("name".into(), client(app).into());
    own.insert("command".into(), app.program.clone().into());
    // Everything ends with it.
    own.insert("essential".into(), true.into());
    processes.push(own);
    let mut all = system.rest.clone();
    let processes: Vec<Value> = processes.into_iter().map(Value::Table).collect();
    all.insert(PROCESS.into(), processes.into());
    // Nothing else belongs to it.
    all.insert("attach".into(), false.into());
    all
}

fn host(platform: &Platform, look: Look) -> Table {
    let mut table = Table::new();
    table.insert("name".into(), HOST.into());
    table.insert("profile".into(), HOST.into());
    table.insert("essential".into(), true.into());
    match platform.programs {
        Programs::Threads => {
            table.insert("command".into(), PARENT.into());
        }
        Programs::Processes => {
            table.insert("command".into(), platform.host.program.clone().into());
            table.insert("args".into(), platform.host.args.clone().into());
            let mut variables = Table::new();
            variables.insert(LOOK.into(), look.name().into());
            table.insert("env".into(), variables.into());
        }
    }
    table
}

/// Have the app start with these as well.
pub fn add_arguments(session: &mut Table, app: &App, arguments: &[String]) {
    let name = client(app);
    let all = session.get_mut(PROCESS).and_then(Value::as_array_mut);
    let own = all.into_iter().flatten();
    let mut own = own.filter(|p| p.get("name").and_then(Value::as_str) == Some(&*name));
    if let Some(Value::Table(own)) = own.next() {
        own.insert("args".into(), arguments.to_vec().into());
    }
}
