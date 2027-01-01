//! The page “On-Screen Keyboard”. What each setting does is in `services/keyboard/KEYBOARD.md`.

use byo::Prop;
use byo_kit::component::{self, list};
use byo_kit::form::{Moves, card_in_order, movable_row, remove, reordered};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::devices;
use crate::layouts;
use crate::parts::{button, card, card_with_note, later, row, select, switch};
use crate::settings::Settings;
use crate::typing::Typing;

const AUTO: &str = "auto";

/// Keys with several letters each, in the list of arrangements
const PAD: &str = "pad";

/// Languages without Latin letters that can have those, see `pads.rs` of the keyboard
const PADS: [&str; 6] = ["ru", "uk", "bg", "bg-phonetic", "el", "he"];

/// What knows which words fit a sentence
const MODEL: &str = "language-model";

/// What can only be on or off: the key, what it is called, and a hint
type Switch = (&'static str, &'static str, &'static str);

const PHRASES: [Switch; 1] = [(
    "phrases",
    tr_later!("Suggest phrases"),
    tr_later!("Shows several words at once if they are likely to come next"),
)];

const WORDS: [Switch; 9] = [
    (
        "suggestions",
        tr_later!("Suggestions"),
        tr_later!("Shows words above the keys. Touch and hold one to remove it"),
    ),
    ("corrections", tr_later!("Auto-correction"), ""),
    ("emoji-suggestions", tr_later!("Suggest emoji"), ""),
    (
        "multilingual",
        tr_later!("Combine languages"),
        tr_later!("Suggests words in all languages that you have added"),
    ),
    (
        "swipe",
        tr_later!("Slide to type"),
        tr_later!("Slide from letter to letter to write a word"),
    ),
    (
        "learn",
        tr_later!("Learn new words"),
        tr_later!("Words stay on this device"),
    ),
    ("capitals", tr_later!("Auto-capitalization"), ""),
    (
        "full-stops",
        // Translators: Pressing the space bar twice writes a period (.)
        tr_later!("Period shortcut"),
        tr_later!("Press the space bar twice to insert a period"),
    ),
    (
        "smart-punctuation",
        // Translators: Turns straight quotes into curly ones and two hyphens into a dash
        tr_later!("Smart punctuation"),
        tr_later!("Uses typographic quotes and dashes"),
    ),
];

const KEYS: [Switch; 5] = [
    ("number-row", tr_later!("Number row"), ""),
    ("arrows", tr_later!("Arrow keys"), ""),
    ("dictation-key", tr_later!("Dictation key"), ""),
    ("writing-tools", tr_later!("Writing Tools"), ""),
    ("stickers", tr_later!("Stickers"), ""),
];

const FEEDBACK: [Switch; 3] = [
    // Translators: Each letter is shown larger while its key is pressed
    ("previews", tr_later!("Character previews"), ""),
    ("sounds", tr_later!("Key clicks"), ""),
    (
        "haptics",
        tr_later!("Vibration"),
        tr_later!("On devices that can vibrate"),
    ),
];

const PLACES: [(&str, &str); 5] = [
    ("full", tr_later!("Full Width")),
    ("left", tr_later!("Left Hand")),
    ("right", tr_later!("Right Hand")),
    // Translators: The on-screen keyboard in two halves, one for each hand
    ("split", tr_later!("Split")),
    // Translators: The on-screen keyboard floats above everything else
    ("floating", tr_later!("Floating")),
];

/// `full` for a layout without another arrangement, and with it, `dvorak` for `en+dvorak`
fn parts(layout: &str) -> (&str, &str) {
    layout.split_once('+').unwrap_or((layout, ""))
}

fn name_of(language: &str) -> String {
    match language {
        "en" => tr!("English (US)").to_owned(),
        "en-gb" => tr!("English (UK)").to_owned(),
        // The same for the others, with the country or the letters that they are for
        "bg-phonetic" => tr!("Bulgarian (Phonetic)").to_owned(),
        "sr-latn" => tr!("Serbian (Latin)").to_owned(),
        language => byo_kit::language::shown(language),
    }
}

/// Input methods that the keyboard has keys for, which `byo-input` has the list of
const SOURCES: [(&str, &str); 4] = [
    ("pinyin", tr_later!("Chinese, Simplified")),
    ("pinyin-traditional", tr_later!("Chinese, Traditional")),
    ("japanese", tr_later!("Japanese")),
    ("korean", tr_later!("Korean")),
];

/// Those that type letters as they are, in the same list
const PLAIN: [&str; 2] = ["abc", "us-international"];

fn source_name(source: &str) -> Option<&'static str> {
    let found = SOURCES.iter().find(|(id, _)| *id == source);
    found.map(|(_, name)| tr_now!(name))
}

