//! The page “On-Screen Keyboard”. What each setting does is in `services/keyboard/KEYBOARD.md`.

use byo::Prop;
use byo_kit::component::{self, list};
use byo_kit::form::{Moves, card_in_order, movable_row, remove, reordered};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::devices;
use crate::layouts;
use crate::parts::{button, card, card_with_note, row, select, switch};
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
    "Suggest phrases",
    "Shows several words at once if they are likely to come next",
)];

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

/// Input methods that the keyboard has keys for, which `byo-input` has the list of
const SOURCES: [(&str, &str); 4] = [
    ("pinyin", "Chinese, Simplified"),
    ("pinyin-traditional", "Chinese, Traditional"),
    ("japanese", "Japanese"),
    ("korean", "Korean"),
];

/// Those that type letters as they are, in the same list
const PLAIN: [&str; 2] = ["abc", "us-international"];

fn source_name(source: &str) -> Option<&'static str> {
    let found = SOURCES.iter().find(|(id, _)| *id == source);
    found.map(|(_, name)| *name)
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
        "japanese" => Some("Romaji"),
        "korean" => Some("Dubeolsik"),
        "pinyin" | "pinyin-traditional" => Some("QWERTY"),
        _ => layouts::usual_name(language),
    };
    let mut options = vec![format!("full={}", usual.unwrap_or("Full Keyboard"))];
    let others = layouts::others(language).into_iter();
    options.extend(others.map(|(id, name)| format!("{id}={name}")));
    if has_latin || layout.is_none() || PADS.contains(&language) {
        options.push(format!("{PAD}=9 Keys"));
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
    card_in_order("screen-layouts", "Keyboards", &order, page, |page| {
        let is_only = all.len() == 1;
        let moves = if is_only { Moves::No } else { Moves::Yes };
        for entry in &all {
            let (id, language, arrangement, name) = match entry {
                Entry::Layout(id) => {
                    let (language, arrangement) = parts(id);
                    (id, language, arrangement, name_of(language))
                }
                Entry::Source(id) => (id, id.as_str(), "", source_name(id).unwrap_or(id)),
            };
            movable_row(&entry.row(), moves, ("", name, ""), page, |page| {
                // Next to each other, however little space there is
                let id_of_both = format!("screen-controls-{language}");
                page.view(
                    &id_of_both,
                    "flex-row items-center gap-1 shrink-0",
                    |page| {
                        draw_arrangement(language, arrangement, pads.contains(id), page);
                        remove(&format!("screen-remove-{language}"), name, is_only, page);
                    },
                );
            });
        }
        if let Some(id) = latin {
            let (row, name) = (format!("screen-layout-{id}"), name_of(id));
            let note = "Always there for addresses and passwords";
            movable_row(&row, Moves::No, ("", name, note), page, |page| {
                draw_arrangement(id, "", pads.iter().any(|p| p == id), page);
            });
        }
        row("screen-keys-layout-r", "Add keyboard", "", page, |page| {
            let is_there = |id: &str| {
                let is_it = |entry: &Entry| match entry {
                    Entry::Layout(layout) => parts(layout).0 == id,
                    Entry::Source(source) => source == id,
                };
                latin == Some(id) || all.iter().any(is_it)
            };
            let languages = layouts::languages().iter().map(|l| (l.english, l.id));
            let sources = SOURCES.iter().filter(|_| typing.is_there());
            let sources = sources.map(|(id, name)| (*name, *id));
            let mut rest: Vec<_> = languages.chain(sources).collect();
            rest.retain(|(_, id)| !is_there(id));
            rest.sort_unstable();
            let options: Vec<_> = rest
                .iter()
                .map(|(name, id)| format!("{id}={name}"))
                .collect();
            select("screen-add", &options.join("\n"), "", page);
        });
        if all.iter().any(|entry| matches!(entry, Entry::Source(_))) {
            typing.draw_missing("screen-dictionaries", "screen-fetch", page);
        }
        if !pads.is_empty() {
            let options = "predictive=Predictive\nmultitap=Press Repeatedly";
            let label = "Typing with 9 keys";
            choice("pad-typing", label, "", options, settings, page);
        }
    });
    if all.len() + usize::from(latin.is_some()) > 1 {
        let footer = "To switch between keyboards, press the globe key.";
        page.patch("form-group", "screen-layouts", &[val("footer", footer)]);
    }
}

pub fn draw(settings: &Settings, typing: &Typing, page: &mut Page) {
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
    draw_keyboards(settings, typing, page);
    card("screen-words", "Typing", page, |page| {
        switches(&WORDS, settings, page);
        if list::find("words").is_some_and(|words| !words.is_there()) {
            let note = "Download the most common words of about 40 languages";
            row("screen-list-r", "Word lists", note, page, |page| {
                button("screen-get-words", "Get…", "", page);
            });
        }
        match list::find(MODEL).is_some_and(|model| model.is_there()) {
            true => switches(&PHRASES, settings, page),
            // Without it, nothing knows what comes after a word.
            false => {
                let note = "Download a language model that suggests words that fit the sentence. Nothing you type leaves this device";
                row(
                    "screen-phrases-r",
                    "Smarter suggestions",
                    note,
                    page,
                    |page| {
                        button("screen-get-model", "Get…", "", page);
                    },
                );
            }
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
