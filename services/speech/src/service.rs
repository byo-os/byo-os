//! What is read aloud, and how far that is. See `SPEECH.md`.

use std::ops::Range;

use byo::{Command, Prop};
use byo_kit::alert::Alert;
use byo_kit::component::items::{self, Item};
use byo_kit::component::list::Entry;
use byo_kit::floating::{self, Floating};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};
use byo_speech::detect;
use byo_speech::language::{self, main_part};
use byo_speech::setup::{self, Outcome, Setup};
use byo_speech::wav::Sound;

use crate::engine::{Voice, choose};
use crate::player;
use crate::text::{Piece, pieces};

const APP: &str = "byo-speech";

/// The object that takes messages
const ID: &str = "main";

/// The one with the voices that Settings can remove, although it doesn't know them
const ITEMS: &str = "installed";

/// The settings, in the domain `speech`, and what they are by default
const SETTINGS: [(&str, &str); 3] = [("voice", "auto"), ("rate", "1"), ("controls", "true")];

/// How fast and slow it can be
const RATES: (f64, f64) = (0.5, 6.0);

/// Those that the buttons go through
const STEPS: [f64; 8] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0];

/// How many sentences are made before they are needed
const AHEAD: usize = 2;

/// How many characters can be seen while they are read
const SHOWN: usize = 44;

/// The small panel with the controls, and how wide it is, so that these fit into it
const PANEL: &str = "speech-panel";
const WIDTH: f64 = 560.0;

/// What takes long, and happens elsewhere. The answers come as [`Input`](crate::Input).
pub trait Work {
    /// Find out which voices there are.
    fn look(&mut self);
    fn make(&mut self, run: u64, index: usize, voice: &Voice, text: &str, rate: f64);
    /// `made` is the rate at which it was made, which can be another one by now.
    fn play(&mut self, run: u64, index: usize, sound: Sound, made: f64, rate: f64);
    /// Go on at another rate, also with what is there already.
    fn set_rate(&mut self, rate: f64);
    fn pause(&mut self);
    fn resume(&mut self);
    fn stop(&mut self);
    /// The voices that aren't components
    fn others(&self) -> Vec<Item>;
    /// Delete one of these.
    fn remove(&mut self, id: &str) -> Result<(), String>;
    /// What can be installed for a language
    fn needed(&self, language: &str) -> Vec<&'static Entry>;
    fn tell(&self) -> setup::Tell;
}

/// What someone wants to have read
#[derive(Debug, Clone, Default)]
struct Wish {
    text: String,
    voice: String,
    language: String,
    rate: Option<f64>,
    seat: String,
    /// The object that is told which word it is
    to: String,
    /// Without a panel, and without saying that there is no voice for a part of it, such as for a screen reader
    is_quiet: bool,
    /// Where to begin, in characters
    start: usize,
}

/// Some of a text that isn't read, as nobody knows its language
struct Missing {
    language: String,
    /// To read the rest of it, from there on
    wish: Wish,
    /// There is something to install for it.
    can_get: bool,
}

/// A text that is being read
struct Reading {
    is_quiet: bool,
    run: u64,
    pieces: Vec<Piece>,
    /// Who reads each of them
    voices: Vec<Voice>,
    rate: f64,
    /// At which each was made, as far as they are
    rates: Vec<f64>,
    to: String,
    /// When each sentence can be heard, in seconds of its sound, once that is there
    loud: Vec<Option<(f64, f64)>>,
    /// Sound that waits for the one before it
    made: Vec<Option<Sound>>,
    /// Which is the next to be made, and to be played
    to_make: usize,
    to_play: usize,
    /// The sentence and word that are heard now
    piece: usize,
    word: usize,
    is_paused: bool,
}

pub struct Service {
    out: SharedOut,
    work: Box<dyn Work>,
    voice: String,
    rate: f64,
    has_controls: bool,
    /// `None` until they are known
    voices: Option<Vec<Voice>>,
    /// What waits for a voice
    waiting: Option<Wish>,
    setup: Option<Setup>,
    missing: Option<Missing>,
    reading: Option<Reading>,
    run: u64,
    /// The numbers of the last events
    seqs: [u64; 2],
    told: Vec<Prop>,
    has_frame: bool,
    drawn: Parts,
}

fn rate_of(text: &str) -> Option<f64> {
    let rate = text.parse().ok().filter(|r: &f64| r.is_finite())?;
    Some(rate.clamp(RATES.0, RATES.1))
}

fn next_rate(now: f64, is_faster: bool) -> Option<f64> {
    match is_faster {
        true => STEPS.into_iter().find(|step| *step > now),
        false => STEPS.into_iter().rev().find(|step| *step < now),
    }
}

