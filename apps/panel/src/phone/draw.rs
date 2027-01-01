//! What the status bar and all that comes from it looks like.

use std::fmt::Write;
use std::time::Instant;

use byo_kit::motion::SOFT;
use byo_kit::{formats, tr, tr_now};

use super::{BANNER_WIDTH, ENDS, Kind, Page, Phone, SHEET_WIDTH};
use crate::controls::{self, device, first, network, radio, slider};
use crate::draw::{Look, Part, Places, notification, quote, tray_picture};
use crate::{Object, Panel, calendar, is, live, tasks, text};

/// The bar is in front of everything but the lock screen, also of windows in the full screen, and so is what comes from it.
/// Notifications that have just come are below the bar.
pub const FRAME: &str = "
+view phone-over order=655000 events=resize
  class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
+view phone-bar order=656000 events=\"pointerdown, resize\" touch-action=none class=hidden {
  +view phone-third class=\"absolute start-0 top-0 w-1/3 h-full pointer-events-none\"
  +view phone-left class=\"flex-1 basis-0 flex flex-row items-center pointer-events-none\"
  +view phone-gap class=\"shrink-0\"
  +view phone-right class=\"flex-1 basis-0 flex flex-row items-center justify-end pointer-events-none\"
}
@view notes order=654000 class=\"absolute left-0 top-0 w-full h-full pointer-events-none\"
@view hints order=657000
  class=\"absolute left-0 top-[56px] w-full dir-auto flex flex-row justify-center pointer-events-none\"
";

/// How many notifications there are at once
const BANNERS: usize = 3;
const LISTED: usize = 30;

/// The first number of our pictures, after the logos
const FIRST: usize = 10;

/// In white and in black
const SIGNS: [[&str; 2]; 4] = [
    [
        include_str!("wifi-white.b64"),
        include_str!("wifi-black.b64"),
    ],
    [
        include_str!("bluetooth-white.b64"),
        include_str!("bluetooth-black.b64"),
    ],
    [
        include_str!("microphone-white.b64"),
        include_str!("microphone-black.b64"),
    ],
    [
        include_str!("quiet-white.b64"),
        include_str!("quiet-black.b64"),
    ],
];

/// One of these, by its place there
#[derive(Clone, Copy)]
enum Sign {
    Wifi,
    Bluetooth,
    Microphone,
    Quiet,
}

/// All pictures with their numbers
pub fn signs() -> impl Iterator<Item = (usize, &'static str)> {
    let all = SIGNS.iter().flatten().enumerate();
    all.map(|(i, sign)| (FIRST + i, *sign))
}

/// A part that is changed where it is
fn kept(id: &str, commands: String) -> Part {
    Part {
        keeps: true,
        ..Part::new(id, commands)
    }
}

/// How things move that nobody holds: with a spring, and as fast as the finger was
fn moves(axis: &str, speed: Option<f64>) -> String {
    match speed {
        Some(speed) => format!("translate-{axis} {} velocity({speed:.3})", SOFT.name()),
        None => format!("translate-{axis} {}", SOFT.name()),
    }
}

/// Not -0, which is written like that
fn pixels(value: f64) -> String {
    let value = if value.abs() < 0.05 { 0.0 } else { value };
    format!("{value:.1}")
}

pub fn all<W: std::io::Write>(panel: &Panel<W>, look: &Look, now: Instant) -> Places {
    let phone = &panel.phone;
    let (left, width) = place(phone.sheet_place(BANNER_WIDTH, false));
    let banners = format!(
        "+view notes-in class=\"absolute {left} top-[{}px] {width} dir-auto flex flex-col gap-2 px-2 pointer-events-none\"",
        phone.top + 4.0
    );
    // What is in each notification
    let mut inside = Places::new();
    let (banner, content) = match (phone.is_open, phone.kind) {
        (false, _) => (notes(panel, false, look, &mut inside), Vec::new()),
        (true, Kind::Notes) => (Vec::new(), notes(panel, true, look, &mut inside)),
        (true, Kind::Controls) => {
            let content = match phone.page {
                Page::Tiles => tiles(panel, look),
                Page::Ends => vec![ends()],
                Page::Sure(name) => vec![sure(name)],
            };
            (Vec::new(), content)
        }
    };
    let hint = controls::hint(&panel.controls, &panel.tree, look);
    let live = live::on_phone(&live::active(panel), phone.middle_cutout(), phone.gap());
    let places = [
        ("phone-over", sheet(phone, now)),
        ("notes", vec![kept("notes-in", banners)]),
        ("phone-left", vec![clock(panel)]),
        ("phone-gap", live.into_iter().collect()),
        ("phone-third", menus(panel).into_iter().collect()),
        ("phone-right", vec![status(panel)]),
        ("notes-in", banner),
        ("phone-content", content),
        ("hints", hint.into_iter().collect()),
    ];
    let places = places.map(|(place, parts)| (place.to_owned(), parts));
    places.into_iter().chain(inside).collect()
}