/// What the keyboard has if nobody has chosen anything
fn usual() -> Vec<String> {
    let (keys, language) = match cfg!(test) {
        true => (String::new(), "en_US".to_owned()),
        false => (layouts::of_keyboards(), layouts::language()),
    };
    let all = layouts::guess(&keys, &language);
    all.iter().map(|l| l.id.to_owned()).collect()
}

/// The layouts that there are, chosen or not
fn current(settings: &Settings) -> Vec<String> {
    match layouts::parse(settings.get("keyboard-layouts")) {
        Some(all) => all.iter().map(|l| l.id.to_owned()).collect(),
        None => usual(),
    }
}

/// English, if it is only there because none of the others has the letters for addresses
fn for_latin(layouts: &[String]) -> Option<&'static str> {
    let has_latin = |id: &String| layouts::find(id).is_some_and(|l| l.has_latin());
    (!layouts.iter().any(has_latin)).then_some("en")
}

/// All input sources, also those that the keyboard doesn't know
fn all_sources(settings: &Settings) -> Vec<String> {
    let all = settings.get("input-sources");
    let all = all.split(|c: char| c == ',' || c.is_whitespace());
    let all = all.filter(|s| !s.is_empty());
    all.map(str::to_owned).collect()
}

/// One of the list of keyboards
#[derive(Debug, Clone, PartialEq)]
enum Entry {
    Layout(String),
    Source(String),
}

impl Entry {
    fn row(&self) -> String {
        match self {
            Self::Layout(id) => format!("screen-layout-{}", parts(id).0),
            Self::Source(source) => format!("screen-source-{source}"),
        }
    }
}

/// All keyboards, in the order in which the globe goes through them
fn entries(settings: &Settings) -> Vec<Entry> {
    let mut layouts = Some(current(settings).into_iter().map(Entry::Layout));
    let mut all = Vec::new();
    for source in all_sources(settings) {
        if PLAIN.contains(&source.as_str()) {
            all.extend(layouts.take().into_iter().flatten());
        } else if source_name(&source).is_some() {
            all.push(Entry::Source(source));
        }
    }
    if all.is_empty() {
        all.extend(layouts.into_iter().flatten());
    }
    all
}

/// Save the list. Input sources that the keyboard doesn't know stay, at the end.
fn save(all: &[Entry], settings: &mut Settings, out: &SharedOut) {
    let old = all_sources(settings);
    let plain = old.iter().find(|s| PLAIN.contains(&s.as_str()));
    let plain = plain.map_or(PLAIN[0], String::as_str);
    let (mut layouts, mut sources) = (Vec::new(), Vec::<String>::new());
    for entry in all {
        let source = match entry {
            Entry::Layout(id) => {
                layouts.push(id.clone());
                plain
            }
            Entry::Source(source) => source,
        };
        if !sources.iter().any(|s| s == source) {
            sources.push(source.to_owned());
        }
    }
    let is_ours = |s: &str| PLAIN.contains(&s) || source_name(s).is_some();
    sources.extend(old.iter().filter(|s| !is_ours(s)).cloned());
    if !layouts.is_empty() && layouts != current(settings) {
        save_layouts(&layouts, settings, out);
    }
    if sources != old && !(old.is_empty() && sources == PLAIN[..1]) {
        settings.set_list("input-sources", &sources, out);
    }
}

fn pads(settings: &Settings) -> Vec<String> {
    let all = settings.get("keyboard-pads").split_whitespace();
    all.map(str::to_owned).collect()
}

