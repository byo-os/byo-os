//! What the panel looks like.
//!
//! Everything is in a few places that are always there. Each has parts that are replaced one
//! by one if they change, so that others don't lose the pointer.

use std::fmt::Write;

use crate::{
    Object, Panel, calendar, controls, is, live, menus, system, tasks, text, tray, weather,
};
use byo_kit::tr;

/// Of the bar, in pixels.
pub const HEIGHT: u32 = 32;

/// The bar with its places. It is made again if it gets into the taskbar, or out of it.
pub const BAR: &str = "
+view bar order=550000 events=\"pointerdown, pointerenter, pointerleave, resize\"
  class=\"absolute left-0 top-0 w-full h-[32px] dir-auto flex flex-row items-center px-2 skin-menu-bar-content\" {
  +view back-place class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
  +view left class=\"flex flex-row items-center flex-1 basis-0 min-w-0 overflow-hidden\" {
    +view menus events=resize class=\"flex flex-row items-center flex-none\"
  }
  +view right class=\"flex flex-row items-center justify-end flex-none gap-1\"
  +view clock-place class=hidden
  +view live-place class=\"absolute left-0 top-0 w-0 h-0\"
}
";

/// The other places: for notifications, what closes their list, and so on
pub const FRAME: &str = "
+view under order=549000 class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
+view notes order=549500
  class=\"absolute top-[40px] end-[8px] w-[360px] dir-auto flex flex-col gap-2 pointer-events-none\"
+view rest order=549600 class=hidden
+view hints order=560000 class=\"absolute left-0 bottom-[112px] w-full dir-auto flex flex-row
  justify-center pointer-events-none\"
";

/// How many notifications there is room for.
const MOST: usize = 6;

/// A part and its commands.
#[derive(Debug, Clone, PartialEq)]
pub struct Part {
    pub id: String,
    pub commands: String,
    /// It always has the same things in it, so it can be changed where it is.
    pub keeps: bool,
}

impl Part {
    pub fn new(id: impl Into<String>, commands: String) -> Self {
        Self {
            id: id.into(),
            commands,
            keeps: false,
        }
    }
}

pub struct Look {
    bar: &'static str,
    pub card: &'static str,
    pub text: &'static str,
    pub faint: &'static str,
    pub button: &'static str,
    /// What is open in the bar
    pub open: &'static str,
    pub line: &'static str,
}

/// The colors are those of whatever appearance there is.
pub const LOOK: Look = Look {
    bar: "skin-menu-bar",
    card: "skin-card",
    text: "text-fg",
    faint: "text-fg-muted",
    button: "bg-control inside-fg-normal",
    open: "skin-menu-bar-item-active",
    line: "bg-line",
};

pub fn quote(value: &str) -> String {
    let mut quoted = Vec::new();
    byo::emitter::write_value(&mut quoted, value).expect("memory can be written to");
    String::from_utf8(quoted).expect("it is made from a string")
}

/// Places with their parts. Some of them are in parts of those before them.
pub type Places = Vec<(String, Vec<Part>)>;

/// How to get from the old parts of all places to the new ones. A part can go to another place.
pub fn difference(old: &Places, new: &Places) -> String {
    let mut out = String::new();
    let stays = |p: &Part| {
        let now = new.iter().flat_map(|(_, parts)| parts);
        let mut now = now.filter(|n| n.id == p.id);
        now.any(|n| n.commands == p.commands || n.keeps && p.keeps)
    };
    // Those that are in others go before them.
    let all = old.iter().rev().flat_map(|(_, parts)| parts);
    for part in all.filter(|p| !stays(p)) {
        let _ = writeln!(out, "-view {}", part.id);
    }
    for (place, parts) in new {
        let old = old.iter().find(|(p, _)| p == place);
        let old = old.map(|(_, parts)| parts.as_slice()).unwrap_or_default();
        if old == parts || parts.is_empty() {
            continue;
        }
        let mut changes = String::new();
        for part in parts {
            // All are mentioned, for the order.
            if old.contains(part) {
                let _ = writeln!(changes, "@view {}", part.id);
            } else {
                let _ = writeln!(changes, "{}", part.commands);
            }
        }
        let _ = writeln!(out, "@view {place} {{ {changes} }}");
    }
    out
}

/// A card that says that there is nothing in it
fn empty_card(id: &str, words: &str, look: &Look) -> Part {
    let commands = format!(
        "+view {id} class=\"p-3 pointer-events-auto {}\" {{
            +text {id}-t content={} class=\"text-sm {}\" }}",
        look.card,
        quote(words),
        look.faint
    );
    Part::new(id, commands)
}

