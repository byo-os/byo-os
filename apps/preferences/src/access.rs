//! The pages in “Accessibility”. `byo-accessibility` does what they say. Nearly all rows are in [`CARDS`], and change one setting each.

use byo::Prop;
use byo_access::phobias::ALL as PHOBIAS;
use byo_kit::out::{SharedOut, options};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{formats, tr, tr_later, tr_now, trc};

use crate::looks::percent;
use crate::parts::{card_with_note, later, row, select, slider, switch};
use crate::settings::Settings;

pub const READER: &str = "screen-reader";
pub const ZOOM: &str = "zoom";
pub const FILTERS: &str = "color-filters";
pub const KEYS: &str = "sticky-keys";
pub const POINTER: &str = "pointer-control";
pub const CAPTIONS: &str = "live-captions";
pub const VOICE: &str = "voice-control";
pub const SWITCHES: &str = "switch-control";
pub const FOCUS: &str = "distractions";

const ROTOR: &str = "accessibility-reader-rotor";
const HIDDEN: &str = "appearance-phobias";

enum Control {
    Switch,
    Choice(&'static [(&'static str, &'static str)]),
    /// From, to, in steps of
    Slider(f64, f64, f64, Unit),
}

#[derive(Clone, Copy)]
enum Unit {
    Times,
    Percent,
    Milliseconds,
    Seconds,
    Pixels,
    Number,
}

use Control::*;

/// The key, a label and a note
type Row = (&'static str, &'static str, &'static str, Control);

struct Card {
    page: &'static str,
    id: &'static str,
    title: &'static str,
    note: &'static str,
    rows: &'static [Row],
}

/// How long something may take, from fast to slow
const TIMES: (f64, f64, f64) = (0.3, 5.0, 0.1);

static CARDS: [Card; 20] = [
    Card {
        page: READER,
        id: "reader",
        title: "",
        note: "",
        rows: &[
            (
                "reader",
                tr_later!("Screen reader"),
                tr_later!(
                    "Reads what is on the screen aloud. Turn it on or off anywhere with ⌘F5."
                ),
                Switch,
            ),
            (
                "reader-rate",
                tr_later!("Speaking rate"),
                "",
                Slider(0.5, 6.0, 0.25, Unit::Times),
            ),
            (
                "reader-detail",
                tr_later!("Verbosity"),
                tr_later!("“High” also says how to use things."),
                Choice(&[
                    ("low", tr_later!("verbosity", "Low")),
                    ("normal", tr_later!("verbosity", "Medium")),
                    ("high", tr_later!("verbosity", "High")),
                ]),
            ),
            (
                "reader-notifications",
                tr_later!("Read notifications"),
                "",
                Switch,
            ),
            (
                "reader-ring",
                tr_later!("Show a frame around what is read"),
                "",
                Switch,
            ),
            (
                "reader-captions",
                tr_later!("Show captions"),
                tr_later!(
                    "What is read, and the most important keys. Useful for trying out how an app works with the screen reader."
                ),
                Switch,
            ),
        ],
    },
    Card {
        page: READER,
        id: "reader-text",
        title: tr_later!("Text"),
        note: "",
        rows: &[
            (
                "reader-punctuation",
                tr_later!("Punctuation"),
                "",
                Choice(&[
                    ("none", tr_later!("punctuation", "None")),
                    ("some", tr_later!("punctuation", "Some")),
                    ("all", tr_later!("punctuation", "All")),
                ]),
            ),
            (
                "reader-emoji",
                // Translators: How emoji are read aloud
                tr_later!("Emoji"),
                "",
                Choice(&[
                    ("once", tr_later!("Read Repeated Once")),
                    ("all", tr_later!("Read All")),
                    ("none", tr_later!("Don’t Read")),
                ]),
            ),
            (
                "reader-clean",
                tr_later!("Simplify unusual text"),
                tr_later!(
                    "Reads fancy letters, such as those in social media posts, as ordinary ones, and skips decorations."
                ),
                Switch,
            ),
            (
                "reader-longest",
                tr_later!("Shorten long text"),
                "",
                Choice(&[
                    ("300", tr_later!("After 300 Characters")),
                    ("1000", tr_later!("After 1,000 Characters")),
                    ("4000", tr_later!("After 4,000 Characters")),
                    ("0", tr_later!("Never")),
                ]),
            ),
            (
                "reader-typing",
                tr_later!("While typing, read"),
                "",
                Choice(&[
                    ("characters", tr_later!("Characters")),
                    ("words", tr_later!("Words")),
                    ("both", tr_later!("Characters and Words")),
                    ("off", tr_later!("Nothing")),
                ]),
            ),
        ],
    },
    Card {
        page: READER,
        id: "reader-moving",
        title: tr_later!("Navigation"),
        note: "",
        rows: &[
            (
                "reader-modifier",
                tr_later!("Screen reader key"),
                tr_later!("Hold it for commands, such as the arrow keys to move."),
                Choice(&[
                    ("CapsLock Insert", tr_later!("Caps Lock or Insert")),
                    ("CapsLock", tr_later!("Caps Lock")),
                    ("Insert", tr_later!("key", "Insert")),
                    ("Ctrl+Alt", tr_later!("Control and Option")),
                ]),
            ),
            (
                "reader-navigation",
                tr_later!("Move through"),
                tr_later!("With groups, you enter a list or toolbar to get to what is in it."),
                Choice(&[
                    ("flat", tr_later!("All Items")),
                    ("groups", tr_later!("Groups")),
                ]),
            ),
            (
                "reader-quick-keys",
                tr_later!("Single-letter navigation"),
                tr_later!(
                    "On websites, press H for headings, K for links, B for buttons and so on."
                ),
                Switch,
            ),
            (
                "reader-touch",
                tr_later!("Touch gestures"),
                tr_later!(
                    "Drag to hear what is below your finger, swipe to move, and double-tap to select."
                ),
                Switch,
            ),
            ("bridge", tr_later!("Read Wayland and X11 apps"), "", Switch),
        ],
    },
    Card {
        page: ZOOM,
        id: "zoom",
        title: tr_later!("Zoom"),
        note: "",
        rows: &[
            (
                "zoom",
                tr_later!("Zoom"),
                tr_later!("Turn it on or off anywhere with ⌥⌘8, and change it with ⌥⌘= and ⌥⌘-."),
                Switch,
            ),
            (
                "zoom-kind",
                tr_later!("Zoom style"),
                "",
                Choice(&[
                    ("full", tr_later!("Full Screen")),
                    ("lens", tr_later!("Magnifying Lens")),
                    ("docked", tr_later!("zoom", "Docked")),
                ]),
            ),
            (
                "zoom-scale",
                tr_later!("Magnification"),
                "",
                Slider(1.25, 15.0, 0.25, Unit::Times),
            ),
            (
                "zoom-filter",
                tr_later!("Zoom filter"),
                "",
                Choice(&[
                    ("", tr_later!("filter", "None")),
                    ("grayscale", tr_later!("Grayscale")),
                    ("invert", tr_later!("Inverted")),
                    ("grayscale invert", tr_later!("Inverted Grayscale")),
                    ("smart-invert", tr_later!("Smart Invert")),
                ]),
            ),
            (
                "zoom-follow",
                tr_later!("Follow keyboard focus"),
                tr_later!("Shows where you type."),
                Switch,
            ),
            ("zoom-smooth", tr_later!("Smooth images"), "", Switch),
        ],
    },
    Card {
        page: ZOOM,
        id: "hover",
        title: tr_later!("Hover"),
        note: "",
        rows: &[
            (
                "hover-text",
                tr_later!("Hover Text"),
                tr_later!("Shows a large version of the text below the pointer."),
                Switch,
            ),
            (
                "hover-typing",
                tr_later!("Hover Typing"),
                tr_later!("Shows a large version of what you type."),
                Switch,
            ),
            (
                "hover-color",
                tr_later!("Hover Color"),
                tr_later!("Shows the name of the color below the pointer."),
                Switch,
            ),
            (
                "hover-size",
                tr_later!("Hover text size"),
                "",
                Slider(18.0, 96.0, 2.0, Unit::Pixels),
            ),
        ],
    },
    Card {
        page: FILTERS,
        id: "invert",
        title: "",
        note: "",
        rows: &[
            (
                "invert",
                tr_later!("Invert colors"),
                tr_later!("“Smart” leaves images, videos and icons as they are."),
                Choice(&[
                    ("", tr_later!("Off")),
                    ("smart", tr_later!("invert colors", "Smart")),
                    ("all", tr_later!("invert colors", "Classic")),
                ]),
            ),
            (
                "white-point",
                tr_later!("White point"),
                tr_later!("Makes bright colors less intense."),
                Slider(0.1, 1.0, 0.05, Unit::Percent),
            ),
        ],
    },
    Card {
        page: FILTERS,
        id: "filters",
        title: tr_later!("Color Filters"),
        note: "",
        rows: &[
            (
                "color-filter",
                tr_later!("Filter"),
                "",
                Choice(&[
                    ("", tr_later!("Off")),
                    ("grayscale", tr_later!("Grayscale")),
                    ("protanopia", tr_later!("Red/Green (Protanopia)")),
                    ("deuteranopia", tr_later!("Green/Red (Deuteranopia)")),
                    ("tritanopia", tr_later!("Blue/Yellow (Tritanopia)")),
                    ("tint", tr_later!("Color Tint")),
                ]),
            ),
            (
                "color-intensity",
                tr_later!("Intensity"),
                "",
                Slider(0.1, 1.0, 0.05, Unit::Percent),
            ),
            (
                "color-tint",
                tr_later!("Tint color"),
                "",
                Choice(&[
                    ("#ff3b30", tr_later!("color", "Red")),
                    ("#ff9500", tr_later!("color", "Orange")),
                    ("#ffcc00", tr_later!("color", "Yellow")),
                    ("#34c759", tr_later!("color", "Green")),
                    ("#007aff", tr_later!("color", "Blue")),
                    ("#af52de", tr_later!("color", "Purple")),
                ]),
            ),
        ],
    },
    Card {
        page: KEYS,
        id: "sticky",
        title: "",
        note: "",
        rows: &[
            (
                "sticky-keys",
                tr_later!("Sticky Keys"),
                tr_later!(
                    "Press modifier keys one after the other instead of holding them. Press one twice to lock it."
                ),
                Switch,
            ),
            (
                "slow-keys",
                tr_later!("Slow Keys"),
                tr_later!("A key has to be held for a moment before it is typed."),
                Choice(&[
                    ("0", tr_later!("Off")),
                    ("250", tr_later!("delay", "Short")),
                    ("500", tr_later!("delay", "Medium")),
                    ("1000", tr_later!("delay", "Long")),
                ]),
            ),
            (
                "bounce-keys",
                tr_later!("Bounce Keys"),
                tr_later!("Ignores a key that is pressed again right away."),
                Choice(&[
                    ("0", tr_later!("Off")),
                    ("200", tr_later!("delay", "Short")),
                    ("500", tr_later!("delay", "Medium")),
                    ("1000", tr_later!("delay", "Long")),
                ]),
            ),
        ],
    },
    Card {
        page: KEYS,
        id: "repeat",
        title: tr_later!("Key Repeat"),
        note: "",
        rows: &[
            (
                "key-repeat",
                tr_later!("Repeat keys while held"),
                "",
                Switch,
            ),
            (
                "key-repeat-delay",
                tr_later!("Delay until repeat"),
                "",
                Choice(&[
                    ("0", tr_later!("Default")),
                    ("250", tr_later!("delay", "Short")),
                    ("1000", tr_later!("delay", "Long")),
                    ("2000", tr_later!("delay", "Very Long")),
                ]),
            ),
        ],
    },
    Card {
        page: KEYS,
        id: "mouse-keys",
        title: tr_later!("Mouse Keys"),
        note: "",
        rows: &[
            (
                "mouse-keys",
                tr_later!("Mouse Keys"),
                tr_later!("Move the pointer with the number pad. 5 clicks."),
                Switch,
            ),
            (
                "mouse-keys-speed",
                tr_later!("Mouse Keys speed"),
                "",
                Slider(100.0, 2000.0, 100.0, Unit::Number),
            ),
        ],
    },
    Card {
        page: POINTER,
        id: "clicks",
        title: tr_later!("Clicks"),
        note: "",
        rows: &[
            (
                "double-click",
                tr_later!("Double-click interval"),
                tr_later!("How much time there may be between two clicks"),
                Slider(200.0, 2000.0, 50.0, Unit::Milliseconds),
            ),
            (
                "click-distance",
                tr_later!("Ignore small movements while clicking"),
                "",
                Slider(0.0, 40.0, 2.0, Unit::Pixels),
            ),
        ],
    },
    Card {
        page: POINTER,
        id: "steady",
        title: tr_later!("Steady Pointer"),
        note: "",
        rows: &[
            (
                "steady",
                tr_later!("Reduce shaking"),
                tr_later!("Evens out movements of the mouse."),
                Slider(0.0, 1.0, 0.05, Unit::Percent),
            ),
            (
                "hold-still",
                tr_later!("Hold still after clicks"),
                "",
                Slider(0.0, 1000.0, 50.0, Unit::Milliseconds),
            ),
        ],
    },
    Card {
        page: POINTER,
        id: "dwell",
        title: tr_later!("Dwell Control"),
        note: "",
        rows: &[
            (
                "dwell",
                tr_later!("Dwell Control"),
                tr_later!("Clicks when the pointer stays in one place."),
                Switch,
            ),
            (
                "dwell-time",
                tr_later!("Dwell time"),
                "",
                Slider(TIMES.0, TIMES.1, TIMES.2, Unit::Seconds),
            ),
            (
                "dwell-radius",
                tr_later!("Movement tolerance"),
                "",
                Slider(4.0, 60.0, 2.0, Unit::Pixels),
            ),
            (
                "dwell-panel",
                tr_later!("Show panel"),
                tr_later!("For right-clicks, double-clicks and dragging"),
                Switch,
            ),
        ],
    },
    Card {
        page: POINTER,
        id: "head",
        title: tr_later!("Head and Eye Tracking"),
        note: tr_later!("Uses your camera. Pictures never leave this computer and aren’t saved."),
        rows: &[
            (
                "head-pointer",
                tr_later!("Move the pointer with"),
                "",
                Choice(&[
                    ("", tr_later!("Off")),
                    ("head", tr_later!("Head")),
                    ("eyes", tr_later!("Eyes (Experimental)")),
                ]),
            ),
            (
                "head-speed",
                tr_later!("Head pointer speed"),
                "",
                Slider(200.0, 3000.0, 100.0, Unit::Number),
            ),
            (
                "head-gestures",
                tr_later!("Facial gestures"),
                tr_later!(
                    "Smile to click. Tilt your head to the left to double-click, or to the right to right-click."
                ),
                Switch,
            ),
        ],
    },
    Card {
        page: CAPTIONS,
        id: "captions",
        title: "",
        note: tr_later!(
            "Made on this computer with the models for dictation, which may have to be downloaded first. Captions can be wrong, and pause while you dictate or use Voice Control."
        ),
        rows: &[(
            "live-captions",
            tr_later!("Live Captions"),
            tr_later!(
                "Shows what people say in videos, calls and other apps as text at the bottom of the screen."
            ),
            Switch,
        )],
    },
    Card {
        page: VOICE,
        id: "voice",
        title: "",
        note: "",
        rows: &[
            (
                "voice-control",
                tr_later!("Voice Control"),
                tr_later!(
                    "Say what you see, such as “Click Save”, or “Show numbers”. Say “What can I say” for all commands."
                ),
                Switch,
            ),
            (
                "voice-dictation",
                tr_later!("Type what isn’t a command"),
                tr_later!("In text fields"),
                Switch,
            ),
            (
                "voice-labels",
                tr_later!("Always show"),
                "",
                Choice(&[
                    ("", tr_later!("labels", "Nothing")),
                    ("numbers", tr_later!("Item Numbers")),
                    ("names", tr_later!("Item Names")),
                ]),
            ),
        ],
    },
    Card {
        page: SWITCHES,
        id: "switches",
        title: "",
        note: "",
        rows: &[
            (
                "switch-control",
                tr_later!("Switch Control"),
                tr_later!(
                    "Use the computer with one or two keys or buttons. Each item is highlighted in turn until you select one."
                ),
                Switch,
            ),
            (
                "switch-choose",
                tr_later!("Select with"),
                "",
                Choice(&[
                    ("Space", tr_later!("key", "Space")),
                    ("Enter", tr_later!("key", "Return")),
                    ("F7", "F7"),
                    ("F13", "F13"),
                    ("ShiftRight", tr_later!("Right Shift")),
                ]),
            ),
            (
                "switch-next",
                tr_later!("Next item with"),
                "",
                Choice(&[
                    ("", tr_later!("switch", "None")),
                    ("Tab", tr_later!("key", "Tab")),
                    ("Enter", tr_later!("key", "Return")),
                    ("F8", "F8"),
                    ("F14", "F14"),
                ]),
            ),
        ],
    },
    Card {
        page: SWITCHES,
        id: "scanning",
        title: tr_later!("Auto Scanning"),
        note: "",
        rows: &[
            ("switch-auto", tr_later!("Auto scanning"), "", Switch),
            (
                "switch-time",
                tr_later!("Scanning time"),
                "",
                Slider(TIMES.0, TIMES.1, TIMES.2, Unit::Seconds),
            ),
            (
                "switch-rounds",
                tr_later!("Loops"),
                "",
                Slider(1.0, 10.0, 1.0, Unit::Number),
            ),
        ],
    },
    Card {
        page: FOCUS,
        id: "focus-mode",
        title: tr_later!("One Thing at a Time"),
        note: "",
        rows: &[
            (
                "focus-mode",
                tr_later!("Dim everything except"),
                tr_later!("Turn it on or off anywhere with ⌃⌥⌘F."),
                Choice(&[
                    ("", tr_later!("Off")),
                    ("window", tr_later!("Active Window")),
                    ("app", tr_later!("Active App")),
                ]),
            ),
            (
                "focus-dim",
                tr_later!("Dimming"),
                "",
                Slider(0.2, 1.0, 0.05, Unit::Percent),
            ),
            (
                "single-app",
                tr_later!("Single App Mode"),
                tr_later!("Only the app that you use next can be used. Press ⌃⌥Esc to end it."),
                Switch,
            ),
        ],
    },
    Card {
        page: FOCUS,
        id: "motion",
        title: tr_later!("Vehicle Motion Cues"),
        note: "",
        rows: &[
            (
                "motion-cues",
                tr_later!("Vehicle Motion Cues"),
                tr_later!(
                    "Dots at the edges of the screen move with the car, which can help with motion sickness. Needs a motion sensor in this device."
                ),
                Switch,
            ),
            ("motion-cues-more", tr_later!("More dots"), "", Switch),
        ],
    },
];

/// What one can move by with the screen reader
const KINDS: [(&str, &str); 15] = [
    ("headings", tr_later!("Headings")),
    ("links", tr_later!("Links")),
    ("controls", tr_later!("Controls")),
    ("fields", tr_later!("Text Fields")),
    ("landmarks", tr_later!("Sections")),
    ("text", tr_later!("rotor", "Text")),
    ("lists", tr_later!("Lists")),
    ("tables", tr_later!("Tables")),
    ("images", tr_later!("Images")),
    ("lines", tr_later!("Lines")),
    ("words", tr_later!("Words")),
    ("characters", tr_later!("Characters")),
    ("rate", tr_later!("Speaking Rate")),
    ("detail", tr_later!("Verbosity")),
    ("punctuation", tr_later!("Punctuation")),
];

fn name_of(phobia: &str) -> &'static str {
    match phobia {
        "spiders" => tr!("Spiders"),
        "insects" => tr!("Insects and worms"),
        "snakes" => tr!("Snakes"),
        "clowns" => tr!("Clowns"),
        "rodents" => tr!("Mice and rats"),
        "birds" => tr!("Birds"),
        "dogs" => tr!("Dogs"),
        "sharks" => tr!("Sharks and sea creatures"),
        "blood" => tr!("Blood and needles"),
        "death" => tr!("Skulls and ghosts"),
        "holes" => tr!("Clusters of holes"),
        "heights" => tr!("Heights"),
        _ => "",
    }
}

fn write(value: f64, unit: Unit) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    match unit {
        // Translators: How many times as fast or large, such as “2×”
        Unit::Times => tr!("{count}×", count = rounded).to_string(),
        Unit::Percent => percent(value),
        // Translators: Milliseconds
        Unit::Milliseconds => tr!("{count} ms", count = rounded).to_string(),
        // Translators: Seconds
        Unit::Seconds => tr!("{count} s", count = rounded).to_string(),
        // Translators: Pixels
        Unit::Pixels => tr!("{count} px", count = rounded).to_string(),
        Unit::Number => formats::number(rounded, 0),
    }
}

