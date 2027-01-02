//! An observer that was there from the start must end up with the same tree as one
//! that joins at any later point. If it doesn't, what is on the screen depends on
//! history, and a restarted compositor shows something else.
//!
//! These tests replay the commands sent to each observer, strictly, and compare.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::OnceLock;

use byo::protocol::{Command, Prop, RequestKind};
use byo::tree::arrange_children;
use byo_orchestrator::channel::TrackedUnboundedReceiver;
use byo_orchestrator::firewall::{Access, Firewall, Profiles};
use byo_orchestrator::process::WriteMsg;
use byo_orchestrator::router::{Router, RouterMsg};

use crate::{cmds_to_bytes, mock_process, pid, send_byo};

type Rx = TrackedUnboundedReceiver<WriteMsg>;

fn props_of(map: &mut BTreeMap<String, String>, props: &[Prop]) {
    for prop in props {
        match prop {
            Prop::Value { key, value } => map.insert(key.to_string(), format!("={value}")),
            Prop::Boolean { key } => map.insert(key.to_string(), String::new()),
            Prop::Remove { key } => map.remove(&**key),
            Prop::Refer { .. } => panic!("observers never get references"),
        };
    }
}

#[derive(Default, Debug, Clone)]
struct Node {
    kind: String,
    props: BTreeMap<String, String>,
    parent: Option<String>,
    children: Vec<String>,
}

/// Does what a compositor does, but panics on anything questionable.
#[derive(Default, Debug)]
struct Screen(BTreeMap<String, Node>);

impl Screen {
    fn apply(&mut self, cmds: &[Command]) {
        let mut blocks: Vec<(String, Vec<(String, bool)>)> = Vec::new();
        let mut last: Option<String> = None;
        for cmd in cmds {
            match cmd {
                Command::Upsert { kind, id, props } => {
                    let id = id.to_string();
                    let parent = blocks.last().map(|b| b.0.clone());
                    let old = self.0.get(&id).cloned();
                    let mut node = old.clone().unwrap_or_default();
                    assert!(old.is_none() || node.kind == **kind, "{id} changed type");
                    node.kind = kind.to_string();
                    node.props.clear();
                    props_of(&mut node.props, props);
                    let old_parent = node.parent.clone();
                    if parent.is_some() {
                        node.parent = parent.clone();
                    }
                    self.0.insert(id.clone(), node);
                    if let Some(parent) = parent {
                        let mut up = Some(parent.clone());
                        while let Some(p) = up {
                            assert_ne!(p, id, "cycle");
                            up = self.0[&p].parent.clone();
                        }
                        let new = old_parent.as_ref() != Some(&parent);
                        if new {
                            if let Some(p) = old_parent {
                                self.0.get_mut(&p).unwrap().children.retain(|c| *c != id);
                            }
                            self.0.get_mut(&parent).unwrap().children.push(id.clone());
                        }
                        blocks.last_mut().unwrap().1.push((id.clone(), new));
                    }
                    last = Some(id);
                }
                Command::Patch { kind, id, props } => {
                    let id = id.to_string();
                    let node = self
                        .0
                        .get_mut(&id)
                        .unwrap_or_else(|| panic!("@ unknown {id}"));
                    assert_eq!(node.kind, **kind);
                    props_of(&mut node.props, props);
                    if let Some(block) = blocks.last_mut() {
                        assert_eq!(node.parent.as_ref(), Some(&block.0), "{id} isn't here");
                        block.1.push((id.clone(), false));
                    }
                    last = Some(id);
                }
                Command::Destroy { kind, id } => {
                    assert_eq!(self.0[&**id].kind, **kind);
                    if let Some(p) = self.0[&**id].parent.clone() {
                        self.0.get_mut(&p).unwrap().children.retain(|c| **c != **id);
                    }
                    let mut stack = vec![id.to_string()];
                    while let Some(id) = stack.pop() {
                        stack.extend(self.0.remove(&id).unwrap().children);
                    }
                    last = None;
                }
                Command::Push { slot } => {
                    assert!(slot.is_none(), "observer got a slot block");
                    blocks.push((last.take().expect("block without object"), Vec::new()));
                }
                Command::Pop => {
                    let (id, mentioned) = blocks.pop().unwrap();
                    arrange_children(&mut self.0.get_mut(&id).unwrap().children, &mentioned);
                }
                other => panic!("observer got {other:?}"),
            }
        }
    }

