//! What the window looks like.

use byo::Prop;
use byo_kit::empty::Empty;
use byo_kit::menus::{self, Items};
use byo_kit::out::{flag, val};
use byo_kit::page::{self, Page, Part, flag_if};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, trc_later};

use super::{APP, App};
use crate::keys::{ARROWS, Held, Key, MEDIA, MODS, TYPING, VOLUME, sign};
use crate::pad;

pub const MENUS: [(&str, Items); 2] = [
    (
        trc_later!("menu", "File"),
        &[("close", tr_later!("Close"), "Ctrl+W")],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("trackpad", tr_later!("Trackpad"), ""),
            ("controller", tr_later!("Game Controller"), ""),
            ("-", "", ""),
            ("keyboard", tr_later!("Text Field"), "Ctrl+K"),
            // Translators: Keys of a keyboard
            ("keys", tr_later!("Keys"), "Ctrl+Shift+K"),
            ("-", "", ""),
            ("pace-slow", tr_later!("Slow Pointer"), ""),
            ("pace-normal", tr_later!("Normal Pointer"), ""),
            ("pace-fast", tr_later!("Fast Pointer"), ""),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Trackpad")),
        val("app-id", APP),
        val("menus", "bar"),
        val("decorations", "overlay"),
        val("width", "460"),
        val("height", "520"),
        val("min-width", "320"),
        val("min-height", "300"),
    ];
    let body = page::window("col", "keydown, blur");
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            let bar = [
                val("name", APP),
                val("window", "w"),
                val(
                    "class",
                    "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar shrink-0",
                ),
            ];
            page.put("toolbar", "bar", &bar);
            let class = "w-full flex-1 min-h-0 flex-col gap-2 px-3 pb-safe-or-3";
            page.view("rest", class, |_| ());
        });
    });
    page.put("menu", "menus", &[val("window", "w")]);
}

pub fn menus(app: &App) -> Vec<Part> {
    menus::draw(byo_kit::here!(), &MENUS, |item| match item.name {
        "keyboard" => {
            item.check(app.has_field);
            item.disable(!app.is_on() || app.is_pad);
        }
        "trackpad" => item.choose(!app.is_pad),
        "controller" => item.choose(app.is_pad),
        "keys" => {
            item.check(app.has_keys);
            item.disable(app.is_pad);
        }
        name => {
            if let Some(pace) = name.strip_prefix("pace-") {
                item.choose(app.pace == pace);
            }
        }
    })
}

pub fn bar(app: &App) -> Vec<Part> {
    let mut parts = Vec::new();
    if !app.devices.is_empty() {
        // Lines and signs of equality would be other options.
        let one = |(id, device): (&String, &super::Device)| {
            format!("{id}={}", device.name.replace(['\n', '='], " "))
        };
        let options: Vec<_> = app.devices.iter().map(one).collect();
        let props = [
            val("options", options.join("\n")),
            val("value", app.device.clone().unwrap_or_default()),
            val("placeholder", tr!("Choose Device")),
            val("variant", "bubble"),
            val("class", "min-w-0 max-w-56"),
        ];
        parts.push(Part::new("toolbar-item", "devices", |id, page| {
            let item = [val("label", tr!("Device")), flag("always")];
            page.put_with("toolbar-item", id, &item, |page| {
                page.put("select", "device", &props);
            });
        }));
    }
    parts.push(Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    }));
    if !app.devices.is_empty() {
        let name = if app.is_pad { "trackpad" } else { "controller" };
        let (icon, label) = match app.is_pad {
            true => (
                "sf:rectangle.and.hand.point.up.left fd:input-touchpad",
                tr!("Trackpad"),
            ),
            false => ("sf:gamecontroller fd:input-gaming", tr!("Game Controller")),
        };
        parts.push(Part::new("button", format!("do-{name}"), |id, page| {
            let props = [
                val("name", "mode"),
                val("icon", icon),
                val("label", label),
                flag("always"),
            ];
            page.put("button", id, &props);
        }));
    }
    if app.is_on() && !app.is_pad {
        parts.push(Part::new("button", "do-keyboard", |id, page| {
            let mut props = vec![
                val("name", "keyboard"),
                val("icon", "sf:keyboard fd:input-keyboard-virtual"),
                val("label", tr!("Text Field")),
                flag("always"),
            ];
            flag_if(&mut props, "selected", app.has_field);
            page.put("button", id, &props);
        }));
    }
    parts
}

