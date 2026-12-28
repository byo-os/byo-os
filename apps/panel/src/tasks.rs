//! What takes long, of all programs: how far each `task` is, how long it still takes, and
//! buttons to pause and end it.

use std::fmt::Write;
use std::time::{Duration, Instant};

use byo_kit::formats;
use byo_kit::objects::{is, share, text};

use crate::Object;
use crate::draw::{Look, Part, quote};

/// Rates over less than this are only noise.
const STEP: Duration = Duration::from_millis(500);

/// Before this, nobody knows how long it takes.
const SOON: Duration = Duration::from_secs(2);

/// How much the last seconds count
const SMOOTH: f64 = 6.0;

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

fn done(task: &Object) -> f64 {
    text(task, "done").parse().unwrap_or(0.0)
}

pub fn runs(task: &Object) -> bool {
    !matches!(
        text(task, "state"),
        "paused" | "waiting" | "failed" | "done"
    )
}

impl Pace {
    /// It is this far now.
    pub fn learn(&mut self, task: &Object, now: Instant) {
        self.now = Some(now);
        let new = (now, share(task).unwrap_or(0.0), done(task));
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
        if let Ok(seconds) = text(task, "eta").parse::<f64>() {
            return Some(seconds);
        }
        let known = self.now? - self.started? >= SOON;
        let rate = self.rate?.0;
        (known && rate > 1e-7).then_some((1.0 - share(task)?) / rate)
    }
}

/// The line below the bar
fn details(task: &Object, pace: &Pace) -> String {
    match text(task, "state") {
        "done" => return "Done".to_owned(),
        "failed" => return String::new(),
        _ => {}
    }
    let mut parts = Vec::new();
    let is_size = text(task, "unit") == "bytes";
    let known = |name| text(task, name).parse::<f64>().ok();
    let show = |count: f64| match is_size {
        true => formats::bytes(count as u64),
        false => count.to_string(),
    };
    match (known("done"), known("total").filter(|t| *t > 0.0)) {
        (Some(done), Some(total)) if is_size => {
            parts.push(formats::part(done as u64, total as u64));
        }
        (Some(done), Some(total)) => {
            let unit = match text(task, "unit") {
                "" => String::new(),
                unit => format!(" {unit}"),
            };
            parts.push(format!("{done} of {total}{unit}"));
        }
        (Some(done), None) => parts.push(show(done)),
        _ => parts.extend(share(task).map(|s| format!("{:.0}%", (s * 100.0).floor()))),
    }
    match text(task, "state") {
        "paused" => parts.push("paused".to_owned()),
        "waiting" => parts.push("waiting".to_owned()),
        _ => {
            if let Some((_, rate)) = pace.rate.filter(|(_, r)| is_size && *r >= 1.0) {
                parts.push(format!("{}/s", formats::bytes(rate as u64)));
            }
            parts.extend(pace.left(task).and_then(formats::left));
        }
    }
    parts.join(" · ")
}

/// How far everything together is: the one that is the furthest from being done.
fn all_together(tasks: &[&Object]) -> f64 {
    let shares = tasks.iter().filter(|t| runs(t)).filter_map(|t| share(t));
    shares.min_by(f64::total_cmp).unwrap_or(0.0)
}

/// The one in the bar that shows and hides them
pub fn button(tasks: &[&Object], is_open: bool, look: &Look) -> Part {
    let has_failed = tasks.iter().any(|t| text(t, "state") == "failed");
    let is_known = tasks.iter().any(|t| share(t).is_some());
    let color = match has_failed {
        true => "bg-red-500",
        false => "bg-accent",
    };
    let width = match is_known || has_failed {
        true if has_failed => 100.0,
        true if !tasks.iter().any(|t| runs(t)) => 100.0,
        true => (all_together(tasks) * 100.0).round(),
        false => 30.0,
    };
    let back = if is_open { look.open } else { "" };
    Part {
        id: "tasks".into(),
        commands: format!(
            "+view tasks events=click class=\"flex items-center h-6 px-2 skin-menu-bar-item {back}\" {{
                +view tasks-line class=\"w-9 h-1.5 rounded-full overflow-hidden {}\" {{
                    +view tasks-done class=\"h-1.5 rounded-full {color}\" width=\"{width}%\" }} }}",
            look.line
        ),
        keeps: true,
    }
}

/// What all that are shown are in, one below the other. It is always there, so that they can come and go.
pub fn list(is_shown: bool, look: &Look) -> Part {
    let class = match is_shown {
        true => format!("flex flex-col w-full pointer-events-auto {}", look.card),
        false => "hidden".to_owned(),
    };
    Part {
        keeps: true,
        ..Part::new(LIST, format!("+view {LIST} class=\"{class}\""))
    }
}

