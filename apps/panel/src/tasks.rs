//! What takes long, of all programs: how far each `task` is, how long it still takes, and
//! buttons to pause and end it.

use std::fmt::Write;

use byo_kit::formats;
use byo_kit::objects::{is, share, text};
pub use byo_kit::pace::{Pace, runs};
use byo_kit::{tr, trc};

use crate::draw::{Look, Part, quote};
use crate::{Object, live};

/// The line below the bar
fn details(task: &Object, pace: &Pace) -> String {
    match text(task, "state") {
        "done" => return trc!("state", "Done").to_owned(),
        "failed" => return String::new(),
        _ => {}
    }
    let mut parts = Vec::new();
    let is_size = text(task, "unit") == "bytes";
    let known = |name| text(task, name).parse::<f64>().ok();
    let show = |count: f64| match is_size {
        true => formats::bytes(count as u64),
        false => formats::number(count, 2),
    };
    match (known("done"), known("total").filter(|t| *t > 0.0)) {
        (Some(done), Some(total)) if is_size => {
            parts.push(formats::part(done as u64, total as u64));
        }
        (Some(done), Some(total)) => {
            let (done, total) = (show(done), show(total));
            parts.push(match text(task, "unit") {
                "" => tr!("{done} of {total}", done, total),
                // Translators: {unit} is what is counted, such as “files”
                unit => tr!("{done} of {total} {unit}", done, total, unit),
            });
        }
        (Some(done), None) => parts.push(show(done)),
        _ => parts.extend(share(task).map(|s| formats::percent((s * 100.0).floor() / 100.0))),
    }
    match text(task, "state") {
        "paused" => parts.push(tr!("paused").to_owned()),
        // If it says what for, that is enough.
        "waiting" if !text(task, "status").is_empty() => {}
        // Translators: The state of a task, in a list such as “45 %, waiting”
        "waiting" => parts.push(tr!("waiting").to_owned()),
        _ => {
            if let Some(rate) = pace.rate().filter(|r| is_size && *r >= 1.0) {
                let size = formats::bytes(rate as u64);
                // Translators: How fast something goes: “3 MB/s”
                parts.push(tr!("{size}/s", size));
            }
            parts.extend(pace.left(task).and_then(formats::left));
        }
    }
    parts.join(" · ")
}

/// How far everything together is: the one that is the furthest from being done. Those that wait only count if nothing else goes on.
fn all_together(tasks: &[&Object]) -> f64 {
    let least = |all: &mut dyn Iterator<Item = &&Object>| {
        all.filter_map(|t| share(t)).min_by(f64::total_cmp)
    };
    let running = least(&mut tasks.iter().filter(|t| runs(t)));
    let rest = || least(&mut tasks.iter().filter(|t| text(t, "state") != "done"));
    running.or_else(rest).unwrap_or(1.0)
}

/// The one in the bar that shows and hides them
pub fn button(tasks: &[&Object], is_open: bool, look: &Look) -> Part {
    let has_failed = tasks.iter().any(|t| text(t, "state") == "failed");
    let is_known = tasks.iter().any(|t| share(t).is_some());
    let is_waiting = |t: &&Object| matches!(text(t, "state"), "paused" | "waiting");
    let color = match has_failed {
        true => "bg-red-500",
        false if !tasks.iter().any(|t| runs(t)) && tasks.iter().any(is_waiting) => "bg-fg-muted",
        false => "bg-accent",
    };
    let width = match is_known || has_failed {
        true if has_failed => 100.0,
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
            +text tasks-none-t content={} class=\"text-sm {}\" }}",
        quote(tr!("No tasks")),
        look.faint
    );
    Part::new("tasks-none", commands)
}

/// Below all of them: the page of Task Manager that has more about them
pub fn more() -> Part {
    let commands = format!(
        "+view tasks-more class=\"flex flex-row justify-end p-1.5 border-t border-line\" {{
            +button tasks-app label={} size=sm variant=ghost events=press }}",
        quote(tr!("Open Task Manager"))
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
    let has_ui = is(task, "ui");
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
    if has_ui {
        inside.clear();
    }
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
    if has_ui {
        return live::row(task, number, &inside, events, line);
    }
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