/// The classes for something that is as wide as the screen, or only there
fn place(place: Option<(f64, f64)>) -> (String, String) {
    match place {
        Some((left, width)) => (format!("left-[{left}px]"), format!("w-[{width}px]")),
        None => ("left-0".to_owned(), "w-full".to_owned()),
    }
}

/// The sheet and what is behind it. Both are always there, as what is in them can go from one place to another.
fn sheet(phone: &Phone, now: Instant) -> Vec<Part> {
    let up = phone.up(now);
    let height = phone.height();
    let shown = if phone.is_open { "" } else { "hidden" };
    let is_dragged = phone.is_dragged();
    // While it slides, only the place where it ends counts.
    let (up, speed) = match phone.slide {
        _ if is_dragged || phone.closes_at.is_some() => (up, None),
        Some(slide) => (0.0, Some(-slide.speed)),
        None => (up, None),
    };
    let transition = match is_dragged || !phone.is_open {
        true => "none".to_owned(),
        false => moves("y", speed),
    };
    let share = (1.0 - up / height.max(1.0)).clamp(0.0, 1.0);
    let fades = if is_dragged {
        "none"
    } else {
        "opacity 250ms ease-out"
    };
    let auto = if phone.closes_at.is_some() {
        "pointer-events-none"
    } else {
        "pointer-events-auto"
    };
    let behind = format!(
        "+view phone-behind events=pointerdown opacity={share:.2} transition=\"{fades}\"
            class=\"absolute left-0 top-0 w-full h-full bg-black/40 {auto} {shown}\""
    );
    let top = phone.top;
    let most = (phone.screen - 40.0).max(200.0);
    let (left, width) = place(phone.sheet_place(SHEET_WIDTH, phone.kind == Kind::Controls));
    let class = format!(
        "absolute {left} top-0 {width} max-h-[{most}px] dir-auto flex flex-col pt-[{top}px] rounded-b-3xl
            skin-pull-down {auto} {shown}"
    );
    let sheet = format!(
        "+view phone-sheet events=resize translate-y={} transition=\"{transition}\" class=\"{class}\" {{
            +scroll-view phone-scroll events=none class=\"w-full min-h-0\" {{
                +view phone-content class=\"w-full shrink-0 self-start flex flex-col gap-3 px-3 pt-1\" }}
            +view phone-grip events=pointerdown touch-action=none
                class=\"w-full h-9 shrink-0 flex flex-row items-center justify-center\" {{
                +view phone-grip-line class=\"w-10 h-[5px] rounded-full bg-fg-muted/50 pointer-events-none\" }} }}",
        pixels(0.0 - up)
    );
    vec![kept("phone-behind", behind), kept("phone-sheet", sheet)]
}

fn color(is_white: bool) -> &'static str {
    if is_white { "white" } else { "black" }
}

/// The time, with a small sign next to it if there are menus to pull down
fn clock<W: std::io::Write>(panel: &Panel<W>) -> Part {
    let time = formats::time(panel.calendar.now, "%H:%M");
    let shown = match panel.menus_name() {
        Some(_) => "",
        None => "hidden",
    };
    // Two edges of a box that is turned
    let commands = format!(
        "+view phone-time class=\"flex flex-row items-center gap-2\" {{
            +text phone-clock content={} class=\"text-[15px] font-semibold whitespace-nowrap text-{}\"
            +view phone-more class=\"w-[6px] h-[6px] shrink-0 border-r-[1.5px] border-b-[1.5px] border-fg-faint
                rotate-45 -translate-y-[1px] {shown}\" }}",
        quote(&time),
        color(panel.is_status_white())
    );
    kept("phone-time", commands)
}

