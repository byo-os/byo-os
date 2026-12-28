//! What takes long, of all programs: the `task` objects that the panel shows, too, with more about
//! each, and what became of those that are over.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::formats;
use byo_kit::objects::{Object, is, share, text};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts};

use crate::groups::local;
use crate::history::History;
use crate::plot::{self, Graph, POINTS, Pictures, Size};
use crate::words::{describe_part, describe_rate, describe_size, scale_for};

/// Rates over less than this are only noise.
const STEP: Duration = Duration::from_millis(500);

/// Before this, nobody knows how long it takes.
const SOON: Duration = Duration::from_secs(2);

/// How much the last seconds count
const SMOOTH: f64 = 6.0;

/// The graph of a rate, which can be seen on dark and light
const COLOR: plot::Color = [43, 140, 207];

/// How many are kept of those that are over
const MOST: usize = 50;

/// Learns how fast something is.
#[derive(Debug, Default)]
pub struct Pace {
    started: Option<Instant>,
    /// When it was how far, as a share of all and in units
    last: Option<(Instant, f64, f64)>,
    /// Per second, both
    rate: Option<(f64, f64)>,
    now: Option<Instant>,
}

fn number(task: &Object, name: &str) -> Option<f64> {
    let number = text(task, name).parse::<f64>().ok();
    number.filter(|n| n.is_finite())
}

pub fn runs(task: &Object) -> bool {
    !matches!(
        text(task, "state"),
        "paused" | "waiting" | "failed" | "done"
    )
}

fn is_over(task: &Object) -> bool {
    matches!(text(task, "state"), "done" | "failed")
}

impl Pace {
    /// It is this far now.
    pub fn learn(&mut self, task: &Object, now: Instant) {
        self.now = Some(now);
        let done = number(task, "done").unwrap_or(0.0);
        let new = (now, share(task).unwrap_or(0.0), done);
        // What was before a break says nothing about after it.
        if !runs(task) {
            self.last = None;
            return;
        }
        self.started.get_or_insert(now);
        let Some((then, share, count)) = self.last else {
            self.last = Some(new);
            return;
        };
        let time = now - then;
        if new.1 < share || new.2 < count {
            // It begins with something else.
            *self = Self {
                started: Some(now),
                last: Some(new),
                ..Self::default()
            };
        } else if time >= STEP {
            let seconds = time.as_secs_f64();
            let rate = ((new.1 - share) / seconds, (new.2 - count) / seconds);
            let weight = 1.0 - (-seconds / SMOOTH).exp();
            let mix = |old: f64, new: f64| old + (new - old) * weight;
            self.rate = Some(match self.rate {
                Some(old) => (mix(old.0, rate.0), mix(old.1, rate.1)),
                None => rate,
            });
            self.last = Some(new);
        }
    }

    /// How many seconds it still takes
    fn left(&self, task: &Object) -> Option<f64> {
        if let Some(seconds) = number(task, "eta") {
            return Some(seconds);
        }
        let known = self.now? - self.started? >= SOON;
        let rate = self.rate?.0;
        (known && rate > 1e-7).then_some((1.0 - share(task)?) / rate)
    }
}

/// How fast it is, in whatever it counts
fn show_rate(rate: f64, unit: &str) -> String {
    match unit {
        "bytes" => describe_rate(rate),
        unit if rate >= 10.0 => format!("{rate:.0} {unit}/s"),
        unit => format!("{rate:.1} {unit}/s"),
    }
}

/// The line below the bar
fn describe(task: &Object, pace: &Pace) -> String {
    let unit = text(task, "unit");
    let mut parts = Vec::new();
    let show = |count: f64| match unit {
        "bytes" => describe_size(count),
        "" => count.to_string(),
        unit => format!("{count} {unit}"),
    };
    let known = share(task);
    match (
        number(task, "done"),
        number(task, "total").filter(|t| *t > 0.0),
    ) {
        (Some(done), Some(total)) if unit == "bytes" => parts.push(describe_part(done, total)),
        (Some(done), Some(total)) => parts.push(format!("{done} of {}", show(total))),
        (Some(done), None) => parts.push(show(done)),
        _ => {}
    }
    parts.extend(known.map(|s| format!("{:.0}%", (s * 100.0).floor())));
    match text(task, "state") {
        "paused" => parts.push("Paused".to_owned()),
        "waiting" => parts.push("Waiting".to_owned()),
        "done" | "failed" => {}
        _ => {
            let rate = pace
                .rate
                .filter(|(_, rate)| !unit.is_empty() && *rate > 0.0);
            parts.extend(rate.map(|(_, rate)| show_rate(rate, unit)));
            parts.extend(pace.left(task).and_then(formats::left));
        }
    }
    parts.join(" · ")
}