pub fn body(app: &App) -> Vec<Part> {
    if app.devices.is_empty() {
        let empty = Empty::new(tr!("No Devices"))
            .icon("sf:rectangle.and.hand.point.up.left fd:input-touchpad")
            .note(tr!("Add a device to control it from here."));
        return vec![empty.part("none")];
    }
    if !app.is_on() {
        return vec![waiting(app).part("wait")];
    }
    if app.is_pad {
        return vec![controller()];
    }
    let mut parts = vec![surface(app)];
    if app.has_field {
        parts.push(field(app));
    }
    if app.has_keys {
        parts.push(keys(app));
    }
    parts
}

/// `pad.rs` draws what is on it.
fn controller() -> Part {
    Part::new("view", pad::VIEW, |id, page| {
        let [class, events, action] =
            byo_pads::draw::touch_props("dir-ltr relative w-full flex-1 min-h-0");
        let events = match get(&[events], "events") {
            Some(events) => val("events", format!("{events}, resize")),
            None => val("events", "resize"),
        };
        let props = [
            class,
            events,
            action,
            val("label", tr!("Game Controller")),
            flag("keep-awake"),
        ];
        page.put("view", id, &props);
    })
}

/// All of it is for fingers. There is only something to read on it if that isn't as good as it should be.
fn surface(app: &App) -> Part {
    let note = match () {
        () if app.state == "lost" => tr!("Reconnecting…"),
        () if app.is_slow => tr!("Slow connection"),
        () => "",
    };
    Part::new("view", "surface", |id, page| {
        let props = [
            val(
                "class",
                "w-full flex-1 min-h-0 flex-col items-center justify-end p-3 rounded-card bg-control \
                 border border-line",
            ),
            val("label", tr!("Trackpad")),
            val(
                "events",
                "pointerdown verbose, pointermove verbose, pointerup verbose, pointercancel verbose, \
                 lostpointercapture, scroll",
            ),
            val("touch-action", "none"),
            flag("keep-awake"),
        ];
        page.put_with("view", id, &props, |page| {
            if !note.is_empty() {
                page.text(
                    "surface-note",
                    note,
                    "text-sm text-fg-muted pointer-events-none",
                );
            }
        });
    })
}

fn waiting(app: &App) -> Empty {
    let (title, note, can_retry) = app.problem();
    let empty = Empty::new(title).note(note);
    match can_retry {
        true => empty.button("do-retry", tr!("Try Again"), "primary"),
        false => empty,
    }
}

fn field(app: &App) -> Part {
    let id = app.field_id();
    Part::new("view", format!("row-{id}"), |row, page| {
        page.view(row, "w-full shrink-0 flex-row items-center gap-2", |page| {
            let props = [
                val("placeholder", tr!("Type or dictate text")),
                val("enter", "send"),
                val("class", "flex-1 min-w-0"),
                val("events", "input, change"),
                flag("autofocus"),
            ];
            page.put("text-field", &id, &props);
            page.put("button", "do-send", &[val("label", tr!("Send"))]);
        });
    })
}

const ROW: &str = "w-full flex-row gap-1.5";

/// What all keys look like, as those of the calculator
fn look(label: &str) -> Vec<Prop> {
    vec![
        val("label", label),
        val("variant", "bubble"),
        val("size", "lg"),
        val("class", "flex-1 min-w-0 p-0"),
        flag("raised"),
    ]
}

fn button(page: &mut Page, key: &Key) {
    let is_icon = key.sign.starts_with("sf:");
    let mut props = look(key.shown());
    props.extend(is_icon.then(|| val("icon", key.sign)));
    page.put("button", &format!("key-{}", key.name), &props);
}

fn keys(app: &App) -> Part {
    Part::new("view", "keys", |id, page| {
        page.view(id, "w-full shrink-0 flex-col gap-1.5", |page| {
            page.view("keys-type", ROW, |page| {
                let [escape, tab, others @ ..] = &TYPING;
                button(page, escape);
                button(page, tab);
                for (at, one) in MODS.iter().enumerate() {
                    let held = app.mods.held(at);
                    let mut props = look(sign(at, app.style));
                    props.extend((held == Held::Locked).then(|| val("tone", "accent")));
                    flag_if(&mut props, "selected", held == Held::Once);
                    page.put("button", &format!("mod-{}", one.0), &props);
                }
                others.iter().for_each(|key| button(page, key));
            });
            page.view("keys-more", ROW, |page| {
                let all = ARROWS.iter().chain(&MEDIA).chain(&VOLUME);
                all.for_each(|key| button(page, key));
            });
        });
    })
}
