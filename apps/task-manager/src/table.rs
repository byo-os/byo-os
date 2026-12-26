//! What is in the list: apps or processes, below each other, sorted and searched.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use byo_kit::find;

use crate::groups::{Group, Kind, local};
use crate::sampler::Process;

/// What a row is about, however the list is sorted
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Section(Section),
    /// By the ID of its group
    Group(String),
    Process(u32),
}

/// What the lists of apps are divided into, in this order
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Apps,
    /// What isn't from an app, or not that anyone knew
    Background,
    /// The parts of BYO/OS
    System,
}

impl Section {
    fn name(self) -> &'static str {
        match self {
            Self::Apps => "Apps",
            Self::Background => "Background",
            Self::System => "BYO/OS",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Name,
    Cpu,
    Memory,
    Pid,
    User,
    Energy,
    Average,
    Wakes,
}

const SORTS: [(Sort, &str); 8] = [
    (Sort::Name, "name"),
    (Sort::Cpu, "cpu"),
    (Sort::Memory, "memory"),
    (Sort::Pid, "pid"),
    (Sort::User, "user"),
    (Sort::Energy, "energy"),
    (Sort::Average, "average"),
    (Sort::Wakes, "wakes"),
];

impl Sort {
    pub fn parse(name: &str) -> Option<Self> {
        SORTS.iter().find(|(_, n)| *n == name).map(|(s, _)| *s)
    }

    pub fn name(self) -> &'static str {
        SORTS
            .iter()
            .find(|(s, _)| *s == self)
            .map_or("", |(_, n)| *n)
    }
}

/// What one uses, or several together
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Use {
    pub cpu: f64,
    weight: f64,
    pub memory: u64,
    pub energy: Option<f64>,
    pub average: Option<f64>,
    pub wakes: Option<f64>,
}

impl Use {
    fn of(process: &Process) -> Self {
        Self {
            cpu: process.cpu,
            weight: process.weight,
            memory: process.memory,
            energy: process.energy,
            average: process.average,
            wakes: process.wakes,
        }
    }

