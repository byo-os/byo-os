//! What takes long, of all programs: how far each `task` is, how long it still takes, and
//! buttons to pause and end it.

use std::fmt::Write;
use std::time::{Duration, Instant};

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

/// As people say it. Nobody can know it exactly.
fn describe_time(seconds: f64) -> Option<String> {
    let several = |count: f64, what: &str| match count {
        1.0 => format!("1 {what} remaining"),
        count => format!("{count} {what}s remaining"),
    };
    Some(match seconds {
        s if !s.is_finite() || s > 60.0 * 86400.0 => return None,
        ..5.5 => "a few seconds remaining".to_owned(),
        ..55.0 => several((seconds / 5.0).ceil() * 5.0, "second"),
        ..3300.0 => several((seconds / 60.0).round().max(1.0), "minute"),
        ..86400.0 => {
            let minutes = (seconds / 300.0).round() * 5.0;
            match (minutes / 60.0).floor() {
                hours if minutes % 60.0 == 0.0 => several(hours, "hour"),
                hours => format!("{hours} h {} min remaining", minutes % 60.0),
            }
        }
        _ => several((seconds / 86400.0).round(), "day"),
    })
}

fn describe_size(bytes: f64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB"];
    let power = (bytes.max(1.0).log10() / 3.0) as usize;
    let power = power.min(units.len() - 1);
    let value = bytes / 1000f64.powi(power as i32);
    match value {
        value if power == 0 || value >= 100.0 => format!("{value:.0} {}", units[power]),
        value => format!("{value:.1} {}", units[power]),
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
        true => describe_size(count),
        false => count.to_string(),
    };
    match (known("done"), known("total").filter(|t| *t > 0.0)) {
        (Some(done), Some(total)) => {
            let unit = match (is_size, text(task, "unit")) {
                (true, _) | (_, "") => String::new(),
                (_, unit) => format!(" {unit}"),
            };
            // Only one unit, if it is the same
            let (done, total) = (show(done), show(total));
            let done = match (done.split_once(' '), total.split_once(' ')) {
                (Some((number, a)), Some((_, b))) if a == b => number.to_owned(),
                _ => done,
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
                parts.push(format!("{}/s", describe_size(rate)));
            }
            parts.extend(pace.left(task).and_then(describe_time));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let is = |seconds, text: &str| assert_eq!(describe_time(seconds).as_deref(), Some(text));
        is(2.0, "a few seconds remaining");
        is(31.0, "35 seconds remaining");
        is(57.0, "1 minute remaining");
        is(200.0, "3 minutes remaining");
        is(3600.0, "1 hour remaining");
        is(5000.0, "1 h 25 min remaining");
        is(2e5, "2 days remaining");
        assert_eq!(describe_time(f64::INFINITY), None);
        assert_eq!(describe_size(1234567.0), "1.2 MB");
    }
}