    fn show(&self) -> String {
        fn node(screen: &Screen, id: &str, depth: usize, out: &mut String) {
            let n = &screen.0[id];
            let _ = write!(out, "{:1$}{2} {id}", "", depth * 2, n.kind);
            for (k, v) in &n.props {
                let _ = write!(out, " {k}{v}");
            }
            out.push('\n');
            for c in &n.children {
                node(screen, c, depth + 1, out);
            }
        }
        let mut out = String::new();
        // The order of top-level objects isn't guaranteed, so ignore it.
        for (id, _) in self.0.iter().filter(|(_, n)| n.parent.is_none()) {
            node(self, id, 0, &mut out);
        }
        out
    }
}

/// The last one doesn't see what is of one of the apps.
const OBSERVED: [&str; 5] = [
    "view,text",
    "view",
    "text",
    "view,text,panel,button,dialog",
    "view,text without other",
];
const APPS: [u32; 2] = [11, 12];

fn without_others() -> Access {
    static ACCESS: OnceLock<Access> = OnceLock::new();
    let make = || {
        let rules = ["allow all".to_owned(), "deny observe * to other".to_owned()];
        let firewall = Firewall::built_in();
        firewall.access("screen", &rules, &Profiles::None).unwrap()
    };
    ACCESS.get_or_init(make).clone()
}

struct World {
    router: Router,
    screens: Vec<(u32, &'static str, Screen, Rx)>,
    apps: HashMap<u32, Rx>,
    daemon: Option<(u32, Rx)>,
    /// `?expand` requests that haven't been answered.
    asked: Vec<(u64, String, BTreeMap<String, String>)>,
    next_pid: u32,
}

impl World {
    async fn new() -> Self {
        let mut world = World {
            router: Router::new(),
            screens: Vec::new(),
            apps: HashMap::new(),
            daemon: None,
            asked: Vec::new(),
            next_pid: 100,
        };
        for (i, types) in OBSERVED.iter().enumerate() {
            world.join(1 + i as u32, types).await;
        }
        for (id, name) in APPS.iter().zip(["app", "other"]) {
            let (process, rx) = mock_process(*id, name);
            world.router.add_process(process);
            world.apps.insert(*id, rx);
        }
        world.start_daemon().await;
        world
    }

    async fn join(&mut self, id: u32, types: &'static str) {
        let (mut process, rx) = mock_process(id, &format!("screen{id}"));
        let (observed, without) = types.split_once(" without ").unwrap_or((types, ""));
        if !without.is_empty() {
            process.access = without_others();
        }
        self.router.add_process(process);
        send_byo(&mut self.router, pid(id), &format!("#observe {observed}")).await;
        self.screens.push((id, types, Screen::default(), rx));
    }

    async fn start_daemon(&mut self) {
        self.next_pid += 1;
        let (process, rx) = mock_process(self.next_pid, "ctl");
        self.router.add_process(process);
        self.daemon = Some((self.next_pid, rx));
        send_byo(
            &mut self.router,
            pid(self.next_pid),
            "#claim button,dialog,scroll,t",
        )
        .await;
        self.collect();
    }

    async fn stop_daemon(&mut self) {
        let (id, _) = self.daemon.take().unwrap();
        self.asked.clear();
        let process = pid(id);
        self.router
            .handle(RouterMsg::Disconnected { process })
            .await;
    }

    /// Note new requests to the daemon.
    fn collect(&mut self) {
        while let Some((_, rx)) = &mut self.daemon
            && let Ok(WriteMsg::Byo(cmds)) = rx.try_recv()
        {
            for cmd in cmds.iter() {
                if let Command::Request {
                    kind: RequestKind::Expand,
                    seq,
                    targets,
                    props,
                } = cmd
                {
                    let mut map = BTreeMap::new();
                    props_of(&mut map, props);
                    self.asked.push((*seq, targets[0].to_string(), map));
                }
            }
        }
    }

    async fn answer(&mut self, index: usize) {
        let (seq, id, props) = self.asked.remove(index);
        let body = expansion(&id, &props);
        let daemon = pid(self.daemon.as_ref().unwrap().0);
        send_byo(
            &mut self.router,
            daemon,
            &format!(".expand {seq} {{ {body} }}"),
        )
        .await;
        self.collect();
    }