/// What one presses for the menus of the app. The clock is on top of it.
fn menus<W: std::io::Write>(panel: &Panel<W>) -> Option<Part> {
    let name = panel.menus_name()?;
    let commands = format!(
        "+view phone-app events=pointerdown touch-action=none aria-label={}
            class=\"w-full h-full pointer-events-auto\"",
        quote(&tr!("Menus of {app}", app = name))
    );
    Some(kept("phone-app", commands))
}

/// Everything between the signs at the right, as in the classes there
const GAP: f64 = 6.0;

/// The space that is left for them
struct Space(f64);

impl Space {
    /// What has to be there
    fn take(&mut self, width: f64) {
        self.0 -= width + GAP;
    }

    /// What is only there if there is enough space
    fn fits(&mut self, width: f64) -> bool {
        let fits = self.0 >= width + GAP;
        if fits {
            self.take(width);
        }
        fits
    }
}

/// Everything at the right: marks for what goes on, and how the device is. There isn't space for all of it next to a camera.
fn status<W: std::io::Write>(panel: &Panel<W>) -> Part {
    let tree = &panel.tree;
    let is_white = panel.is_status_white();
    let color = color(is_white);
    let battery = first(tree, "battery");
    let is_recorded = panel.recording().is_some();
    let is_filmed = first(tree, "camera-use").is_some();
    let is_heard = panel.is_microphone_used();
    let mut space = Space(panel.phone.side() + GAP);
    // How wide each is. People have to know that they are recorded.
    for (width, _) in [
        (27.0, battery.is_some()),
        (10.0, is_recorded),
        (10.0, is_filmed),
        (18.0, is_heard),
    ]
    .iter()
    .filter(|(_, is_there)| *is_there)
    {
        space.take(*width);
    }
    // All others, the most important ones first
    let used = network(tree);
    let has_wifi =
        used.is_some_and(|n| text(n, "kind") == "wifi" && text(n, "state") == "connected");
    let has_wifi = has_wifi && space.fits(18.0);
    let is_quiet = panel.controls.is_quiet && space.fits(18.0);
    let runs = panel.tree.objects_of_type("task");
    let runs = runs.into_iter().filter(|t| tasks::runs(t));
    let shares: Vec<Option<f64>> = runs.map(byo_kit::objects::share).collect();
    let has_runs = !shares.is_empty() && space.fits(24.0);
    let devices = tree.objects_of_type("bluetooth-device");
    let has_bluetooth = devices.iter().any(|d| text(d, "state") == "connected");
    let has_bluetooth = has_bluetooth && space.fits(18.0);
    let mut inside = String::new();
    let signs = [
        (Sign::Quiet, is_quiet),
        (Sign::Microphone, is_heard),
        (Sign::Bluetooth, has_bluetooth),
        (Sign::Wifi, has_wifi),
    ];
    for (sign, _) in signs.into_iter().filter(|(_, is_there)| *is_there) {
        let number = FIRST + sign as usize * 2 + usize::from(!is_white);
        let _ = writeln!(
            inside,
            "+view phone-sign-{number} background-image=\"$img({number})\" class=\"w-[18px] h-[18px] flex-none\""
        );
    }
    let mut marks = String::new();
    if is_recorded {
        marks += "+view phone-records class=\"w-[10px] h-[10px] rounded-full rounded-always bg-red-500 flex-none\"\n";
    }
    if is_filmed {
        marks += "+view phone-films class=\"w-[10px] h-[10px] rounded-full rounded-always bg-green-500 flex-none\"\n";
    }
    if has_runs {
        let least = shares.iter().flatten().copied().min_by(f64::total_cmp);
        let width = least.map_or(30.0, |s| (s * 100.0).round());
        let _ = writeln!(
            marks,
            "+view phone-runs class=\"w-6 h-[5px] rounded-full overflow-hidden flex-none bg-{color}/30\" {{
                +view phone-runs-done class=\"h-full rounded-full bg-{color}\" width=\"{width}%\" }}"
        );
    }
    let battery = battery.map(|b| {
        let level = level_of(b);
        // About as wide as these letters are
        let width = level.to_string().len() as f64 * 8.0 + 12.0;
        self::battery(b, color, space.fits(width))
    });
    let commands = format!(
        "+view phone-status class=\"flex flex-row items-center flex-none gap-[{GAP}px]\" {{ {marks} {inside} {} }}",
        battery.unwrap_or_default()
    );
    Part::new("phone-status", commands)
}

