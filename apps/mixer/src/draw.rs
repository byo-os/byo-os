//! What the window looks like.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::form::{self, select_as_wide};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, cut, flag_if};

use super::{APP, App, Mode};
use crate::board::{self, Board};
use crate::cables::COLORS;
use crate::model::{Device, Group, Model, Stream};

/// The menu bar: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        "File",
        &[
            ("settings", "Settings…", "Ctrl+,"),
            LINE,
            ("close", "Close", "Ctrl+W"),
        ],
    ),
    ("Edit", &[("delete", "Disconnect", "")]),
    (
        "Sound",
        &[
            ("louder", "Increase Volume", "Ctrl+Up"),
            ("quieter", "Decrease Volume", "Ctrl+Down"),
            ("mute", "Mute", "Ctrl+Alt+Down"),
        ],
    ),
    (
        "View",
        &[
            ("mixer", "Mixer", "Ctrl+1"),
            ("switchboard", "Switchboard", "Ctrl+2"),
            LINE,
            ("channels", "Show Channels", "Ctrl+Shift+E"),
            LINE,
            ("toolbar", "Customize Toolbar…", ""),
            ("full", "Enter Full Screen", "Ctrl+Alt+F"),
        ],
    ),
];

const OUTPUT: &str = "sf:speaker.wave.2.fill fd:audio-volume-high";
const INPUT: &str = "sf:mic.fill fd:audio-input-microphone";
const CHANNELS: &str = "sf:list.bullet.indent sf:list.bullet fd:view-list-tree fd:view-list";
const DISCONNECT: &str = "sf:scissors fd:edit-cut";

/// What the window got last, so that only what is different is sent
#[derive(Default)]
pub struct Drawn {
    props: HashMap<&'static str, Vec<Prop>>,
    bar: Parts,
    all: Parts,
    cards: Parts,
    titles: Parts,
}

