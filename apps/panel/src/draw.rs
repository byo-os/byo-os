//! What the panel looks like.
//!
//! Everything is in a few places that are always there. Each has parts that are replaced one
//! by one if they change, so that others don't lose the pointer.

use std::fmt::Write;

use crate::{Object, Panel, is, text};

/// Of the bar, in pixels.
pub const HEIGHT: u32 = 32;

/// The places. Those for the bar are in it, notifications and what closes menus are not.
pub const FRAME: &str = "
+view bar order=550000 events=pointerdown
  class=\"absolute left-0 top-0 w-full h-[32px] flex flex-row items-center px-2\" {
  +view back-place class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
  +view left class=\"flex flex-row items-center flex-1 basis-0 gap-2 min-w-0\"
  +view middle class=\"flex flex-row items-center flex-none\"
  +view right class=\"flex flex-row items-center justify-end flex-1 basis-0 gap-1\"
}
+view under order=549000 class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
+view notes order=549500
  class=\"absolute top-[40px] right-[8px] w-[360px] flex flex-col gap-2 pointer-events-none\"
";

/// How many notifications there is room for.
const MOST: usize = 6;

/// A part and its commands.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: String,
    pub commands: String,
}

pub struct Look {
    bar: &'static str,
    card: &'static str,
    text: &'static str,
    faint: &'static str,
    button: &'static str,
    line: &'static str,
}

impl Look {
    pub fn new(is_dark: bool) -> Self {
        if is_dark {
            Self {
                bar: "bg-zinc-900",
                card: "bg-zinc-800 border border-zinc-700",
                text: "text-zinc-100",
                faint: "text-zinc-400",
                button: "bg-zinc-700",
                line: "bg-zinc-700",
            }
        } else {
            Self {
                bar: "bg-zinc-100",
                card: "bg-white border border-zinc-300",
                text: "text-zinc-900",
                faint: "text-zinc-500",
                button: "bg-zinc-200",
                line: "bg-zinc-300",
            }
        }
    }
}

pub fn quote(value: &str) -> String {
    let mut quoted = Vec::new();
    byo::emitter::write_value(&mut quoted, value).expect("memory can be written to");
    String::from_utf8(quoted).expect("it is made from a string")
}

/// How to get from the old parts of a place to the new ones.
pub fn difference(place: &str, old: &[Part], new: &[Part], out: &mut String) {
    if old == new {
        return;
    }
    let mut changes = String::new();
    for part in new {
        // All are mentioned, for the order.
        if old.contains(part) {
            let _ = writeln!(changes, "@view {}", part.id);
        } else {
            let _ = writeln!(changes, "{}", part.commands);
        }
    }
    for part in old.iter().filter(|p| !new.contains(p)) {
        let _ = writeln!(out, "-view {}", part.id);
    }
    if !changes.is_empty() {
        let _ = writeln!(out, "@view {place} {{ {changes} }}");
    }
}

pub fn all<W: std::io::Write>(panel: &Panel<W>, look: &Look) -> Vec<(&'static str, Vec<Part>)> {
    let number = |o: &Object| panel.numbers.get(&o.id).copied().unwrap_or_default();

    // What plays is more interesting than what doesn't.
    let players = panel.all("media-player");
    let playing = |o: &&&Object| text(o, "status") == "playing";
    let paused = |o: &&&Object| text(o, "status") == "paused";
    let last = players.iter().rfind(playing);
    let last = last.or_else(|| players.iter().rfind(paused));
    let left = last.map(|o| player(o, number(o), look));

    let mut right = Vec::new();
    for item in panel.all("tray-item") {
        if text(item, "status") != "passive" {
            let is_open = panel.menu.as_ref() == Some(&item.id);
            let menu = is_open.then(|| menu(panel, item, look)).flatten();
            right.push(tray_item(item, number(item), menu, look));
        }
    }
    let notifications = panel.all("notification");
    if !notifications.is_empty() {
        right.push(bell(notifications.len(), look));
    }
    right.push(scheme(panel.is_dark, look));

    let is_shown = |o: &Object| panel.is_list_open || panel.popups.contains_key(&o.id);
    let shown = notifications.iter().rev().filter(|o| is_shown(o));
    let notes = shown.take(MOST).map(|o| {
        let actions = o.children.iter().filter_map(|c| panel.tree.get(c));
        let actions: Vec<_> = actions.map(|a| (number(a), text(a, "label"))).collect();
        notification(o, number(o), &actions, look)
    });

    let is_open = panel.menu.is_some() || panel.is_list_open;
    let behind = Part {
        id: "behind".into(),
        commands: "+view behind events=pointerdown
            class=\"absolute left-0 top-0 w-full h-full pointer-events-auto\""
            .into(),
    };
    let back = Part {
        id: "back".into(),
        commands: format!(
            "+view back class=\"absolute left-0 top-0 w-full h-full pointer-events-none {}\"",
            look.bar
        ),
    };
    let time = Part {
        id: "time".into(),
        commands: format!(
            "+view time {{ +text clock content={} class=\"text-sm {}\" }}",
            quote(&panel.time),
            look.text
        ),
    };
    vec![
        ("back-place", vec![back]),
        ("under", is_open.then_some(behind).into_iter().collect()),
        ("left", left.into_iter().collect()),
        ("middle", vec![time]),
        ("right", right),
        ("notes", notes.collect()),
    ]
}