    fn add(self, other: Self) -> Self {
        // Of some, nobody may know it.
        let sum = |a: Option<f64>, b: Option<f64>| match (a, b) {
            (Some(a), Some(b)) => Some(a + b),
            (a, b) => a.or(b),
        };
        Self {
            cpu: self.cpu + other.cpu,
            weight: self.weight + other.weight,
            memory: self.memory + other.memory,
            energy: sum(self.energy, other.energy),
            average: sum(self.average, other.average),
            wakes: sum(self.wakes, other.wakes),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Node {
    pub key: Key,
    pub name: String,
    pub icon: String,
    /// Of itself, and with everything below it
    own: Use,
    all: Use,
    pub pid: Option<u32>,
    pub user: String,
    pub is_own: bool,
    pub is_hanging: bool,
    children: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub node: Node,
    pub depth: usize,
    /// `None` if there is nothing below it
    pub is_open: Option<bool>,
    /// How many are directly below it
    pub count: usize,
    /// If it is closed, this is also what those below it use.
    pub used: Use,
}

/// How to show them
pub struct View<'a> {
    pub sort: Sort,
    pub is_down: bool,
    pub query: &'a str,
    /// Whether all are open but those in `turned`, or closed. Sections are always open at first.
    pub is_open: bool,
    pub turned: &'a HashSet<Key>,
    /// Where each was before, so that those that are alike stay there
    pub places: &'a HashMap<Key, usize>,
}

const PROGRAM: &str = "fd:application-x-executable mime:application/x-executable sf:terminal";
const SYSTEM: &str = "sf:gearshape.2 fd:applications-system";

fn node_of(process: &Process, icon: &str) -> Node {
    Node {
        key: Key::Process(process.pid),
        name: process.name.clone(),
        icon: icon.to_owned(),
        own: Use::of(process),
        all: Use::of(process),
        pid: Some(process.pid),
        user: process.user.clone(),
        is_own: process.is_own,
        is_hanging: false,
        children: Vec::new(),
    }
}

fn icon_of(group: &Group) -> String {
    match group.kind {
        Kind::App => format!("app:{} {PROGRAM}", local(&group.id)),
        Kind::Program => PROGRAM.to_owned(),
        Kind::System => SYSTEM.to_owned(),
    }
}

/// One with several below it. It has the user that all of them have.
fn sum_up(key: Key, name: &str, icon: String, children: Vec<Node>) -> Node {
    let first = children.first();
    let user = first.map_or(String::new(), |c| c.user.clone());
    let is_same = children.iter().all(|c| c.user == user);
    let used = children
        .iter()
        .fold(Use::default(), |sum, c| sum.add(c.all));
    Node {
        key,
        name: name.to_owned(),
        icon,
        own: used,
        all: used,
        pid: None,
        user: if is_same { user } else { String::new() },
        is_own: children.iter().all(|c| c.is_own),
        is_hanging: children.iter().any(|c| c.is_hanging),
        children,
    }
}

/// Apps with their processes, everything else that runs, and the parts of BYO/OS
pub fn apps(processes: &[Process], groups: &[Group], owners: &HashMap<u32, usize>) -> Vec<Node> {
    let mut members: Vec<Vec<Node>> = vec![Vec::new(); groups.len()];
    for process in processes {
        if let Some(i) = owners.get(&process.pid) {
            members[*i].push(node_of(process, PROGRAM));
        }
    }
    let mut all = Vec::new();
    let mut parts = Vec::new();
    let others = processes.iter().filter(|p| !owners.contains_key(&p.pid));
    let others = others.map(|p| node_of(p, PROGRAM)).collect();
    for (group, members) in groups.iter().zip(members) {
        // The number is that of the one that it began with.
        let is_root = |n: &&Node| n.pid.is_some_and(|pid| group.roots.contains(&pid));
        let root = members.iter().find(is_root).and_then(|n| n.pid);
        let key = Key::Group(group.id.clone());
        let mut node = sum_up(key, &group.name, icon_of(group), members);
        node.is_hanging = group.is_hanging;
        node.pid = root.or(group.roots.first().copied());
        if node.children.len() == 1 {
            node.children.clear();
        }
        match group.kind {
            Kind::System => parts.push(node),
            _ => all.push(node),
        }
    }
    let sections = [
        (Section::Apps, all),
        (Section::Background, others),
        (Section::System, parts),
    ];
    let sections = sections.into_iter().filter(|(_, nodes)| !nodes.is_empty());
    let sections = sections.map(|(section, nodes)| {
        let mut node = sum_up(Key::Section(section), section.name(), String::new(), nodes);
        // Not all at once
        (node.is_own, node.is_hanging) = (false, false);
        node.user.clear();
        node
    });
    sections.collect()
}

/// All processes, with the icons of their apps
pub fn list(processes: &[Process], groups: &[Group], owners: &HashMap<u32, usize>) -> Vec<Node> {
    let nodes = processes.iter().map(|process| {
        let group = owners.get(&process.pid).map(|i| &groups[*i]);
        let icon = group.map_or(PROGRAM.to_owned(), icon_of);
        let mut node = node_of(process, &icon);
        let is_root = |g: &&Group| g.roots.contains(&process.pid);
        node.is_hanging = group.filter(is_root).is_some_and(|g| g.is_hanging);
        node
    });
    nodes.collect()
}

/// The same, below the processes that have started them
pub fn tree(nodes: Vec<Node>, processes: &[Process]) -> Vec<Node> {
    let there: HashSet<u32> = processes.iter().map(|p| p.pid).collect();
    let mut below: HashMap<Option<u32>, Vec<Node>> = HashMap::new();
    for (node, process) in nodes.into_iter().zip(processes) {
        let is_there = |parent: &u32| there.contains(parent) && *parent != process.pid;
        let parent = process.parent.filter(is_there);
        below.entry(parent).or_default().push(node);
    }
    fn take(parent: Option<u32>, below: &mut HashMap<Option<u32>, Vec<Node>>) -> Vec<Node> {
        let mut nodes = below.remove(&parent).unwrap_or_default();
        for node in &mut nodes {
            node.children = take(node.pid, below);
            node.all = node.children.iter().fold(node.own, |sum, c| sum.add(c.all));
        }
        nodes
    }
    take(None, &mut below)
}

/// Whether it fits, or something below it. If only that does, the rest below it goes.
fn keep(node: &mut Node, query: &str) -> bool {
    let is_number = node
        .pid
        .is_some_and(|pid| pid.to_string().starts_with(query));
    let is_section = matches!(node.key, Key::Section(_));
    let fits = is_number || find::rank(&[&node.name, &node.user], query).is_some();
    if fits && !is_section {
        return true;
    }
    node.children.retain_mut(|child| keep(child, query));
    !node.children.is_empty()
}

/// To two digits, as it can be of any size. What nobody knows is less than nothing.
fn round(value: Option<f64>) -> f64 {
    let Some(value) = value else {
        return -1.0;
    };
    if value < 0.001 {
        return 0.0;
    }
    let step = 10f64.powf(value.log10().floor() - 1.0);
    (value / step).round() * step
}

impl View<'_> {
    fn compare(&self, a: &Node, b: &Node) -> Ordering {
        if let (Key::Section(a), Key::Section(b)) = (&a.key, &b.key) {
            return a.cmp(b);
        }
        // Something busy below it counts, too, or nobody would find it.
        let by = |of: fn(&Use) -> f64| of(&a.all).total_cmp(&of(&b.all));
        let order = match self.sort {
            Sort::Name => find::compare_names(&a.name, &b.name),
            // Nobody wants to see things jump around for less than that.
            Sort::Cpu => by(|u| u.weight.round()),
            Sort::Memory => (a.all.memory / 1_000_000).cmp(&(b.all.memory / 1_000_000)),
            Sort::Energy => by(|u| round(u.energy)),
            Sort::Average => by(|u| round(u.average)),
            Sort::Wakes => by(|u| u.wakes.unwrap_or(-1.0).round()),
            Sort::Pid => a.pid.cmp(&b.pid),
            Sort::User => find::compare_names(&a.user, &b.user),
        };
        let order = if self.is_down { order.reverse() } else { order };
        let place = |n: &Node| self.places.get(&n.key).copied().unwrap_or(usize::MAX);
        order
            .then_with(|| place(a).cmp(&place(b)))
            .then_with(|| find::compare_names(&a.name, &b.name))
            .then_with(|| a.pid.cmp(&b.pid))
    }

    fn add(&self, mut nodes: Vec<Node>, depth: usize, rows: &mut Vec<Row>) {
        nodes.sort_by(|a, b| self.compare(a, b));
        for mut node in nodes {
            let children = std::mem::take(&mut node.children);
            let is_open_first = self.is_open || matches!(node.key, Key::Section(_));
            let is_turned = self.turned.contains(&node.key);
            let is_open = is_turned != is_open_first || !self.query.is_empty();
            rows.push(Row {
                used: if is_open { node.own } else { node.all },
                node,
                depth,
                is_open: (!children.is_empty()).then_some(is_open),
                count: children.len(),
            });
            if is_open {
                self.add(children, depth + 1, rows);
            }
        }
    }

    pub fn rows(&self, mut nodes: Vec<Node>) -> Vec<Row> {
        if !self.query.is_empty() {
            nodes.retain_mut(|node| keep(node, self.query));
        }
        let mut rows = Vec::new();
        self.add(nodes, 0, &mut rows);
        rows
    }
}

/// Indexes as lists have them: `0-4 7`
pub fn ranges(indexes: &[usize]) -> String {
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for index in indexes {
        match ranges.last_mut() {
            Some((_, last)) if *last + 1 == *index => *last = *index,
            _ => ranges.push((*index, *index)),
        }
    }
    let show = |(first, last): &(usize, usize)| match first == last {
        true => first.to_string(),
        false => format!("{first}-{last}"),
    };
    ranges.iter().map(show).collect::<Vec<_>>().join(" ")
}

pub fn parse_ranges(text: &str, count: usize) -> Vec<usize> {
    if text == "all" {
        return (0..count).collect();
    }
    let parts = text.split_whitespace().filter_map(|part| {
        let (first, last) = part.split_once('-').unwrap_or((part, part));
        let last = last.parse::<usize>().ok()?.min(count.checked_sub(1)?);
        Some(first.parse().ok()?..=last)
    });
    parts.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn process(pid: u32, parent: u32, name: &str, cpu: f64, memory: u64) -> Process {
        Process {
            pid,
            parent: Some(parent),
            name: name.into(),
            user: "ana".into(),
            is_own: true,
            cpu,
            weight: cpu,
            memory: memory * 1_000_000,
            ..Process::default()
        }
    }

    fn group(id: &str, kind: Kind, name: &str, root: u32) -> Group {
        Group {
            id: id.into(),
            kind,
            name: name.into(),
            is_hanging: false,
            roots: vec![root],
        }
    }

    fn some() -> (Vec<Process>, Vec<Group>, HashMap<u32, usize>) {
        let processes = vec![
            process(1, 0, "init", 0.0, 5),
            process(10, 1, "web", 3.0, 100),
            process(11, 10, "web-page", 20.0, 300),
            process(12, 11, "helper", 1.0, 10),
            process(20, 1, "notes", 2.0, 50),
            process(30, 1, "byo-controls", 0.4, 20),
            process(31, 1, "byo-text", 0.2, 25),
        ];
        let groups = vec![
            group("apps:web", Kind::App, "Web", 10),
            group("apps:notes", Kind::App, "Notes", 20),
            group("orchestrator:controls", Kind::System, "controls", 30),
            group("orchestrator:text", Kind::System, "text", 31),
        ];
        let owners = crate::groups::owners(&processes, &groups);
        (processes, groups, owners)
    }

    fn show(rows: &[Row]) -> Vec<String> {
        let show = |r: &Row| format!("{}{}", " ".repeat(r.depth), r.node.name);
        rows.iter().map(show).collect()
    }

    #[test]
    fn apps_with_their_processes() {
        let (processes, groups, owners) = some();
        let nodes = apps(&processes, &groups, &owners);
        let mut turned = HashSet::new();
        let places = HashMap::new();
        let view = |turned: &HashSet<Key>, query: &str| {
            let view = View {
                sort: Sort::Cpu,
                is_down: true,
                query,
                is_open: false,
                turned,
                places: &places,
            };
            view.rows(nodes.clone())
        };
        let rows = view(&turned, "");
        let closed = [
            "Apps",
            " Web",
            " Notes",
            "Background",
            " init",
            "BYO/OS",
            " controls",
            " text",
        ];
        assert_eq!(show(&rows), closed);
        let web = &rows[1];
        assert_eq!((web.is_open, web.count), (Some(false), 3));
        assert_eq!(rows[2].is_open, None, "a single process is the app");
        assert_eq!((web.used.cpu, web.used.memory), (24.0, 410_000_000));
        assert_eq!(web.node.pid, Some(10));
        assert!(web.node.is_own && !rows[0].node.is_own);
        assert_eq!((rows[0].count, rows[0].is_open), (2, Some(true)));
        assert!(web.node.icon.starts_with("app:web "));
        turned.insert(Key::Group("apps:web".into()));
        turned.insert(Key::Section(Section::System));
        turned.insert(Key::Section(Section::Background));
        let rows = view(&turned, "");
        let open = [
            "Apps",
            " Web",
            "  web-page",
            "  web",
            "  helper",
            " Notes",
            "Background",
            "BYO/OS",
        ];
        assert_eq!(show(&rows), open);
        let rows = view(&HashSet::new(), "contr");
        assert_eq!(show(&rows), ["BYO/OS", " controls"]);
        assert_eq!(show(&view(&HashSet::new(), "31")), ["BYO/OS", " text"]);
        assert!(view(&HashSet::new(), "Backgr").is_empty(), "no program");
    }

    #[test]
    fn trees() {
        let (processes, groups, owners) = some();
        let nodes = tree(list(&processes, &groups, &owners), &processes);
        let turned = HashSet::from([Key::Process(11)]);
        let view = View {
            sort: Sort::Pid,
            is_down: false,
            query: "",
            is_open: true,
            turned: &turned,
            places: &HashMap::new(),
        };
        let rows = view.rows(nodes);
        let all = [
            "init",
            " web",
            "  web-page",
            " notes",
            " byo-controls",
            " byo-text",
        ];
        assert_eq!(show(&rows), all);
        // The closed one has what those below it use, the others only their own.
        assert_eq!((rows[2].is_open, rows[2].used.cpu), (Some(false), 21.0));
        assert_eq!((rows[1].is_open, rows[1].used.cpu), (Some(true), 3.0));
        // What is busiest is at the top, with those that have started it.
        let view = View {
            sort: Sort::Cpu,
            is_down: true,
            ..view
        };
        let nodes = tree(list(&processes, &groups, &owners), &processes);
        assert_eq!(show(&view.rows(nodes))[..3], ["init", " web", "  web-page"]);
    }

    #[test]
    fn energy() {
        let (mut processes, groups, owners) = some();
        processes[1].energy = Some(2.0);
        processes[3].energy = Some(0.5);
        let nodes = apps(&processes, &groups, &owners);
        assert_eq!(nodes[0].all.energy, Some(2.5));
        assert_eq!(nodes[1].all.energy, None);
        assert!((round(Some(1.26)) - 1.3).abs() < 1e-9);
        assert!((round(Some(1234.0)) - 1200.0).abs() < 1e-9);
        assert!(round(None) < round(Some(0.0)));
    }

    #[test]
    fn those_that_are_alike_stay() {
        let (mut processes, groups, owners) = some();
        let mut places = HashMap::new();
        let turned = HashSet::new();
        let mut update = |processes: &[Process]| {
            let view = View {
                sort: Sort::Cpu,
                is_down: true,
                query: "",
                is_open: true,
                turned: &turned,
                places: &places,
            };
            let rows = view.rows(list(processes, &groups, &owners));
            places = rows
                .iter()
                .enumerate()
                .map(|(i, r)| (r.node.key.clone(), i))
                .collect();
            show(&rows)
        };
        let before = update(&processes);
        assert_eq!(before[..3], ["web-page", "web", "notes"]);
        // Less than one percent
        processes[4].weight = 3.3;
        assert_eq!(update(&processes), before);
        processes[4].weight = 7.0;
        assert_eq!(update(&processes)[..3], ["web-page", "notes", "web"]);
    }

    #[test]
    fn indexes() {
        assert_eq!(ranges(&[0, 1, 2, 7]), "0-2 7");
        assert_eq!(ranges(&[]), "");
        assert_eq!(parse_ranges("0-2 7", 8), [0, 1, 2, 7]);
        assert_eq!(parse_ranges("1-99", 3), [1, 2]);
        assert_eq!(parse_ranges("all", 2), [0, 1]);
        assert_eq!(parse_ranges("3", 0), [0usize; 0]);
    }
}