/// In percent
fn level_of(battery: &Object) -> f64 {
    let level: f64 = text(battery, "level").parse().unwrap_or(0.0);
    level.clamp(0.0, 100.0).round()
}

/// A small one that is as full as it is, with its percentage if there is space for that
fn battery(battery: &Object, color: &str, has_level: bool) -> String {
    let level = level_of(battery);
    let full = match text(battery, "state") {
        _ if controls::is_low(battery) => "red-500",
        "charging" => "green-500",
        _ => color,
    };
    // 20 pixels are inside
    let width = (level / 5.0).round().max(1.0);
    let words = match has_level {
        true => format!(
            "+text phone-level content={} class=\"text-[13px] font-medium whitespace-nowrap text-{color}\"",
            quote(&formats::percent(level / 100.0))
        ),
        false => String::new(),
    };
    format!(
        "{words}
         +view phone-battery class=\"flex flex-row items-center flex-none\" {{
            +view phone-battery-in
                class=\"w-[24px] h-[12px] p-px flex flex-row items-stretch rounded-[4px] rounded-always
                    border border-{color}/50\" {{
                +view phone-battery-full class=\"w-[{width}px] h-full rounded-[2px] rounded-always bg-{full}\" }}
            +view phone-battery-end class=\"w-[2px] h-[4px] ms-px rounded-e-[1px] bg-{color}/50\" }}"
    )
}

/// Notifications, in the sheet or as they come. What is in each of them is a place of its own in `inside`.
fn notes<W: std::io::Write>(
    panel: &Panel<W>,
    is_sheet: bool,
    look: &Look,
    inside: &mut Places,
) -> Vec<Part> {
    let number = |o: &Object| panel.numbers.get(&o.id).copied().unwrap_or_default();
    let is_shown = |o: &&&Object| is_sheet || panel.popups.contains_key(&o.id);
    let most = if is_sheet { LISTED } else { BANNERS };
    let mut parts = Vec::new();
    if is_sheet {
        let day = formats::time(panel.calendar.now, "%A, %-d %B");
        let commands = format!(
            "+view phone-day class=\"w-full px-1\" {{
                +text phone-day-t content={} class=\"text-2xl font-semibold text-fg\" }}",
            quote(&day)
        );
        parts.push(kept("phone-day", commands));
        parts.extend(calendar::upcoming(&panel.calendar, &panel.tree, look));
    }

    let all = panel.all("task");
    let shown = all.iter().rev().filter(is_shown).take(most);
    let nothing = tasks::Pace::default();
    let rows = shown.enumerate().map(|(i, o)| {
        let pace = panel.paces.get(&o.id).unwrap_or(&nothing);
        let apps = panel.tree.objects_of_type("application");
        let app = byo_kit::apps::find(apps, o);
        tasks::row(o, app, number(o), pace, i == 0, look)
    });
    let rows: Vec<Part> = rows.collect();
    parts.push(tasks::list(!rows.is_empty(), look));
    inside.push((tasks::LIST.to_owned(), rows));

    let all = panel.all("notification");
    for note in all.iter().rev().filter(is_shown).take(most) {
        let n = number(note);
        let actions = note.children.iter().filter_map(|c| panel.tree.get(c));
        let actions: Vec<_> = actions.map(|a| (number(a), text(a, "label"))).collect();
        let id = format!("swipe-{n}");
        let (x, is_held) = panel.swiped(&id);
        let width = panel.phone.width;
        let share = 1.0 - (x.abs() / panel.phone.breadth().max(1.0)).clamp(0.0, 1.0) * 0.8;
        let transition = match is_held {
            true => "none".to_owned(),
            false => format!("{}, opacity 200ms ease-out", moves("x", None)),
        };
        let away = if x < 0.0 { 0.0 - width } else { width };
        // It goes to the side only if someone has moved it there.
        let exit = match x == 0.0 {
            true => "opacity-0".to_owned(),
            false => format!("translate-x-[{away}px] opacity-0"),
        };
        let commands = format!(
            "+view {id} translate-x={} opacity={share:.2} transition=\"{transition}\"
                enter=\"opacity-0 scale-95\" exit=\"{exit}\" class=\"w-full pointer-events-auto\"
                events=\"pointerdown, pointermove, pointerup, pointercancel, lostpointercapture\"",
            pixels(x)
        );
        parts.push(kept(&id, commands));
        inside.push((id, vec![notification(note, n, &actions, look)]));
    }
    if is_sheet && all.is_empty() {
        let commands = format!(
            "+view phone-none class=\"w-full py-4 flex flex-row justify-center\" {{
            +text phone-none-t content={} class=\"text-sm text-fg-muted\" }}",
            quote(tr!("No notifications"))
        );
        parts.push(Part::new("phone-none", commands));
    }
    parts
}

