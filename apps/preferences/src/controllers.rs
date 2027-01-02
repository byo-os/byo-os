//! The page “Controllers”, and the sheet in which one tries a controller and says what its buttons do. What each setting does is in
//! `services/controllers/CONTROLLERS.md`.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use byo::{Command, Prop};
use byo_kit::dialog::Actions;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, Sheet};
use byo_kit::props::{get, has, patch};
use byo_kit::{formats, tr, tr_later, tr_now, trc};
use byo_pads::changes::Changes;
use byo_pads::names::{Button, Input, Lettering};

use crate::parts::{button, card, card_with_note, row, select, slider, switch};
use crate::settings::Settings;

pub const NAME: &str = "controllers";

pub const OBSERVED: [&str; 1] = ["game-controller"];

const SHEET: &str = "pad-sheet";
/// What has the sheet hear of what is pressed
const TRIES: &str = "pad-tries";
const CHANGES: &str = "controllers-changes";
/// How long Start has to be held to close the sheet
const HOLD: Duration = Duration::from_millis(800);

/// Sticks and so on, which can also do what another one does
const STICKS: [(Input, &str); 3] = [
    (Input::LeftStick, tr_later!("Left stick")),
    (Input::RightStick, tr_later!("Right stick")),
    (Input::Dpad, tr_later!("D-pad")),
];

const AXES: [(&str, &str); 2] = [
    (tr_later!("Invert left stick"), "left-y"),
    (tr_later!("Invert right stick"), "right-y"),
];

#[derive(Default)]
pub struct Controllers {
    /// By their IDs
    all: BTreeMap<String, Vec<Prop>>,
    /// The one that the sheet is about
    tried: Option<String>,
    /// What is pressed or moved on it now, by what the daemon calls it
    held: BTreeMap<String, String>,
    /// Since when Start is held
    start_at: Option<Instant>,
    parts: Parts,
}

fn name_of(pad: &[Prop]) -> &str {
    let name = get(pad, "name").filter(|n| !n.is_empty());
    name.unwrap_or_else(|| tr!("Controller"))
}

fn lettering_of(pad: &[Prop]) -> Lettering {
    get(pad, "lettering")
        .and_then(Lettering::parse)
        .unwrap_or(Lettering::Generic)
}

/// What people call a button: where it is, and what is written on it
fn title(button: Button, lettering: Lettering) -> String {
    let place = match button {
        Button::South => tr!("Bottom button"),
        Button::East => tr!("Right button"),
        Button::West => tr!("Left button"),
        Button::North => tr!("Top button"),
        Button::LeftTrigger => tr!("Left bumper"),
        Button::RightTrigger => tr!("Right bumper"),
        Button::LeftTrigger2 => tr!("Left trigger"),
        Button::RightTrigger2 => tr!("Right trigger"),
        Button::LeftThumb => tr!("Left stick button"),
        Button::RightThumb => tr!("Right stick button"),
        Button::DPadUp => return tr!("D-pad up").to_owned(),
        Button::DPadDown => return tr!("D-pad down").to_owned(),
        Button::DPadLeft => return tr!("D-pad left").to_owned(),
        Button::DPadRight => return tr!("D-pad right").to_owned(),
        _ => return lettering.label(button).to_owned(),
    };
    format!("{place} ({})", lettering.label(button))
}

/// The changes that are for one kind of controller in all apps. Those for an app are in `changes`, too, and stay as they are.
fn changes_of(settings: &Settings, kind: &str) -> Changes {
    let all = settings.get(CHANGES).lines().filter_map(Changes::parse);
    let mut all = all.filter(|c| c.app.is_none() && c.kind.as_deref() == Some(kind));
    all.next().unwrap_or_else(|| Changes {
        kind: Some(kind.to_owned()),
        ..Changes::default()
    })
}

fn save(new: &Changes, settings: &mut Settings, out: &SharedOut) {
    let is_it = |c: &Changes| c.app == new.app && c.kind == new.kind;
    let all = settings.get(CHANGES).lines();
    let all = all.filter(|line| Changes::parse(line).is_none_or(|c| !is_it(&c)));
    let mut lines: Vec<String> = all.map(str::to_owned).collect();
    let is_empty = new.all.is_empty() && new.rest.is_none() && !new.flipped.contains(&true);
    if !is_empty {
        lines.push(new.text());
    }
    settings.set(CHANGES, &lines.join("\n"), out);
}

/// The `options` of a menu
fn choices(all: &[(&str, &str)]) -> String {
    let all: Vec<String> = all
        .iter()
        .map(|(name, label)| format!("{name}={label}"))
        .collect();
    all.join("\n")
}