struct Entry {
    number: u64,
    pace: Pace,
    rates: History,
    /// How large the view for the graph is, once that is known
    size: Option<Size>,
    /// As it was last. The object is gone when someone wants to know what became of it.
    object: Object,
    /// Someone has cancelled it here.
    is_cancelled: bool,
}

/// One that is over
#[derive(Debug, Clone, PartialEq)]
struct Past {
    number: u64,
    title: String,
    app: String,
    icon: String,
    /// What went wrong, if it did
    status: String,
    end: &'static str,
    time: String,
}

#[derive(Default)]
pub struct Tasks {
    /// By their objects
    entries: HashMap<String, Entry>,
    past: VecDeque<Past>,
    next: u64,
    cards: Parts,
}

fn app_of<'a>(task: &Object, tree: &'a ObjectTree) -> Option<&'a Object> {
    let id = text(task, "app-id");
    let apps = tree.objects_of_type("application").into_iter();
    let ranked = apps.filter_map(|app| {
        let rank = byo_kit::apps::rank(id, text(app, "app-id"), &app.id)?;
        Some(((rank, &app.id), app))
    });
    ranked.min_by_key(|(key, _)| *key).map(|(_, app)| app)
}

/// The name of the app, or what the task says about it
fn app_name(task: &Object, app: Option<&Object>) -> String {
    let name = app.map(|a| text(a, "name")).filter(|n| !n.is_empty());
    name.unwrap_or(text(task, "app-id")).to_owned()
}

/// In a single line
fn status_of(task: &Object) -> String {
    let words: Vec<&str> = text(task, "status").split_whitespace().collect();
    words.join(" ")
}

/// Some only say which app they are of.
fn title_of(task: &Object, app: Option<&Object>) -> String {
    match text(task, "title") {
        "" => app_name(task, app),
        title => title.to_owned(),
    }
}

fn icon_of(task: &Object, app: Option<&Object>) -> String {
    let app = app.map(|a| format!("app:{}", local(&a.id)));
    let own = Some(text(task, "icon").to_owned()).filter(|i| !i.is_empty());
    let names: Vec<String> = app.into_iter().chain(own).collect();
    match names.is_empty() {
        true => "fd:system-run sf:gearshape".to_owned(),
        false => names.join(" "),
    }
}

impl Tasks {
    /// The object says something new.
    pub fn learn(&mut self, task: &Object, now: Instant) {
        let next = &mut self.next;
        let entry = self.entries.entry(task.id.clone()).or_insert_with(|| {
            *next += 1;
            Entry {
                number: *next,
                pace: Pace::default(),
                rates: History::new(POINTS),
                size: None,
                object: task.clone(),
                is_cancelled: false,
            }
        });
        entry.object = task.clone();
        entry.pace.learn(task, now);
    }

    /// Those whose objects are gone are over. `time` is what the clock says.
    pub fn forget(&mut self, tree: &ObjectTree, time: &str) {
        let gone = self.entries.keys().filter(|id| tree.get(id).is_none());
        let mut gone: Vec<String> = gone.cloned().collect();
        gone.sort();
        for id in gone {
            let Some(entry) = self.entries.remove(&id) else {
                continue;
            };
            let task = &entry.object;
            let app = app_of(task, tree);
            let end = match text(task, "state") {
                "failed" => "Failed",
                "done" => "Done",
                _ if entry.is_cancelled => "Cancelled",
                _ if share(task).is_some_and(|s| s > 0.999) => "Done",
                // Most just take it away, whether it was done or not.
                _ => "Ended",
            };
            let status = match end {
                "Failed" => status_of(task),
                _ => String::new(),
            };
            self.past.push_front(Past {
                number: entry.number,
                title: title_of(task, app),
                app: app_name(task, app),
                icon: icon_of(task, app),
                status,
                end,
                time: time.to_owned(),
            });
        }
        self.past.truncate(MOST);
    }