/// What tiles say while someone presses them
const PRESSES: &str = "click, pointerdown, pointerup, pointerleave, pointercancel";

/// What is on top of a tile while it is pressed
pub fn back_id(tile: &str) -> String {
    format!("{tile}-back")
}

fn back(tile: &str, round: &str) -> String {
    format!(
        "+view {} opacity=0 transition=\"opacity 150ms ease-out\"
            class=\"absolute inset-0 pointer-events-none {round} skin-tile-pressed\"",
        back_id(tile)
    )
}

/// A large one with what it is connected to
fn wide(id: &str, icon: &str, label: &str, note: &str, is_on: bool) -> String {
    let (back, name, more) = match is_on {
        true => (ON, "text-on-accent", "text-on-accent opacity-80"),
        false => ("skin-tile", "text-fg", "text-fg-muted"),
    };
    format!(
        "+view {id} events=\"{PRESSES}\"
            class=\"relative flex-1 min-w-0 basis-0 h-[64px] px-4 flex flex-row items-center gap-3 rounded-3xl {back}\" {{
            {}
            +icon {id}-i name=\"{icon}\" size=26 class=\"flex-none pointer-events-none\"
            +view {id}-in class=\"flex flex-col flex-1 min-w-0 overflow-clip pointer-events-none\" {{
                +text {id}-l content={} class=\"text-[14px] font-semibold truncate {name}\"
                +text {id}-n content={} class=\"text-[12px] truncate {more}\" }} }}\n",
        self::back(id, "rounded-3xl"),
        quote(label),
        quote(note)
    )
}

/// A small one, for something that is on or off, or that is done at once
fn small(id: &str, icon: &str, label: &str, is_on: bool) -> String {
    let (back, name) = match is_on {
        true => (ON, "text-on-accent"),
        false => ("skin-tile", "text-fg"),
    };
    format!(
        "+view {id} events=\"{PRESSES}\"
            class=\"relative flex-1 min-w-0 basis-0 h-[76px] px-1 flex flex-col items-center justify-center gap-1.5
                rounded-3xl {back}\" {{
            {}
            +icon {id}-i name=\"{icon}\" size=26 class=\"flex-none pointer-events-none\"
            +text {id}-l content={} class=\"text-[12px] whitespace-nowrap {name}\" }}\n",
        self::back(id, "rounded-3xl"),
        quote(label)
    )
}

fn row(id: &str, inside: &str) -> Part {
    let commands = format!("+view {id} class=\"w-full flex flex-row gap-3\" {{ {inside} }}");
    Part::new(id, commands)
}

/// Something loud or bright, with a slider that is as wide as the screen
fn level(id: &str, icon: &str, inside: &str) -> Part {
    let commands = format!(
        "+view {id} class=\"w-full h-[60px] px-4 flex flex-row items-center gap-4 rounded-3xl skin-tile-box\" {{
            {icon} {inside} }}"
    );
    kept(id, commands)
}

