//! Which app opens what: `mimeapps.list`.
//! See https://specifications.freedesktop.org/mime-apps-spec/latest/

use std::collections::HashMap;
use std::path::PathBuf;

use crate::desktop::App;

/// What our own apps are for. It counts less than all files.
const OWN: &str = include_str!("mimeapps.list");

/// Of one file. Those that come first count more.
#[derive(Debug, Default)]
struct List {
    defaults: HashMap<String, Vec<String>>,
    added: HashMap<String, Vec<String>>,
    removed: HashMap<String, Vec<String>>,
}

#[derive(Debug, Default)]
pub struct Defaults(Vec<List>);

impl List {
    fn parse(content: &str) -> Self {
        let mut list = Self::default();
        let mut group = "";
        for line in content.lines().map(str::trim) {
            if line.starts_with('[') {
                group = line;
                continue;
            }
            let map = match group {
                "[Default Applications]" => &mut list.defaults,
                "[Added Associations]" => &mut list.added,
                "[Removed Associations]" => &mut list.removed,
                _ => continue,
            };
            if let Some((kind, apps)) = line.split_once('=') {
                let apps = apps.split(';').map(str::trim);
                let apps = apps.map(|a| a.strip_suffix(".desktop").unwrap_or(a));
                let apps = apps.filter(|a| !a.is_empty()).map(str::to_owned);
                map.insert(kind.trim().to_owned(), apps.collect());
            }
        }
        list
    }
}

impl Defaults {
    /// Files that may be there or not, the most important first.
    pub fn read(files: &[PathBuf]) -> Self {
        let read = |f| std::fs::read_to_string(f).unwrap_or_default();
        let lists = files.iter().map(|f| List::parse(&read(f)));
        Self(lists.chain([List::parse(OWN)]).collect())
    }

    /// The apps for something, the best first. `kinds` are its type, and more general ones.
    pub fn apps<'a>(&self, kinds: &[String], apps: &'a [App]) -> Vec<&'a App> {
        let mut found: Vec<&App> = Vec::new();
        let mut removed: Vec<&String> = Vec::new();
        for kind in kinds {
            let find = |id: &String| apps.iter().find(|a| a.id == *id);
            let defaults = self.0.iter().filter_map(|l| l.defaults.get(kind)).flatten();
            let mut all: Vec<&App> = defaults.filter_map(find).collect();
            for list in &self.0 {
                all.extend(list.added.get(kind).into_iter().flatten().filter_map(find));
                removed.extend(list.removed.get(kind).into_iter().flatten());
            }
            let is_removed = |app: &App| removed.contains(&&app.id);
            all.retain(|a| !is_removed(a));
            let others = apps.iter().filter(|a| a.types.contains(kind));
            let mut others: Vec<&App> = others.filter(|a| !is_removed(a)).collect();
            // Those made for this desktop, if nobody has said anything else, and websites last
            others.sort_by_key(|a| (a.is_web, !a.is_native));
            all.extend(others);
            for app in all {
                if !found.iter().any(|a| a.id == app.id) {
                    found.push(app);
                }
            }
        }
        found
    }
}

/// `content` of a file with `app` as the default for `kind`.
pub fn with_default(content: &str, kind: &str, app: &str) -> String {
    const GROUP: &str = "[Default Applications]";
    let new = format!("{kind}={app}.desktop");
    let mut lines: Vec<&str> = content.lines().collect();
    let start = lines.iter().position(|l| l.trim() == GROUP);
    let start = start.unwrap_or_else(|| {
        lines.push(GROUP);
        lines.len() - 1
    });
    let end = lines[start + 1..].iter().position(|l| l.starts_with('['));
    let end = end.map_or(lines.len(), |e| start + 1 + e);
    let is_it = |l: &&str| l.split_once('=').is_some_and(|(k, _)| k.trim() == kind);
    match lines[start..end].iter().position(is_it) {
        Some(at) => lines[start + at] = &new,
        None => lines.insert(start + 1, &new),
    }
    lines.join("\n") + "\n"
}