/// Where a sentence begins in the whole text
fn start_of(piece: &Piece) -> usize {
    piece.words.first().map_or(0, |w| w.from)
}

/// The language of each sentence, or nothing if nobody knows it. If someone has said it, or wants a certain voice, that counts.
fn languages(wish: &Wish, pieces: &[Piece]) -> Vec<String> {
    if !wish.language.is_empty() || !wish.voice.is_empty() {
        return vec![wish.language.clone(); pieces.len()];
    }
    let paragraphs = detect::paragraphs(&wish.text, &language::system());
    let of = |piece: &Piece| {
        let start = start_of(piece);
        let found = paragraphs.iter().find(|(range, _)| range.contains(&start));
        let code = found.and_then(|(_, code)| *code);
        code.unwrap_or_default().to_owned()
    };
    pieces.iter().map(of).collect()
}

/// The part of a sentence that is shown: as many whole words as there is space for, with the current one among them.
/// Also where that is in it.
fn shown(piece: &Piece, word: usize) -> (String, Range<usize>) {
    let Some(first) = piece.words.first() else {
        return (String::new(), 0..0);
    };
    let word = word.min(piece.words.len() - 1);
    let mut line = 0;
    for (i, w) in piece.words.iter().enumerate().take(word + 1) {
        if w.to - piece.words[line].from > SHOWN {
            line = i;
        }
    }
    let start = piece.words[line].from;
    let fits = |w: &&crate::text::Word| w.to - start <= SHOWN;
    let last = piece.words[line..].iter().take_while(fits).last();
    // A single word can be longer than that.
    let end = last.map_or(start + SHOWN, |w| w.to);
    let text = piece.text.chars().skip(start - first.from);
    let current = piece.words[word];
    let mark = current.from - start..current.to.min(end) - start;
    (text.take(end - start).collect(), mark)
}

impl Service {
    pub fn new(out: SharedOut, work: Box<dyn Work>) -> Self {
        Self {
            out,
            work,
            voice: String::new(),
            rate: 1.0,
            has_controls: true,
            voices: None,
            waiting: None,
            setup: None,
            missing: None,
            reading: None,
            run: 0,
            seqs: [0; 2],
            told: Vec::new(),
            has_frame: false,
            drawn: Parts::default(),
        }
    }