pub fn window(page: &mut Page) {
    let window = [
        val("title", "Audio Mixer"),
        val("app-id", APP),
        val("width", "780"),
        val("height", "620"),
        val("min-width", "680"),
        val("min-height", "360"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
    ];
    let body = [
        val(
            "class",
            "w-full h-full flex-col skin-window-content rounded-concentric overflow-clip",
        ),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    let rest = [
        val("class", "w-full flex-1 min-h-0 flex-col"),
        // The toolbar is below the buttons of the window already.
        val("safe-area", "0 inherit inherit"),
        val("safe-corners", "0 0 inherit inherit"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0 border-b border-line-faint";
            let bar = [val("name", APP), val("window", "w"), val("class", class)];
            page.put("toolbar", "bar-top", &bar);
            page.put_with("view", "rest", &rest, |page| {
                page.view("simple", "hidden", |page| {
                    let class = "flex-col items-center px-3 sm:px-5 pt-5 pb-safe-offset-5";
                    page.scroll("sheet", "w-full h-full", class, |page| {
                        page.view("all", "@container w-full max-w-3xl flex-col gap-2 flex-1", |_| ());
                    });
                });
                page.view("board", "hidden", |page| {
                    page.scroll("desk", "w-full h-full", "flex-col", table);
                });
            });
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// Where the cables are. Nothing in it gets the pointer, so all places are those in the table.
fn table(page: &mut Page) {
    let table = [
        val("class", "relative w-full flex-1 shrink-0"),
        val(
            "events",
            "resize,pointerdown,pointermove,pointerup,lostpointercapture",
        ),
        val("aria-label", "Switchboard"),
    ];
    page.put_with("view", "table", &table, |page| {
        let layer = "absolute inset-0 pointer-events-none";
        page.view("cards", layer, |_| ());
        page.view("cables", layer, |_| ());
    });
}

impl Drawn {
    pub fn update(&mut self, app: &App, page: &mut Page) {
        let is_board = app.mode() == Mode::Switchboard;
        let look = |is_shown: bool| {
            let class = if is_shown {
                "w-full flex-1 min-h-0 flex-col"
            } else {
                "hidden"
            };
            [val("class", class)]
        };
        self.patch("view", "simple", &look(!is_board), page);
        self.patch("view", "board", &look(is_board), page);
        self.bar.update_in("toolbar", "bar-top", toolbar(app), page);
        self.titles.update_in("menu", "bar", titles(app), page);
        if is_board {
            let class = format!(
                "relative w-full flex-1 shrink-0 min-h-[{:.0}px]",
                app.board.height
            );
            self.patch("view", "table", &[val("class", class)], page);
            self.cards.update("cards", cards(app), page);
        } else {
            self.all.update("all", mixer(app), page);
        }
    }

    fn patch(&mut self, kind: &str, id: &'static str, props: &[Prop], page: &mut Page) {
        if self.props.get(id).is_none_or(|old| old != props) {
            page.patch(kind, id, props);
            self.props.insert(id, props.to_vec());
        }
    }
}

fn icon(id: &str, names: &str, size: &str, page: &mut Page) {
    let class = "flex-none pointer-events-none";
    let props = [val("name", names), val("size", size), val("class", class)];
    page.put("icon", id, &props);
}

fn toolbar(app: &App) -> Vec<Part> {
    let title = Part::new("toolbar-item", "title", |id, page| {
        let props = [val("label", "Title"), flag("flexible"), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            let class = "text-sm font-semibold text-fg truncate flex-1 min-w-0 pl-1";
            page.text("title-text", "Audio Mixer", class);
        });
    });
    // There is nothing to choose if the system has no cables.
    if !app.model.can_link {
        return vec![title];
    }
    let mode = app.mode();
    let modes = Part::new("toolbar-item", "modes", |id, page| {
        let props = [val("name", "mode"), val("label", "Mode"), flag("always")];
        page.put_with("toolbar-item", id, &props, |page| {
            let options = Mode::ALL.map(|m| format!("{}={}", m.name(), m.label()));
            let props = [
                val("options", options.join("\n")),
                val("value", mode.name()),
                val("variant", "bubble"),
                val("class", "w-36"),
                val("events", "change"),
            ];
            page.put("select", "mode", &props);
        });
    });
    let button = |name: &str, icon: &str, label: &str| {
        let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
        flag_if(&mut props, "hidden", mode != Mode::Switchboard);
        flag_if(&mut props, "disabled", !can(app, name));
        flag_if(&mut props, "selected", is_on(app, name) == Some(true));
        Part::new("button", format!("do-{name}"), |id, page| {
            page.put("button", id, &props);
        })
    };
    vec![
        title,
        button("delete", DISCONNECT, "Disconnect"),
        button("channels", CHANNELS, "Show Channels"),
        modes,
    ]
}

/// Something in the middle, if there is nothing else
fn nothing(title: &str, text: &str) -> Part {
    Part::new("view", "nothing", |id, page| {
        let class = "w-full flex-1 flex-col items-center justify-center gap-2 p-6";
        page.view(id, class, |page| {
            page.text(
                "nothing-title",
                title,
                "text-base font-semibold text-fg text-center",
            );
            page.text("nothing-text", text, "text-sm text-fg-muted text-center");
        });
    })
}

// -- The mixer -----------------------------------------------------------------

fn mixer(app: &App) -> Vec<Part> {
    let model = &app.model;
    if !model.is_there() {
        let text = match cfg!(target_os = "macos") {
            true => "The sound service isn’t responding.",
            false => "Audio Mixer requires PipeWire.",
        };
        return vec![nothing("Sound Isn’t Available", text)];
    }
    let mut all = vec![device_card(app, true), device_card(app, false)];
    let (playing, recording) = (model.groups(true), model.groups(false));
    all.push(group_card(app, "playing", "Apps", &playing));
    if !recording.is_empty() {
        all.push(group_card(
            app,
            "recording",
            "Apps using the microphone",
            &recording,
        ));
    }
    all
}

/// A row with a name, a volume and a device, which are below each other if there is little space
const LINE_CLASS: &str = "w-full flex-col gap-2 @xl:flex-row @xl:items-center @xl:gap-3";

fn percent(volume: f64) -> String {
    format!("{:.0}%", volume * 100.0)
}

/// The sliders of all rows are below each other. `scope` says what they are for, see [`Model::meant`].
fn volume(scope: &str, volume: f64, is_muted: bool, page: &mut Page) {
    let class = "w-full @xl:w-auto shrink-0 flex-row items-center gap-3";
    page.view(&format!("volume-{scope}"), class, |page| {
        controls(scope, volume, is_muted, page);
    });
}

fn controls(scope: &str, volume: f64, is_muted: bool, page: &mut Page) {
    let mute = [
        val("label", if is_muted { "Unmute" } else { "Mute" }),
        val("size", "sm"),
        val("class", "w-16 shrink-0"),
    ];
    page.put("button", &format!("mute-{scope}"), &mute);
    // Some apps are louder than they should be, but nobody can choose that here.
    let most = if volume > 1.0 { "1.5" } else { "1" };
    let slider = [
        val("min", "0"),
        val("max", most),
        val("step", "0.01"),
        val("value", volume.to_string()),
        val("aria-label", "Volume"),
        val("events", "input,change"),
        flag("plain"),
    ];
    page.view(
        &format!("level-{scope}-box"),
        "flex-1 min-w-0 @xl:flex-none @xl:w-36 flex-col",
        |page| {
            page.put("slider", &format!("level-{scope}"), &slider);
        },
    );
    let look = if is_muted {
        "text-fg-faint"
    } else {
        "text-fg-muted"
    };
    let class = format!("w-10 shrink-0 text-xs text-right {look}");
    page.text(&format!("percent-{scope}"), &percent(volume), &class);
}

/// How loud it is right now. Only its width changes later.
fn meter(name: &str, page: &mut Page) {
    let class = "w-full h-1 rounded-full bg-fg/10 overflow-clip pointer-events-none";
    page.view(&format!("meter-{name}"), class, |page| {
        let bar = [
            val("class", "h-full rounded-full bg-success"),
            val("width", "0%"),
        ];
        page.put("view", &format!("bar-{name}"), &bar);
    });
}

fn device_card(app: &App, is_output: bool) -> Part {
    let (name, title, sign) = match is_output {
        true => ("output", "Output", OUTPUT),
        false => ("input", "Input", INPUT),
    };
    let model = &app.model;
    Part::new("form-group", name, |id, page| {
        form::card(id, title, page, |page| {
            let devices: Vec<_> = model.devices(is_output).collect();
            let chosen = model.usual(is_output).or(devices.first().copied());
            let Some(chosen) = chosen else {
                let text = if is_output {
                    "No output devices"
                } else {
                    "No input devices"
                };
                form::plain_row(&format!("{name}-none"), page, |page| {
                    page.text(&format!("{name}-none-text"), text, "text-sm text-fg-muted");
                });
                return;
            };
            form::row_with_icon(
                &format!("{name}-device"),
                sign,
                "Device",
                "",
                page,
                |page| {
                    let options = options(devices.iter().copied());
                    select_as_wide(
                        &format!("choose-{name}"),
                        &options,
                        &chosen.id,
                        "w-64",
                        page,
                    );
                },
            );
            if chosen.is_fixed {
                let note = "This device has no volume control";
                form::row(&format!("{name}-volume"), "Volume", note, page, |_| ());
                return;
            }
            form::plain_row(&format!("{name}-volume"), page, |page| {
                page.view(&format!("{name}-line"), LINE_CLASS, |page| {
                    page.view(
                        &format!("{name}-what"),
                        "w-full @xl:flex-1 min-w-0 flex-col gap-1.5",
                        |page| {
                            page.text(
                                &format!("{name}-label"),
                                "Volume",
                                "text-sm skin-form-label",
                            );
                            if app.hears(is_output) {
                                meter(name, page);
                            }
                        },
                    );
                    volume(&chosen.id, chosen.volume, chosen.is_muted, page);
                });
            });
        });
    })
}

/// A line for each device
fn options<'a>(devices: impl Iterator<Item = &'a Device>) -> String {
    let lines = devices.map(|d| format!("{}={}", d.id, d.name.replace(char::is_control, " ")));
    lines.collect::<Vec<_>>().join("\n")
}

/// Where an app plays to or records from. `choice` is `None` if that isn't the same for all that it plays.
fn device_menu(model: &Model, scope: &str, is_output: bool, choice: Option<&str>, page: &mut Page) {
    let default = match model.usual(is_output) {
        Some(device) => format!("Default ({})", device.name.replace(char::is_control, " ")),
        None => "Default".to_owned(),
    };
    let mut lines = format!("default={default}\n{}", options(model.devices(is_output)));
    if choice.is_none() {
        lines.push_str("\nmixed=Multiple Devices");
    }
    let choice = choice.unwrap_or("mixed");
    select_as_wide(
        &format!("to-{scope}"),
        &lines,
        choice,
        "w-full @xl:w-44 shrink-0",
        page,
    );
}

fn group_card(app: &App, id: &str, title: &str, groups: &[Group]) -> Part {
    let is_fixed = groups.iter().any(|g| g.first().is_fixed);
    let note = match is_fixed {
        true => "Changing the volume and device of individual apps isn’t supported on macOS yet.",
        false => "",
    };
    // All names begin at the same place.
    let has_more = !is_fixed && groups.iter().any(|g| g.streams.len() > 1);
    Part::new("form-group", id, |id, page| {
        form::card_with_note(id, title, note, page, |page| {
            if groups.is_empty() {
                form::plain_row("nobody", page, |page| {
                    page.text(
                        "nobody-text",
                        "No apps are playing audio",
                        "text-sm text-fg-muted",
                    );
                });
            }
            for group in groups {
                let is_open = app.open.contains(&group.first().id);
                group_row(app, group, has_more, is_open, page);
                if is_open && group.streams.len() > 1 {
                    for stream in &group.streams {
                        stream_row(app, stream, page);
                    }
                }
            }
        });
    })
}

fn group_row(app: &App, group: &Group, has_more: bool, is_open: bool, page: &mut Page) {
    let first = group.first();
    let id = &first.id;
    let count = group.streams.len();
    let note = match count {
        1 => cut(&first.detail, 100),
        count if !first.is_fixed => format!("{count} streams"),
        _ => String::new(),
    };
    form::plain_row(&format!("app-{id}"), page, |page| {
        page.view(&format!("app-{id}-line"), LINE_CLASS, |page| {
            let head = "w-full @xl:flex-1 min-w-0 flex-row items-center gap-3";
            page.view(&format!("app-{id}-head"), head, |page| {
                if has_more {
                    page.row_button(&format!("open-{id}"), (count > 1).then_some(is_open));
                }
                icon(&format!("app-{id}-icon"), &first.icon, "24", page);
                let has_meter = app.hears(first.is_output) && first.is_output;
                what(&format!("app-{id}"), &first.name, &note, page, |page| {
                    if has_meter {
                        meter(&format!("all-{id}"), page);
                    }
                });
            });
            if !first.is_fixed {
                let scope = format!("all-{id}");
                volume(&scope, group.volume(), group.is_muted(), page);
                device_menu(&app.model, &scope, first.is_output, group.choice(), page);
            }
        });
    });
}

/// One of several that an app plays
fn stream_row(app: &App, stream: &Stream, page: &mut Page) {
    let id = &stream.id;
    let name = if stream.detail.is_empty() {
        &stream.name
    } else {
        &stream.detail
    };
    form::plain_row(&format!("one-{id}"), page, |page| {
        let row = format!("{LINE_CLASS} pl-6 @xl:pl-14");
        page.view(&format!("one-{id}-line"), &row, |page| {
            let head = "w-full @xl:flex-1 min-w-0 flex-row";
            page.view(&format!("one-{id}-head"), head, |page| {
                what(&format!("one-{id}"), &cut(name, 100), "", page, |page| {
                    if app.hears(stream.is_output) && stream.is_output {
                        meter(id, page);
                    }
                });
            });
            volume(id, stream.volume, stream.is_muted, page);
            device_menu(
                &app.model,
                id,
                stream.is_output,
                Some(stream.choice()),
                page,
            );
        });
    });
}

fn what(id: &str, name: &str, note: &str, page: &mut Page, below: impl FnOnce(&mut Page)) {
    page.view(
        &format!("{id}-what"),
        "flex-1 min-w-0 flex-col gap-1",
        |page| {
            page.text(
                &format!("{id}-label"),
                name,
                "text-sm skin-form-label truncate w-full",
            );
            if !note.is_empty() {
                page.text(
                    &format!("{id}-note"),
                    note,
                    "text-xs skin-form-note truncate w-full",
                );
            }
            below(page);
        },
    );
}

/// The bars that there are now, each with what it shows. Their IDs are `bar-` and the name.
pub fn bars(app: &App) -> Vec<(String, Vec<String>)> {
    let model = &app.model;
    let mut all = Vec::new();
    if app.mode() == Mode::Switchboard {
        return all;
    }
    for (is_output, name) in [(true, "output"), (false, "input")] {
        let first = || model.devices(is_output).next();
        let device = model.usual(is_output).or_else(first);
        let device = device.filter(|d| !d.is_fixed && app.hears(is_output));
        all.extend(device.map(|d| (name.to_owned(), vec![d.id.clone()])));
    }
    if !app.hears(true) {
        return all;
    }
    for group in model.groups(true).iter().filter(|g| !g.first().is_fixed) {
        let id = &group.first().id;
        let ids = group.streams.iter().map(|s| s.id.clone());
        all.push((format!("all-{id}"), ids.collect()));
        if app.open.contains(id) && group.streams.len() > 1 {
            let each = group.streams.iter();
            all.extend(each.map(|s| (s.id.clone(), vec![s.id.clone()])));
        }
    }
    all
}

// -- The switchboard -----------------------------------------------------------

fn place(x: f64, y: f64, width: f64, height: f64, class: &str) -> [Prop; 5] {
    [
        val("class", class),
        val("left", format!("{x:.1}")),
        val("top", format!("{y:.1}")),
        val("width", format!("{width:.1}")),
        val("height", format!("{height:.1}")),
    ]
}

fn cards(app: &App) -> Vec<Part> {
    let board = &app.board;
    let target = app.pull.as_ref().and_then(|p| p.target);
    let titles = [
        ("left", "Sources", board::SIDE),
        ("right", "Destinations", 0.0),
    ];
    let titles = titles.map(|(side, title, x)| {
        let x = if side == "left" {
            x
        } else {
            right_side(board, app.size.width)
        };
        Part::new("view", format!("title-of-{side}"), |id, page| {
            let place = place(x, 16.0, board.wide, 20.0, "absolute flex-row items-center");
            page.put_with("view", id, &place, |page| {
                page.text(
                    &format!("{id}-text"),
                    title,
                    "text-xs font-semibold text-fg-muted",
                );
            });
        })
    });
    let cards = board.cards.iter().enumerate();
    titles
        .into_iter()
        .chain(cards.map(|(i, _)| card(board, i, target)))
        .collect()
}

fn right_side(board: &Board, width: f64) -> f64 {
    let card = board.cards.iter().find(|c| !c.is_left);
    card.map_or(width - board::SIDE - board.wide, |c| c.at.0)
}

fn card(board: &Board, index: usize, target: Option<usize>) -> Part {
    let card = &board.cards[index];
    let side = if card.is_left { "from" } else { "to" };
    let is_target = target.is_some_and(|t| board.sockets[t].of == index);
    Part::new("view", format!("{side}-{}", card.id), |id, page| {
        let border = if is_target {
            "border-accent"
        } else {
            "border-line"
        };
        let class = format!("absolute rounded-card border bg-raised {border}");
        let around = place(card.at.0, card.at.1, board.wide, card.height, &class);
        page.put_with("view", id, &around, |page| {
            let head_class = match board.wide < 180.0 {
                true => "absolute flex-row items-center gap-1.5 px-2.5",
                false => "absolute flex-row items-center gap-2.5 px-4",
            };
            let head = place(0.0, 0.0, board.wide - 2.0, board::CARD.1 - 2.0, head_class);
            page.put_with("view", &format!("{id}-head"), &head, |page| {
                icon(&format!("{id}-icon"), &card.icon, "24", page);
                page.view(&format!("{id}-what"), "flex-1 min-w-0 flex-col", |page| {
                    let class = "text-sm text-fg truncate w-full";
                    page.text(&format!("{id}-name"), &cut(&card.title, 80), class);
                    if !card.detail.is_empty() {
                        let class = "text-xs text-fg-muted truncate w-full";
                        page.text(&format!("{id}-detail"), &cut(&card.detail, 80), class);
                    }
                });
            });
            let sockets = board.sockets.iter().enumerate();
            for (i, _) in sockets.filter(|(_, s)| s.of == index) {
                socket(board, i, target == Some(i), page);
            }
        });
    })
}

fn socket(board: &Board, index: usize, is_target: bool, page: &mut Page) {
    const WIDE: f64 = 12.0;
    let socket = &board.sockets[index];
    let card = &board.cards[socket.of];
    let id = format!(
        "socket-{}-{}",
        if socket.is_out { "out" } else { "in" },
        socket.id
    );
    // In the card, which has a border
    let (x, y) = (socket.at.0 - card.at.0 - 1.0, socket.at.1 - card.at.1 - 1.0);
    if !socket.label.is_empty() {
        let side = if socket.is_out {
            "justify-end"
        } else {
            "justify-start"
        };
        let class = format!("absolute flex-row items-center px-4 {side}");
        let wide = board.wide - 2.0;
        let line = place(0.0, y - board::ROW / 2.0, wide, board::ROW, &class);
        page.put_with("view", &format!("{id}-line"), &line, |page| {
            page.text(
                &format!("{id}-label"),
                &cut(&socket.label, 40),
                "text-xs text-fg-muted",
            );
        });
    }
    let border = if is_target {
        "border-accent"
    } else {
        "border-line-strong"
    };
    let class = format!("absolute rounded-full border-2 bg-field {border}");
    let half = WIDE / 2.0;
    page.put("view", &id, &place(x - half, y - half, WIDE, WIDE, &class));
}

pub fn color(board: &Board, socket: usize) -> [u8; 3] {
    COLORS[board.color_of(socket) % COLORS.len()]
}

// -- Menus ---------------------------------------------------------------------

/// Whether something is on, for what can be
fn is_on(app: &App, name: &str) -> Option<bool> {
    match name {
        "channels" => Some(app.settings.is("channels")),
        "mute" => Some(app.model.usual(true).is_some_and(|d| d.is_muted)),
        _ => Mode::by_name(name).map(|m| m == app.mode()),
    }
}

pub fn can(app: &App, name: &str) -> bool {
    let is_board = app.mode() == Mode::Switchboard;
    match name {
        "switchboard" => app.model.can_link,
        "channels" => is_board,
        "delete" => is_board && app.picked_cable().is_some(),
        "louder" | "quieter" | "mute" => app.model.usual(true).is_some_and(|d| !d.is_fixed),
        _ => true,
    }
}

fn titles(app: &App) -> Vec<Part> {
    let menus = MENUS.iter().map(|(title, items)| {
        Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with("menu-item", id, &byo_kit::bar::title(title), |page| {
                for (i, (name, label, keys)) in items.iter().enumerate() {
                    if *name == "-" {
                        let line = [val("type", "separator")];
                        page.put("menu-item", &format!("line-{title}-{i}"), &line);
                        continue;
                    }
                    let label = match *name {
                        "full" if app.is_full => "Exit Full Screen",
                        _ => label,
                    };
                    let mut props = vec![val("label", label)];
                    props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                    if let Some(is_on) = is_on(app, name) {
                        let is_mode = Mode::by_name(name).is_some();
                        props.push(val("type", if is_mode { "radio" } else { "checkbox" }));
                        flag_if(&mut props, "checked", is_on);
                    }
                    flag_if(&mut props, "disabled", !can(app, name));
                    page.put("menu-item", &format!("menu-{name}"), &props);
                }
            });
        })
    });
    menus.collect()
}