pub const LIST: &str = "tasks-list";

/// Instead of them, if there are none
pub fn none(look: &Look) -> Part {
    let commands = format!(
        "+view tasks-none class=\"p-3\" {{
            +text tasks-none-t content=\"No tasks\" class=\"text-sm {}\" }}",
        look.faint
    );
    Part::new("tasks-none", commands)
}

/// Below all of them: the page of Task Manager that has more about them
pub fn more() -> Part {
    let commands = String::from(
        "+view tasks-more class=\"flex flex-row justify-end p-1.5 border-t border-line\" {
            +button tasks-app label=\"Open Task Manager\" size=sm variant=ghost events=press }",
    );
    Part {
        keeps: true,
        ..Part::new("tasks-more", commands)
    }
}

/// One of them. Everything in it is always there, so that it can change while someone is about
/// to press one of the buttons.
pub fn row(
    task: &Object,
    app: Option<&Object>,
    number: u32,
    pace: &Pace,
    is_first: bool,
    look: &Look,
) -> Part {
    let id = format!("task-{number}");
    let mut inside = String::new();
    let local = |id: &str| id.rsplit(':').next().unwrap_or(id).to_owned();
    let picture = app.map(|a| format!("app:{}", local(&a.id)));
    let icon = Some(text(task, "icon").to_owned()).filter(|i| !i.is_empty());
    let icons: Vec<String> = picture.into_iter().chain(icon).collect();
    let icons = icons.join(" ");
    let _ = writeln!(
        inside,
        "+icon {id}-icon name={} size=32 class=\"flex-none\"",
        quote(&icons)
    );
    let state = text(task, "state");
    let (known, color) = match state {
        "failed" => (share(task).or(Some(1.0)), "bg-red-500"),
        "paused" | "waiting" => (share(task), "bg-fg-muted"),
        _ => (share(task), "bg-accent"),
    };
    // Without a length, it is only there to say that something goes on.
    let (width, color) = match known {
        Some(share) => ((share * 100.0).round(), color.to_owned()),
        None => (100.0, format!("{color} opacity-40 animate-pulse")),
    };
    let line = |name: &str, content: &str, class: &str| {
        let shown = if content.is_empty() { "hidden" } else { "flex" };
        let content = quote(content);
        format!(
            "+view {id}-{name}-line class=\"{shown}\" {{
                +text {id}-{name} content={content} class=\"{class}\" }}\n"
        )
    };
    // Some only say which app they are of.
    let title = match (text(task, "title"), app) {
        ("", Some(app)) => text(app, "name"),
        ("", None) => text(task, "app-id"),
        (title, _) => title,
    };
    let mut column = line(
        "title",
        title,
        &format!("text-sm font-semibold {}", look.text),
    );
    column += &line(
        "status",
        text(task, "status"),
        &format!("text-xs {}", look.faint),
    );
    let _ = writeln!(
        column,
        "+view {id}-line class=\"h-1.5 my-1 rounded-full overflow-hidden {}\" {{
            +view {id}-done class=\"h-1.5 rounded-full {color}\" width=\"{width}%\" }}",
        look.line
    );
    column += &line(
        "details",
        &details(task, pace),
        &format!("text-xs {}", look.faint),
    );
    let _ = writeln!(
        inside,
        "+view {id}-column class=\"flex flex-col flex-1 min-w-0\" {{ {column} }}"
    );
    let can = |what| text(task, "can").split_whitespace().any(|c| c == what);
    let is_over = matches!(state, "done" | "failed");
    let is_paused = state == "paused";
    let hold = match is_paused {
        true => "sf:play.fill fd:media-playback-start",
        false => "sf:pause.fill fd:media-playback-pause",
    };
    let hold = format!("+icon hold-{number}-i name=\"{hold}\" size=14");
    let end = format!(
        "+text end-{number}-i content=✕ class=\"text-xs {}\"",
        look.text
    );
    let buttons = [
        ("hold", hold, can("pause") && !is_over),
        ("end", end, can("cancel") || is_over),
    ];
    for (name, content, is_there) in buttons {
        let shown = if is_there { "flex" } else { "hidden" };
        let _ = writeln!(
            inside,
            "+view {name}-{number} events=click
                class=\"{shown} items-center justify-center flex-none w-6 h-6 rounded-full {}\" {{
                {content} }}",
            look.button
        );
    }
    let events = match is(task, "default") {
        true => "events=click",
        false => "",
    };
    let line = if is_first { "" } else { "border-t border-line" };
    let commands = format!(
        "+view {id} {events}
            class=\"flex flex-row items-center gap-2 p-3 w-full {line}\" {{ {inside} }}"
    );
    Part {
        id,
        commands,
        keeps: true,
    }
}