    pub fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out.batch(|em| {
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "speech"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
        self.tell();
        self.work.look();
    }

    /// Whoever shows the settings, or has something to read, knows from this what there is.
    fn tell(&mut self) {
        let mut props = Vec::new();
        if let Some(voices) = &self.voices {
            let lines = voices.iter().map(|v| format!("{}={}", v.id, v.label()));
            props.push(val("voices", lines.collect::<Vec<_>>().join("\n")));
        }
        flag_if(&mut props, "speaking", self.reading.is_some());
        let is_paused = self.reading.as_ref().is_some_and(|r| r.is_paused);
        flag_if(&mut props, "paused", is_paused);
        if props != self.told || self.told.is_empty() {
            self.out.batch(|em| em.upsert("speech", ID, &props));
            self.told = props;
        }
    }

    pub fn looked(&mut self, voices: Vec<Voice>) {
        self.voices = Some(voices);
        self.tell();
        // Translators: The name of the service that reads text aloud
        let others = items::write(
            "voice",
            trc!("reading aloud", "Speech"),
            &self.work.others(),
        );
        self.out.batch(|em| em.upsert(items::TYPE, ITEMS, &others));
        if self.setup.is_none()
            && let Some(wish) = self.waiting.take()
        {
            self.speak(wish);
        }
    }

    // -- Reading -----------------------------------------------------------------

    fn speak(&mut self, wish: Wish) {
        self.stop();
        let Some(voices) = &self.voices else {
            // They are being looked for already.
            self.waiting = Some(wish);
            return;
        };
        let mut pieces = pieces(&wish.text);
        pieces.retain(|p| start_of(p) >= wish.start);
        if pieces.is_empty() {
            return;
        }
        let wanted = if wish.voice.is_empty() {
            &self.voice
        } else {
            &wish.voice
        };
        let languages = languages(&wish, &pieces);
        let found = pieces.into_iter().zip(&languages).map(|(piece, language)| {
            let voice = choose(voices, wanted, language).cloned();
            (piece, voice)
        });
        let found: Vec<_> = found.collect();
        let first = found.iter().position(|(_, voice)| voice.is_none());
        let missing = first.map(|i| (languages[i].clone(), start_of(&found[i].0)));
        let read = found.into_iter().filter_map(|(p, v)| Some((p, v?)));
        let (pieces, voices): (Vec<Piece>, Vec<Voice>) = read.unzip();
        if let Some((language, start)) = missing {
            let can_get = self.can_get(&language);
            // Without any voice, or anything to say about it, there is nothing to choose.
            let is_first = self.voices.as_ref().is_some_and(Vec::is_empty);
            if pieces.is_empty() && (is_first || !can_get) {
                return self.offer(wish, &language);
            }
            self.missing = (!wish.is_quiet).then(|| Missing {
                language,
                wish: Wish {
                    start,
                    ..wish.clone()
                },
                can_get,
            });
        }
        if pieces.is_empty() {
            return;
        }
        self.run += 1;
        self.reading = Some(Reading {
            run: self.run,
            loud: vec![None; pieces.len()],
            made: vec![None; pieces.len()],
            rates: Vec::new(),
            pieces,
            voices,
            rate: wish.rate.unwrap_or(self.rate),
            is_quiet: wish.is_quiet,
            to: wish.to,
            to_make: 0,
            to_play: 0,
            piece: 0,
            word: 0,
            is_paused: false,
        });
        self.make_more();
        self.tell_word();
        self.tell();
    }

    /// Whether there is something to install for a language
    fn can_get(&self, language: &str) -> bool {
        let system = language::system();
        let language = if language.is_empty() {
            system.as_str()
        } else {
            language
        };
        let needed = self.work.needed(language);
        needed.iter().any(|e| !e.is_there())
    }

    /// Nobody can read it. Say what can be installed.
    fn offer(&mut self, wish: Wish, language: &str) {
        if let Some(setup) = &mut self.setup {
            setup.show(&wish.seat, &self.out);
            self.waiting = Some(wish);
            return;
        }
        let system = language::system();
        let language = match language {
            "" => system.as_str(),
            language => language,
        };
        let needed = self.work.needed(language);
        let tell = self.work.tell();
        // Translators: The name of the service that reads text aloud
        self.setup = Setup::open(
            trc!("reading aloud", "Speech"),
            APP,
            needed,
            tell,
            &wish.seat,
            &self.out,
        );
        if self.setup.is_some() {
            self.waiting = Some(wish);
        } else {
            let language = language::shown(&main_part(language));
            self.fail(
                &tr!("There is no voice for {language}.", language),
                &wish.seat,
            );
        }
    }

    fn fail(&self, why: &str, seat: &str) {
        let mut page = Page::new(());
        let mut alert = Alert::new(tr!("The text can’t be read aloud")).text(why);
        if !seat.is_empty() {
            alert = alert.with("seat", seat);
        }
        alert.put("problem", &mut page);
        page.send(&self.out);
    }

    /// Have the next sentences made, a few before they are needed.
    fn make_more(&mut self) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        while reading.to_make < reading.pieces.len() && reading.to_make <= reading.piece + AHEAD {
            let i = reading.to_make;
            let text = &reading.pieces[i].text;
            self.work
                .make(reading.run, i, &reading.voices[i], text, reading.rate);
            reading.rates.push(reading.rate);
            reading.to_make += 1;
        }
    }

    /// The sound of a sentence is there. The order is that of the text, whichever was done first.
    pub fn made(&mut self, run: u64, index: usize, result: Result<Sound, String>) {
        let Some(reading) = self.reading.as_mut().filter(|r| r.run == run) else {
            return;
        };
        match result {
            Ok(sound) => {
                reading.loud[index] = Some(sound.loud());
                reading.made[index] = Some(sound);
            }
            Err(why) => {
                self.stop();
                return self.fail(&why, "");
            }
        }
        while let Some(sound) = reading.made.get_mut(reading.to_play).and_then(Option::take) {
            let made = reading.rates[reading.to_play];
            self.work
                .play(run, reading.to_play, sound, made, reading.rate);
            reading.to_play += 1;
        }
    }

    pub fn heard(&mut self, said: player::Said) {
        let is_ours = |run: u64| self.reading.as_ref().is_some_and(|r| r.run == run);
        match said {
            player::Said::At(run, index, seconds) if is_ours(run) => self.at(index, seconds),
            player::Said::Played(run, index) if is_ours(run) => {
                let count = self.reading.as_ref().map_or(0, |r| r.pieces.len());
                if index + 1 >= count {
                    return self.end();
                }
                if let Some(reading) = &mut self.reading {
                    (reading.piece, reading.word) = (index + 1, 0);
                }
                self.make_more();
                self.tell_word();
            }
            player::Said::Failed(why) => {
                self.stop();
                self.fail(&why, "");
            }
            _ => {}
        }
    }