/// A green dot while a camera is on. Nobody can hide it.
fn filmed<W: std::io::Write>(panel: &Panel<W>) -> Option<Part> {
    let uses = panel.all("camera-use");
    let camera = text(uses.last()?, "camera");
    let title = match camera {
        "" => tr!("A camera is in use").to_owned(),
        name => tr!("“{name}” is in use", name),
    };
    Some(Part {
        keeps: false,
        id: "films".into(),
        commands: format!(
            "+view films title={} class=\"flex items-center justify-center flex-none w-6 h-6\" {{
                +view films-dot class=\"w-2 h-2 rounded-full rounded-always bg-green-500 pointer-events-none\" }}",
            quote(&title)
        ),
    })
}

pub fn all<W: std::io::Write>(panel: &Panel<W>, entries: &[tray::Entry], look: &Look) -> Places {
    let number = |o: &Object| panel.numbers.get(&o.id).copied().unwrap_or_default();
    let shows = |what: &str| panel.open.as_ref().is_some_and(|(id, _)| id == what);
    let titles = panel.titles();
    let titles: Vec<_> = match panel.has_menus_button() && !titles.is_empty() {
        true => vec![menus::button(shows(menus::ID), look)],
        false => (titles.iter())
            .map(|t| title(t, number(t.object), shows(&t.id), look))
            .collect(),
    };
    let logo = logo(panel, shows(system::ID), look);
    let menus = match panel.tray.area {
        // They are in the menu with all apps, and in the windows.
        Some(_) => Vec::new(),
        None => std::iter::once(logo).chain(titles).collect(),
    };

    let tasks = panel.all("task");
    let notifications = panel.all("notification");
    let clock = Part {
        // Its size is only known again if it stays.
        keeps: true,
        id: "time".into(),
        commands: format!(
            "+view time events=\"click, pointerdown, resize\" class=\"flex items-center flex-none h-6 px-2 \
                    skin-menu-bar-item {}\" {{
                +text clock content={} class=\"text-sm {}\" }}",
            if panel.calendar.is_open {
                look.open
            } else {
                ""
            },
            quote(&panel.time),
            look.text
        ),
    };

    let is_task_shown = |o: &&&Object| panel.are_tasks_open || panel.popups.contains_key(&o.id);
    let shown_tasks = tasks.iter().rev().filter(is_task_shown).take(MOST);
    let nothing = tasks::Pace::default();
    let rows = shown_tasks.enumerate().map(|(i, o)| {
        let pace = panel.paces.get(&o.id).unwrap_or(&nothing);
        let apps = panel.tree.objects_of_type("application");
        let app = byo_kit::apps::find(apps, o);
        tasks::row(o, app, number(o), pace, i == 0, look)
    });
    let more = panel.are_tasks_open.then(tasks::more);
    let none = (panel.are_tasks_open && tasks.is_empty()).then(|| tasks::none(look));
    let rows: Vec<_> = rows.chain(none).chain(more).collect();
    let list = tasks::list(!rows.is_empty(), look);

    let is_shown = |o: &Object| panel.is_list_open || panel.popups.contains_key(&o.id);
    let shown = notifications.iter().rev().filter(|o| is_shown(o));
    let notes = shown.take(MOST).map(|o| {
        let actions = o.children.iter().filter_map(|c| panel.tree.get(c));
        let actions: Vec<_> = actions.map(|a| (number(a), text(a, "label"))).collect();
        notification(o, number(o), &actions, look)
    });
    let is_empty = panel.is_list_open && notifications.is_empty();
    let empty = is_empty.then(|| empty_card("notes-none", tr!("No notifications"), look));
    let is_silent = panel.tray.is_media_open;
    let silence = is_silent.then(|| empty_card("media-none", tr!("Not playing"), look));

    let is_open = panel.has_card();
    let behind = Part {
        keeps: false,
        id: "behind".into(),
        commands: "+view behind events=pointerdown
            class=\"absolute left-0 top-0 w-full h-full pointer-events-auto\""
            .into(),
    };
    let back = Part {
        keeps: false,
        id: "back".into(),
        commands: format!(
            "+view back class=\"absolute left-0 top-0 w-full h-full pointer-events-none {}\"",
            look.bar
        ),
    };
    let card = panel
        .controls
        .is_open
        .then(|| controls::card(&panel.controls, &panel.tree, look));
    let calendar = &panel.calendar;
    let month = calendar
        .is_open
        .then(|| calendar::card(calendar, &panel.tree, look));
    let forecast = &panel.forecast;
    let forecast = forecast
        .is_open
        .then(|| weather::card(forecast, &panel.tree, look));
    let hint = controls::hint(&panel.controls, &panel.tree, look);
    let notes = card
        .into_iter()
        .chain(month)
        .chain(forecast)
        .chain(silence)
        .chain([list])
        .chain(empty)
        .chain(notes);
    let around = panel
        .bar_cutout()
        .and_then(|c| live::around(&live::active(panel), c));
    let places = [
        ("back-place", vec![back]),
        ("under", is_open.then_some(behind).into_iter().collect()),
        ("menus", menus),
        ("notes", notes.collect()),
        (tasks::LIST, rows),
        ("hints", hint.into_iter().collect()),
        (live::PLACE, around.into_iter().collect()),
    ];
    let places = places.map(|(place, parts)| (place.to_owned(), parts));
    let mut tray = tray::places(&panel.tray, entries, look, clock);
    let right = tray.iter_mut().find(|(place, _)| place == "right");
    if let (Some((_, right)), Some(filmed)) = (right, filmed(panel)) {
        let at = right.iter().position(|p| p.id == "time");
        right.insert(at.unwrap_or(right.len()), filmed);
    }
    places.into_iter().chain(tray).collect()
}

