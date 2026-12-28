//! What is read aloud, and how far that is. See `SPEECH.md`.

use std::ops::Range;

use byo::{Command, Prop};
use byo_kit::alert::Alert;
use byo_kit::component::list::Entry;
use byo_kit::floating::{self, Floating};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::get;
use byo_speech::language;
use byo_speech::setup::{self, Outcome, Setup};
use byo_speech::wav::Sound;

use crate::engine::{Voice, choose};
use crate::player;
use crate::text::{Piece, pieces};

const APP: &str = "byo-speech";

/// The object that takes messages
const ID: &str = "main";

/// The settings, in the domain `speech`, and what they are by default
const SETTINGS: [(&str, &str); 3] = [("voice", "auto"), ("rate", "1"), ("controls", "true")];

/// How fast and slow it can be
const RATES: (f64, f64) = (0.5, 3.0);

/// How many sentences are made before they are needed
const AHEAD: usize = 2;

/// How many characters can be seen while they are read
const SHOWN: usize = 44;

/// The small panel with the controls, and how wide it is, so that these fit into it
const PANEL: &str = "speech-panel";
const WIDTH: f64 = 450.0;

/// What takes long, and happens elsewhere. The answers come as [`Input`](crate::Input).
pub trait Work {
    /// Find out which voices there are.
    fn look(&mut self);
    fn make(&mut self, run: u64, index: usize, voice: &Voice, text: &str, rate: f64);
    fn play(&mut self, run: u64, index: usize, sound: Sound);
    fn pause(&mut self);
    fn resume(&mut self);
    fn stop(&mut self);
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
}

/// A text that is being read
struct Reading {
    run: u64,
    pieces: Vec<Piece>,
    voice: Voice,
    rate: f64,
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
            reading: None,
            run: 0,
            seqs: [0; 2],
            told: Vec::new(),
            has_frame: false,
            drawn: Parts::default(),
        }
    }

    pub fn start(&mut self) {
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
        let wanted = if wish.voice.is_empty() {
            &self.voice
        } else {
            &wish.voice
        };
        let Some(voice) = choose(voices, wanted, &wish.language).cloned() else {
            return self.offer(wish);
        };
        let pieces = pieces(&wish.text);
        if pieces.is_empty() {
            return;
        }
        self.run += 1;
        self.reading = Some(Reading {
            run: self.run,
            loud: vec![None; pieces.len()],
            made: vec![None; pieces.len()],
            pieces,
            voice,
            rate: wish.rate.unwrap_or(self.rate),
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

    /// Nobody can read it. Say what can be installed.
    fn offer(&mut self, wish: Wish) {
        if let Some(setup) = &mut self.setup {
            setup.show(&wish.seat, &self.out);
            self.waiting = Some(wish);
            return;
        }
        let system = language::system();
        let language = match wish.language.as_str() {
            "" => system.as_str(),
            language => language,
        };
        let needed = self.work.needed(language);
        let tell = self.work.tell();
        self.setup = Setup::open("Speech", APP, needed, tell, &wish.seat, &self.out);
        if self.setup.is_some() {
            self.waiting = Some(wish);
        } else {
            let name = language::name(&language::main_part(language));
            self.fail(&format!("There is no voice for {name}."), &wish.seat);
        }
    }

    fn fail(&self, why: &str, seat: &str) {
        let mut page = Page::new(());
        let mut alert = Alert::new("The text can’t be read aloud").text(why);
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
                .make(reading.run, i, &reading.voice, text, reading.rate);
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
            self.work.play(run, reading.to_play, sound);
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

    fn stop(&mut self) {
        self.waiting = None;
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

    fn set(&mut self, key: &str, value: &str) {
        match key {
            "voice" => value.clone_into(&mut self.voice),
            "rate" => self.rate = rate_of(value).unwrap_or(1.0),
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
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                }
                _ => {}
            }
        }
        self.draw();
    }

    // -- Showing it --------------------------------------------------------------

    pub fn draw(&mut self) {
        let reading = self.reading.as_ref().filter(|_| self.has_controls);
        if reading.is_none() && !self.has_frame {
            return;
        }
        let bar =
            reading.map(|r| Part::new("view", "speech-bar", |id, page| draw_bar(id, r, page)));
        let mut page = Page::new(());
        match bar {
            Some(bar) => {
                if !std::mem::replace(&mut self.has_frame, true) {
                    // At the top, as what is dictated is at the bottom
                    let place = Floating {
                        title: "Speaking",
                        width: WIDTH,
                        place: "top",
                        ..Floating::default()
                    };
                    page.put(floating::KIND, PANEL, &place.props());
                }
                (self.drawn).update_in(floating::KIND, PANEL, vec![bar], &mut page);
            }
            None => {
                self.has_frame = false;
                self.drawn.clear();
                page.remove(floating::KIND, PANEL);
            }
        }
        page.send(&self.out);
    }
}

fn draw_bar(id: &str, reading: &Reading, page: &mut Page) {
    let class = "w-full flex-row items-center gap-2 pl-3 pr-2 pt-1 pb-2";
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
        let (icon, label) = match reading.is_paused {
            true => ("sf:play.fill fd:media-playback-start", "Resume"),
            false => ("sf:pause.fill fd:media-playback-pause", "Pause"),
        };
        page.put_with(
            "button-group",
            "speech-buttons",
            &[flag("separators")],
            |page| {
                let pause = [val("icon", icon), val("label", label)];
                page.put("button", "speech-pause", &pause);
                let stop = "sf:stop.fill fd:media-playback-stop";
                let stop = [val("icon", stop), val("label", "Stop Speaking")];
                page.put("button", "speech-stop", &stop);
            },
        );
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
        fn play(&mut self, _: u64, index: usize, _: Sound) {
            self.did(format!("play {index}"));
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
        assert_eq!(t.1.take(), ["make 0 espeak:de 3 Eins"]);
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
        assert_eq!(t.1.take(), ["make 0 espeak:de 3 Zwei", "stop"]);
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
    fn no_voice_for_a_language() {
        let mut t = Test::new();
        t.0.looked(voices_for_tests());
        let out = t.send(".speak speech:main text=a language=xx");
        assert!(out.contains("There is no voice for xx."), "{out}");
        assert!(t.1.take().is_empty());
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