    async fn settle(&mut self) {
        self.collect();
        while !self.asked.is_empty() {
            self.answer(0).await;
        }
    }

    async fn app(&mut self, app: u32, payload: &str) {
        send_byo(&mut self.router, pid(app), payload).await;
        self.collect();
    }

    /// Compare every screen with a new one for the same types.
    async fn check(&mut self) -> Result<(), String> {
        for i in 0..OBSERVED.len() {
            self.next_pid += 1;
            let id = self.next_pid;
            let types = self.screens[i].1;
            self.join(id, types).await;
            for (_, _, screen, rx) in &mut self.screens {
                while let Ok(WriteMsg::Byo(cmds)) = rx.try_recv() {
                    // Go through the wire format, as real observers do.
                    let text = String::from_utf8(cmds_to_bytes(&cmds)).unwrap();
                    screen.apply(&byo::parser::parse(&text).unwrap());
                }
            }
            let late = self.screens.pop().unwrap().2.show();
            let process = pid(id);
            self.router
                .handle(RouterMsg::Disconnected { process })
                .await;
            let live = self.screens[i].2.show();
            if live != late {
                return Err(format!(
                    "observing {types}\n-- live:\n{live}-- late:\n{late}"
                ));
            }
        }
        Ok(())
    }
}

/// How the daemon in these tests renders its controls.
fn expansion(id: &str, props: &BTreeMap<String, String>) -> String {
    let x = id.replace(':', "-");
    let has = |name| props.contains_key(name);
    let label = props.get("a").map_or("", |v| v.trim_start_matches('='));
    match &props["kind"][1..] {
        // Without slots, and with parts that come and go in the middle.
        "button" => format!(
            "+view {x}-r {{ {} +text {x}-l content='{label}' {} }} {}",
            if has("b") {
                format!("+view {x}-icon")
            } else {
                String::new()
            },
            if has("c") {
                format!("+text _ content=x +view {x}-z {{ +text {x}-zz }}")
            } else {
                String::new()
            },
            if has("d") || has("device") {
                format!("+text {x}-second")
            } else {
                String::new()
            },
        ),
        // Slots with fallbacks that come and go and move, and a nested control.
        // What is in it can be on something else.
        "dialog" => {
            let device = match label {
                "3" | "4" => " device=phone",
                "5" => " device=desktop",
                _ => "",
            };
            let header = format!("::header {{ +text {x}-hdr content='{label}' }}");
            format!(
                "+view {x}-r{device} {{ {} +view {x}-body {{ {} ::_ {{}} }} {} }}",
                if has("b") { "" } else { &header },
                if has("b") && has("c") { &header } else { "" },
                if has("d") {
                    format!("+button {x}-ok a='{label}'")
                } else {
                    String::new()
                },
            )
        }
        // Passes its content on to a slot of another control, or to nothing.
        "scroll" => match (has("b"), has("c")) {
            (true, _) => {
                format!("+dialog {x}-d {{ +view {x}-w {{ ::_ {{}} }} ::header {{ +text {x}-t }} }}")
            }
            (_, true) => format!("+panel {x}-p"),
            _ => format!(
                "+dialog {x}-d a='{label}' b {{ ::_ {{ ::_ {{ +text {x}-empty }} }} }} ::unused {{}}"
            ),
        },
        "t" => format!("+text {x}-t content='T{label}'"),
        other => panic!("{other}"),
    }
}

struct Rng(u64);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) % n
    }

    fn pick<'a>(&mut self, from: &[&'a str]) -> &'a str {
        from[self.below(from.len() as u64) as usize]
    }

    fn props(&mut self, removals: bool, out: &mut String) {
        for name in ["a", "b", "c", "d"] {
            match self.below(6) {
                0 => {
                    let _ = write!(out, " {name}={}", self.below(9));
                }
                1 => {
                    let _ = write!(out, " {name}");
                }
                2 if removals => {
                    let _ = write!(out, " ~{name}");
                }
                _ => {}
            }
        }
        match self.below(8) {
            0 | 1 => {
                let _ = write!(out, " label=$t(o{})", self.below(10));
            }
            2 if removals => out.push_str(" ~label"),
            _ => {}
        }
        match self.below(16) {
            0 => {
                let _ = write!(out, " device={}", self.pick(&["phone", "desktop", "x"]));
            }
            1 if removals => out.push_str(" ~device"),
            _ => {}
        }
    }

    fn commands(&mut self, depth: u64, out: &mut String) {
        for _ in 0..1 + self.below(3) {
            let id = self.below(10);
            // Mostly the same type for an ID, but not always.
            let kinds = [
                "view", "text", "panel", "button", "dialog", "t", "scroll", "view", "t",
            ];
            let kind = if self.below(12) == 0 {
                self.pick(&kinds)
            } else {
                kinds[id as usize % kinds.len()]
            };
            match self.below(8) {
                0 => {
                    let _ = write!(out, " -{kind} o{id}");
                    continue;
                }
                1..=2 => {
                    let _ = write!(out, " @{kind} o{id}");
                    self.props(true, out);
                }
                _ => {
                    let anonymous = self.below(12) == 0;
                    let name = if anonymous {
                        "_".into()
                    } else {
                        format!("o{id}")
                    };
                    let _ = write!(out, " +{kind} {name}");
                    self.props(false, out);
                }
            }
            if depth < 4 && self.below(2) == 0 {
                out.push_str(" {");
                for _ in 0..self.below(3) {
                    if self.below(3) == 0 {
                        let _ = write!(out, " ::{} {{", self.pick(&["_", "header", "other"]));
                        if self.below(4) > 0 {
                            self.commands(depth + 1, out);
                        }
                        out.push_str(" }");
                    } else {
                        self.commands(depth + 1, out);
                    }
                }
                out.push_str(" }");
            }
        }
    }
}

