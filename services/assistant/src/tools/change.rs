//! Changing something, so that it can be undone: windows and settings. Everything is asked first, with what will be
//! different, and noted down.

use std::collections::BTreeMap;
use std::fmt::Write;
use std::time::Duration;

use byo::Prop;
use byo_acp::mcp::{Outcome, text as said};
use byo_acp::tools::{Access, Act, Deed, Level, Scope, value_of};
use byo_kit::out::val;
use byo_kit::plain;
use byo_kit::props::get;
use toml::Value;

use super::desk::{self, Window};
use super::{Input, Work, see};

/// Settings that say what agents and others may do or get, or that start programs. People change these themselves.
const NEVER: [&str; 13] = [
    "agents",
    "writing-tools",
    "dictation",
    "passwords",
    "lock",
    "devices",
    "together",
    "terminal",
    "share",
    "backup",
    "remote-desktop",
    "contacts",
    "mail",
];

/// The same for some keys of other domains: who gets something, and what is never kept or shown. In addition, all that end
/// with `allowed` are what someone has agreed to.
const NEVER_KEYS: [(&str, &[&str]); 8] = [
    (
        "browser",
        &["search", "suggestions", "block-pop-ups", "scripts"],
    ),
    ("clipboard", &["ignore", "save", "share-with-host"]),
    ("containers", &["engine"]),
    ("maps", &["tiles", "search", "routes"]),
    ("search", &["devices", "excluded", "sources-off"]),
    ("torrents", &["open-port", "find-others", "only-encrypted"]),
    ("wallpapers", &["source"]),
    ("weather", &["provider", "search"]),
];

const SETTINGS: &str = "settings:all";

/// How something was before
#[derive(Debug, Clone, PartialEq)]
pub enum Undo {
    Window(Box<Window>),
    Setting {
        domain: String,
        key: String,
        /// `None` if nobody had set it
        old: Option<String>,
        new: Option<String>,
    },
}

// Windows

fn all_windows(work: &Work) -> Result<Vec<Window>, String> {
    work.observe(desk::WINDOWS)?;
    work.with(|_, tools| {
        let mut all = tools.desk.windows(&tools.blocked);
        all.retain(|w| !w.is_secret);
        Ok(all)
    })
}

pub fn list_windows(work: &Work) -> Outcome {
    let access = Access::new(Scope::Windows, Level::See);
    work.need(access, "")?;
    let all = all_windows(work)?;
    let (screens, spaces) = work.with(|_, tools| {
        let desk = &tools.desk;
        let spaces = desk.tree.objects_of_type("space").into_iter().map(|s| {
            let is_current = if desk::has(s, "current") {
                ", shown"
            } else {
                ""
            };
            let name = plain::line(desk::text(s, "name"), 60);
            format!("desktop {}: {name}{is_current}", desk::text(s, "number"))
        });
        Ok((desk.screens(), spaces.collect::<Vec<_>>()))
    })?;
    let mut out = see::show_windows(&all);
    if all.is_empty() {
        out.push_str("There are no windows.\n");
    }
    for space in spaces {
        let _ = writeln!(out, "{space}");
    }
    for s in screens {
        let main = if s.is_main { ", main" } else { "" };
        let name = plain::line(&s.name, 60);
        let _ = writeln!(
            out,
            "screen {}: {name}, {} × {}{main}",
            s.id, s.width, s.height
        );
    }
    said(out)
}

const TILES: [&str; 14] = [
    "left",
    "right",
    "top",
    "bottom",
    "top-left",
    "top-right",
    "bottom-left",
    "bottom-right",
    "left-third",
    "center-third",
    "right-third",
    "left-two-thirds",
    "right-two-thirds",
    "center",
];