/// The icons that programs have in the menu bar of a desktop
fn tray<W: std::io::Write>(panel: &Panel<W>, look: &Look) -> Option<Part> {
    let all = panel.tray_of_others(look);
    if all.is_empty() {
        return None;
    }
    let mut inside = String::new();
    for (item, number, label) in all {
        let back = match text(item, "status") {
            "attention" => "skin-tile bg-red-500",
            _ => "skin-tile",
        };
        let _ = writeln!(
            inside,
            "+view tray-{number} events=\"{PRESSES}\"
                class=\"relative h-11 max-w-full px-3.5 flex flex-row items-center gap-2 rounded-2xl {back}\" {{
                {}
                +view phone-tray-{number} class=\"flex-none pointer-events-none\" {{ {} }}
                +text phone-tray-{number}-l content={}
                    class=\"min-w-0 text-[13px] truncate text-fg pointer-events-none\" }}",
            self::back(&format!("tray-{number}"), "rounded-2xl"),
            tray_picture(item, number, "", look),
            quote(&label)
        );
    }
    let commands =
        format!("+view phone-tray class=\"w-full flex flex-row flex-wrap gap-2\" {{ {inside} }}");
    Some(Part::new("phone-tray", commands))
}

/// A wide button of a list, or half of a row
fn wide_button(id: &str, icon: &str, label: &str, look: &str) -> String {
    let icon = match icon {
        "" => String::new(),
        icon => {
            format!("+icon {id}-i name=\"{icon}\" size=22 class=\"flex-none pointer-events-none\"")
        }
    };
    format!(
        "+view {id} events=\"{PRESSES}\"
            class=\"relative min-w-0 h-[52px] px-4 flex flex-row items-center gap-3 rounded-2xl {look}\" {{
            {} {icon} +text {id}-l content={} class=\"text-[15px] font-medium truncate pointer-events-none\" }}\n",
        back(id, "rounded-2xl"),
        quote(label)
    )
}

const CALM: &str = "skin-tile text-fg";
const ON: &str = "skin-tile skin-tile-on";

/// The ways to end everything
fn ends() -> Part {
    let mut inside = String::new();
    let is_live = byo_kit::live::is_live();
    let all = ENDS.into_iter();
    for (name, label, icon) in all.filter(|e| crate::system::is_offered(e.0, is_live)) {
        inside += &wide_button(
            &format!("phone-end-{name}"),
            icon,
            tr_now!(label),
            &format!("w-full {CALM}"),
        );
    }
    let look = format!("w-full justify-center {CALM}");
    inside += &wide_button("phone-end-no", "", tr!("Cancel"), &look);
    let commands = format!("+view phone-ends class=\"w-full flex flex-col gap-2\" {{ {inside} }}");
    Part::new("phone-ends", commands)
}

/// The question before one of them
fn sure(name: &str) -> Part {
    let (title, more, label) = crate::system::question(name).unwrap_or_default();
    let look = format!("flex-1 basis-0 justify-center {CALM}");
    let no = wide_button("phone-end-no", "", tr!("Cancel"), &look);
    let look = format!("flex-1 basis-0 justify-center {ON} text-on-accent");
    let yes = wide_button("phone-end-yes", "", label, &look);
    let commands = format!(
        "+view phone-sure class=\"w-full px-1 flex flex-col gap-2\" {{
            +text phone-sure-q content={} class=\"text-lg font-semibold text-fg\"
            +text phone-sure-m content={} class=\"text-[14px] text-fg-muted\"
            +view phone-sure-row class=\"w-full pt-2 flex flex-row gap-3\" {{ {no} {yes} }} }}",
        quote(title),
        quote(more)
    );
    Part::new("phone-sure", commands)
}

