//! Which processes belong to which app.
//!
//! The orchestrator says which programs it has started, `byo-apps` which apps there are, and windows
//! which process they are from. What those have started belongs to the same app, unless it is another.

use std::collections::{BTreeMap, HashMap, HashSet};

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};

use crate::sampler::Process;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// There is an `application` for it.
    App,
    /// Someone has started it, but nobody knows it as an app.
    Program,
    /// A part of BYO/OS
    System,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    /// The `application`, or else the `process`
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub is_hanging: bool,
    /// The processes that it began with
    pub roots: Vec<u32>,
}

/// An ID without whose it is
pub fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

fn client(id: &str) -> &str {
    id.split(':').next().unwrap_or(id)
}

fn pid_of(object: &Object) -> Option<u32> {
    text(object, "pid").parse().ok().filter(|pid| *pid > 1)
}

/// Whether a `process` is there because of `system.toml`, and not because someone has started it.
pub fn is_system(process: &Object) -> bool {
    !is(process, "attached") && !local(&process.id).starts_with("app-")
}

/// What the orchestrator calls the first process of an app
fn process_name(app: &Object) -> String {
    let is_fine = |c: &char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let name: String = local(&app.id).chars().filter(is_fine).collect();
    format!("app-{name}")
}

/// Everything that runs, as far as it is known here, sorted by its ID
pub fn collect(tree: &ObjectTree) -> Vec<Group> {
    let mut processes = tree.objects_of_type("process");
    processes.sort_by(|a, b| a.id.cmp(&b.id));
    let mut apps = tree.objects_of_type("application");
    apps.sort_by(|a, b| a.id.cmp(&b.id));
    let windows = tree.objects_of_type("window-info");

    // Which app each program of the orchestrator is, the surest first
    let mut owners: HashMap<&str, &Object> = HashMap::new();
    let mut pids: BTreeMap<&str, Vec<u32>> = BTreeMap::new();
    let names: HashMap<String, &Object> = apps.iter().map(|a| (process_name(a), *a)).collect();
    for process in &processes {
        if let Some(app) = names.get(local(&process.id)) {
            owners.insert(local(&process.id), app);
        }
    }
    for window in &windows {
        let Some(app) = byo_kit::apps::find(apps.iter().copied(), window) else {
            continue;
        };
        let client = client(text(window, "window"));
        match pid_of(window) {
            Some(pid) => pids.entry(&app.id).or_default().push(pid),
            None if client.starts_with("app-") || client.starts_with("attached-") => {
                owners.entry(client).or_insert(app);
            }
            // Someone who has the windows of others
            None => {}
        }
    }
    for object in tree.objects_of_type("app") {
        let ranked = apps.iter().filter_map(|app| {
            let id = text(object, "app-id");
            Some((byo_kit::apps::rank(id, text(app, "app-id"), &app.id)?, *app))
        });
        if let Some((_, app)) = ranked.min_by_key(|(rank, _)| *rank) {
            owners.entry(client(&object.id)).or_insert(app);
        }
    }
    for process in &processes {
        // The second one of the same app has a number at the end.
        let name = local(&process.id);
        if let Some((start, number)) = name.rsplit_once('-')
            && number.parse::<u32>().is_ok()
            && let Some(app) = names.get(start)
        {
            owners.entry(name).or_insert(app);
        }
    }

    let mut groups: Vec<Group> = Vec::new();
    for app in &apps {
        let of_app = |p: &&&Object| owners.get(local(&p.id)).is_some_and(|a| a.id == app.id);
        let own: Vec<_> = processes.iter().filter(of_app).collect();
        let mut roots = pids.remove(app.id.as_str()).unwrap_or_default();
        roots.extend(own.iter().filter_map(|p| pid_of(p)));
        roots.sort_unstable();
        roots.dedup();
        if own.is_empty() && roots.is_empty() {
            continue;
        }
        groups.push(Group {
            id: app.id.clone(),
            kind: Kind::App,
            name: text(app, "name").to_owned(),
            is_hanging: own.iter().any(|p| is(p, "not-responding")),
            roots,
        });
    }
    for process in processes {
        let name = local(&process.id);
        if owners.contains_key(name) {
            continue;
        }
        let is_system = is_system(process);
        let of_process = |w: &&&Object| client(text(w, "window")) == name && pid_of(w).is_none();
        let title = windows.iter().find(of_process).map(|w| text(w, "title"));
        let title = title.filter(|t| !t.is_empty() && !is_system);
        let plain = name.strip_prefix("app-").unwrap_or(name);
        groups.push(Group {
            id: process.id.clone(),
            kind: if is_system {
                Kind::System
            } else {
                Kind::Program
            },
            name: title.unwrap_or(plain).to_owned(),
            is_hanging: is(process, "not-responding"),
            roots: pid_of(process).into_iter().collect(),
        });
    }
    groups
}

