use std::sync::mpsc::Receiver;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    manager: Manager,
    take: Box<dyn Fn() -> String>,
    orders: Receiver<Order>,
    gpus: Receiver<bool>,
    power: Receiver<bool>,
    goes_on: bool,
}

fn process(pid: u32, parent: u32, name: &str, cpu: f64) -> Process {
    Process {
        pid,
        parent: Some(parent),
        name: name.into(),
        user: if pid == 1 { "root" } else { "ana" }.into(),
        is_own: pid != 1,
        cpu,
        weight: cpu,
        memory: 50_000_000,
        started: 1000 + u64::from(pid),
        energy: Some(cpu * 2.0),
        ..Process::default()
    }
}

fn sample(processes: Option<Vec<Process>>) -> Sample {
    Sample {
        at: Instant::now(),
        chip: Default::default(),
        cpu: 12.0,
        cores: vec![12.0, 0.0],
        speed: 0,
        counts: None,
        memory: (8_000_000_000, 16_000_000_000),
        swap: (0, 0),
        facts: Vec::new(),
        disks: Vec::new(),
        networks: Vec::new(),
        uptime: 100,
        is_measured: None,
        processes,
    }
}

const OBJECTS: &str = "+process orchestrator:app-web pid=10 +process orchestrator:controls pid=30
    +process orchestrator:app-odd pid=40
    +application apps:web name=Web app-id=org.web running";

impl Test {
    fn new(tab: Tab) -> Self {
        let (out, take) = test_out();
        let (sender, orders) = mpsc::channel();
        let (gpu_sender, gpus) = mpsc::channel();
        let (power_sender, power) = mpsc::channel();
        let threads = Threads {
            sampler: sender,
            gpus: gpu_sender,
            power: power_sender,
        };
        let pictures = Pictures::new(Shared::new(io::sink()));
        let mut manager = Manager::new(out, pictures, threads);
        manager.open(tab);
        let mut test = Self {
            manager,
            take: Box::new(take),
            orders,
            gpus,
            power,
            goes_on: true,
        };
        test.send(OBJECTS);
        test
    }

    fn send(&mut self, text: &str) -> String {
        self.goes_on &= self.manager.commands(parse(text).unwrap(), Instant::now());
        (self.take)()
    }

    fn sample(&mut self, change: impl FnOnce(&mut Vec<Process>)) -> String {
        let mut processes = vec![
            process(1, 0, "init", 0.0),
            process(10, 1, "web", 3.0),
            process(11, 10, "web-page", 20.0),
            process(20, 1, "bash", 1.0),
            process(30, 1, "byo-controls", 0.0),
            process(40, 1, "odd", 0.0),
        ];
        change(&mut processes);
        self.manager
            .news(News::Sample(Box::new(sample(Some(processes)))));
        (self.take)()
    }

    /// The pids that are told to end
    fn victims(&self) -> Vec<(u32, bool)> {
        let orders = self.orders.try_iter();
        let victims = orders.filter_map(|o| match o {
            Order::End(victim) => Some((victim.pid, victim.force)),
            _ => None,
        });
        victims.collect()
    }

    fn names(&self) -> Vec<&str> {
        self.manager.rows.iter().map(|r| &*r.node.name).collect()
    }

    fn place(&self, name: &str) -> usize {
        self.names().iter().position(|n| *n == name).unwrap()
    }
}

#[test]
fn apps() {
    let mut t = Test::new(Tab::Apps);
    t.send("!range 0 list1 first=0 last=30");
    let out = t.sample(|_| ());
    let closed = [
        "Apps",
        "Web",
        "odd",
        "Background",
        "bash",
        "init",
        "BYO/OS",
        "controls",
    ];
    assert_eq!(t.names(), closed);
    assert!(out.contains("count=8"), "{out}");
    assert!(out.contains("list1-r0-c content=(2)"), "{out}");
    assert!(out.contains("name=\"app:web "), "{out}");
    assert!(out.contains("content=23.0%"), "{out}");
    assert!(
        out.contains("6 processes  ·  CPU 12%  ·  Memory 8.0 of 16.0 GB"),
        "{out}"
    );

    let out = t.send("!pointerdown 0 list1-t1 button=0");
    assert_eq!(t.names()[..5], ["Apps", "Web", "web-page", "web", "odd"]);
    assert!(out.contains("!ack pointerdown 0 handled=true"), "{out}");
    t.send("!select 0 list1 selected=2 current=2 !keydown 0 body key=ArrowLeft");
    assert_eq!(t.manager.chosen, [Key::Group("apps:web".into())]);
    t.send("!keydown 1 body key=ArrowLeft");
    assert_eq!(t.names(), closed);

    // It asks first, and `byo-apps` does the rest.
    let out = t.send("!press 0 do-end");
    assert!(
        out.contains("Quit “Web”?") && !out.contains("?quit"),
        "{out}"
    );
    let out = t.send("!press 1 ask button=yes seat=c:s");
    assert!(out.contains("?quit 0 apps:web seat=c:s"), "{out}");
    assert!(out.contains("-alert ask"), "{out}");
    assert!(t.victims().is_empty());
    t.send(".quit 0 error=not-found");
    assert_eq!(t.victims(), [(10, false)], "it has to be done here then");

    let at = t.place("odd");
    t.send(&format!("!select 1 list1 selected={at} !press 2 do-end"));
    let out = t.send("!press 3 ask button=yes");
    let end = "?end 0 orchestrator:session process=orchestrator:app-odd";
    assert!(out.contains(end), "{out}");
}