    fn at(&mut self, index: usize, seconds: f64) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        let (from, to) = reading.loud[index].unwrap_or_default();
        let share = (seconds - from) / (to - from).max(0.001);
        let words = &reading.pieces[index].words;
        let word = words
            .partition_point(|w| w.start <= share)
            .saturating_sub(1);
        if (reading.piece, reading.word) != (index, word) {
            (reading.piece, reading.word) = (index, word);
            self.tell_word();
        }
    }

    /// Tell whoever wanted it which word it is.
    fn tell_word(&mut self) {
        let Some(reading) = self.reading.as_ref().filter(|r| !r.to.is_empty()) else {
            return;
        };
        let Some(word) = reading.pieces[reading.piece].words.get(reading.word) else {
            return;
        };
        let props = [
            val("from", word.from.to_string()),
            val("to", word.to.to_string()),
        ];
        let seq = self.seqs[0];
        self.out
            .batch(|em| em.event("speaking", seq, &reading.to, &props));
        self.seqs[0] += 1;
    }

    /// Something else than before, for what is read now as well
    fn change_rate(&mut self, rate: f64) {
        self.rate = rate;
        if let Some(reading) = self.reading.as_mut().filter(|r| r.rate != rate) {
            reading.rate = rate;
            self.work.set_rate(rate);
        }
    }

    /// The next faster or slower one, which is also kept
    fn step_rate(&mut self, is_faster: bool) {
        let Some(now) = self.reading.as_ref().map(|r| r.rate) else {
            return;
        };
        if let Some(rate) = next_rate(now, is_faster) {
            self.change_rate(rate);
            let value = [val("value", rate.to_string())];
            self.out.batch(|em| em.message("set", "set-rate", &value));
        }
    }

    fn stop(&mut self) {
        self.waiting = None;
        self.missing = None;
        if self.reading.is_some() {
            self.work.stop();
            self.end();
        }
    }

    /// It is over, one way or the other.
    fn end(&mut self) {
        let Some(reading) = self.reading.take() else {
            return;
        };
        if !reading.to.is_empty() {
            let seq = self.seqs[1];
            self.out
                .batch(|em| em.event("spoken", seq, &reading.to, &[] as &[Prop]));
            self.seqs[1] += 1;
        }
        self.tell();
    }

    fn pause(&mut self, is_paused: bool) {
        let Some(reading) = &mut self.reading else {
            return;
        };
        reading.is_paused = is_paused;
        match is_paused {
            true => self.work.pause(),
            false => self.work.resume(),
        }
        self.tell();
    }

    // -- What others say ---------------------------------------------------------

    fn message(&mut self, kind: &str, props: &[Prop]) {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        match kind {
            "speak" => {
                let wish = Wish {
                    text: text("text"),
                    voice: text("voice"),
                    language: text("language"),
                    rate: get(props, "rate").and_then(rate_of),
                    seat: text("seat"),
                    to: text("for"),
                    is_quiet: has(props, "quiet"),
                    start: 0,
                };
                // One could have been removed since then, or be new.
                let has_voice = self.voices.as_ref().is_some_and(|v| !v.is_empty());
                if self.voices.is_some() && !has_voice && self.setup.is_none() {
                    self.stop();
                    self.waiting = Some(wish);
                    return self.work.look();
                }
                self.speak(wish);
            }
            "pause" => self.pause(true),
            "resume" => self.pause(false),
            "stop" => self.stop(),
            "look" => self.work.look(),
            _ => {}
        }
    }

    /// Settings wants to have a voice gone.
    fn remove(&mut self, props: &[Prop]) -> Result<(), String> {
        self.work.remove(get(props, "id").unwrap_or_default())?;
        self.work.look();
        Ok(())
    }

    fn set(&mut self, key: &str, value: &str) {
        match key {
            "voice" => value.clone_into(&mut self.voice),
            "rate" => {
                let rate = rate_of(value).unwrap_or(1.0);
                // One that only this text was to have stays, unless someone has changed the setting.
                if rate != self.rate {
                    self.change_rate(rate);
                }
            }
            "controls" => self.has_controls = value != "false",
            _ => {}
        }
    }

    pub fn heard_setup(&mut self, said: setup::Said) {
        if let Some(setup) = &mut self.setup {
            let outcome = setup.hear(said, &self.out);
            self.go_on(outcome);
        }
    }

    fn go_on(&mut self, outcome: Outcome) {
        match outcome {
            Outcome::Other | Outcome::GoesOn => {}
            Outcome::Done => {
                self.setup = None;
                // What waits is read once they are known.
                self.work.look();
            }
            Outcome::Closed => (self.setup, self.waiting) = (None, None),
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) {
        if let Some(setup) = &mut self.setup {
            let outcome = setup.event(kind, id, props, &self.out);
            self.go_on(outcome);
            if outcome != Outcome::Other {
                return;
            }
        }
        match (kind, id) {
            ("press", "speech-pause") => {
                let is_paused = self.reading.as_ref().is_some_and(|r| r.is_paused);
                self.pause(!is_paused);
            }
            ("press", "speech-stop") | ("close", PANEL) => self.stop(),
            ("press", "speech-slower") => self.step_rate(false),
            ("press", "speech-faster") => self.step_rate(true),
            ("press", "speech-get") => {
                if let Some(Missing { language, wish, .. }) = self.missing.take() {
                    self.stop();
                    self.offer(wish, &language);
                }
            }
            ("press", "problem") => self.out.batch(|em| em.destroy("alert", "problem")),
            ("change", id) => {
                if let Some(key) = id.strip_prefix("set-") {
                    self.set(key, get(props, "value").unwrap_or_default());
                }
            }
            _ => {}
        }
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        if byo_kit::formats::is_new(&commands) && self.voices.is_some() {
            self.tell();
        }
        for command in commands {
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let id = id.rsplit(':').next().unwrap_or(&id);
                    self.event(kind.as_str(), id, &props);
                    let handled = [val("handled", "true")];
                    self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
                }
                Command::Message { kind, props, .. } => self.message(kind.as_str(), &props),
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let is_item = |t: &str| t.rsplit(':').next() == Some(ITEMS);
                    let is_item = targets.iter().any(|t| is_item(t));
                    let error = match kind.as_str() {
                        "remove" if is_item => self.remove(&props).err(),
                        _ => Some("unhandled".to_owned()),
                    };
                    let error = error.map(|e| val("error", e));
                    let error = error.as_slice();
                    self.out.batch(|em| em.response(kind.as_str(), seq, error));
                }
                _ => {}
            }
        }
        self.draw();
    }

    // -- Showing it --------------------------------------------------------------

    pub fn draw(&mut self) {
        let reading = self.reading.as_ref();
        let reading = reading.filter(|r| self.has_controls && !r.is_quiet);
        let missing = self.missing.as_ref();
        if reading.is_none() && missing.is_none() && !self.has_frame {
            return;
        }
        let bar =
            reading.map(|r| Part::new("view", "speech-bar", |id, page| draw_bar(id, r, page)));
        let missing =
            missing.map(|m| Part::new("view", "speech-missing", |id, p| draw_missing(id, m, p)));
        let parts: Vec<Part> = bar.into_iter().chain(missing).collect();
        let mut page = Page::new(());
        match parts.is_empty() {
            false => {
                if !std::mem::replace(&mut self.has_frame, true) {
                    // At the top, as what is dictated is at the bottom
                    let place = Floating {
                        // Translators: The title of a small panel while text is read aloud
                        title: tr!("Speaking"),
                        width: WIDTH,
                        place: "top",
                        ..Floating::default()
                    };
                    page.put(floating::KIND, PANEL, &place.props());
                }
                (self.drawn).update_in(floating::KIND, PANEL, parts, &mut page);
            }
            true => {
                self.has_frame = false;
                self.drawn.clear();
                page.remove(floating::KIND, PANEL);
            }
        }
        page.send(&self.out);
    }
}

