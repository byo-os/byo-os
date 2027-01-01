//! What only a phone has: the home screen, and the keyboard on the screen. What a display is used as is in `screens.rs`.
//! See `services/PHONES.md`.

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;
use byo_kit::tr;

use crate::devices;
use crate::parts::{card, card_with_note, row, select, switch};
use crate::settings::Settings;

pub const NAME: &str = "home";

/// The layouts of the keyboard on the screen, see `services/keyboard/KEYBOARD.md`
const LAYOUTS: [&str; 12] = [
    "en", "en-gb", "da", "de", "es", "fi", "fr", "it", "no", "pt", "pt-br", "sv",
];

fn name_of(layout: &str) -> String {
    match layout {
        "en" => tr!("English (US)").to_owned(),
        "en-gb" => tr!("English (UK)").to_owned(),
        "pt-br" => byo_kit::language::shown("pt-BR"),
        other => byo_kit::language::shown(other),
    }
}

const AUTO: &str = "auto";

/// The page “Home Screen”
pub fn draw(settings: &Settings, page: &mut Page) {
    card("home", "", page, |page| {
        let note = tr!("The first apps kept in the dock are shown");
        row("home-dock-r", tr!("Apps in the dock"), note, page, |page| {
            let options = &options(&[
                ("0", tr!("None")),
                ("1", "1"),
                ("2", "2"),
                ("3", "3"),
                ("4", "4"),
            ]);
            select(
                "opt-home-dock-size",
                options,
                settings.get("home-dock-size"),
                page,
            );
        });
        let note = tr!("Moves all apps back and removes folders");
        row("home-reset-r", tr!("Default layout"), note, page, |page| {
            let mut props = vec![val("label", tr!("Reset Home Screen")), val("size", "sm")];
            flag_if(&mut props, "disabled", !is_arranged(settings));
            page.put("button", "home-reset", &props);
        });
    });
}

/// Whether someone has moved apps on the home screen
fn is_arranged(settings: &Settings) -> bool {
    !settings.get("home-pages").is_empty()
}

/// Those that someone has chosen, or none if that is up to the computer
fn layouts(settings: &Settings) -> Vec<&str> {
    let all = settings.get("keyboard-layouts").split_whitespace();
    all.filter(|l| *l != AUTO).collect()
}

/// The page “On-Screen Keyboard”
pub fn draw_keyboard(settings: &Settings, page: &mut Page) {
    let note = tr!("For phones and touchscreens");
    card_with_note("screen-keys", "", note, page, |page| {
        let shows = settings.get("keyboard-show");
        let note = match shows {
            AUTO => tr!("On phones, and elsewhere when you select a text field"),
            _ => "",
        };
        row("screen-keys-show-r", tr!("Show"), note, page, |page| {
            let options = &options(&[
                ("auto", tr!("Automatic")),
                ("always", tr!("Always")),
                ("never", tr!("Never")),
            ]);
            select("opt-keyboard-show", options, shows, page);
        });
        let chosen = layouts(settings);
        for id in &chosen {
            let name = &name_of(id);
            row(&format!("screen-layout-{id}"), name, "", page, |page| {
                byo_kit::form::remove(&format!("screen-remove-{id}"), name, false, page);
            });
        }
        let (label, note) = match chosen.is_empty() {
            true => (
                tr!("Layout"),
                tr!("Automatic follows the keyboard and language of the system"),
            ),
            false => (tr!("Add layout"), ""),
        };
        row("screen-keys-layout-r", label, note, page, |page| {
            let rest = LAYOUTS.iter().filter(|l| !chosen.contains(l));
            let mut options: Vec<_> = rest.map(|l| format!("{l}={}", name_of(l))).collect();
            let value = match chosen.is_empty() {
                true => {
                    options.insert(0, format!("{AUTO}={}", tr!("Automatic")));
                    AUTO
                }
                false => "",
            };
            select("screen-add", &options.join("\n"), value, page);
        });
        row("screen-keys-size-r", tr!("Key size"), "", page, |page| {
            let options = &options(&[
                ("small", tr!("Small")),
                ("normal", tr!("Default")),
                ("large", tr!("Large")),
            ]);
            let size = settings.get("keyboard-size");
            select("opt-keyboard-size", options, size, page);
        });
        for (key, label, note) in [
            ("capitals", tr!("Auto-capitalization"), ""),
            (
                "full-stops",
                tr!("Period shortcut"),
                tr!("Press the space bar twice to insert a period"),
            ),
            ("previews", tr!("Character previews"), ""),
        ] {
            let name = format!("keyboard-{key}");
            row(&format!("screen-{key}-r"), label, note, page, |page| {
                switch(&format!("opt-{name}"), settings.is(&name), page);
            });
        }
    });
    if devices::on_phone() {
        return;
    }
    let note = tr!("A keyboard for the mouse, in a panel that you can move and resize");
    card_with_note("screen-panel", tr!("Desktop"), note, page, |page| {
        for (key, label) in [
            ("panel", tr!("Show keyboard panel")),
            ("function-keys", tr!("Function keys")),
        ] {
            let name = format!("keyboard-{key}");
            row(&format!("screen-{key}-r"), label, "", page, |page| {
                switch(&format!("opt-{name}"), settings.is(&name), page);
            });
        }
    });
}

/// Returns whether it was about this.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    match (kind, id) {
        ("press", "home-reset") => {
            let mut page = Page::new(());
            Alert::new(tr!("Reset the home screen?"))
                .text(tr!("All apps go back to where they were at first, and folders are removed. The apps stay installed."))
                .danger("reset", tr!("Reset"))
                .cancel()
                .parent("settings")
                .put("home-ask", &mut page);
            page.send(out);
        }
        ("press", "home-ask") => {
            if Answer::of(props).button == "reset" {
                settings.unset("home-pages", out);
            }
            out.batch(|em| em.destroy("alert", id));
        }
        ("change", "screen-add") => {
            let new = get(props, "value").unwrap_or(AUTO);
            let mut all = layouts(settings);
            if new != AUTO && !new.is_empty() && !all.contains(&new) {
                all.push(new);
                let all = all.join(" ");
                settings.set("keyboard-layouts", &all, out);
            }
        }
        ("press", id) => {
            let Some(gone) = id.strip_prefix("screen-remove-") else {
                return false;
            };
            let mut all = layouts(settings);
            all.retain(|l| *l != gone);
            let all = match all.is_empty() {
                true => AUTO.to_owned(),
                false => all.join(" "),
            };
            settings.set("keyboard-layouts", &all, out);
        }
        _ => return false,
    }
    true
}