fn is_listed(settings: &Settings, name: &str, id: &str) -> bool {
    let all = settings.get(name).split([' ', ',']);
    all.into_iter().any(|one| one == id)
}

/// Whether a page is on, for the row that leads to it
pub fn is_on(page: &str, settings: &Settings) -> Option<bool> {
    let keys: &[&str] = match page {
        READER => &["reader"],
        ZOOM => &["zoom", "hover-text", "hover-typing", "hover-color"],
        FILTERS => &["invert", "color-filter"],
        KEYS => &["sticky-keys", "slow-keys", "bounce-keys", "mouse-keys"],
        POINTER => &["dwell", "head-pointer"],
        CAPTIONS => &["live-captions"],
        VOICE => &["voice-control"],
        SWITCHES => &["switch-control"],
        FOCUS => &["focus-mode", "single-app", "motion-cues"],
        _ => return None,
    };
    let is_on = |key: &&str| {
        let value = settings.get(&format!("accessibility-{key}"));
        !matches!(value, "" | "0" | "false")
    };
    Some(keys.iter().any(is_on))
}

pub fn draw(name: &str, settings: &Settings, voices: Option<&str>, page: &mut Page) {
    for card in CARDS.iter().filter(|c| c.page == name) {
        let id = format!("access-{}", card.id);
        let here = |text: &'static str| if text.is_empty() { "" } else { tr_now!(text) };
        card_with_note(&id, here(card.title), here(card.note), page, |page| {
            for (key, label, note, control) in card.rows {
                let setting = format!("accessibility-{key}");
                if *key == "color-tint" && settings.get("accessibility-color-filter") != "tint" {
                    continue;
                }
                draw_row(&setting, (label, note), control, settings, page);
            }
            if card.id == "reader" {
                draw_voice(settings, voices, page);
            }
        });
    }
    match name {
        READER => {
            let note = tr!("What you can move by when you turn the rotor, in this order");
            // Translators: What one chooses kinds of things to move by with, as in VoiceOver
            card_with_note("access-rotor", tr!("Rotor"), note, page, |page| {
                for (id, label) in KINDS {
                    row(&format!("rotor-{id}-r"), tr_now!(label), "", page, |page| {
                        switch(&format!("rotor-{id}"), is_listed(settings, ROTOR, id), page);
                    });
                }
            });
        }
        FOCUS => {
            let note = tr!(
                "Hides emoji, and images that are known to show these, such as card backs and online wallpapers. Pictures on websites and in your files aren’t checked."
            );
            card_with_note("access-hidden", tr!("Hide Images Of"), note, page, |page| {
                for phobia in &PHOBIAS {
                    let id = phobia.id;
                    row(&format!("hide-{id}-r"), name_of(id), "", page, |page| {
                        switch(&format!("hide-{id}"), is_listed(settings, HIDDEN, id), page);
                    });
                }
            });
        }
        _ => {}
    }
}