fn act_of(name: &str, to: Option<&str>) -> Result<Act, String> {
    let to = to.map(str::to_owned).ok_or("It needs 'to'");
    let act = match name {
        "activate" => Act::Activate,
        "maximize" => Act::Maximize,
        "restore" => Act::Restore,
        "full_screen" => Act::FullScreen,
        "minimize" => Act::Minimize,
        "close" => Act::Close,
        "tile" => Act::Tile(to.clone()?),
        "to_desktop" => Act::ToSpace(to.clone()?),
        "to_screen" => Act::ToScreen(to.clone()?),
        _ => return Err(format!("There is no action '{name}'")),
    };
    match &act {
        Act::Tile(to) if !TILES.contains(&to.as_str()) => {
            Err(format!("'to' has to be one of {}", TILES.join(", ")))
        }
        Act::ToSpace(to)
            if to.parse::<u32>().is_err()
                && !["next", "previous", "new"].contains(&to.as_str()) =>
        {
            Err(
                "'to' has to be the number of a desktop, or \"next\", \"previous\" or \"new\""
                    .into(),
            )
        }
        _ => Ok(act),
    }
}

/// The messages that do it
fn messages(act: &Act, now: &Window) -> Vec<(&'static str, Option<String>)> {
    match act {
        Act::Activate => vec![("activate", None)],
        Act::Maximize => vec![("maximize", None)],
        Act::Restore => match now.mode.as_str() {
            _ if now.is_minimized => vec![("activate", None)],
            "fullscreen" => vec![("unfullscreen", None)],
            _ => vec![("unmaximize", None)],
        },
        Act::Tile(to) => vec![("tile", Some(to.clone()))],
        Act::FullScreen => vec![("fullscreen", None)],
        Act::Minimize => vec![("minimize", None)],
        Act::ToSpace(to) => vec![("to-space", Some(to.clone()))],
        Act::ToScreen(to) => vec![("to-screen", Some(to.clone()))],
        Act::Close => vec![("close", None)],
    }
}

/// What makes a window like it was
fn back(was: &Window, now: &Window) -> Vec<(&'static str, Option<String>)> {
    let mut all = Vec::new();
    if now.mode == "fullscreen" && was.mode != "fullscreen" {
        all.push(("unfullscreen", None));
    }
    if was.screen != now.screen && !was.screen.is_empty() {
        all.push(("to-screen", Some(was.screen.clone())));
    }
    // A window with the full screen has a space of its own, which is gone.
    if was.space != now.space
        && !was.space.is_empty()
        && was.mode != "fullscreen"
        && now.mode != "fullscreen"
    {
        all.push(("to-space", Some(was.space.clone())));
    }
    if was.mode != now.mode {
        match was.mode.as_str() {
            "fullscreen" => all.push(("fullscreen", None)),
            "maximized" => all.push(("maximize", None)),
            tile if TILES.contains(&tile) => all.push(("tile", Some(tile.to_owned()))),
            _ if now.mode != "fullscreen" => all.push(("unmaximize", None)),
            _ => {}
        }
    }
    match (was.is_minimized, now.is_minimized) {
        (true, false) => all.push(("minimize", None)),
        (false, true) => all.push(("activate", None)),
        _ => {}
    }
    all
}