/// A button with a single character.
fn symbol(id: &str, content: &str, look: &Look) -> String {
    format!(
        "+view {id} events=click class=\"flex items-center justify-center h-6 px-1 rounded\" {{
            +text {id}-t content={content} class=\"text-sm {}\" }}",
        look.text
    )
}

fn scheme(is_dark: bool, look: &Look) -> Part {
    let content = if is_dark { "☾" } else { "☀" };
    Part {
        id: "scheme".into(),
        commands: symbol("scheme", content, look),
    }
}

fn bell(count: usize, look: &Look) -> Part {
    Part {
        id: "bell".into(),
        commands: format!(
            "+view bell events=click class=\"flex items-center h-6 px-2 rounded-full {}\" {{
                +text bell-t content={count} class=\"text-xs {}\" }}",
            look.button, look.text
        ),
    }
}

fn player(object: &Object, number: u32, look: &Look) -> Part {
    let can = |what| text(object, "can").split_whitespace().any(|c| c == what);
    let mut inside = String::new();
    if is(object, "image") {
        let _ = writeln!(
            inside,
            "+view art-{number} background-image={} class=\"w-6 h-6 rounded flex-none\"",
            quote(text(object, "image"))
        );
    }
    let title = match text(object, "title") {
        "" => text(object, "app"),
        title => title,
    };
    let _ = writeln!(
        inside,
        "+view raise-{number} events=click class=\"overflow-hidden max-w-[320px]\" {{
            +text title-{number} content={} class=\"text-sm whitespace-nowrap {}\" }}",
        quote(&match text(object, "artist") {
            "" => title.to_owned(),
            artist => format!("{artist} – {title}"),
        }),
        look.text
    );
    let is_playing = text(object, "status") == "playing";
    let buttons = [
        ("previous", "◄◄", can("previous")),
        ("play", "❚❚", is_playing && can("pause")),
        ("play", "►", !is_playing && can("play")),
        ("next", "►►", can("next")),
    ];
    for (name, content, is_there) in buttons {
        if is_there {
            let _ = writeln!(
                inside,
                "{}",
                symbol(&format!("{name}-{number}"), content, look)
            );
        }
    }
    let id = format!("player-{number}");
    let commands =
        format!("+view {id} class=\"flex flex-row items-center gap-1 min-w-0\" {{ {inside} }}");
    Part { id, commands }
}

fn tray_item(object: &Object, number: u32, menu: Option<String>, look: &Look) -> Part {
    let id = format!("tray-{number}");
    let icon = match text(object, "icon") {
        "" => {
            // The first letter of what it is called
            let names = ["title", "app-id"].map(|n| text(object, n));
            let first = names.iter().find_map(|n| n.chars().next()).unwrap_or('?');
            let first = quote(&first.to_uppercase().to_string());
            format!(
                "+text letter-{number} content={first} class=\"text-sm {}\"",
                look.text
            )
        }
        icon => format!(
            "+view icon-{number} background-image={} class=\"w-5 h-5\"",
            quote(icon)
        ),
    };
    let back = match text(object, "status") {
        "attention" => "bg-red-500",
        _ if menu.is_some() => look.button,
        _ => "",
    };
    let commands = format!(
        "+view {id} events=\"click, pointerdown, scroll\"
            class=\"relative flex items-center justify-center w-7 h-7 rounded {back}\"
            {{ {icon} {} }}",
        menu.unwrap_or_default()
    );
    Part { id, commands }
}

/// The menu of an item, once it is there.
fn menu<W: std::io::Write>(panel: &Panel<W>, item: &Object, look: &Look) -> Option<String> {
    let objects = item.children.iter().filter_map(|c| panel.tree.get(c));
    let menu = objects
        .into_iter()
        .find(|o| o.kind.as_type() == Some("menu"))?;
    let mut inside = String::new();
    items(panel, menu, 0, look, &mut inside);
    let number = panel.numbers.get(&menu.id)?;
    Some(format!(
        "+view menu-{number} events=\"click, pointerdown\"
            class=\"absolute top-[32px] right-0 min-w-[200px] flex flex-col p-1 rounded-lg
                    shadow-lg {}\"
            {{ {inside} }}",
        look.card
    ))
}

