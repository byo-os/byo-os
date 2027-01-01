//! The page “On-Screen Keyboard”. What each setting does is in `services/keyboard/KEYBOARD.md`.

use byo::Prop;
use byo_kit::component::{self, list};
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::devices;
use crate::layouts::{self, ARRANGEMENTS};
use crate::parts::{button, card, card_with_note, row, select, switch};
use crate::settings::Settings;

const AUTO: &str = "auto";

/// Keys with several letters each, in the list of arrangements
const PAD: &str = "pad";

/// Languages without Latin letters that can have those, see `pads.rs` of the keyboard
const PADS: [&str; 6] = ["ru", "uk", "bg", "bg-phonetic", "el", "he"];

/// What can only be on or off: the key, what it is called, and a hint
type Switch = (&'static str, &'static str, &'static str);

const WORDS: [Switch; 9] = [
    (
        "suggestions",
        "Suggestions",
        "Shows words above the keys. Touch and hold one to remove it",
    ),
    ("corrections", "Auto-correction", ""),
    ("emoji-suggestions", "Suggest emoji", ""),
    (
        "multilingual",
        "Combine languages",
        "Suggests words in all languages that you have added",
    ),
    (
        "swipe",
        "Slide to type",
        "Slide from letter to letter to write a word",
    ),
    ("learn", "Learn new words", "Words stay on this device"),
    ("capitals", "Auto-capitalization", ""),
    (
        "full-stops",
        "Period shortcut",
        "Press the space bar twice to insert a period",
    ),
    (
        "smart-punctuation",
        "Smart punctuation",
        "Uses typographic quotes and dashes",
    ),
];

const KEYS: [Switch; 5] = [
    ("number-row", "Number row", ""),
    ("arrows", "Arrow keys", ""),
    ("dictation-key", "Dictation key", ""),
    ("writing-tools", "Writing Tools", ""),
    ("stickers", "Stickers", ""),
];

const FEEDBACK: [Switch; 3] = [
    ("previews", "Character previews", ""),
    ("sounds", "Key clicks", ""),
    ("haptics", "Vibration", "On devices that can vibrate"),
];

const PLACES: &str =
    "full=Full Width\nleft=Left Hand\nright=Right Hand\nsplit=Split\nfloating=Floating";

/// `full` for a layout without another arrangement, and with it, `dvorak` for `en+dvorak`
fn parts(layout: &str) -> (&str, &str) {
    layout.split_once('+').unwrap_or((layout, ""))
}

fn name_of(language: &str) -> &str {
    layouts::find(language).map_or(language, |l| l.english)
}

/// Those that someone has chosen, or none if that is up to the computer
fn chosen(settings: &Settings) -> Vec<String> {
    let all = settings.get("keyboard-layouts").split_whitespace();
    all.filter(|l| *l != AUTO).map(str::to_owned).collect()
}

/// Input methods that can have a few large keys, too
fn sources(settings: &Settings) -> Vec<(&str, &'static str)> {
    let all = settings
        .get("input-sources")
        .split(|c: char| c == ',' || c.is_whitespace());
    let name = |source: &str| match source {
        "japanese" => Some("Japanese"),
        "korean" => Some("Korean"),
        "pinyin" => Some("Chinese, Simplified"),
        "pinyin-traditional" => Some("Chinese, Traditional"),
        _ => None,
    };
    all.filter_map(|s| Some((s, name(s)?))).collect()
}

fn pads(settings: &Settings) -> Vec<String> {
    let all = settings.get("keyboard-pads").split_whitespace();
    all.map(str::to_owned).collect()
}

fn switches(all: &[Switch], settings: &Settings, page: &mut Page) {
    for (key, label, note) in all {
        let name = format!("keyboard-{key}");
        row(&format!("screen-{key}-r"), label, note, page, |page| {
            switch(&format!("opt-{name}"), settings.is(&name), page);
        });
    }
}

fn choice(key: &str, label: &str, note: &str, options: &str, settings: &Settings, page: &mut Page) {
    let name = format!("keyboard-{key}");
    row(&format!("screen-{key}-r"), label, note, page, |page| {
        select(&format!("opt-{name}"), options, settings.get(&name), page);
    });
}

fn draw_layouts(settings: &Settings, page: &mut Page) {
    let (chosen, pads) = (chosen(settings), pads(settings));
    for id in &chosen {
        let (language, arrangement) = parts(id);
        let name = name_of(language);
        row(
            &format!("screen-layout-{language}"),
            name,
            "",
            page,
            |page| {
                let layout = layouts::find(language);
                let has_pad = layout.is_some_and(|l| l.has_latin()) || PADS.contains(&language);
                let mut options = vec!["full=Standard".to_owned()];
                if layout.is_some_and(|l| l.has_latin()) {
                    options.extend(
                        ARRANGEMENTS
                            .iter()
                            .map(|(id, name, _)| format!("{id}={name}")),
                    );
                }
                if has_pad {
                    options.push(format!("{PAD}=9 Keys"));
                }
                let value = match arrangement {
                    _ if pads.iter().any(|p| p == id) => PAD,
                    "" => "full",
                    arrangement => arrangement,
                };
                if options.len() > 1 {
                    select(
                        &format!("screen-keys-of-{language}"),
                        &options.join("\n"),
                        value,
                        page,
                    );
                }
                byo_kit::form::remove(&format!("screen-remove-{language}"), name, false, page);
            },
        );
    }
    for (source, name) in sources(settings) {
        row(&format!("screen-source-{source}"), name, "", page, |page| {
            let value = if pads.iter().any(|p| p == source) {
                PAD
            } else {
                "full"
            };
            let options = format!("full=Standard\n{PAD}=9 Keys");
            select(&format!("screen-keys-of-{source}"), &options, value, page);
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
        let is_new = |id: &str| !chosen.iter().any(|c| parts(c).0 == id);
        let mut rest: Vec<_> = (layouts::languages().iter())
            .filter(|l| is_new(l.id))
            .map(|l| (l.english, l.id))
            .collect();
        rest.sort_unstable();
        let mut options: Vec<_> = rest
            .iter()
            .map(|(name, id)| format!("{id}={name}"))
            .collect();
        let value = match chosen.is_empty() {
            true => {
                options.insert(0, "auto=Automatic".to_owned());
                AUTO
            }
            false => "",
        };
        select("screen-add", &options.join("\n"), value, page);
    });
    if !pads.is_empty() {
        let options = "predictive=Predictive\nmultitap=Press Repeatedly";
        choice(
            "pad-typing",
            "Typing with 9 keys",
            "",
            options,
            settings,
            page,
        );
    }
}

pub fn draw(settings: &Settings, page: &mut Page) {
    let note = "For phones and touchscreens";
    card_with_note("screen-keys", "", note, page, |page| {
        let note = match settings.get("keyboard-show") {
            AUTO => "On phones, and elsewhere when you select a text field",
            "pinned" => "Stays on the screen, even if nothing takes text",
            _ => "",
        };
        row("screen-keys-show-r", "Show", note, page, |page| {
            let options = "auto=Automatic\nalways=In Text Fields\npinned=Always\nnever=Never";
            select(
                "opt-keyboard-show",
                options,
                settings.get("keyboard-show"),
                page,
            );
        });
        row("screen-keys-size-r", "Key size", "", page, |page| {
            let options = "small=Small\nnormal=Default\nlarge=Large";
            select(
                "opt-keyboard-size",
                options,
                settings.get("keyboard-size"),
                page,
            );
        });
        choice("place", "Position", "", PLACES, settings, page);
        let note = "While a phone is on its side";
        choice(
            "place-sideways",
            "Position in landscape",
            note,
            PLACES,
            settings,
            page,
        );
    });
    card("screen-layouts", "Layouts", page, |page| {
        draw_layouts(settings, page)
    });
    card("screen-words", "Typing", page, |page| {
        switches(&WORDS, settings, page);
        if list::find("words").is_some_and(|words| !words.is_there()) {
            let note = "Download the most common words of about 40 languages";
            row("screen-list-r", "Word lists", note, page, |page| {
                button("screen-get-words", "Get…", "", page);
            });
        }
        row("screen-forget-r", "Learned words", "", page, |page| {
            button("screen-forget", "Clear", "", page);
        });
        let removed = settings.get("keyboard-never");
        if !removed.is_empty() {
            let note = removed.lines().collect::<Vec<_>>().join(", ");
            row(
                "screen-never-r",
                "Removed suggestions",
                &note,
                page,
                |page| {
                    button("screen-suggest-again", "Restore", "", page);
                },
            );
        }
    });
    card("screen-more", "Keys", page, |page| {
        switches(&KEYS, settings, page);
        let note = match settings.get("keyboard-modifiers") {
            AUTO => "In terminals and code editors",
            _ => "",
        };
        let options = "auto=Automatic\nalways=Always\nnever=Never";
        choice("modifiers", "Modifier keys", note, options, settings, page);
        let options = "phone=1 2 3 on Top\ncalculator=7 8 9 on Top";
        choice("number-pad", "Number keyboard", "", options, settings, page);
        let note = "Moves a pointer with your finger";
        switches(&[("trackpad", "Trackpad", note)], settings, page);
        let note = "On large screens";
        let options = "=None\nnavigation=Navigation Keys\nnumbers=Navigation Keys and Number Pad";
        choice(
            "large-keys",
            "Additional keys",
            note,
            options,
            settings,
            page,
        );
    });
    card("screen-feedback", "Feedback", page, |page| {
        switches(&FEEDBACK, settings, page)
    });
    if devices::on_phone() {
        return;
    }
    let note = "A computer keyboard for the mouse or a touchscreen";
    card_with_note("screen-panel", "Desktop", note, page, |page| {
        switches(&[("panel", "Show keyboard panel", "")], settings, page);
        let options = "floating=Floating\ndocked=Docked\nscreen=Entire Screen";
        choice("panel-place", "Panel position", "", options, settings, page);
        let options = "=None\nnavigation=Navigation Keys\nnumbers=Navigation Keys and Number Pad";
        choice(
            "panel-keys",
            "Additional panel keys",
            "",
            options,
            settings,
            page,
        );
        let more = [
            ("function-keys", "Function keys", ""),
            (
                "panel-trackpad",
                "Trackpad below the keys",
                "When the panel is docked or fills a screen",
            ),
        ];
        switches(&more, settings, page);
    });
}

fn save_layouts(all: &[String], settings: &mut Settings, out: &SharedOut) {
    let all = match all.is_empty() {
        true => AUTO.to_owned(),
        false => all.join(" "),
    };
    settings.set("keyboard-layouts", &all, out);
}

/// Another arrangement of the keys of a language, or of an input method
fn arrange(language: &str, value: &str, settings: &mut Settings, out: &SharedOut) {
    let mut all = chosen(settings);
    let mut id = language.to_owned();
    if let Some(layout) = all.iter_mut().find(|l| parts(l).0 == language) {
        if !matches!(value, PAD | "full") {
            id = format!("{language}+{value}");
        }
        if *layout != id {
            layout.clone_from(&id);
            save_layouts(&all, settings, out);
        }
    }
    let old = pads(settings);
    let mut pads = old.clone();
    pads.retain(|p| parts(p).0 != language);
    if value == PAD {
        pads.push(id);
    }
    if pads != old {
        settings.set("keyboard-pads", &pads.join(" "), out);
    }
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
        ("change", "screen-add") => {
            let new = get(props, "value").unwrap_or(AUTO);
            let mut all = chosen(settings);
            if new != AUTO && !new.is_empty() && !all.iter().any(|l| l == new) {
                all.push(new.to_owned());
                save_layouts(&all, settings, out);
            }
        }
        ("press", "screen-get-words") => component::show("words", out),
        ("press", "screen-forget") => {
            out.batch(|em| em.message("forget", "keyboard:screen-keys", &[]));
        }
        ("press", "screen-suggest-again") => settings.set("keyboard-never", "", out),
        ("change", id) => {
            let Some(language) = id.strip_prefix("screen-keys-of-") else {
                return false;
            };
            arrange(
                language,
                get(props, "value").unwrap_or_default(),
                settings,
                out,
            );
        }
        ("press", id) => {
            let Some(gone) = id.strip_prefix("screen-remove-") else {
                return false;
            };
            let mut all = chosen(settings);
            all.retain(|l| parts(l).0 != gone);
            save_layouts(&all, settings, out);
        }
        _ => return false,
    }
    true
}