fn tell(work: &Work, id: &str, all: Vec<(&'static str, Option<String>)>) -> Result<(), String> {
    let id = id.to_owned();
    work.with(move |_, tools| {
        tools.out.batch(|em| {
            all.iter().try_for_each(|(kind, to)| {
                let to: Vec<Prop> = to.iter().map(|to| val("to", to.as_str())).collect();
                em.message(kind, &id, &to)
            })
        });
        Ok(())
    })
}

pub fn arrange_window(work: &Work, input: &Input) -> Outcome {
    let act = act_of(input.must("action")?, input.text("to"))?;
    let id = input.must("window")?;
    let missing = || "There is no such window. See list_windows.".to_owned();
    let find = |all: Vec<Window>| all.into_iter().find(|w| w.id == id).ok_or_else(missing);
    let window = find(all_windows(work)?)?;
    if let Act::ToScreen(to) = &act {
        let to = to.clone();
        let is_there =
            work.with(move |_, tools| Ok(tools.desk.screens().iter().any(|s| s.id == to)))?;
        if !is_there {
            return Err("There is no such screen. See list_windows.".into());
        }
    }
    let title = match window.title.as_str() {
        "" => window.app_name.clone(),
        title => title.to_owned(),
    };
    let deed = Deed::Window {
        window: title,
        act: act.clone(),
    };
    work.agree(deed.clone(), input.why())?;
    // It can be different since then.
    let was = find(all_windows(work)?)?;
    tell(work, id, messages(&act, &was))?;
    work.pause(Duration::from_millis(600))?;
    let now = all_windows(work)?.into_iter().find(|w| w.id == id);
    let can_undo = !matches!(act, Act::Close | Act::Activate);
    note(work, deed, can_undo.then(|| Undo::Window(Box::new(was))))?;
    match now {
        Some(now) => said(format!(
            "Now it is like this:\n{}",
            see::show_windows(&[now])
        )),
        None if act == Act::Close => said("It is closed."),
        None => said("The window is gone."),
    }
}

pub fn open_app(work: &Work, input: &Input) -> Outcome {
    work.observe(desk::WINDOWS)?;
    let name = input.must("app")?.to_owned();
    let app = work.with(move |_, tools| {
        let all = tools.desk.all_apps(&tools.blocked);
        let mut all = all.into_iter().filter(|a| a.object.is_some());
        let found = all.find(|a| desk::is_named(a, &name));
        found.ok_or_else(|| {
            "There is no such app, or agents can't use it. See list_apps.".to_owned()
        })
    })?;
    let deed = Deed::Open(app.name.clone());
    work.agree(deed.clone(), input.why())?;
    let object = app.object.unwrap_or_default();
    work.ask("launch", &object, Vec::new())
        .map_err(|e| format!("It couldn't be opened: {e}"))?;
    note(work, deed, None)?;
    // Until it has a window, so that whoever asked can go on
    let id = app.id;
    for _ in 0..25 {
        work.pause(Duration::from_millis(200))?;
        let windows: Vec<Window> = all_windows(work)?
            .into_iter()
            .filter(|w| w.app == id)
            .collect();
        if !windows.is_empty() {
            return said(format!("It is open.\n{}", see::show_windows(&windows)));
        }
    }
    said("It was started, but has no window yet.")
}

// Settings

/// All values of a file, with the names of tables and dots before their keys
fn flat(table: &toml::Table, before: &str, out: &mut BTreeMap<String, String>) {
    for (key, value) in table {
        let is_bare = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_');
        let key = match !key.is_empty() && key.chars().all(is_bare) {
            true => key.clone(),
            false => Value::String(key.clone()).to_string(),
        };
        let key = match before {
            "" => key,
            before => format!("{before}.{key}"),
        };
        match value {
            Value::Table(table) => flat(table, &key, out),
            value => drop(out.insert(key, value.to_string())),
        }
    }
}

fn values(text: &str) -> Result<BTreeMap<String, String>, String> {
    let table: toml::Table = text
        .parse()
        .map_err(|e: toml::de::Error| e.message().to_owned())?;
    let mut all = BTreeMap::new();
    flat(&table, "", &mut all);
    Ok(all)
}

/// What someone has set in a domain, and what counts otherwise
struct Domain {
    own: BTreeMap<String, String>,
    base: BTreeMap<String, String>,
}

fn read(work: &Work, domain: &str) -> Result<Domain, String> {
    let answer = work.ask("read", SETTINGS, vec![val("domain", domain)])?;
    if let Some(mistake) = get(&answer, "mistake") {
        return Err(format!("There is a mistake in the file: {mistake}"));
    }
    let of = |name| values(get(&answer, name).unwrap_or_default());
    Ok(Domain {
        own: of("own")?,
        base: of("base")?,
    })
}

fn check(domain: &str) -> Result<(), String> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    if domain.is_empty() || !domain.chars().all(is_name) {
        return Err("There is no such domain".into());
    }
    match NEVER.contains(&domain) {
        true => Err("Only the user can change and see these settings.".into()),
        false => Ok(()),
    }
}

/// The name of a key can also be one in a table, such as `a.b`.
fn check_key(domain: &str, key: &str) -> Result<(), String> {
    let of_people = NEVER_KEYS.iter().find(|(d, _)| *d == domain);
    let is_never = |part: &str| {
        let part = part.trim_matches(['"', '\'', ' ']);
        part.ends_with("allowed") || of_people.is_some_and(|(_, keys)| keys.contains(&part))
    };
    match key.split('.').any(is_never) {
        true => Err("Only the user can change this setting.".into()),
        false => Ok(()),
    }
}

