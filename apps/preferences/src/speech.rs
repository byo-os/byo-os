//! “Dictation” and “Spoken Text”: writing by speaking, and having text read aloud. `byo-dictation` and `byo-speech` do that.

use byo::{Command, Prop};
use byo_kit::formats;
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::parts::{button, card, later, row, select, switch, with_own};
use crate::settings::Settings;

pub const NAME: &str = "speech";
pub const DICTATION: &str = "dictation";
pub const OBSERVED: [&str; 2] = ["speech", "dictation"];

/// Long enough to try out other rates meanwhile
const SAMPLE: &str = tr_later!(
    "The quick brown fox jumps over the lazy dog. Then it rests in the shade of an old tree for a while, \
                      and thinks about the way home."
);

const KEYS: [(&str, &str); 3] = [
    ("Control*2", tr_later!("Press Control Twice")),
    ("Alt*2", tr_later!("Press Alt Twice")),
    ("none", tr_later!("Off")),
];

const ENGINES: [(&str, &str); 3] = [
    ("whisper", "Whisper"),
    // Translators: A kind of dictation that writes words while someone speaks
    ("live", tr_later!("Live")),
    ("online", tr_later!("Online Service")),
];

const MODELS: [(&str, &str); 3] = [
    // Translators: A speech model that is fast, but makes more mistakes
    ("fast", tr_later!("Fast")),
    // Translators: A speech model that is neither the fastest nor the most accurate
    ("balanced", tr_later!("Balanced")),
    ("accurate", tr_later!("Accurate")),
];

const LIVE_MODELS: [(&str, &str); 2] = [
    // Translators: A speech model that is fast, but makes more mistakes
    ("fast", tr_later!("Fast")),
    // Translators: A speech model that makes few mistakes
    ("accurate", tr_later!("Accurate")),
];

const RATES: [&str; 8] = ["0.5", "0.75", "1", "1.25", "1.5", "2", "2.5", "3"];

/// What the two services say. `None` for one that isn't there
#[derive(Default)]
pub struct Speech {
    reader: Option<Reader>,
    /// The languages of the one that listens, with a `code=name` in each line
    languages: Option<String>,
    /// Where it is
    listener: String,
}

struct Reader {
    place: String,
    /// The same with voices
    voices: String,
    is_speaking: bool,
}

impl Speech {
    pub fn can_read(&self) -> bool {
        self.reader.is_some()
    }

    /// With a `voice=name` in each line, if there is anyone who reads
    pub fn voices(&self) -> Option<&str> {
        self.reader.as_ref().map(|r| r.voices.as_str())
    }

    pub fn can_listen(&self) -> bool {
        self.languages.is_some()
    }

    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, props } => {
                let text = |name| get(&props, name).unwrap_or_default().to_owned();
                if kind == "dictation" {
                    self.languages = Some(text("languages"));
                    self.listener = id.to_string();
                } else {
                    self.reader = Some(Reader {
                        place: id.to_string(),
                        voices: text("voices"),
                        is_speaking: byo_kit::props::has(&props, "speaking"),
                    });
                }
            }
            Command::Destroy { kind, .. } if kind == "dictation" => self.languages = None,
            Command::Destroy { .. } => self.reader = None,
            _ => {}
        }
    }

    /// The page is shown. There may be new voices since the last time.
    pub fn enter(&self, out: &SharedOut) {
        self.say("look", &[], out);
    }

    fn say(&self, what: &str, props: &[Prop], out: &SharedOut) {
        if let Some(reader) = &self.reader {
            out.batch(|em| em.message(what, &reader.place, props));
        }
    }

    /// The page “Dictation”
    pub fn draw_dictation(&self, settings: &Settings, page: &mut Page) {
        if let Some(languages) = &self.languages {
            card("dictation", "", page, |page| {
                draw_dictation(languages, settings, page);
            });
        }
    }

    /// The page “Spoken Text”
    pub fn draw(&self, settings: &Settings, page: &mut Page) {
        if let Some(reader) = &self.reader {
            card("spoken", "", page, |page| {
                draw_spoken(reader, settings, page);
            });
        }
    }

    /// Returns whether it was about this. The rest are settings.
    pub fn event(
        &self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &Settings,
        out: &SharedOut,
    ) -> bool {
        match (kind, id) {
            ("press", "speech-sample") => {
                // It is about the voice, also if that is one for another language.
                let voice = settings.get("speech-voice");
                let mut sample = vec![val("text", tr_now!(SAMPLE)), val("voice", voice)];
                sample.extend(get(props, "seat").map(|s| val("seat", s)));
                self.say("speak", &sample, out);
            }
            ("press", "speech-stop") => self.say("stop", &[], out),
            ("press", "dictation-set-up") if self.can_listen() => {
                // It has the window for that itself, as only what someone presses there can allow anything.
                let seat: Vec<Prop> = get(props, "seat")
                    .map(|s| val("seat", s))
                    .into_iter()
                    .collect();
                out.batch(|em| em.message("set-up", &self.listener, &seat));
            }
            _ => return false,
        }
        true
    }
}