/// Everything that one can change
fn tiles<W: std::io::Write>(panel: &Panel<W>, look: &Look) -> Vec<Part> {
    let (tree, controls) = (&panel.tree, &panel.controls);
    let mut parts = Vec::new();
    let mut radios = String::new();
    if let Some(wifi) = radio(tree, "wifi") {
        let is_on = is(wifi, "on");
        let used = network(tree).filter(|n| text(n, "kind") == "wifi");
        let note = match used {
            _ if !is_on => tr!("Off"),
            Some(network) => text(network, "name"),
            None => tr!("Not connected"),
        };
        let icon = match is_on {
            true => "sf:wifi fd:network-wireless",
            false => "sf:wifi.slash fd:network-wireless",
        };
        radios += &wide("phone-wifi", icon, "Wi-Fi", note, is_on);
    }
    if let Some(bluetooth) = radio(tree, "bluetooth") {
        let is_on = is(bluetooth, "on");
        let devices = tree.objects_of_type("bluetooth-device").into_iter();
        let mut used = devices.filter(|d| text(d, "state") == "connected");
        let note = match used.next() {
            _ if !is_on => tr!("Off"),
            Some(device) => text(device, "name"),
            None => tr!("On"),
        };
        let icon = "fd:bluetooth sf:wave.3.right";
        radios += &wide("phone-bluetooth", icon, tr!("Bluetooth"), note, is_on);
    }
    if !radios.is_empty() {
        parts.push(row("phone-radios", &radios));
    }

    let mut others = vec![small(
        "phone-dark",
        "sf:circle.lefthalf.filled fd:weather-clear-night",
        tr!("Dark Mode"),
        panel.is_dark(),
    )];
    others.push(small(
        "phone-quiet",
        "sf:bell.slash.fill fd:notifications-disabled",
        // Translators: A switch: no notifications are shown while it is on
        tr!("Quiet"),
        controls.is_quiet,
    ));
    others.push(small(
        "phone-keyboard",
        "sf:keyboard fd:input-keyboard-virtual",
        tr!("Keyboard"),
        controls.is_keyboard_pinned(),
    ));
    others.push(small(
        "phone-controller",
        "sf:gamecontroller.fill fd:input-gaming",
        // Translators: A switch: a game controller is on the screen while it is on
        tr!("Controller"),
        controls.is_controller_shown(),
    ));
    if panel.own_settings().is_some() {
        let (icon, label) = match panel.has_sensor() {
            true => (
                "sf:rectangle.portrait.rotate fd:rotation-allowed",
                // Translators: A switch: the screen turns when the phone is turned
                tr!("Rotate"),
            ),
            // Translators: The screen is wider than high
            false => ("sf:rectangle fd:video-display", tr!("Landscape")),
        };
        others.push(small("phone-turn", icon, label, panel.is_rotation_on()));
    }
    if !tree.objects_of_type("capture-tool").is_empty() {
        let camera = "sf:camera.fill fd:camera-photo";
        others.push(small("phone-picture", camera, tr!("Screenshot"), false));
    }
    let record = "sf:record.circle fd:media-record";
    if panel.own_recording().is_some() {
        others.push(small("phone-stop", record, tr!("Stop"), true));
    } else if !tree.objects_of_type("capture-tool").is_empty() {
        // Translators: A button that starts recording a video of the screen
        others.push(small("phone-video", record, tr!("Record"), false));
    }
    // More than that are too narrow for what they are called.
    let most = if others.len() > 5 {
        others.len().div_ceil(2)
    } else {
        5
    };
    for (tiles, id) in others.chunks(most).zip(["phone-switches", "phone-more"]) {
        parts.push(row(id, &tiles.concat()));
    }

    if let Some(output) = device(tree, "output") {
        let volume = controls.level(output, "volume");
        let icon = controls::volume_icon(volume, is(output, "muted"));
        let icon = format!(
            "+view ctl-mute events=click class=\"flex-none\" {{
                +icon ctl-mute-i name=\"{icon}\" size=26 class=\"pointer-events-none\" }}"
        );
        parts.push(level("phone-volume", &icon, &slider("ctl-volume", volume)));
    }
    if let Some(light) = first(tree, "backlight") {
        let bright = controls.level(light, "level");
        let icon = "+icon phone-light-i name=\"sf:sun.max.fill fd:display-brightness\" size=26 class=\"flex-none\"";
        parts.push(level("phone-light", icon, &slider("ctl-light", bright)));
    }

    let players = panel.all("media-player");
    let playing = players.iter().rfind(|p| text(p, "status") == "playing");
    if let Some(player) = playing.or(players.last()) {
        parts.push(media(player, panel));
    }

    parts.extend(tray(panel, look));
    let board = "+view phone-widgets class=\"w-full\" {
        +widget-board ctl-widgets place=control-center class=\"w-full\" }";
    parts.push(kept("phone-widgets", board.to_owned()));

    let battery = first(tree, "battery").map(|b| {
        let level = formats::percent(level_of(b) / 100.0);
        format!("{level} · {}", controls::battery_text(b))
    });
    let mut buttons = vec![
        ("end", "sf:power fd:system-shutdown"),
        ("settings", "sf:gearshape.fill fd:preferences-system"),
    ];
    if !tree.objects_of_type("locker").is_empty() {
        buttons.insert(0, ("lock", "sf:lock.fill fd:system-lock-screen"));
    }
    let inside: String = buttons.iter().fold(String::new(), |all, (name, icon)| {
        format!(
            "{all}+view phone-{name} events=\"{PRESSES}\" class=\"relative p-2.5 rounded-full skin-tile-button\" {{
                {}
                +icon phone-{name}-i name=\"{icon}\" size=24 class=\"pointer-events-none\" }}\n",
            back(&format!("phone-{name}"), "rounded-full")
        )
    });
    let commands = format!(
        "+view phone-foot class=\"w-full px-1 flex flex-row items-center justify-between\" {{
            +text phone-power content={} class=\"text-[13px] {}\"
            +view phone-foot-in class=\"flex flex-row items-center gap-2\" {{ {inside} }} }}",
        quote(&battery.unwrap_or_default()),
        look.faint
    );
    parts.push(kept("phone-foot", commands));
    parts
}