fn draw_voice(settings: &Settings, voices: Option<&str>, page: &mut Page) {
    let note = match voices {
        Some("") => tr!("No voice is installed. Get one in Spoken Text."),
        Some(_) => "",
        None => tr!("byo-speech isn’t running, so nothing can be read aloud."),
    };
    row(
        "reader-voice-r",
        trc!("speech", "Voice"),
        note,
        page,
        |page| {
            let own = options(&[("", tr!("Same as Spoken Text"))]);
            let all = format!("{own}\n{}", voices.unwrap_or_default());
            let id = "accessibility-reader-voice";
            select(&format!("opt-{id}"), &all, settings.get(id), page);
        },
    );
}

fn draw_row(
    setting: &str,
    (label, note): (&'static str, &'static str),
    control: &Control,
    settings: &Settings,
    page: &mut Page,
) {
    let mut note = match note {
        "" => String::new(),
        note => tr_now!(note).to_owned(),
    };
    let value = settings.get(setting);
    let number = value.parse::<f64>().ok().filter(|v| v.is_finite());
    if let Slider(from, _, _, unit) = control {
        let now = write(number.unwrap_or(*from), *unit);
        note = match &*note {
            "" => now,
            note => format!("{now}\n{note}"),
        };
    }
    let id = format!("opt-{setting}");
    row(
        &format!("{setting}-r"),
        tr_now!(label),
        &note,
        page,
        |page| match control {
            Switch => switch(&id, settings.is(setting), page),
            Choice(all) => {
                let is_known = all.iter().any(|(v, _)| *v == value);
                // Someone may have another one in the file.
                let own = (!is_known).then(|| format!("\n{value}={value}"));
                let all = format!("{}{}", later(all), own.unwrap_or_default());
                select(&id, &all, value, page);
            }
            Slider(from, to, step, _) => {
                slider(&id, (*from, *to, *step), number.unwrap_or(*from), page);
            }
        },
    );
}

pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    let parts = id.split_once('-').filter(|_| kind == "change");
    let (setting, order, id): (_, Vec<&str>, _) = match parts {
        Some(("rotor", id)) => (ROTOR, KINDS.iter().map(|(k, _)| *k).collect(), id),
        Some(("hide", id)) => (HIDDEN, PHOBIAS.iter().map(|p| p.id).collect(), id),
        _ => return false,
    };
    if !order.contains(&id) {
        return false;
    }
    let is_on = get(props, "checked") == Some("true");
    let mut all: Vec<&str> = settings.get(setting).split_whitespace().collect();
    all.retain(|one| *one != id);
    if is_on {
        // Where it usually is, and after all that someone has sorted before it
        let place = |id: &str| order.iter().position(|o| *o == id);
        let at = all.iter().position(|one| place(one) > place(id));
        all.insert(at.unwrap_or(all.len()), id);
    }
    settings.set(setting, &all.join(" "), out);
    true
}

#[cfg(test)]
mod tests {
    use byo_kit::out::val;

    use super::*;
    use byo_kit::out::test_out;

    #[test]
    fn every_row_has_a_setting() {
        let (out, take) = test_out();
        let mut settings = Settings::default();
        for (key, .., control) in CARDS.iter().flat_map(|c| c.rows) {
            let name = format!("accessibility-{key}");
            let value = settings.get(&name).to_owned();
            match control {
                Choice(all) => assert!(all.iter().any(|(v, _)| *v == value), "{key}"),
                Slider(from, to, ..) => {
                    let value: f64 = value.parse().unwrap();
                    assert!((*from..=*to).contains(&value), "{key}");
                }
                Switch => assert!(matches!(&*value, "true" | "false"), "{key}"),
            }
        }
        assert_eq!(is_on(ZOOM, &settings), Some(false));
        settings.set("accessibility-zoom", "true", &out);
        assert_eq!(is_on(ZOOM, &settings), Some(true));
        take();
        let on = [val("checked", "true")];
        assert!(event("change", "hide-clowns", &on, &mut settings, &out));
        assert!(event("change", "hide-spiders", &on, &mut settings, &out));
        assert_eq!(settings.get(HIDDEN), "spiders clowns");
        assert!(take().contains(".set set-appearance-phobias value=clowns"));
        let off = [val("checked", "false")];
        assert!(event("change", "rotor-links", &off, &mut settings, &out));
        assert!(settings.get(ROTOR).starts_with("headings controls"));
        assert!(event("change", "rotor-links", &on, &mut settings, &out));
        assert!(settings.get(ROTOR).starts_with("headings links controls"));
        assert!(!event("change", "hide-nothing", &on, &mut settings, &out));
    }

    #[test]
    fn all_pages_can_be_drawn() {
        let settings = Settings::default();
        let pages = [READER, ZOOM, FILTERS, KEYS, POINTER, VOICE, SWITCHES, FOCUS];
        for name in pages {
            let mut page = Page::new(());
            draw(name, &settings, Some("say:Anna=Anna"), &mut page);
            let (out, take) = test_out();
            page.send(&out);
            assert!(take().contains("opt-accessibility-"), "{name}");
        }
    }
}
