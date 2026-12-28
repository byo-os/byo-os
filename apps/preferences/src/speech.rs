//! “Dictation” and “Spoken Text”: writing by speaking, and having text read aloud. `byo-dictation` and `byo-speech` do that.

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::parts::{button, card, row, select, switch, with_own};
use crate::settings::Settings;

pub const NAME: &str = "speech";
pub const DICTATION: &str = "dictation";
pub const OBSERVED: [&str; 2] = ["speech", "dictation"];

/// Long enough to try out other rates meanwhile
const SAMPLE: &str = "The quick brown fox jumps over the lazy dog. Then it rests in the shade of an old tree for a while, \
                      and thinks about the way home.";

const KEYS: &str = "Control*2=Press Control Twice\nAlt*2=Press Alt Twice\nnone=Off";

const MODELS: &str = "fast=Fast\nbalanced=Balanced\naccurate=Accurate";

const RATES: &str = "0.5=0.5×\n0.75=0.75×\n1=1×\n1.25=1.25×\n1.5=1.5×\n2=2×\n2.5=2.5×\n3=3×";

/// What the two services say. `None` for one that isn't there
#[derive(Default)]
pub struct Speech {
    reader: Option<Reader>,
    /// The languages of the one that listens, with a `code=name` in each line
    languages: Option<String>,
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

    pub fn can_listen(&self) -> bool {
        self.languages.is_some()
    }

    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, props } => {
                let text = |name| get(&props, name).unwrap_or_default().to_owned();
                if kind == "dictation" {
                    self.languages = Some(text("languages"));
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
                let mut sample = vec![val("text", SAMPLE), val("voice", voice)];
                sample.extend(get(props, "seat").map(|s| val("seat", s)));
                self.say("speak", &sample, out);
            }
            ("press", "speech-stop") => self.say("stop", &[], out),
            _ => return false,
        }
        true
    }
}

fn draw_dictation(languages: &str, settings: &Settings, page: &mut Page) {
    let note = "What you say is turned into text on this computer and isn’t sent anywhere";
    let is_on = settings.is("dictation-enabled");
    row(
        "dictation-enabled-r",
        "Use the microphone for dictation",
        note,
        page,
        |page| {
            switch("opt-dictation-enabled", is_on, page);
        },
    );
    row("dictation-shortcut-r", "Shortcut", "", page, |page| {
        let keys = settings.get("dictation-shortcut");
        let options = with_own(KEYS, keys, || keys.to_owned());
        select("opt-dictation-shortcut", &options, keys, page);
    });
    row("dictation-language-r", "Language", "", page, |page| {
        let language = settings.get("dictation-language");
        let options = format!("system=System Language\nauto=Detect Automatically\n{languages}");
        let options = with_own(&options, language, || language.to_owned());
        select("opt-dictation-language", &options, language, page);
    });
    let note = "Accurate needs a fast computer";
    row("dictation-model-r", "Recognition", note, page, |page| {
        let model = settings.get("dictation-model");
        let options = with_own(MODELS, model, || model.to_owned());
        select("opt-dictation-model", &options, model, page);
    });
}

fn draw_spoken(reader: &Reader, settings: &Settings, page: &mut Page) {
    row("speech-voice-r", "Voice", "", page, |page| {
        let voice = settings.get("speech-voice");
        let options = format!("auto=Automatic\n{}", reader.voices);
        let options = with_own(&options, voice, || "Not Installed".to_owned());
        select("opt-speech-voice", options.trim_end(), voice, page);
    });
    row("speech-rate-r", "Speaking rate", "", page, |page| {
        let rate = settings.get("speech-rate");
        let options = with_own(RATES, rate, || format!("{rate}×"));
        select("opt-speech-rate", &options, rate, page);
    });
    // Whoever changes the rate meanwhile hears that at once.
    row("speech-sample-r", "Sample", "", page, |page| {
        match reader.is_speaking {
            true => button("speech-stop", "Stop", "default", page),
            false => button("speech-sample", "Play", "default", page),
        }
    });
    row(
        "speech-controls-r",
        "Show controls while speaking",
        "",
        page,
        |page| {
            switch("opt-speech-controls", settings.is("speech-controls"), page);
        },
    );
}