#[test]
fn parts_of_the_system() {
    let mut t = Test::new(Tab::Apps);
    t.sample(|_| ());
    let at = t.place("BYO/OS");
    let out = t.send(&format!("!select 0 list1 selected={at} !press 0 do-force"));
    assert!(!out.contains("+alert"), "not all at once: {out}");
    t.send(&format!("!open 0 list1 index={at}"));
    assert_eq!(t.names().last(), Some(&"BYO/OS"));
    t.send(&format!("!open 1 list1 index={at}"));
    let at = t.place("controls");
    t.send(&format!("!select 1 list1 selected={at}"));
    assert!(!t.manager.can_end(false) && t.manager.can_end(true));
    let out = t.send("!activate 0 menu-force");
    assert!(out.contains("part of BYO/OS"), "{out}");
    assert!(out.contains("danger=yes"), "not by accident: {out}");
    t.send("!press 1 ask button=yes");
    assert_eq!(t.victims(), [(30, true)]);
}

#[test]
fn processes() {
    let mut t = Test::new(Tab::Processes);
    t.send("!range 0 list1 first=0 last=30 !press 9 do-list");
    t.sample(|_| ());
    assert_eq!(t.names()[..3], ["web-page", "web", "bash"]);
    t.send("!select 0 list1 selected=2 current=2");
    // It stays chosen, wherever it is then.
    let out = t.sample(|all| all[3].cpu = 90.0);
    assert_eq!(t.names()[0], "bash");
    assert!(out.contains("selected=0"), "{out}");
    let out = t.sample(|all| all[3].cpu = 0.0);
    let at = t.place("bash");
    assert!(at == 0 || out.contains(&format!("selected={at}")), "{out}");
    t.send("!press 0 do-force !press 1 ask button=yes");
    assert_eq!(t.victims(), [(20, true)]);
    let out = t.sample(|all| drop(all.remove(3)));
    assert!(
        t.manager.chosen.is_empty() && out.contains("count=5"),
        "{out}"
    );

    // Not someone else's
    let at = t.place("init");
    let out = t.send(&format!("!select 1 list1 selected={at} !press 2 do-end"));
    assert!(!out.contains("+alert"), "{out}");

    let out = t.send("!input 0 find value=web");
    assert_eq!(t.names().len(), 2);
    assert!(out.contains("count=2"), "{out}");
    let out = t.send("!input 1 find value=\"\" !press 3 do-tree");
    assert!(out.contains(".set opt-tree value=true"), "{out}");
    let depths: Vec<_> = t
        .manager
        .rows
        .iter()
        .map(|r| (&*r.node.name, r.depth))
        .collect();
    assert_eq!(depths[0], ("init", 0));
    assert!(depths.contains(&("web-page", 2)), "{depths:?}");

    let out = t.send("!sort 0 list1 column=name");
    assert!(out.contains("sort=name ~descending"), "{out}");
    assert!(out.contains(".set opt-descending value=false"), "{out}");
    let out = t.send("!select 2 list1 selected=1 !pointerdown 0 list1-around button=2 client-x=5 client-y=6 seat=c:s");
    assert!(out.contains("+popup popup x=5 y=6 seat=c:s"), "{out}");
    assert!(out.contains("+menu-item pop-end label=Quit…"), "{out}");
}