/// What plays, with its picture and large buttons
fn media<W: std::io::Write>(player: &Object, panel: &Panel<W>) -> Part {
    let number = panel.numbers.get(&player.id).copied().unwrap_or_default();
    let can = |what| {
        text(player, "can")
            .split_whitespace()
            .any(|c: &str| c == what)
    };
    let mut inside = String::new();
    if is(player, "image") {
        let _ = writeln!(
            inside,
            "+view art-{number} background-image={} class=\"w-14 h-14 rounded-xl flex-none pointer-events-none\"",
            quote(text(player, "image"))
        );
    }
    let title = match text(player, "title") {
        "" => text(player, "app"),
        title => title,
    };
    let _ = writeln!(
        inside,
        "+view raise-{number} events=click class=\"flex flex-col flex-1 min-w-0 overflow-clip\" {{
            +text title-{number} content={} class=\"text-[15px] font-semibold truncate text-fg pointer-events-none\"
            +text artist-{number} content={} class=\"text-[13px] truncate text-fg-muted pointer-events-none\" }}",
        quote(title),
        quote(text(player, "artist"))
    );
    let play = match text(player, "status") {
        "playing" => (
            "play",
            "sf:pause.fill fd:media-playback-pause",
            can("pause"),
        ),
        _ => ("play", "sf:play.fill fd:media-playback-start", can("play")),
    };
    let buttons = [
        (
            "previous",
            "sf:backward.fill fd:media-skip-backward",
            can("previous"),
        ),
        play,
        ("next", "sf:forward.fill fd:media-skip-forward", can("next")),
    ];
    for (name, icon, _) in buttons.into_iter().filter(|(.., is_there)| *is_there) {
        let _ = writeln!(
            inside,
            "+view {name}-{number} events=\"{PRESSES}\"
                class=\"relative w-11 h-11 rounded-full flex flex-none items-center justify-center skin-tile-button\" {{
                {}
                +icon {name}-{number}-i name=\"{icon}\" size=24 class=\"pointer-events-none\" }}",
            back(&format!("{name}-{number}"), "rounded-full")
        );
    }
    let commands = format!(
        "+view phone-media class=\"w-full p-3 flex flex-row items-center gap-2 rounded-3xl skin-tile-box\" {{ {inside} }}"
    );
    Part::new("phone-media", commands)
}