/// Which of the groups each process belongs to: the one of the closest that has started it.
pub fn owners(processes: &[Process], groups: &[Group]) -> HashMap<u32, usize> {
    let mut roots = HashMap::new();
    for (i, group) in groups.iter().enumerate() {
        for pid in &group.roots {
            // The first ones are apps, which say more.
            roots.entry(*pid).or_insert(i);
        }
    }
    let parents: HashMap<u32, Option<u32>> = processes.iter().map(|p| (p.pid, p.parent)).collect();
    let find = |pid: u32| {
        let mut seen = HashSet::new();
        let mut next = Some(pid);
        while let Some(pid) = next.filter(|p| seen.insert(*p)) {
            if let Some(group) = roots.get(&pid) {
                return Some(*group);
            }
            next = parents.get(&pid).copied().flatten();
        }
        None
    };
    let owned = processes.iter().filter_map(|p| Some((p.pid, find(p.pid)?)));
    owned.collect()
}

/// A process, and those that have started it, the closest first
fn line<'a>(
    processes: &'a HashMap<u32, &'a Process>,
    pid: u32,
) -> impl Iterator<Item = &'a Process> {
    let mut seen = HashSet::new();
    let first = processes.get(&pid).copied();
    let all = std::iter::successors(first, move |p| processes.get(&p.parent?).copied());
    all.take_while(move |p| seen.insert(p.pid))
}