pub fn read_settings(work: &Work, input: &Input) -> Outcome {
    let access = Access::new(Scope::Settings, Level::See);
    work.need(access, input.why())?;
    let Some(domain) = input.text("domain") else {
        work.observe(desk::SETTINGS)?;
        let mut all = work.with(|_, tools| {
            let all = tools.desk.tree.objects_of_type("settings-domain");
            let names = all.iter().map(|d| desk::text(d, "name").to_owned());
            Ok(names.filter(|n| check(n).is_ok()).collect::<Vec<_>>())
        })?;
        all.sort();
        return said(format!("Domains: {}", all.join(", ")));
    };
    check(domain)?;
    let found = read(work, domain)?;
    let mut out = String::new();
    for (key, value) in &found.own {
        let _ = writeln!(out, "{key} = {value}");
    }
    for (key, value) in found
        .base
        .iter()
        .filter(|(k, _)| !found.own.contains_key(*k))
    {
        let _ = writeln!(out, "{key} = {value}  # not set by the user");
    }
    if out.is_empty() {
        out.push_str("Nothing is set there, so all is as it is by default.");
    }
    said(byo_kit::page::cut(&out, 20_000))
}

pub fn change_setting(work: &Work, input: &Input) -> Outcome {
    let (domain, key) = (input.must("domain")?, input.must("key")?);
    check(domain)?;
    // As it will be in the file, so that what is shown to people is what it is
    let new = match &input.0["value"] {
        serde_json::Value::Null => None,
        value => {
            let value =
                Value::try_from(value).map_err(|_| "'value' can't be a setting".to_owned())?;
            if matches!(value, Value::Table(_)) {
                return Err("Change one value at a time. 'key' can have dots for tables.".into());
            }
            Some(value.to_string())
        }
    };
    let place = format!("{key} = 0");
    let key = values(&place).ok().filter(|all| all.len() == 1);
    let key = key
        .and_then(|all| all.into_keys().next())
        .ok_or("'key' isn't one")?;
    check_key(domain, &key)?;
    let now = read(work, domain)?;
    let shown = now.own.get(&key).or(now.base.get(&key)).cloned();
    if now.own.get(&key) == new.as_ref() {
        return said("It is like this already, so nothing was changed.");
    }
    let deed = Deed::Setting {
        domain: domain.to_owned(),
        key: key.clone(),
        old: shown,
        new: new.clone(),
    };
    work.agree(deed.clone(), input.why())?;
    // What it was when someone agreed could have changed since.
    let old = read(work, domain)?.own.get(&key).cloned();
    edit(work, domain, &key, new.as_deref())?;
    let undo = Undo::Setting {
        domain: domain.to_owned(),
        key: key.clone(),
        old,
        new: new.clone(),
    };
    let id = note(work, deed, Some(undo))?;
    said(format!(
        "{key} is {} now. Use undo with change={id} to take it back.",
        value_of(new.as_deref())
    ))
}

fn edit(work: &Work, domain: &str, key: &str, value: Option<&str>) -> Result<(), String> {
    let mut props = vec![val("domain", domain), val("key", key)];
    props.extend(value.map(|v| val("value", v)));
    let result = work.ask("edit", SETTINGS, props);
    result
        .map(drop)
        .map_err(|e| format!("The setting couldn't be changed: {e}"))
}

// Undoing

/// Remember what was done.
fn note(work: &Work, deed: Deed, undo: Option<Undo>) -> Result<u64, String> {
    let key = work.key;
    work.with(move |engine, tools| {
        let id = engine.add_change(key, deed, undo.is_some());
        if let Some(undo) = undo {
            tools.stages.entry(key).or_default().undo.insert(id, undo);
        }
        Ok(id)
    })
}

pub fn list_changes(work: &Work) -> Outcome {
    let key = work.key;
    work.with(move |engine, _| {
        let all = engine.changes(key).iter().map(|c| {
            let state = match (c.is_undone, c.can_undo) {
                (true, _) => " (undone)",
                (_, true) => "",
                _ => " (can't be undone)",
            };
            format!("{}: {}{state}", c.id, c.deed.label())
        });
        let all: Vec<String> = all.collect();
        match all.is_empty() {
            true => said("Nothing was changed in this session."),
            false => said(all.join("\n")),
        }
    })
}