fn draw_bar(id: &str, reading: &Reading, page: &mut Page) {
    let class = "w-full flex-row items-center gap-2 ps-3 pe-2 pt-1 pb-2";
    page.view(id, class, |page| {
        let (text, mark) = shown(&reading.pieces[reading.piece], reading.word);
        let mut props = vec![
            val("content", text),
            val(
                "class",
                "flex-1 min-w-0 text-sm text-fg whitespace-nowrap overflow-clip",
            ),
        ];
        if !mark.is_empty() {
            let mark = format!("{}-{} bg-accent/25 rounded-sm", mark.start, mark.end);
            props.push(val("marks", mark));
        }
        page.put("text", "speech-text", &props);
        let class = "w-9 shrink-0 text-end text-xs text-fg-muted whitespace-nowrap";
        page.text(
            "speech-rate",
            &format!("{}×", byo_kit::formats::number(reading.rate, 2)),
            class,
        );
        page.put_with(
            "button-group",
            "speech-rates",
            &[flag("separators")],
            |page| {
                let buttons = [
                    (
                        "speech-slower",
                        "sf:minus fd:list-remove",
                        tr!("Slower"),
                        false,
                    ),
                    ("speech-faster", "sf:plus fd:list-add", tr!("Faster"), true),
                ];
                for (id, icon, label, is_faster) in buttons {
                    let mut props = vec![val("icon", icon), val("label", label)];
                    let is_last = next_rate(reading.rate, is_faster).is_none();
                    flag_if(&mut props, "disabled", is_last);
                    page.put("button", id, &props);
                }
            },
        );
        let (icon, label) = match reading.is_paused {
            true => ("sf:play.fill fd:media-playback-start", tr!("Resume")),
            false => ("sf:pause.fill fd:media-playback-pause", tr!("Pause")),
        };
        page.put_with(
            "button-group",
            "speech-buttons",
            &[flag("separators")],
            |page| {
                let pause = [val("icon", icon), val("label", label)];
                page.put("button", "speech-pause", &pause);
                let stop = "sf:stop.fill fd:media-playback-stop";
                let stop = [val("icon", stop), val("label", tr!("Stop Speaking"))];
                page.put("button", "speech-stop", &stop);
            },
        );
    });
}