/// In its colors, and in the color of text in the dark and in the light. They have the numbers
/// 1 to 3.
pub const LOGOS: [&str; 3] = [
    include_str!("logo.b64"),
    include_str!("logo-dark.b64"),
    include_str!("logo-light.b64"),
];

impl<W: std::io::Write> Panel<W> {
    /// Something that the bar has opened is below it.
    pub fn has_card(&self) -> bool {
        self.is_list_open
            || self.are_tasks_open
            || self.controls.is_open
            || self.calendar.is_open
            || self.forecast.is_open
            || self.tray.is_open
            || self.tray.is_media_open
    }

    /// The number of the image, and its size
    pub fn logo(&self) -> (u32, &'static str) {
        // The bar can have another color in a theme.
        let is_light = match self.look().map(|l| text(l, "panel-logo")) {
            Some("light") => true,
            Some("dark") => false,
            _ => self.is_dark(),
        };
        match (self.is_colorful, is_light) {
            (true, _) => (1, "w-[38px] h-[16px] rounded-[3px]"),
            (_, true) => (2, "w-[33px] h-[13px]"),
            (_, false) => (3, "w-[33px] h-[13px]"),
        }
    }
}

/// For the menu of the system
fn logo<W: std::io::Write>(panel: &Panel<W>, is_open: bool, look: &Look) -> Part {
    let (image, class) = panel.logo();
    let id = format!("title-{}", system::NUMBER);
    let back = if is_open { look.open } else { "" };
    let commands = format!(
        "+view {id} events=pointerdown
            class=\"flex items-center justify-center flex-none h-6 px-2 skin-menu-bar-item {back}\" {{
            +view {id}-i background-image=\"$img({image})\" class=\"{class}\" }}"
    );
    Part::new(id, commands)
}

/// One of the menu bar. That of the app stands out.
fn title(title: &byo_kit::bar::Title, number: u32, is_open: bool, look: &Look) -> Part {
    let id = format!("title-{number}");
    let back = if is_open { look.open } else { "" };
    let weight = if title.is_app { "font-semibold" } else { "" };
    let commands = format!(
        "+view {id} events=pointerdown
            class=\"flex items-center flex-none h-6 px-2 skin-menu-bar-item {back}\" {{
            +text {id}-t content={} class=\"text-sm whitespace-nowrap {weight} skin-menu-bar-label\" }}",
        quote(title.label)
    );
    Part::new(id, commands)
}

/// A button with a single character.
fn symbol(id: &str, content: &str, look: &Look) -> String {
    format!(
        "+view {id} events=click class=\"flex items-center justify-center h-6 px-1 rounded\" {{
            +text {id}-t content={content} class=\"text-sm {}\" }}",
        look.text
    )
}

/// The same in both, as one sees which it is. A moon or a sun could be the weather, which is next to it.
pub fn scheme(look: &Look) -> Part {
    Part {
        keeps: false,
        id: "scheme".into(),
        commands: symbol("scheme", "◐", look),
    }
}

pub fn bell(count: usize, look: &Look) -> Part {
    Part {
        keeps: false,
        id: "bell".into(),
        commands: format!(
            "+view bell events=click class=\"flex items-center h-6 px-2 rounded-full {}\" {{
                +text bell-t content={count} class=\"text-xs {}\" }}",
            look.button, look.text
        ),
    }
}

