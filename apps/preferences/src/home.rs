//! What only a phone has: the home screen, and the keyboard on the screen. What a display is used as is in `screens.rs`.
//! See `services/PHONES.md`.

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, flag_if};
use byo_kit::props::get;

use crate::devices;
use crate::parts::{card, card_with_note, row, select, switch};
use crate::settings::Settings;

pub const NAME: &str = "home";

/// The layouts of the keyboard on the screen, see `services/keyboard/KEYBOARD.md`
const LAYOUTS: [(&str, &str); 12] = [
    ("en", "English (US)"),
    ("en-gb", "English (UK)"),
    ("da", "Danish"),
    ("de", "German"),
    ("es", "Spanish"),
    ("fi", "Finnish"),
    ("fr", "French"),
    ("it", "Italian"),
    ("no", "Norwegian"),
    ("pt", "Portuguese"),
    ("pt-br", "Portuguese (Brazil)"),
    ("sv", "Swedish"),
];

const AUTO: &str = "auto";

/// The page “Home Screen”
pub fn draw(settings: &Settings, page: &mut Page) {
    card("home", "", page, |page| {
        let note = "The first apps kept in the dock are shown";
        row("home-dock-r", "Apps in the dock", note, page, |page| {
            let options = "0=None\n1=1\n2=2\n3=3\n4=4";
            select(
                "opt-home-dock-size",
                options,
                settings.get("home-dock-size"),
                page,
            );
        });
        let note = "Moves all apps back and removes folders";
        row("home-reset-r", "Default layout", note, page, |page| {
            let mut props = vec![val("label", "Reset Home Screen"), val("size", "sm")];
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
    let note = "For phones and touchscreens";
    card_with_note("screen-keys", "", note, page, |page| {
        let shows = settings.get("keyboard-show");
        let note = match shows {
            AUTO => "On phones, and elsewhere when you select a text field",
            _ => "",
        };
        row("screen-keys-show-r", "Show", note, page, |page| {
            let options = "auto=Automatic\nalways=Always\nnever=Never";
            select("opt-keyboard-show", options, shows, page);
        });
        let chosen = layouts(settings);
        for id in &chosen {
            let found = LAYOUTS.iter().find(|(l, _)| l == id);
            let name = found.map_or(*id, |(_, name)| name);
            row(&format!("screen-layout-{id}"), name, "", page, |page| {
                byo_kit::form::remove(&format!("screen-remove-{id}"), name, false, page);
            });
        }
        let (label, note) = match chosen.is_empty() {
            true => (
                "Layout",
                "Automatic follows the keyboard and language of the system",
            ),
            false => ("Add layout", ""),
        };
        row("screen-keys-layout-r", label, note, page, |page| {
            let rest = LAYOUTS.iter().filter(|(l, _)| !chosen.contains(l));
            let mut options: Vec<_> = rest.map(|(l, name)| format!("{l}={name}")).collect();
            let value = match chosen.is_empty() {
                true => {
                    options.insert(0, "auto=Automatic".to_owned());
                    AUTO
                }
                false => "",
            };
            select("screen-add", &options.join("\n"), value, page);
        });
        row("screen-keys-size-r", "Key size", "", page, |page| {
            let options = "small=Small\nnormal=Default\nlarge=Large";
            let size = settings.get("keyboard-size");
            select("opt-keyboard-size", options, size, page);
        });
        for (key, label, note) in [
            ("capitals", "Auto-capitalization", ""),
            (
                "full-stops",
                "Period shortcut",
                "Press the space bar twice to insert a period",
            ),
            ("previews", "Character previews", ""),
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
    let note = "A keyboard for the mouse, in a panel that you can move and resize";
    card_with_note("screen-panel", "Desktop", note, page, |page| {
        for (key, label) in [
            ("panel", "Show keyboard panel"),
            ("function-keys", "Function keys"),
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
            Alert::new("Reset the home screen?")
                .text("All apps go back to where they were at first, and folders are removed. The apps stay installed.")
                .danger("reset", "Reset")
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