/// What isn't read, and what can be done about it
fn draw_missing(id: &str, missing: &Missing, page: &mut Page) {
    let class = "w-full flex-row items-center gap-2 ps-3 pe-2 pt-1 pb-2";
    page.view(id, class, |page| {
        let language = language::shown(&main_part(&missing.language));
        let text = tr!("There is no voice for {language}.", language);
        page.text(
            "speech-missing-text",
            &text,
            "flex-1 min-w-0 text-sm text-fg-muted",
        );
        if missing.can_get {
            let props = [val("label", tr!("Install Voice…")), val("size", "sm")];
            page.put("button", "speech-get", &props);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::voices_for_tests;
    use byo::parser::parse;
    use byo_kit::component::list;
    use byo_kit::out::test_out;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Fake(Rc<RefCell<Vec<String>>>);

    impl Fake {
        fn did(&self, what: impl Into<String>) {
            self.0.borrow_mut().push(what.into());
        }
        fn take(&self) -> Vec<String> {
            self.0.take()
        }
    }

    impl Work for Fake {
        fn look(&mut self) {
            self.did("look");
        }
        fn make(&mut self, _: u64, index: usize, voice: &Voice, text: &str, rate: f64) {
            self.did(format!("make {index} {} {rate} {text}", voice.id));
        }
        fn play(&mut self, _: u64, index: usize, _: Sound, made: f64, rate: f64) {
            let other = match made == rate {
                true => String::new(),
                false => format!(" at {rate} instead of {made}"),
            };
            self.did(format!("play {index}{other}"));
        }
        fn set_rate(&mut self, rate: f64) {
            self.did(format!("rate {rate}"));
        }
        fn pause(&mut self) {
            self.did("pause");
        }
        fn resume(&mut self) {
            self.did("resume");
        }
        fn stop(&mut self) {
            self.did("stop");
        }
        fn others(&self) -> Vec<Item> {
            vec![Item {
                id: "en_US-own".into(),
                name: "Own – English".into(),
                bytes: 5,
            }]
        }
        fn remove(&mut self, id: &str) -> Result<(), String> {
            self.did(format!("remove {id}"));
            (id == "en_US-own").then_some(()).ok_or("No".into())
        }
        fn needed(&self, language: &str) -> Vec<&'static Entry> {
            // One that no computer has, as its folder is only for tests
            let ids = if language == "xx" {
                None
            } else {
                Some("voice-en-US-kristin")
            };
            ids.and_then(list::find).into_iter().collect()
        }
        fn tell(&self) -> setup::Tell {
            Arc::new(|_| ())
        }
    }

    struct Test(Service, Fake, Box<dyn Fn() -> String>);

    impl Test {
        fn new() -> Self {
            let (out, take) = test_out();
            let fake = Fake::default();
            let service = Service::new(out, Box::new(fake.clone()));
            Self(service, fake, Box::new(take))
        }
        fn send(&mut self, text: &str) -> String {
            self.0.update(parse(text).unwrap());
            (self.2)()
        }
    }

    fn sound(seconds: usize) -> Sound {
        Sound {
            rate: 10,
            samples: vec![0.5; seconds * 10],
        }
    }

    #[test]
    fn from_the_first_word_to_the_last() {
        let mut t = Test::new();
        t.0.start();
        assert_eq!(t.1.take(), ["look"]);
        // Nobody knows the voices yet.
        t.send(".speak speech:main text=\"One two. Three. Four. Five.\" for=text:x seat=c:s");
        assert!(t.1.take().is_empty());
        t.0.looked(voices_for_tests());
        assert_eq!(
            t.1.take(),
            [
                "make 0 say:Anna 1 One two.",
                "make 1 say:Anna 1 Three.",
                "make 2 say:Anna 1 Four."
            ]
        );
        let out = (t.2)();
        assert!(out.contains("+speech main voices="), "{out}");
        assert!(out.contains("!speaking 0 text:x from=0 to=3"), "{out}");
        assert!(out.contains(" speaking"), "{out}");
        let run = t.0.run;
        // The second one is done first.
        t.0.made(run, 1, Ok(sound(1)));
        assert!(t.1.take().is_empty());
        t.0.made(run, 0, Ok(sound(2)));
        assert_eq!(t.1.take(), ["play 0", "play 1"]);
        t.0.heard(player::Said::At(run, 0, 1.5));
        assert!((t.2)().contains("!speaking 1 text:x from=4 to=8"));
        t.0.heard(player::Said::At(run, 0, 1.6));
        assert_eq!((t.2)(), "");
        t.0.heard(player::Said::Played(run, 0));
        assert_eq!(t.1.take(), ["make 3 say:Anna 1 Five."]);
        assert!(t.send("").contains("+text speech-text content=Three."));
        for i in 1..4 {
            t.0.heard(player::Said::Played(run, i));
        }
        let out = t.send("");
        assert!(out.contains("!spoken 0 text:x"), "{out}");
        assert!(out.contains("-floating-panel speech-panel"), "{out}");
        // What is still said about it doesn't matter.
        t.0.made(run, 3, Ok(sound(1)));
        assert!(t.1.take().is_empty());
    }

    #[test]
    fn pausing_and_stopping() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        t.send("!change 0 set-rate value=9 !change 1 set-voice value=espeak:de");
        t.send(".speak speech:main text=Eins");
        assert_eq!(t.1.take(), ["make 0 espeak:de 6 Eins"]);
        let out = t.send("!press 0 speech-pause");
        assert!(
            out.contains("+speech main") && out.contains("paused"),
            "{out}"
        );
        assert!(out.contains("label=Resume"), "{out}");
        t.send(".resume speech:main !press 0 speech-stop .stop speech:main");
        assert_eq!(t.1.take(), ["pause", "resume", "stop"]);
        // Closing the panel is the same.
        let out = t.send(".speak speech:main text=Zwei");
        assert!(
            out.contains("+floating-panel speech-panel title=Speaking"),
            "{out}"
        );
        let out = t.send("!close 0 speech-panel");
        assert!(out.contains("-floating-panel speech-panel"), "{out}");
        assert_eq!(t.1.take(), ["make 0 espeak:de 6 Zwei", "stop"]);
        // Nothing to read
        t.send(".speak speech:main text=\" … \"");
        assert!(t.1.take().is_empty());
        t.send("!change 2 set-controls value=false");
        assert!(
            !t.send(".speak speech:main text=a rate=0.1")
                .contains("+view speech-bar")
        );
        assert_eq!(t.1.take(), ["make 0 espeak:de 0.5 a"]);
        t.0.heard(player::Said::Failed("No sound output device found.".into()));
        assert!((t.2)().contains("+alert problem"));
        assert_eq!(t.1.take(), ["stop"]);
    }

    #[test]
    fn nothing_to_see_for_a_screen_reader() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let out = t.send(".speak speech:main text=Hello for=accessibility:say quiet rate=4");
        assert!(!out.contains("floating-panel"), "{out}");
    }

    #[test]
    fn no_voice_for_a_language() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let out = t.send(".speak speech:main text=a language=xx");
        assert!(out.contains("There is no voice for xx."), "{out}");
        assert!(t.1.take().is_empty());
    }

    #[test]
    fn voices_of_someone() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let out = t.send("");
        let items = "+installed-items installed kind=voice used-by=Speech ids=en_US-own";
        assert!(out.contains(items), "{out}");
        let out = t.send("?remove 1 speech:installed id=en_US-own ?remove 2 speech:main id=x");
        assert_eq!(t.1.take(), ["remove en_US-own", "look"]);
        assert!(!out.contains(".remove 1 error"), "{out}");
        assert!(out.contains(".remove 2 error=unhandled"), "{out}");
        assert!(
            t.send("?remove 3 speech:installed id=x")
                .contains("error=No")
        );
    }

    const GERMAN: &str = "Das ist der letzte Satz, und er ist nicht auf Englisch.";
    const FRENCH: &str = "Il ne faut pas que tu sois triste pour ça, c’est la vie.";

    #[test]
    fn faster_and_slower() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        t.send(".speak speech:main text=\"One. Two. Three. Four.\"");
        let run = t.0.run;
        t.0.made(run, 0, Ok(sound(1)));
        t.1.take();
        let out = t.send("!press 0 speech-faster");
        assert!(out.contains(".set set-rate value=1.25"), "{out}");
        assert!(out.contains("content=1.25×"), "{out}");
        assert_eq!(t.1.take(), ["rate 1.25"]);
        // The setting says it as well, which is nothing new.
        t.send("!change 0 set-rate value=1.25");
        assert!(t.1.take().is_empty());
        // This one was made before that, and the last one is made as it should be.
        t.0.made(run, 1, Ok(sound(1)));
        t.0.heard(player::Said::Played(run, 0));
        assert_eq!(
            t.1.take(),
            ["play 1 at 1.25 instead of 1", "make 3 say:Anna 1.25 Four."]
        );
        // From the settings
        let out = t.send("!change 1 set-rate value=0.5");
        assert_eq!(t.1.take(), ["rate 0.5"]);
        assert!(out.contains("+button speech-slower") && out.contains("disabled"));
        assert!(!t.send("!press 1 speech-slower").contains(".set"));
        // Those in between are possible, too.
        assert_eq!(next_rate(1.1, true), Some(1.25));
        assert_eq!(next_rate(1.1, false), Some(1.0));
        assert_eq!(next_rate(3.0, true), None);
    }

    #[test]
    fn a_voice_for_each_paragraph() {
        // The first one of the tests has the language of the system.
        if main_part(&language::system()) != "en" {
            return;
        }
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let english = "He said it to me, and I have not forgotten what it was.";
        let text = format!("{english}\\n{GERMAN}");
        t.send(&format!(".speak speech:main text=\"{text}\""));
        let all = [
            format!("make 0 say:Anna 1 {english}"),
            format!("make 1 espeak:de 1 {GERMAN}"),
        ];
        assert_eq!(t.1.take(), all);
        // Whoever says what it is knows better.
        t.send(&format!(
            ".speak speech:main voice=say:Anna text=\"{GERMAN}\""
        ));
        let first = format!("make 0 say:Anna 1 {GERMAN}");
        assert_eq!(t.1.take(), ["stop", first.as_str()]);
    }

    #[test]
    fn some_that_nobody_can_read() {
        if matches!(main_part(&language::system()).as_str(), "de" | "fr") {
            return;
        }
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let text = format!("{GERMAN}\\n{FRENCH}\\n{GERMAN}");
        let out = t.send(&format!(".speak speech:main text=\"{text}\""));
        // The rest is read.
        assert_eq!(t.1.take().len(), 2);
        assert!(out.contains("There is no voice for French."), "{out}");
        assert!(out.contains("+view speech-bar"), "{out}");
        // It still says so when that is over.
        let run = t.0.run;
        t.0.heard(player::Said::Played(run, 1));
        let out = t.send("");
        assert!(out.contains("-view speech-bar"), "{out}");
        assert!(!out.contains("-floating-panel"), "{out}");
        assert_eq!(
            t.0.missing.as_ref().unwrap().wish.start,
            GERMAN.chars().count() + 1
        );
        let out = t.send("!close 0 speech-panel");
        assert!(out.contains("-floating-panel speech-panel"), "{out}");

        // Nothing of it can be read, but there are other voices.
        let out = t.send(&format!(".speak speech:main text=\"{FRENCH}\""));
        let can_get = t.0.can_get("fr");
        assert_eq!(out.contains("+button speech-get"), can_get, "{out}");
        assert!(out.contains("There is no voice for French."), "{out}");
        assert!(t.1.take().is_empty());
        if can_get {
            let out = t.send("!press 0 speech-get");
            assert!(out.contains("+app-window setup title=Speech"), "{out}");
            assert!(out.contains("-floating-panel speech-panel"), "{out}");
            assert!(t.0.waiting.is_some());
        }
    }

    #[test]
    fn what_can_be_seen() {
        let text = "one two three four five six seven eight nine ten eleven twelve thirteen";
        let piece = &pieces(text)[0];
        let (line, mark) = shown(piece, 1);
        assert_eq!(line, "one two three four five six seven eight nine");
        assert_eq!(&line[mark], "two");
        let (line, mark) = shown(piece, 10);
        assert_eq!(line, "ten eleven twelve thirteen");
        assert_eq!(&line[mark], "eleven");
        let long = "x".repeat(60);
        let (line, mark) = shown(&pieces(&long)[0], 0);
        assert_eq!((line.len(), mark), (SHOWN, 0..SHOWN));
    }
}