fn draw_dictation(languages: &str, settings: &Settings, page: &mut Page) {
    let engine = settings.get("dictation-engine");
    let server = settings.get("dictation-address");
    let server = server.split_once("://").map_or(server, |(_, rest)| rest);
    let sent = tr!("What you say is sent to {server}", server);
    let note = match engine {
        "online" => sent.as_str(),
        _ => tr!("What you say is turned into text on this computer and isn’t sent anywhere"),
    };
    let is_on = settings.is("dictation-enabled");
    row(
        "dictation-enabled-r",
        tr!("Use the microphone for dictation"),
        note,
        page,
        |page| {
            switch("opt-dictation-enabled", is_on, page);
        },
    );
    // Translators: The keys that start dictation
    row("dictation-shortcut-r", tr!("Shortcut"), "", page, |page| {
        let keys = settings.get("dictation-shortcut");
        let options = with_own(&later(&KEYS), keys, || keys.to_owned());
        select("opt-dictation-shortcut", &options, keys, page);
    });
    row("dictation-language-r", tr!("Language"), "", page, |page| {
        let language = settings.get("dictation-language");
        let own = options(&[
            ("system", tr!("System Language")),
            ("auto", tr!("Detect Automatically")),
            ("-", ""),
        ]);
        let options = format!("{own}\n{languages}");
        let options = with_own(&options, language, || language.to_owned());
        select("opt-dictation-language", &options, language, page);
    });
    let note = match engine {
        "live" => tr!("Text appears while you speak"),
        "online" => tr!("Requires an account with the service"),
        _ => {
            tr!(
                "Text appears while you speak if your computer is fast enough, and after each sentence otherwise"
            )
        }
    };
    row(
        "dictation-engine-r",
        tr!("Speech recognition"),
        note,
        page,
        |page| {
            let options = with_own(&later(&ENGINES), engine, || engine.to_owned());
            select("opt-dictation-engine", &options, engine, page);
        },
    );
    let model = |name: &str, options: &[(&str, &str)], note: &str, page: &mut Page| {
        row(
            "dictation-model-r",
            trc!("AI", "Model"),
            note,
            page,
            |page| {
                let model = settings.get(name);
                let options = with_own(&later(options), model, || model.to_owned());
                select(&format!("opt-{name}"), &options, model, page);
            },
        );
    };
    match engine {
        "live" => {
            let note = tr!(
                "Fast is only for English, German and Spanish. Other languages always use Accurate."
            );
            model("dictation-live-model", &LIVE_MODELS, note, page);
        }
        "online" => row("dictation-model-r", tr!("Server"), server, page, |page| {
            button("dictation-set-up", tr!("Set Up…"), "default", page);
        }),
        _ => model(
            "dictation-model",
            &MODELS,
            tr!("Accurate needs a fast computer"),
            page,
        ),
    }
}

fn draw_spoken(reader: &Reader, settings: &Settings, page: &mut Page) {
    row("speech-voice-r", tr!("Voice"), "", page, |page| {
        let voice = settings.get("speech-voice");
        let own = options(&[("auto", tr!("Automatic")), ("-", "")]);
        let options = format!("{own}\n{}", reader.voices);
        let options = with_own(&options, voice, || tr!("Not Installed").to_owned());
        select("opt-speech-voice", options.trim_end(), voice, page);
    });
    row("speech-rate-r", tr!("Speaking rate"), "", page, |page| {
        let rate = settings.get("speech-rate");
        let times = |rate: &str| match rate.parse() {
            Ok(number) => format!("{}×", formats::number(number, 2)),
            Err(_) => format!("{rate}×"),
        };
        let all = RATES.map(|rate| format!("{rate}={}", times(rate)));
        let options = with_own(&all.join("\n"), rate, || times(rate));
        select("opt-speech-rate", &options, rate, page);
    });
    // Whoever changes the rate meanwhile hears that at once.
    row(
        "speech-sample-r",
        // Translators: A label next to a button that plays how the voice sounds
        trc!("sound", "Sample"),
        "",
        page,
        |page| match reader.is_speaking {
            true => button("speech-stop", tr!("Stop"), "default", page),
            false => button("speech-sample", tr!("Play"), "default", page),
        },
    );
    row(
        "speech-controls-r",
        tr!("Show controls while speaking"),
        "",
        page,
        |page| {
            switch("opt-speech-controls", settings.is("speech-controls"), page);
        },
    );
}