    /// A second went by.
    pub fn tick(&mut self) {
        for entry in self.entries.values_mut() {
            let is_running = runs(&entry.object);
            let rate = entry.pace.rate.filter(|_| is_running);
            entry.rates.push(rate.map(|(_, rate)| rate));
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn has_past(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn clear_past(&mut self) {
        self.past.clear();
    }

    /// Where they were is gone.
    pub fn redraw(&mut self) {
        self.cards.clear();
        for entry in self.entries.values_mut() {
            entry.size = None;
        }
    }

    /// The view for a graph has another size. Returns whether it is one of ours.
    pub fn resize(&mut self, id: &str, size: Size) -> bool {
        let number = id.strip_prefix("rate-").and_then(|n| n.parse().ok());
        let entry = self.entries.values_mut().find(|e| Some(e.number) == number);
        let Some(entry) = entry else {
            return false;
        };
        entry.size = Some(size);
        true
    }

    /// The object and what to tell its owner, if someone has pressed one of the buttons
    pub fn press(&mut self, button: &str) -> Option<(String, &'static str)> {
        let (what, number) = button.rsplit_once('-')?;
        let number: u64 = number.parse().ok()?;
        let mut entries = self.entries.iter_mut();
        let (id, entry) = entries.find(|(_, e)| e.number == number)?;
        let event = match (what, text(&entry.object, "state")) {
            ("hold", "paused") => "resume",
            ("hold", _) => "pause",
            ("cancel", "done" | "failed") => "close",
            ("cancel", _) => {
                entry.is_cancelled = true;
                "cancel"
            }
            ("show", _) => "activate",
            _ => return None,
        };
        Some((id.clone(), event))
    }

    pub fn draw(
        &mut self,
        place: &str,
        tree: &ObjectTree,
        pictures: &mut Pictures,
        page: &mut Page,
    ) {
        let mut entries: Vec<&Entry> = self.entries.values().collect();
        entries.sort_by_key(|e| std::cmp::Reverse(e.number));
        let mut parts: Vec<Part> = entries.iter().map(|e| card(e, tree, pictures)).collect();
        if parts.is_empty() {
            parts.push(Part::new("view", "tasks-empty", |id, page| {
                let class = "w-full flex-col items-center gap-1 py-10 shrink-0";
                page.view(id, class, |page| {
                    let class = "text-sm font-medium text-fg";
                    page.text("tasks-empty-title", "No Tasks", class);
                    let note =
                        "Downloads, copies and other long tasks appear here while they’re running.";
                    page.text(
                        "tasks-empty-note",
                        note,
                        "text-xs text-fg-muted text-center",
                    );
                });
            }));
        }
        if !self.past.is_empty() {
            parts.push(Part::new("view", "past-head", |id, page| {
                let class = "w-full flex-row items-center justify-between pt-3 shrink-0";
                page.view(id, class, |page| {
                    page.text("past-title", "Recent", "text-sm font-semibold text-fg");
                    let props = [
                        val("label", "Clear"),
                        val("size", "sm"),
                        val("variant", "ghost"),
                    ];
                    page.put("button", "do-clear", &props);
                });
            }));
            let past = &self.past;
            parts.push(Part::new("view", "past", |id, page| {
                let class = "w-full flex-col shrink-0 rounded-card border border-line-faint \
                             bg-raised overflow-clip";
                page.view(id, class, |page| {
                    for (i, one) in past.iter().enumerate() {
                        draw_past(one, i > 0, page);
                    }
                });
            }));
        }
        self.cards.update(place, parts, page);
    }
}

/// How fast it is only says something if it counts something.
fn has_graph(task: &Object) -> bool {
    !text(task, "unit").is_empty() && number(task, "done").is_some() && !is_over(task)
}

fn draw_past(past: &Past, has_line: bool, page: &mut Page) {
    let id = format!("past-{}", past.number);
    let line = if has_line {
        "border-t border-line-faint"
    } else {
        ""
    };
    let class = format!("w-full flex-row items-center gap-3 px-4 py-2 shrink-0 {line}");
    page.view(&id, class.trim_end(), |page| {
        let icon = [
            val("name", &*past.icon),
            val("size", "20"),
            val("class", "shrink-0"),
        ];
        page.put("icon", &format!("{id}-icon"), &icon);
        page.view(&format!("{id}-column"), "flex-1 min-w-0 flex-col", |page| {
            let class = "text-sm text-fg truncate w-full";
            page.text(&format!("{id}-title"), &past.title, class);
            if !past.status.is_empty() {
                let class = "text-xs text-fg-muted break-words w-full";
                page.text(&format!("{id}-status"), &past.status, class);
            }
        });
        if past.app != past.title {
            let class = "text-xs text-fg-muted whitespace-nowrap hidden @md:flex";
            page.text(&format!("{id}-app"), &past.app, class);
        }
        let color = if past.end == "Failed" {
            "text-danger"
        } else {
            "text-fg-muted"
        };
        let end = format!("{} at {}", past.end, past.time);
        let class = format!("text-xs whitespace-nowrap {color}");
        page.text(&format!("{id}-end"), &end, &class);
    });
}

fn card(entry: &Entry, tree: &ObjectTree, pictures: &mut Pictures) -> Part {
    let task = &entry.object;
    let app = app_of(task, tree);
    let number = entry.number;
    let size = entry.size.filter(|_| has_graph(task));
    let graph = Graph {
        lines: vec![&entry.rates],
        top: scale_for(entry.rates.most(), 1e-3),
    };
    let png = size.and_then(|size| plot::one(size, &graph, COLOR, false));
    let picture = png.map(|png| pictures.put(&format!("rate-{number}"), png));
    Part::new("view", format!("task-{number}"), |id, page| {
        let class = "w-full flex-row items-start gap-3 p-4 shrink-0 rounded-card border \
                     border-line-faint bg-raised";
        page.view(id, class, |page| {
            let icon = [
                val("name", icon_of(task, app)),
                val("size", "32"),
                val("class", "shrink-0"),
            ];
            page.put("icon", &format!("{id}-icon"), &icon);
            page.view(
                &format!("{id}-column"),
                "flex-1 min-w-0 flex-col gap-1.5",
                |page| {
                    draw_head(entry, app, page);
                    let mut bar = vec![val("class", "w-full")];
                    match text(task, "state") {
                        "failed" => bar.push(val("state", "error")),
                        "paused" | "waiting" => bar.push(val("state", "paused")),
                        _ => {}
                    }
                    let known = share(task);
                    let known = known.or_else(|| (text(task, "state") == "failed").then_some(1.0));
                    bar.extend(known.map(|s| val("value", format!("{s:.4}"))));
                    page.put("progress-bar", &format!("{id}-bar"), &bar);
                    let color = match text(task, "state") {
                        "failed" => "text-danger",
                        _ => "text-fg-muted",
                    };
                    let status = status_of(task);
                    if !status.is_empty() {
                        let class = format!("text-xs break-words w-full {color}");
                        page.text(&format!("{id}-status"), &status, &class);
                    }
                    let details = match text(task, "state") {
                        "failed" => "Failed".to_owned(),
                        "done" => "Done".to_owned(),
                        _ => describe(task, &entry.pace),
                    };
                    if !details.is_empty() {
                        page.text(&format!("{id}-details"), &details, "text-xs text-fg-muted");
                    }
                    if has_graph(task) {
                        draw_graph(entry, picture, page);
                    }
                },
            );
        });
    })
}

/// What it is, of which app, and what one can do with it
fn draw_head(entry: &Entry, app: Option<&Object>, page: &mut Page) {
    let task = &entry.object;
    let number = entry.number;
    let id = format!("task-{number}");
    let button = |page: &mut Page, name: &str, label: &str, more: &[Prop]| {
        let mut props = vec![val("label", label), val("size", "sm")];
        props.extend_from_slice(more);
        page.put("button", &format!("{name}-{number}"), &props);
    };
    page.view(
        &format!("{id}-head"),
        "w-full flex-row items-center gap-2",
        |page| {
            page.view(&format!("{id}-names"), "flex-1 min-w-0 flex-col", |page| {
                let title = title_of(task, app);
                let class = "text-sm font-semibold text-fg truncate w-full";
                page.text(&format!("{id}-title"), &title, class);
                let app = app_name(task, app);
                if !app.is_empty() && app != title {
                    let class = "text-xs text-fg-muted truncate w-full";
                    page.text(&format!("{id}-app"), &app, class);
                }
            });
            let can = |what| text(task, "can").split_whitespace().any(|c| c == what);
            if is(task, "default") {
                button(page, "show", "Show", &[]);
            }
            if can("pause") && !is_over(task) {
                let is_paused = text(task, "state") == "paused";
                button(
                    page,
                    "hold",
                    if is_paused { "Resume" } else { "Pause" },
                    &[],
                );
            }
            if is_over(task) {
                button(page, "cancel", "Close", &[]);
            } else if can("cancel") {
                // It takes a moment until it has ended.
                let more = entry.is_cancelled.then(|| flag("disabled"));
                button(page, "cancel", "Cancel", more.as_slice());
            }
        },
    );
}

fn draw_graph(entry: &Entry, picture: Option<Prop>, page: &mut Page) {
    let id = format!("task-{}-graph", entry.number);
    page.view(&id, "w-full flex-row gap-2 h-12 pt-1", |page| {
        let class = "flex-1 min-w-0 h-full rounded-sm border border-line overflow-clip";
        let mut props = vec![val("class", class), val("events", "resize")];
        props.extend(picture);
        page.put("view", &format!("rate-{}", entry.number), &props);
        let class = "w-20 shrink-0 h-full flex-col justify-between";
        page.view(&format!("{id}-scale"), class, |page| {
            let scale = scale_for(entry.rates.most(), 1e-3);
            let unit = text(&entry.object, "unit");
            let faint = "text-xs text-fg-faint whitespace-nowrap";
            page.text(&format!("{id}-top"), &show_rate(scale, unit), faint);
            page.text(&format!("{id}-bottom"), "0", faint);
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn task(props: &str) -> Object {
        let mut tree = ObjectTree::new();
        let commands = parse(&format!("+task a:t {props}")).unwrap();
        tree.apply(&commands, str::to_owned, |_, _| ());
        tree.get(&"a:t".to_owned()).unwrap().clone()
    }

    #[test]
    fn how_far_and_how_long() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut pace = Pace::default();
        pace.learn(&task("done=0 total=100000000 unit=bytes"), at(0));
        let now = task("done=40000000 total=100000000 unit=bytes");
        pace.learn(&now, at(4));
        assert_eq!(
            describe(&now, &pace),
            "40.0 of 100 MB · 40% · 10.0 MB/s · 10 seconds remaining"
        );
        let paused = task("done=40000000 total=100000000 unit=bytes state=paused");
        assert_eq!(describe(&paused, &pace), "40.0 of 100 MB · 40% · Paused");
        let files = task("done=3 total=8 unit=files eta=90");
        assert!(describe(&files, &Pace::default()).starts_with("3 of 8 files · 37% · 2 minutes"));
        assert_eq!(describe(&task("progress=12.5"), &Pace::default()), "12%");
        assert_eq!(describe(&task(""), &Pace::default()), "");
        // It starts again.
        pace.learn(&task("done=5 total=100000000 unit=bytes"), at(5));
        assert_eq!(pace.rate, None);
    }

    #[test]
    fn what_became_of_them() {
        let mut tree = ObjectTree::new();
        let mut tasks = Tasks::default();
        let now = Instant::now();
        for (id, props) in [
            ("a:1", "title=One state=failed status=Full"),
            ("a:2", "title=Two progress=100"),
            ("a:3", "title=Three progress=10"),
            ("a:4", "progress=10 app-id=org.x"),
        ] {
            let commands = parse(&format!("+task {id} {props}")).unwrap();
            tree.apply(&commands, str::to_owned, |_, _| ());
            tasks.learn(tree.get(&id.to_owned()).unwrap(), now);
        }
        assert_eq!(tasks.press("cancel-1"), Some(("a:1".into(), "close")));
        assert_eq!(tasks.press("cancel-3"), Some(("a:3".into(), "cancel")));
        assert_eq!(tasks.press("hold-4"), Some(("a:4".into(), "pause")));
        assert_eq!(tasks.press("hold-9"), None);
        tasks.forget(&ObjectTree::new(), "12:00");
        assert!(tasks.is_empty());
        let past: Vec<_> = tasks.past.iter().map(|p| (&*p.title, p.end)).collect();
        let all = [
            ("org.x", "Ended"),
            ("Three", "Cancelled"),
            ("Two", "Done"),
            ("One", "Failed"),
        ];
        assert_eq!(past, all);
        assert_eq!(tasks.past[3].status, "Full");
    }
}