fn choice(key: &str, label: &str, note: &str, options: &str, settings: &Settings, page: &mut Page) {
    let id = format!("controllers-{key}");
    row(&format!("pads-{key}-r"), label, note, page, |page| {
        select(&format!("opt-{id}"), options, settings.get(&id), page);
    });
}

fn range(
    key: &str,
    label: &str,
    note: &str,
    range: (f64, f64, f64),
    settings: &Settings,
    page: &mut Page,
) {
    let id = format!("controllers-{key}");
    let value = settings.get(&id).parse().unwrap_or(range.0);
    row(&format!("pads-{key}-r"), label, note, page, |page| {
        slider(&format!("opt-{id}"), range, value, page);
    });
}

fn toggle(key: &str, label: &str, note: &str, settings: &Settings, page: &mut Page) {
    let id = format!("controllers-{key}");
    row(&format!("pads-{key}-r"), label, note, page, |page| {
        switch(&format!("opt-{id}"), settings.is(&id), page);
    });
}

impl Controllers {
    /// Whether something is different
    pub fn update(&mut self, commands: &[Command]) -> bool {
        let mut has_changed = false;
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } if *kind == "game-controller" => {
                    self.all.insert(id.to_string(), props.clone());
                }
                Command::Patch { kind, id, props } if *kind == "game-controller" => {
                    patch(self.all.entry(id.to_string()).or_default(), props.clone());
                }
                Command::Destroy { kind, id } if *kind == "game-controller" => {
                    self.all.remove(&**id);
                }
                _ => continue,
            }
            has_changed = true;
        }
        has_changed
    }

    pub fn draw(&self, settings: &Settings, page: &mut Page) {
        card("pads-all", tr!("Connected"), page, |page| {
            if self.all.is_empty() {
                let note = tr!("Connect one with a cable, or in Bluetooth settings");
                row("pads-none", tr!("No controllers"), note, page, |_| ());
            }
            for (id, pad) in &self.all {
                let local = byo_kit::objects::local(id);
                let player = get(pad, "player").unwrap_or("1");
                let charge = get(pad, "battery").and_then(|c| c.parse::<f64>().ok());
                let charge = charge.map(|c| formats::percent(c / 100.0));
                let note = match charge {
                    // Translators: {charge} is how full its battery is, such as 80%
                    Some(charge) if has(pad, "charging") => {
                        tr!("Player {player} · {charge}, charging", player, charge)
                    }
                    Some(charge) => tr!("Player {player} · {charge}", player, charge),
                    None => tr!("Player {player}", player),
                };
                row(
                    &format!("pads-row-{local}"),
                    name_of(pad),
                    &note,
                    page,
                    |page| {
                        button(&format!("pads-try-{local}"), tr!("Customize…"), "", page);
                    },
                );
            }
        });
        // Translators: A heading above how controllers are used outside of games
        card("pads-use", trc!("noun", "Use"), page, |page| {
            let note = tr!("Move between controls with the D-pad, and scroll with the right stick");
            toggle(
                "navigate",
                tr!("Navigate with controllers"),
                note,
                settings,
                page,
            );
            let note = tr!("Confirm with the button that usually goes back");
            toggle(
                "swap-confirm",
                tr!("Swap confirm and back"),
                note,
                settings,
                page,
            );
            let options = &choices(&[
                ("auto", tr!("Automatic")),
                ("pointer", tr!("Move Pointer")),
                ("focus", tr!("Same as D-Pad")),
            ]);
            choice("left-stick", tr!("Left stick"), "", options, settings, page);
            range(
                "pointer-speed",
                tr!("Pointer speed"),
                "",
                (0.2, 3.0, 0.1),
                settings,
                page,
            );
            range(
                "speed",
                tr!("Scrolling speed"),
                "",
                (0.2, 3.0, 0.1),
                settings,
                page,
            );
            range(
                "rumble",
                tr!("Vibration"),
                "",
                (0.0, 1.0, 0.1),
                settings,
                page,
            );
            let note = tr!("How far you have to move a stick before it responds");
            range(
                "rest",
                tr!("Stick dead zone"),
                note,
                (0.0, 0.5, 0.02),
                settings,
                page,
            );
            let options = &choices(&[
                ("auto", tr!("Same as Controller")),
                ("generic", tr!("Generic")),
                // The buttons at the bottom, on the right, on the left and at the top
                ("redmond", "Redmond (A B X Y)"),
                ("kyoto", "Kyoto (B A Y X)"),
                ("tokyo", "Tokyo (✕ ○ □ △)"),
            ]);
            choice("labels", tr!("Button labels"), "", options, settings, page);
        });
        let note = tr!("For phones and touchscreens");
        card_with_note(
            "pads-screen",
            tr!("On-Screen Controller"),
            note,
            page,
            |page| {
                let note = match settings.get("controllers-show") {
                    "auto" => tr!("In games that support controllers, if none is connected"),
                    "always" => tr!("Also outside of games"),
                    _ => "",
                };
                let options = &choices(&[
                    ("auto", tr!("Automatic")),
                    ("always", tr!("Always")),
                    ("never", tr!("Never")),
                ]);
                choice("show", tr!("Show"), note, options, settings, page);
                let options = &choices(&[
                    ("auto", tr!("Chosen by Games")),
                    ("docked", tr!("Docked")),
                    ("split", tr!("Split")),
                    ("overlay", tr!("On Top of the Game")),
                    ("floating", tr!("Floating")),
                ]);
                choice("place", tr!("Position"), "", options, settings, page);
                range("size", tr!("Size"), "", (0.6, 1.6, 0.1), settings, page);
                range(
                    "opacity",
                    tr!("Opacity"),
                    "",
                    (0.2, 1.0, 0.1),
                    settings,
                    page,
                );
            },
        );
        card("pads-others", tr!("Other Apps"), page, |page| {
            let note = tr!("For Linux and Windows games that don’t know the on-screen controller");
            let options = &choices(&[
                ("auto", tr!("Automatic")),
                ("controller", tr!("Controller")),
                ("keys", tr!("Keyboard and Mouse")),
                ("off", trc!("button", "Nothing")),
            ]);
            choice("others", tr!("Act as"), note, options, settings, page);
        });
    }

    // -- The sheet -------------------------------------------------------------------

    fn rows(&self, id: &str, settings: &Settings) -> Vec<Part> {
        let pad = self.all.get(id).map_or(&[][..], Vec::as_slice);
        let (lettering, kind) = (lettering_of(pad), get(pad, "kind").unwrap_or_default());
        let changes = changes_of(settings, kind);
        let names = get(pad, "buttons").unwrap_or_default().split(' ');
        let buttons: Vec<Button> = names.filter_map(Button::parse).collect();
        let does = |from: Input| {
            let found = changes.all.iter().find(|(f, _)| *f == from);
            found
                .map_or(from.name(), |(_, to)| to.map_or("none", Input::name))
                .to_owned()
        };
        let lit = |from: Input, page: &mut Page| {
            let value = self.held.get(from.name()).map_or("", String::as_str);
            let is_on = value
                .split(',')
                .any(|v| v.parse::<f32>().is_ok_and(|v| v.abs() > 0.1));
            let class = match is_on {
                true => "w-2.5 h-2.5 rounded-full shrink-0 bg-accent",
                false => "w-2.5 h-2.5 rounded-full shrink-0 bg-line",
            };
            page.view(&format!("pad-lit-{}", from.name()), class, |_| ());
        };
        let line = |from: Input, label: &str, options: &str, page: &mut Page| {
            let name = from.name();
            row(&format!("pad-of-{name}"), label, "", page, |page| {
                page.view(
                    &format!("pad-both-{name}"),
                    "flex-row items-center gap-3",
                    |page| {
                        lit(from, page);
                        select(&format!("pad-does-{name}"), options, &does(from), page);
                    },
                );
            });
        };
        // Translators: What a button of a controller does
        let nothing = trc!("button", "Nothing");
        let of_sticks = STICKS.map(|(input, label)| format!("{}={}", input.name(), tr_now!(label)));
        let of_sticks = format!("{}\nnone={}", of_sticks.join("\n"), nothing);
        let of_buttons = buttons
            .iter()
            .map(|b| format!("{b}={}", title(*b, lettering)));
        let of_buttons: Vec<String> = of_buttons.collect();
        let of_buttons = format!("{}\nnone={}", of_buttons.join("\n"), nothing);
        let sticks = Part::new("view", "pad-sticks", |id, page| {
            page.view(id, "w-full flex flex-col gap-4", |page| {
                card("pad-sticks-card", tr!("Sticks"), page, |page| {
                    let count = get(pad, "sticks").and_then(|s| s.parse().ok()).unwrap_or(2);
                    let all = STICKS
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| *i < count || *i == 2);
                    for (_, (input, label)) in all {
                        line(*input, tr_now!(label), &of_sticks, page);
                    }
                    for (i, (label, axis)) in AXES.iter().enumerate().take(count) {
                        let is_on = changes.flipped[i * 2 + 1];
                        row(&format!("pad-{axis}-r"), tr_now!(label), "", page, |page| {
                            switch(&format!("pad-flip-{axis}"), is_on, page);
                        });
                    }
                });
                card("pad-buttons-card", tr!("Buttons"), page, |page| {
                    for button in &buttons {
                        let input = Input::Button(*button);
                        line(input, &title(*button, lettering), &of_buttons, page);
                    }
                });
            });
        });
        vec![sticks]
    }

    /// Draw what is different in the sheet.
    pub fn draw_sheet(&mut self, settings: &Settings, page: &mut Page) {
        let Some(id) = self.tried.clone() else {
            return;
        };
        let rows = self.rows(&id, settings);
        self.parts.update("pad-rows", rows, page);
    }

    fn open(&mut self, id: String, out: &SharedOut) {
        let Some(pad) = self.all.get(&id) else {
            return;
        };
        let mut page = Page::new(());
        let title = name_of(pad).to_owned();
        let sheet = Sheet {
            id: SHEET,
            parent: "settings",
            ..Sheet::new("", &title, 520)
        };
        let actions = Actions::new()
            .extra("pad-usual", tr!("Restore Defaults"))
            .confirm("pad-done", tr!("Done"));
        let content = |page: &mut Page| {
            let note = tr!(
                "Press a button to see which one it is, and choose what it does. Hold Start when you’re done."
            );
            page.text("pad-note", note, "text-sm text-fg-muted w-full shrink-0");
            page.view("pad-rows", "w-full flex flex-col shrink-0", |_| ());
        };
        sheet.draw(&mut page, content, actions);
        let player = get(pad, "player").unwrap_or("1").to_owned();
        let tries = [
            val("window", SHEET),
            val("kind", "custom"),
            val("players", "8"),
            val("player", player),
            flag("raw"),
        ];
        page.put("game-controls", TRIES, &tries);
        page.send(out);
        self.tried = Some(id);
        self.held.clear();
        self.start_at = None;
        self.parts.clear();
    }

    pub fn close(&mut self, out: &SharedOut) {
        if self.tried.take().is_some() {
            let mut page = Page::new(());
            page.remove("game-controls", TRIES);
            page.remove("app-window", SHEET);
            page.send(out);
            self.parts.clear();
        }
    }

    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &mut Settings,
        out: &SharedOut,
    ) -> bool {
        match (kind, id) {
            ("press", id) if id.starts_with("pads-try-") => {
                let local = &id["pads-try-".len()..];
                let mut all = self.all.keys();
                let found = all.find(|id| byo_kit::objects::local(id) == local).cloned();
                if let Some(id) = found {
                    self.open(id, out);
                }
                return true;
            }
            ("press", "pad-done") | ("close", SHEET) => {
                self.close(out);
                return true;
            }
            ("keydown", "pad-sheet-body") if get(props, "key") == Some("Escape") => {
                self.close(out);
                return true;
            }
            _ => {}
        }
        let Some(pad) = self.tried.as_ref().and_then(|id| self.all.get(id)) else {
            return false;
        };
        if (kind, id) == ("game-input", TRIES) {
            if get(props, "player") == get(pad, "player") {
                let values = get(props, "values").unwrap_or_default().split(' ');
                let values = values.filter_map(|v| v.split_once('='));
                self.held
                    .extend(values.map(|(k, v)| (k.to_owned(), v.to_owned())));
                // While all of them are tried out, that is how to get on without a mouse.
                let is_held = self.held.get("start").is_some_and(|v| v != "0");
                match self.start_at {
                    None if is_held => self.start_at = Some(Instant::now()),
                    Some(at) if !is_held => {
                        self.start_at = None;
                        if at.elapsed() >= HOLD {
                            self.close(out);
                        }
                    }
                    _ => {}
                }
            }
            return true;
        }
        let of = get(pad, "kind").unwrap_or_default().to_owned();
        let mut changes = changes_of(settings, &of);
        if (kind, id) == ("press", "pad-usual") {
            changes = Changes {
                kind: Some(of),
                ..Changes::default()
            };
        } else if let Some(from) = id.strip_prefix("pad-does-").and_then(Input::parse) {
            let value = get(props, "value").unwrap_or_default();
            changes.all.retain(|(f, _)| *f != from);
            if value != from.name() {
                changes.all.push((from, Input::parse(value)));
            }
        } else if let Some(axis) = id.strip_prefix("pad-flip-") {
            let index = if axis == "left-y" { 1 } else { 3 };
            changes.flipped[index] = get(props, "checked") == Some("true");
        } else {
            return false;
        }
        save(&changes, settings, out);
        true
    }
}