/// The parts of BYO/OS that no `process` is known for: the orchestrator, which has none, and all of ours
/// that it has started and that aren't in a group. Where they are installed doesn't matter, as that can
/// also be a folder that they were built in. `me` is the number of this process.
pub fn parts(
    processes: &[Process],
    groups: &[Group],
    owners: &HashMap<u32, usize>,
    me: u32,
) -> Vec<Group> {
    let by_pid: HashMap<u32, &Process> = processes.iter().map(|p| (p.pid, p)).collect();
    // Someone may have started this from elsewhere, and there can be several orchestrators.
    let known = groups.iter().filter(|g| g.kind == Kind::System);
    let known = known.flat_map(|g| g.roots.iter().copied());
    let mut above = std::iter::once(me)
        .chain(known)
        .flat_map(|pid| line(&by_pid, pid));
    // Linux may have cut the last letter off.
    let Some(orchestrator) = above.find(|p| p.name.starts_with("byo-orchestrat")) else {
        return Vec::new();
    };
    let is_part = |p: &&Process| {
        p.pid != me
            && !owners.contains_key(&p.pid)
            && p.name.starts_with("byo-")
            && line(&by_pid, p.pid).any(|a| a.pid == orchestrator.pid)
    };
    let parts = processes.iter().filter(is_part).map(|p| Group {
        id: format!("part:{}", p.pid),
        kind: Kind::System,
        name: p.name.trim_start_matches("byo-").to_owned(),
        is_hanging: false,
        roots: vec![p.pid],
    });
    parts.collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn tree(text: &str) -> ObjectTree {
        let mut tree = ObjectTree::new();
        tree.apply(&parse(text).unwrap(), str::to_owned, |_, _| ());
        tree
    }

    fn process(pid: u32, parent: u32) -> Process {
        Process {
            pid,
            parent: Some(parent),
            ..Process::default()
        }
    }

    const TREE: &str = "+process orchestrator:controls pid=10 not-responding
        +process orchestrator:app-org_Notes pid=20 +process orchestrator:app-org_Notes-2 pid=21
        +process orchestrator:app-odd pid=30 +process orchestrator:attached-1 attached pid=40
        +process orchestrator:wayland pid=50 +process orchestrator:app-term pid=60
        +application apps:org_Notes name=Notes app-id=org.Notes
        +application apps:foot name=Foot app-id=foot
        +application apps:term name=Terminal app-id=org.byo.Terminal running
        +application apps:off name=Off app-id=off
        +app attached-1:main app-id=org.Notes
        +window-info w:1 window=wayland:w1 app-id=foot pid=70
        +window-info w:2 window=wayland:w2 app-id=off
        +window-info w:3 window=app-odd:main title=\"Odd one\"";

    #[test]
    fn groups() {
        let all = collect(&tree(TREE));
        let find = |id: &str| all.iter().find(|g| g.id == id);
        let notes = find("apps:org_Notes").unwrap();
        assert_eq!(
            (&notes.roots[..], notes.kind),
            (&[20, 21, 40][..], Kind::App)
        );
        assert_eq!(find("apps:foot").unwrap().roots, [70]);
        assert_eq!(find("apps:term").unwrap().roots, [60]);
        assert_eq!(find("apps:off"), None, "nobody knows its process");
        let odd = find("orchestrator:app-odd").unwrap();
        assert_eq!((&*odd.name, odd.kind), ("Odd one", Kind::Program));
        let controls = find("orchestrator:controls").unwrap();
        assert_eq!((&*controls.name, controls.kind), ("controls", Kind::System));
        assert!(controls.is_hanging && !odd.is_hanging);
        assert_eq!(all.len(), 6);
    }

    #[test]
    fn those_that_they_have_started() {
        let groups = collect(&tree(TREE));
        // A terminal with a shell, which has started an app that has a window of its own
        let processes = [
            process(1, 0),
            process(60, 1),
            process(61, 60),
            process(62, 61),
            process(70, 61),
            process(71, 70),
            process(99, 1),
            // A circle, which there should never be
            process(100, 101),
            process(101, 100),
        ];
        let owners = owners(&processes, &groups);
        let name = |pid: u32| owners.get(&pid).map(|i| &*groups[*i].name);
        assert_eq!(name(61), Some("Terminal"));
        assert_eq!(name(62), Some("Terminal"));
        assert_eq!(name(70), Some("Foot"));
        assert_eq!(name(71), Some("Foot"));
        assert_eq!(name(99), None);
        assert_eq!(name(100), None);
    }

    #[test]
    fn parts_without_an_object() {
        let named = |pid, parent, name: &str| Process {
            name: name.into(),
            ..process(pid, parent)
        };
        let processes = [
            named(1, 0, "init"),
            named(5, 1, "byo-orchestrator"),
            named(6, 5, "byo-compositor"),
            named(7, 5, "bash"),
            named(8, 7, "byo-panel"),
            named(10, 5, "byo-controls"),
            // An app, and what it has started
            named(20, 5, "byo-notes"),
            named(22, 20, "byo-helper"),
            named(30, 5, "byo-task-manager"),
            // Of another desktop
            named(90, 1, "byo-orchestrator"),
            named(91, 90, "byo-panel"),
        ];
        let groups = collect(&tree(
            "+process orchestrator:controls pid=10 +process orchestrator:app-notes pid=20",
        ));
        let owners = owners(&processes, &groups);
        let show = |groups: &[Group], me: u32| {
            let parts = parts(&processes, groups, &owners, me);
            let parts = parts.into_iter().map(|p| (p.name, p.roots[0]));
            parts.collect::<Vec<_>>()
        };
        let all = [("orchestrator", 5), ("compositor", 6), ("panel", 8)];
        let all = all.map(|(name, pid)| (name.to_owned(), pid));
        assert_eq!(show(&groups, 30), all);
        // Started from elsewhere, so only what the orchestrator says leads to it. Then nobody can
        // tell that 30 is an app.
        assert_eq!(show(&groups, 1)[..3], all);
        assert!(show(&[], 1).is_empty(), "no orchestrator is known");
    }
}