/// Those of submenus are below the one that they are in.
fn items<W: std::io::Write>(
    panel: &Panel<W>,
    menu: &Object,
    depth: usize,
    look: &Look,
    out: &mut String,
) {
    for item in menu.children.iter().filter_map(|c| panel.tree.get(c)) {
        let Some(number) = panel.numbers.get(&item.id) else {
            continue;
        };
        let kind = text(item, "type");
        if kind == "separator" {
            let class = look.line;
            let _ = writeln!(out, "+view line-{number} class=\"h-px my-1 {class}\"");
            continue;
        }
        let has_more = is(item, "submenu") || !item.children.is_empty();
        let is_open = panel.submenus.contains(&item.id);
        let mark = match (is(item, "checked"), kind) {
            (true, "radio") => "•",
            (true, _) => "✓",
            _ => "",
        };
        let more = match (has_more, is_open) {
            (true, true) => "−",
            (true, false) => "+",
            _ => text(item, "shortcut"),
        };
        let color = if is(item, "disabled") {
            look.faint
        } else {
            look.text
        };
        let _ = writeln!(
            out,
            "+view item-{number} events=click
                class=\"flex flex-row items-center gap-2 px-2 py-1 rounded\" {{
                +view mark-{number} class=\"flex-none w-[{}px]\" {{
                    +text mark-{number}-t content={} class=\"text-sm {color}\" }}
                +text label-{number} content={} class=\"text-sm whitespace-nowrap {color}\"
                +view space-{number} class=\"grow\"
                +text more-{number} content={} class=\"text-xs whitespace-nowrap {}\"
            }}",
            12 + 12 * depth,
            quote(mark),
            quote(text(item, "label")),
            quote(more),
            look.faint
        );
        if is_open {
            items(panel, item, depth + 1, look, out);
        }
    }
}

fn notification(object: &Object, number: u32, actions: &[(u32, &str)], look: &Look) -> Part {
    let id = format!("note-{number}");
    let mut inside = String::new();
    // What it is about says more than which program it is from.
    let picture = ["image", "icon"].map(|n| text(object, n));
    if let Some(picture) = picture.iter().find(|p| !p.is_empty()) {
        let _ = writeln!(
            inside,
            "+view picture-{number} background-image={} class=\"w-10 h-10 rounded flex-none\"",
            quote(picture)
        );
    }
    let mut column = String::new();
    let mut line = |name: &str, content: &str, class: &str| {
        if !content.is_empty() {
            let content = quote(content);
            let _ = writeln!(
                column,
                "+text {name}-{number} content={content} class=\"{class}\""
            );
        }
    };
    line(
        "app",
        text(object, "app"),
        &format!("text-xs {}", look.faint),
    );
    line(
        "summary",
        text(object, "summary"),
        &format!("text-sm font-semibold {}", look.text),
    );
    line(
        "body",
        text(object, "body"),
        &format!("text-sm {}", look.text),
    );
    if let Ok(progress) = text(object, "progress").parse::<f32>() {
        let _ = writeln!(
            column,
            "+view progress-{number} class=\"h-1 mt-1 rounded overflow-hidden {}\" {{
                +view done-{number} class=\"h-1 bg-blue-500\" width=\"{}%\" }}",
            look.line,
            progress.clamp(0.0, 100.0)
        );
    }
    if !actions.is_empty() {
        let mut buttons = String::new();
        for (number, label) in actions {
            let _ = writeln!(
                buttons,
                "+view action-{number} events=click class=\"px-3 py-1 rounded {}\" {{
                    +text action-{number}-t content={} class=\"text-sm {}\" }}",
                look.button,
                quote(label),
                look.text
            );
        }
        let _ = writeln!(
            column,
            "+view actions-{number} class=\"flex flex-row flex-wrap gap-2 mt-1\" {{ {buttons} }}"
        );
    }
    let _ = writeln!(
        inside,
        "+view column-{number} class=\"flex flex-col flex-1 min-w-0 gap-1\" {{ {column} }}
         {}",
        symbol(&format!("close-{number}"), "✕", look)
    );
    let border = match text(object, "urgency") {
        "critical" => "border-red-500",
        _ => "",
    };
    let commands = format!(
        "+view {id} events=\"click, pointerenter, pointerleave\"
            class=\"flex flex-row items-start gap-3 p-3 rounded-xl shadow-lg
                    pointer-events-auto {} {border}\"
            {{ {inside} }}",
        look.card
    );
    Part { id, commands }
}