fn switches(all: &[Switch], settings: &Settings, page: &mut Page) {
    for (key, label, note) in all {
        let name = format!("keyboard-{key}");
        let (label, note) = (tr_now!(label), tr_now!(note));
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

/// How the letters of a language are arranged, or whether there are only a few large keys
fn draw_arrangement(language: &str, arrangement: &str, has_pad: bool, page: &mut Page) {
    let layout = layouts::find(language).filter(|_| source_name(language).is_none());
    let has_latin = layout.is_some_and(|l| l.has_latin());
    let usual = match language {
        "japanese" => Some(tr!("Romaji")),
        "korean" => Some(tr!("Dubeolsik")),
        "pinyin" | "pinyin-traditional" => Some("QWERTY"),
        _ => layouts::usual_name(language),
    };
    let mut options = vec![format!("full={}", usual.unwrap_or(tr!("Full Keyboard")))];
    let others = layouts::others(language).into_iter();
    options.extend(others.map(|(id, name)| format!("{id}={name}")));
    if has_latin || layout.is_none() || PADS.contains(&language) {
        options.push(format!("{PAD}={}", tr!("9 Keys")));
    }
    let value = match arrangement {
        _ if has_pad => PAD,
        // Someone can have written down what is the same as the usual one.
        _ if !options
            .iter()
            .any(|o| o.split_once('=').is_some_and(|(id, _)| id == arrangement)) =>
        {
            "full"
        }
        arrangement => arrangement,
    };
    if options.len() > 1 {
        let id = format!("screen-keys-of-{language}");
        select(&id, &options.join("\n"), value, page);
    }
}

fn draw_keyboards(settings: &Settings, typing: &Typing, page: &mut Page) {
    let (all, pads) = (entries(settings), pads(settings));
    let layouts: Vec<_> = all
        .iter()
        .filter_map(|entry| match entry {
            Entry::Layout(id) => Some(id.clone()),
            Entry::Source(_) => None,
        })
        .collect();
    let latin = for_latin(&layouts).filter(|_| !layouts.is_empty());
    let mut order: Vec<_> = all.iter().map(Entry::row).collect();
    order.extend(latin.map(|id| format!("screen-layout-{id}")));
    order.extend(
        [
            "screen-keys-layout-r",
            "screen-dictionaries",
            "screen-pad-typing-r",
        ]
        .map(str::to_owned),
    );
    card_in_order("screen-layouts", tr!("Keyboards"), &order, page, |page| {
        let is_only = all.len() == 1;
        let moves = if is_only { Moves::No } else { Moves::Yes };
        for entry in &all {
            let (id, language, arrangement, name) = match entry {
                Entry::Layout(id) => {
                    let (language, arrangement) = parts(id);
                    (id, language, arrangement, name_of(language))
                }
                Entry::Source(id) => (
                    id,
                    id.as_str(),
                    "",
                    source_name(id).unwrap_or(id).to_owned(),
                ),
            };
            movable_row(&entry.row(), moves, ("", &name, ""), page, |page| {
                // Next to each other, however little space there is
                let id_of_both = format!("screen-controls-{language}");
                page.view(
                    &id_of_both,
                    "flex-row items-center gap-1 shrink-0",
                    |page| {
                        draw_arrangement(language, arrangement, pads.contains(id), page);
                        remove(&format!("screen-remove-{language}"), &name, is_only, page);
                    },
                );
            });
        }
        if let Some(id) = latin {
            let (row, name) = (format!("screen-layout-{id}"), name_of(id));
            let note = tr!("Always there for addresses and passwords");
            movable_row(&row, Moves::No, ("", &name, note), page, |page| {
                draw_arrangement(id, "", pads.iter().any(|p| p == id), page);
            });
        }
        row(
            "screen-keys-layout-r",
            tr!("Add keyboard"),
            "",
            page,
            |page| {
                let is_there = |id: &str| {
                    let is_it = |entry: &Entry| match entry {
                        Entry::Layout(layout) => parts(layout).0 == id,
                        Entry::Source(source) => source == id,
                    };
                    latin == Some(id) || all.iter().any(is_it)
                };
                let languages = layouts::languages().iter().map(|l| (name_of(l.id), l.id));
                let sources = SOURCES.iter().filter(|_| typing.is_there());
                let sources = sources.map(|(id, name)| (tr_now!(name).to_owned(), *id));
                let mut rest: Vec<_> = languages.chain(sources).collect();
                rest.retain(|(_, id)| !is_there(id));
                rest.sort_by(|a, b| byo_kit::find::compare_names(&a.0, &b.0));
                let options: Vec<_> = rest
                    .iter()
                    .map(|(name, id)| format!("{id}={name}"))
                    .collect();
                select("screen-add", &options.join("\n"), "", page);
            },
        );
        if all.iter().any(|entry| matches!(entry, Entry::Source(_))) {
            typing.draw_missing("screen-dictionaries", "screen-fetch", page);
        }
        if !pads.is_empty() {
            let options = &options(&[
                // Translators: How words are typed on number keys: with one press for each letter (T9)
                ("predictive", tr!("Predictive")),
                ("multitap", tr!("Press Repeatedly")),
            ]);
            let label = tr!("Typing with 9 keys");
            choice("pad-typing", label, "", options, settings, page);
        }
    });
    if all.len() + usize::from(latin.is_some()) > 1 {
        let footer = tr!("To switch between keyboards, press the globe key.");
        page.patch("form-group", "screen-layouts", &[val("footer", footer)]);
    }
}

pub fn draw(settings: &Settings, typing: &Typing, page: &mut Page) {
    let note = tr!("For phones and touchscreens");
    card_with_note("screen-keys", "", note, page, |page| {
        let note = match settings.get("keyboard-show") {
            AUTO => tr!("On phones, and elsewhere when you select a text field"),
            "pinned" => tr!("Stays on the screen, even if nothing takes text"),
            _ => "",
        };
        // Translators: A label for when the on-screen keyboard is shown: “Automatic”, “Always”, “Never”
        row(
            "screen-keys-show-r",
            trc!("label", "Show"),
            note,
            page,
            |page| {
                let options = &options(&[
                    ("auto", tr!("Automatic")),
                    ("always", tr!("In Text Fields")),
                    ("pinned", tr!("Always")),
                    ("never", tr!("Never")),
                ]);
                select(
                    "opt-keyboard-show",
                    options,
                    settings.get("keyboard-show"),
                    page,
                );
            },
        );
        row("screen-keys-size-r", tr!("Key size"), "", page, |page| {
            let options = &options(&[
                ("small", tr!("Small")),
                ("normal", tr!("Default")),
                ("large", tr!("Large")),
            ]);
            select(
                "opt-keyboard-size",
                options,
                settings.get("keyboard-size"),
                page,
            );
        });
        choice(
            "place",
            tr!("Position"),
            "",
            &later(&PLACES),
            settings,
            page,
        );
        let note = tr!("While a phone is on its side");
        choice(
            "place-sideways",
            tr!("Position in landscape"),
            note,
            &later(&PLACES),
            settings,
            page,
        );
    });
    draw_keyboards(settings, typing, page);
    card("screen-words", tr!("Typing"), page, |page| {
        switches(&WORDS, settings, page);
        if list::find("words").is_some_and(|words| !words.is_there()) {
            let note = tr!("Download the most common words of about 40 languages");
            row("screen-list-r", tr!("Word lists"), note, page, |page| {
                // Translators: The button that downloads word lists or a model
                button("screen-get-words", tr!("Get…"), "", page);
            });
        }
        match list::find(MODEL).is_some_and(|model| model.is_there()) {
            true => switches(&PHRASES, settings, page),
            // Without it, nothing knows what comes after a word.
            false => {
                let note = tr!(
                    "Download a language model that suggests words that fit the sentence. Nothing you type leaves this device"
                );
                row(
                    "screen-phrases-r",
                    tr!("Smarter suggestions"),
                    note,
                    page,
                    |page| {
                        // Translators: The button that downloads word lists or a model
                        button("screen-get-model", tr!("Get…"), "", page);
                    },
                );
            }
        }
        row("screen-forget-r", tr!("Learned words"), "", page, |page| {
            button("screen-forget", tr!("Clear"), "", page);
        });
        let removed = settings.get("keyboard-never");
        if !removed.is_empty() {
            let note = byo_kit::formats::list(&removed.lines().collect::<Vec<_>>());
            row(
                "screen-never-r",
                tr!("Removed suggestions"),
                &note,
                page,
                |page| {
                    // Translators: Lets the keyboard suggest the removed words again
                    button("screen-suggest-again", tr!("Restore"), "", page);
                },
            );
        }
    });
    // Translators: Keys of a keyboard
    card("screen-more", tr!("Keys"), page, |page| {
        switches(&KEYS, settings, page);
        let note = match settings.get("keyboard-modifiers") {
            AUTO => tr!("In terminals and code editors"),
            _ => "",
        };
        let options = &options(&[
            ("auto", tr!("Automatic")),
            ("always", tr!("Always")),
            ("never", tr!("Never")),
        ]);
        choice(
            "modifiers",
            tr!("Modifier keys"),
            note,
            options,
            settings,
            page,
        );
        let options = &byo_kit::out::options(&[
            ("phone", tr!("1 2 3 on Top")),
            ("calculator", tr!("7 8 9 on Top")),
        ]);
        choice(
            "number-pad",
            tr!("Number keyboard"),
            "",
            options,
            settings,
            page,
        );
        let note = tr!("Moves a pointer with your finger");
        switches(&[("trackpad", tr!("Trackpad"), note)], settings, page);
        let note = tr!("On large screens");
        let options = &byo_kit::out::options(&[
            ("", tr!("None")),
            ("navigation", tr!("Navigation Keys")),
            ("numbers", tr!("Navigation Keys and Number Pad")),
        ]);
        choice(
            "large-keys",
            tr!("Additional keys"),
            note,
            options,
            settings,
            page,
        );
    });
    // Translators: Sounds and vibration when keys are pressed
    card("screen-feedback", tr!("Feedback"), page, |page| {
        switches(&FEEDBACK, settings, page)
    });
    if devices::on_phone() {
        return;
    }
    let note = tr!("A computer keyboard for the mouse or a touchscreen");
    card_with_note(
        "screen-panel",
        trc!("computer", "Desktop"),
        note,
        page,
        |page| {
            switches(&[("panel", tr!("Show keyboard panel"), "")], settings, page);
            let options = &options(&[
                // Translators: The on-screen keyboard floats above everything else
                ("floating", tr!("Floating")),
                ("docked", tr!("Docked")),
                ("screen", tr!("Entire Screen")),
            ]);
            choice(
                "panel-place",
                tr!("Panel position"),
                "",
                options,
                settings,
                page,
            );
            let options = &byo_kit::out::options(&[
                ("", tr!("None")),
                ("navigation", tr!("Navigation Keys")),
                ("numbers", tr!("Navigation Keys and Number Pad")),
            ]);
            choice(
                "panel-keys",
                tr!("Additional panel keys"),
                "",
                options,
                settings,
                page,
            );
            let more = [
                ("function-keys", tr!("Function keys"), ""),
                (
                    "panel-trackpad",
                    tr!("Trackpad below the keys"),
                    tr!("When the panel is docked or fills a screen"),
                ),
            ];
            switches(&more, settings, page);
        },
    );
}

/// Those that there would be anyway aren't written down, so that they still follow the language of the system.
fn save_layouts(all: &[String], settings: &mut Settings, out: &SharedOut) {
    let all = match all == usual() {
        true => AUTO.to_owned(),
        false => all.join(" "),
    };
    settings.set("keyboard-layouts", &all, out);
}

/// Another arrangement of the keys of a language, or of an input method
fn arrange(language: &str, value: &str, settings: &mut Settings, out: &SharedOut) {
    let mut id = language.to_owned();
    if source_name(language).is_none() {
        let mut all = current(settings);
        if !matches!(value, PAD | "full") {
            id = format!("{language}+{value}");
        }
        match all.iter_mut().find(|l| parts(l).0 == language) {
            Some(layout) => layout.clone_from(&id),
            // That is the English one that is there for addresses.
            None => all.push(id.clone()),
        }
        if all != current(settings) {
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
            let new = get(props, "value").unwrap_or_default();
            let entry = match source_name(new) {
                Some(_) => Entry::Source(new.to_owned()),
                None if layouts::find(new).is_some() => Entry::Layout(new.to_owned()),
                None => return true,
            };
            let mut all = entries(settings);
            if all.contains(&entry) {
                return true;
            }
            // Layouts are next to each other.
            let last = all.iter().rposition(|e| matches!(e, Entry::Layout(_)));
            let at = last.filter(|_| matches!(entry, Entry::Layout(_)));
            all.insert(at.map_or(all.len(), |at| at + 1), entry);
            save(&all, settings, out);
        }
        ("reorder", "screen-layouts") => {
            let (order, _) = reordered(props);
            let mut all = entries(settings);
            all.sort_by_key(|e| order.iter().position(|row| *row == e.row()));
            save(&all, settings, out);
        }
        ("press", "screen-get-words") => component::show("words", out),
        ("press", "screen-get-model") => component::show(MODEL, out),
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
            let mut all = entries(settings);
            all.retain(|entry| match entry {
                Entry::Layout(id) => parts(id).0 != gone,
                Entry::Source(source) => source != gone,
            });
            // Otherwise, there would be nothing to type with.
            if !all.is_empty() {
                save(&all, settings, out);
            }
        }
        _ => return false,
    }
    true
}