/// Undo a change that was noted down. This doesn't have to be asked, as it is how someone has had it.
pub fn undo(work: &Work, id: u64) -> Result<(), String> {
    let key = work.key;
    let undo = work.with(move |_, tools| {
        let stage = tools.stages.get(&key);
        let undo = stage.and_then(|s| s.undo.get(&id)).cloned();
        undo.ok_or_else(|| "It can't be undone, or was already.".to_owned())
    })?;
    match undo {
        Undo::Window(was) => {
            let now = all_windows(work)?.into_iter().find(|w| w.id == was.id);
            let now = now.ok_or("The window isn't open any more.")?;
            tell(work, &was.id, back(&was, &now))?;
        }
        Undo::Setting {
            domain,
            key,
            old,
            new,
        } => {
            // Only if nobody has changed it since
            if read(work, &domain)?.own.get(&key) != new.as_ref() {
                return Err("The setting was changed again since then.".into());
            }
            edit(work, &domain, &key, old.as_deref())?;
        }
    }
    work.with(move |engine, tools| {
        if let Some(stage) = tools.stages.get_mut(&key) {
            stage.undo.remove(&id);
        }
        engine.set_undone(key, id);
        Ok(())
    })
}

pub fn undo_last(work: &Work, input: &Input) -> Outcome {
    let key = work.key;
    let last = work.stage(|stage| stage.undo.keys().next_back().copied())?;
    let id = input.0["change"].as_u64().or(last);
    let id = id.ok_or("There is nothing to undo.")?;
    undo(work, id)?;
    work.with(move |engine, _| {
        let change = engine.changes(key).iter().find(|c| c.id == id);
        said(format!(
            "Undone: {}",
            change.map_or_else(String::new, |c| c.deed.label())
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_people_decide_themselves() {
        for (domain, key) in [
            ("stocks", "ecb-allowed"),
            ("podcasts", "search-allowed"),
            ("weather", "\"search-allowed\""),
            ("x", "allowed.ana"),
            ("maps", "tiles"),
            ("wallpapers", "source"),
        ] {
            assert!(check_key(domain, key).is_err(), "{domain} {key}");
        }
        assert!(check_key("stocks", "currency").is_ok());
        assert!(check_key("files", "search").is_ok());
    }

    #[test]
    fn what_makes_windows_like_before() {
        let window = |mode: &str, space: &str| Window {
            mode: mode.into(),
            space: space.into(),
            ..Window::default()
        };
        let small = window("floating", "1");
        let kinds = |was: &Window, now: &Window| -> Vec<&'static str> {
            back(was, now).into_iter().map(|(kind, _)| kind).collect()
        };
        assert_eq!(kinds(&small, &window("maximized", "1")), ["unmaximize"]);
        assert_eq!(kinds(&small, &window("fullscreen", "3")), ["unfullscreen"]);
        assert_eq!(
            kinds(&window("left", "1"), &window("maximized", "2")),
            ["to-space", "tile"]
        );
        let away = Window {
            is_minimized: true,
            ..small.clone()
        };
        assert_eq!(kinds(&small, &away), ["activate"]);
        assert_eq!(kinds(&away, &small), ["minimize"]);
        assert!(kinds(&small, &small).is_empty());
    }

    #[test]
    fn keys_of_settings() {
        let all = values("size = 64\n[edge]\ngap = [1, 2]\n\"a b\" = 'x'").unwrap();
        let all: Vec<String> = all.into_iter().map(|(k, v)| format!("{k}={v}")).collect();
        assert_eq!(all, ["edge.\"a b\"=\"x\"", "edge.gap=[1, 2]", "size=64"]);
        assert!(check("dock").is_ok() && check("agents").is_err() && check("a/../b").is_err());
    }

    #[test]
    fn what_can_be_done_with_windows() {
        assert!(act_of("tile", Some("left")).is_ok() && act_of("tile", Some("above")).is_err());
        assert!(act_of("tile", None).is_err() && act_of("to_desktop", Some("2")).is_ok());
        assert!(act_of("explode", None).is_err() && act_of("to_desktop", Some("x")).is_err());
    }
}