pub fn player(object: &Object, number: u32, look: &Look) -> Part {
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
    let mut named = match text(object, "artist") {
        "" => title.to_owned(),
        artist => format!("{artist} – {title}"),
    };
    let device = text(object, "from-device");
    if !device.is_empty() {
        let _ = write!(named, " — {device}");
    }
    let _ = writeln!(
        inside,
        "+view raise-{number} events=click class=\"overflow-hidden max-w-[320px]\" {{
            +text title-{number} content={} class=\"text-sm whitespace-nowrap {}\" }}",
        quote(&named),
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
    Part::new(id, commands)
}

/// The picture of a tray icon, or the first letter of what it is called
pub fn tray_picture(object: &Object, number: u32, faint: &str, look: &Look) -> String {
    match text(object, "icon") {
        "" => {
            let names = ["title", "app-id"].map(|n| text(object, n));
            let first = names.iter().find_map(|n| n.chars().next()).unwrap_or('?');
            let first = quote(&first.to_uppercase().to_string());
            format!(
                "+text letter-{number} content={first} class=\"text-sm {faint} {}\"",
                look.text
            )
        }
        icon => any_icon(&format!("icon-{number}"), icon, 20, faint),
    }
}

/// An icon that others say. One with a name looks as people want icons to look, and others are pictures.
pub fn any_icon(id: &str, icon: &str, size: u32, class: &str) -> String {
    match icon.is_empty() || icon.starts_with('$') {
        false => format!(
            "+icon {id} name={} size={size} class=\"{class}\"",
            quote(icon)
        ),
        true => format!(
            "+view {id} background-image={} class=\"w-[{size}px] h-[{size}px] {class}\"",
            quote(icon)
        ),
    }
}

/// `is_faint` is for one that has nothing to say now.
pub fn tray_item(object: &Object, number: u32, is_open: bool, is_faint: bool, look: &Look) -> Part {
    let id = format!("tray-{number}");
    let faint = if is_faint { "opacity-50" } else { "" };
    let (icon, width) = match is(object, "ui") {
        // `byo-widgets` draws it.
        true => {
            let class = format!("flex flex-row items-center pointer-events-none {faint}");
            let view = live::view(&format!("ui-{number}"), object, "ui", &class);
            (view, "min-w-7 max-w-[160px] px-1.5 overflow-clip")
        }
        false => (tray_picture(object, number, faint, look), "w-7"),
    };
    let back = match text(object, "status") {
        "attention" => "bg-red-500",
        _ if is_open => look.open,
        _ => "",
    };
    let commands = format!(
        "+view {id} events=\"click, pointerdown, scroll\"
            class=\"relative flex items-center justify-center {width} h-7 skin-menu-bar-item {back}\"
            {{ {icon} }}"
    );
    Part::new(id, commands)
}

pub fn notification(object: &Object, number: u32, actions: &[(u32, &str)], look: &Look) -> Part {
    let id = format!("note-{number}");
    let mut inside = String::new();
    // What it is about says more than which program it is from.
    let picture = ["image", "icon"].map(|n| text(object, n));
    if let Some(picture) = picture.iter().find(|p| !p.is_empty()) {
        let picture = any_icon(
            &format!("picture-{number}"),
            picture,
            40,
            "rounded flex-none",
        );
        let _ = writeln!(inside, "{picture}");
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
    let app = match text(object, "from-device") {
        "" => text(object, "app").to_owned(),
        device => format!("{} — {device}", text(object, "app")),
    };
    line("app", &app, &format!("text-xs {}", look.faint));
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
    column += &live::in_notification(object, number);
    if let Ok(progress) = text(object, "progress").parse::<f32>() {
        let _ = writeln!(
            column,
            "+view progress-{number} class=\"h-1 mt-1 rounded overflow-hidden {}\" {{
                +view done-{number} class=\"h-1 bg-accent\" width=\"{}%\" }}",
            look.line,
            progress.clamp(0.0, 100.0)
        );
    }
    if !actions.is_empty() {
        let mut buttons = String::new();
        for (number, label) in actions {
            let _ = writeln!(
                buttons,
                "+view action-{number} events=click class=\"px-3 py-1 skin-card-button\" {{
                    +text action-{number}-t content={} class=\"text-sm skin-card-button-label\" }}",
                quote(label)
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
            class=\"flex flex-row items-start gap-3 p-3
                    pointer-events-auto {} {border}\"
            {{ {inside} }}",
        look.card
    );
    Part::new(id, commands)
}