/// Run a random history. Returns what was done, and how it went wrong.
async fn run(seed: u64, steps: u64) -> Result<(), String> {
    let mut rng = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut world = World::new().await;
    let mut log = String::new();
    for _ in 0..steps {
        match rng.below(24) {
            0 if world.daemon.is_some() => {
                log.push_str("daemon stops\n");
                world.stop_daemon().await;
            }
            0..=2 if world.daemon.is_none() => {
                log.push_str("daemon starts\n");
                world.start_daemon().await;
            }
            3 if world.daemon.is_some() => {
                let kind = rng.pick(&["button", "dialog", "t"]);
                let pragma = rng.pick(&["claim", "unclaim"]);
                let _ = writeln!(log, "#{pragma} {kind}");
                let daemon = pid(world.daemon.as_ref().unwrap().0);
                send_byo(&mut world.router, daemon, &format!("#{pragma} {kind}")).await;
                world.collect();
            }
            4..=9 if !world.asked.is_empty() => {
                let index = rng.below(world.asked.len() as u64) as usize;
                let _ = writeln!(log, "answer {:?}", world.asked[index]);
                world.answer(index).await;
            }
            10 => {
                let id = rng.below(2);
                let device = rng.pick(&["", " device=phone", " device=phone main"]);
                let payload = match rng.below(4) {
                    0 => format!("-screen s{id}"),
                    _ => format!("+screen s{id}{device}"),
                };
                let _ = writeln!(log, "{payload}");
                world.app(APPS[1], &payload).await;
            }
            _ => {
                let app = APPS[(rng.below(4) == 0) as usize];
                let mut payload = String::new();
                rng.commands(0, &mut payload);
                let _ = writeln!(log, "{app}:{payload}");
                world.app(app, &payload).await;
            }
        }
        if rng.below(3) == 0 {
            log.push_str("settle\n");
            world.settle().await;
        }
        if let Err(e) = world.check().await {
            return Err(format!("seed {seed}\n{log}{e}"));
        }
    }
    Ok(())
}

#[tokio::test]
async fn random_histories() {
    // To look further: BYO_SEEDS=5000..100000
    let seeds = std::env::var("BYO_SEEDS").unwrap_or("0..400".into());
    let (from, to) = seeds.split_once("..").unwrap();
    let mut shortest: Option<String> = None;
    let mut failures = BTreeSet::new();
    for seed in from.parse().unwrap()..to.parse().unwrap() {
        if let Err(e) = run(seed, 14).await {
            failures.insert(seed);
            if shortest.as_ref().is_none_or(|s| e.len() < s.len()) {
                shortest = Some(e);
            }
        }
    }
    if let Some(e) = shortest {
        panic!("{} histories diverged, the shortest:\n{e}", failures.len());
    }
}