#[test]
fn details() {
    let mut t = Test::new(Tab::Processes);
    t.sample(|_| ());
    assert_eq!(t.names()[..3], ["init", "web", "web-page"], "a tree");
    t.send("!select 0 list1 selected=2 !open 0 list1 index=2");
    let asked = t.orders.try_iter().any(|o| matches!(o, Order::Details(11)));
    assert!(asked);
    let details = sampler::Details {
        pid: 11,
        name: "web-page".into(),
        parent: Some(10),
        command: vec!["web-page".into(), "my file".into()],
        started: 1000,
        ..Default::default()
    };
    t.manager.news(News::Details(Box::new(details)));
    let out = t.send("");
    assert!(
        out.contains("+app-window sheet") && out.contains("web (10)"),
        "{out}"
    );
    assert!(out.contains("web-page 'my file'"), "{out}");
    let out = t.send("!keydown 0 sheet-body key=Escape");
    assert!(out.contains("-app-window sheet"), "{out}");
}

#[test]
fn only_measured_if_someone_looks() {
    let mut t = Test::new(Tab::Apps);
    let watched = |t: &mut Test, text: &str| {
        t.send(text);
        let orders = t.orders.try_iter().filter_map(|o| match o {
            Order::Watch(new) => Some(new),
            _ => None,
        });
        let (gpus, power) = (t.gpus.try_iter().last(), t.power.try_iter().last());
        (orders.last(), gpus, power)
    };
    let processes = Some(Some(Watch::Processes));
    assert_eq!(watched(&mut t, ""), (processes, None, None));
    let hidden = watched(&mut t, "!configure 0 w x=1 y=1 minimized");
    assert_eq!(hidden, (Some(None), None, None));
    let shown = watched(&mut t, "!configure 1 w x=1 y=1");
    assert_eq!(shown, (processes, None, None));
    let other = watched(&mut t, "!keydown 0 body key=3 mod-meta");
    let all = (Some(Some(Watch::Computer)), Some(true), Some(true));
    assert_eq!(other, all);
    let energy = watched(&mut t, "!press 0 do-energy");
    assert_eq!(energy, (Some(Some(Watch::Energy)), Some(false), None));
    let back = watched(&mut t, "!press 1 do-apps");
    assert_eq!(back, (processes, None, Some(false)));
    assert!(t.goes_on);
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn performance() {
    let mut t = Test::new(Tab::Performance);
    t.manager.news(News::Sample(Box::new(sample(None))));
    let out = t.send("");
    assert!(out.contains("+view plot-cpu-0 "), "{out}");
    let out = t.send("!resize 0 plot-cpu-0 width=600 height=256 scale=2");
    assert!(out.contains("background-image"), "{out}");
    assert!(out.contains("!ack resize 0 handled=true"), "{out}");
    let out = t.send("!change 0 cpu-mode value=each");
    assert!(out.contains("Utilization per core (%)"), "{out}");
    assert!(out.contains("type=checkbox checked"), "{out}");
    t.send("!activate 0 menu-cores");
    assert!(!t.manager.performance.each_core);
    let out = t.send("!select 0 side selected=1 current=1");
    assert!(out.contains("-view chart-cpu-0"), "{out}");
    assert!(out.contains("+view plot-memory-0 "), "{out}");
    let out = t.send("!change 1 side-menu value=cpu");
    assert!(
        out.contains("value=cpu") && out.contains("+view plot-cpu-0 "),
        "{out}"
    );
    let out = t.send("!press 0 do-apps");
    assert!(out.contains("-view page-performance"), "{out}");
}

#[test]
fn energy() {
    let mut t = Test::new(Tab::Energy);
    let mut learn = |is_measured: bool| {
        let all = vec![
            process(10, 1, "web", 3.0),
            process(11, 10, "web-page", 20.0),
        ];
        let mut sample = sample(Some(all));
        sample.is_measured = Some(is_measured);
        t.manager.news(News::Sample(Box::new(sample)));
        let list = t.manager.table.as_ref().unwrap().id.clone();
        let mut out = (t.take)();
        out += &t.send(&format!("!range 0 {list} first=0 last=30"));
        out
    };
    learn(true);
    // What the columns are called depends on it.
    let out = learn(false);
    assert!(out.contains("energy=Energy impact 120 right"), "{out}");
    // As wide as there is space
    assert!(out.contains("name=Name 4000"), "{out}");
    assert!(
        out.contains("content=46.0") && out.contains("Estimated from"),
        "{out}"
    );
    let out = learn(true);
    assert!(out.contains("energy=Power 100 right"), "{out}");
    assert!(out.contains("content=\"46.0 W\""), "{out}");
    let list = t.manager.table.as_ref().unwrap().id.clone();
    let out = t.send(&format!("!sort 0 {list} column=wakes descending"));
    assert!(out.contains(".set opt-energy-sort value=wakes"), "{out}");
    assert_eq!(t.manager.layouts[0].sort, Sort::Cpu);
}

#[test]
fn tasks() {
    let mut t = Test::new(Tab::Apps);
    t.send("+task files:job1 title=\"Copying 3 files\" app-id=org.web done=1 total=4 unit=bytes can=\"pause cancel\"");
    let out = t.send("!action 0 main name=tasks seat=c:s");
    assert!(out.contains(".activate w seat=c:s"), "{out}");
    assert!(
        out.contains("Copying 3 files") && out.contains("content=Web"),
        "{out}"
    );
    assert!(
        out.contains("+progress-bar task-1-bar") && out.contains("value=0.2500"),
        "{out}"
    );
    assert!(out.contains("+view rate-1 "), "{out}");
    let out = t.send("!press 0 hold-1 seat=c:s");
    assert!(out.contains("!pause 0 files:job1 seat=c:s"), "{out}");
    let out = t.send("@task files:job1 state=paused");
    assert!(
        out.contains("label=Resume") && out.contains("Paused"),
        "{out}"
    );
    let out = t.send("!press 1 hold-1 !press 2 cancel-1");
    assert!(out.contains("!resume 0 files:job1"), "{out}");
    assert!(out.contains("!cancel 0 files:job1"), "{out}");
    t.manager.tick();
    let out = t.send("-task files:job1");
    assert!(
        out.contains("Cancelled at ") && out.contains("No Tasks"),
        "{out}"
    );
    let out = t.send("!press 3 do-clear");
    assert!(out.contains("-view past"), "{out}");
    let out = t.send("!activate 0 main");
    assert!(out.contains("!ack activate 0 handled=false"), "{out}");
}

#[test]
fn settings() {
    let mut t = Test::new(Tab::Apps);
    let out = t.send("!change 0 opt-widths value=\"name=300 cpu=90\"");
    assert!(out.contains("+list-view list2 "), "{out}");
    assert!(out.contains("name=Name 300\\ncpu=CPU 90 right"), "{out}");
    let out = t.send("!change 0 opt-sort value=memory !change 1 opt-descending value=false");
    assert!(out.contains("sort=memory"), "{out}");
    let layout = t.manager.layout();
    assert_eq!((layout.sort, layout.is_down), (Sort::Memory, false));
    let out =
        t.send("!change 2 opt-energy-widths value=\"name=300\" !change 3 opt-tree value=\"\"");
    assert!(!out.contains("+list-view") && t.manager.is_tree, "{out}");
    let first = |all: &[&str]| first_tab(all.iter().map(|a| (*a).to_owned()));
    assert_eq!(first(&["--tasks"]), Some(Tab::Tasks));
    assert_eq!(first(&["tasks"]), None);
}

#[test]
fn a_window_for_settings() {
    let mut t = Test::new(Tab::Apps);
    t.send("!change 0 preference-start value=performance");
    assert_eq!(t.manager.tab, Tab::Performance);
    let out = t.send("!activate 0 menu-settings");
    assert!(out.contains("+app-window preferences"), "{out}");
    let _ = t.orders.try_iter().count();
    let out = t.send("!change 1 preference-in-every value=5");
    assert!(out.contains(".set preference-every value=5"), "{out}");
    let seconds = t.orders.try_iter().find_map(|o| match o {
        Order::Every(every) => Some(every.as_secs()),
        _ => None,
    });
    assert_eq!(seconds, Some(5));
    // Only what it begins with
    t.send("!change 2 preference-in-start value=tasks");
    assert_eq!(t.manager.tab, Tab::Performance);
}

#[test]
fn a_narrow_window() {
    let mut test = Test::new(Tab::Apps);
    let out = test.send("!configure 0 w width=390 height=844 device=phone");
    assert!(out.contains("+select page-menu"), "{out}");
    assert!(out.contains("item-height=44"), "{out}");
    assert!(
        out.contains("columns=\"name=Name 214\\ncpu=CPU 72 right\\nmemory=Memory 72 right\""),
        "{out}"
    );
    test.send("!change 0 page-menu value=tasks");
    assert_eq!(test.manager.tab, Tab::Tasks);
    let out = test.send("!configure 1 w width=900 height=600");
    assert!(out.contains("+button-group tabs"), "{out}");
}
