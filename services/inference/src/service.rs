//! The object that says which model there is, and the questions about it, which are answered one after the other in a thread.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::Command;
use byo::protocol::Prop;
use byo_kit::component::list::own_folder;
use byo_kit::out::{SharedOut, lines, val};
use byo_kit::props::{get, has, number};

use crate::model::Model;
use crate::predict::{Answer, Predictor, Question};

pub const KIND: &str = "language-model";
/// The one that knows what people may type next
pub const TYPING: &str = "typing";

/// Nobody has typed for so long that the memory can be for something else.
const IDLE: Duration = Duration::from_secs(300);

/// What is longer is cut off, or isn't looked at.
const MOST_TEXT: usize = 1000;
const MOST_WORDS: usize = 32;
const MOST_LETTERS: usize = 48;
const MOST_NEXT: usize = 50;

/// What Granite was made for, as its authors say
const LANGUAGES: &str = "en de es fr ja pt ar cs it ko nl zh";

/// Where the model for typing is, if someone has downloaded it
pub fn typing_model() -> PathBuf {
    own_folder().join("language-models/typing/model.gguf")
}

/// Something that can be asked. Tests have another one.
pub trait Predicts: Send {
    fn answer(
        &mut self,
        question: &Question,
        stops: &dyn Fn() -> bool,
    ) -> Result<Option<Answer>, String>;
}

impl Predicts for Predictor {
    fn answer(
        &mut self,
        question: &Question,
        stops: &dyn Fn() -> bool,
    ) -> Result<Option<Answer>, String> {
        Self::answer(self, question, stops).map_err(|e| e.to_string())
    }
}

pub type Load = Box<dyn FnMut(&Path) -> Result<Box<dyn Predicts>, String> + Send>;

/// Load a file with candle.
pub fn load(path: &Path) -> Result<Box<dyn Predicts>, String> {
    let start = Instant::now();
    let model = Model::load(path).map_err(|e| e.to_string())?;
    tracing::info!("the model was loaded in {:?}", start.elapsed());
    Ok(Box::new(Predictor::new(model)))
}

enum Work {
    Answer(u64, Question),
    /// The file is another one, or gone.
    Forget,
}

pub struct Service {
    out: SharedOut,
    path: PathBuf,
    work: Sender<Work>,
    /// How many questions nobody has looked at yet. Those who write on don't want to know what would have come next.
    waiting: Arc<AtomicUsize>,
    is_there: bool,
}

impl Service {
    pub fn new(out: SharedOut, path: PathBuf, load: Load) -> Self {
        let (work, questions) = mpsc::channel();
        let waiting = Arc::new(AtomicUsize::new(0));
        let worker = Worker {
            out: out.clone(),
            path: path.clone(),
            waiting: waiting.clone(),
            load,
            loaded: None,
        };
        std::thread::spawn(move || worker.run(&questions));
        Self {
            out,
            path,
            work,
            waiting,
            is_there: false,
        }
    }

    pub fn start(&mut self) {
        self.out.batch(|em| em.handle(&format!("{KIND}?predict")));
        self.look();
    }

    /// Say whether there is a model, which may have been downloaded or removed.
    pub fn look(&mut self) {
        let is_there = self.path.is_file();
        // Another file may be in the same place.
        let _ = self.work.send(Work::Forget);
        if is_there == self.is_there {
            return;
        }
        self.is_there = is_there;
        self.out.batch(|em| match is_there {
            true => em.upsert(
                KIND,
                TYPING,
                &[val("name", "Granite 4.0 350M"), val("languages", LANGUAGES)],
            ),
            false => em.destroy(KIND, TYPING),
        });
    }

    pub fn update(&mut self, commands: Vec<Command>) {
        for command in commands {
            match command {
                Command::Event { kind, seq, .. } => {
                    self.out
                        .batch(|em| em.ack(kind.as_str(), seq, &[val("handled", "false")]));
                }
                Command::Request {
                    kind, seq, props, ..
                } => {
                    if kind.as_str() != "predict" || !self.is_there {
                        let error = [val("error", "unhandled")];
                        self.out.batch(|em| em.response(kind.as_str(), seq, &error));
                        continue;
                    }
                    self.waiting.fetch_add(1, Ordering::Relaxed);
                    let _ = self.work.send(Work::Answer(seq, question(&props)));
                }
                _ => {}
            }
        }
    }
}

/// Read a question, which can have anything in it.
fn question(props: &[Prop]) -> Question {
    let text = |key| get(props, key).unwrap_or_default();
    let before = text("before");
    let start = before.char_indices().rev().nth(MOST_TEXT - 1);
    let is_short = |word: &&str| word.chars().nth(MOST_LETTERS).is_none();
    Question {
        before: before[start.map_or(0, |(i, _)| i)..].to_owned(),
        typed: text("typed").chars().take(MOST_LETTERS).collect(),
        words: { text("words").lines() }
            .filter(|w| !w.is_empty())
            .filter(is_short)
            .take(MOST_WORDS)
            .map(str::to_owned)
            .collect(),
        next: number(props, "next").map_or(0, |n| (n as usize).min(MOST_NEXT)),
        wants_phrase: has(props, "phrase"),
    }
}

/// What is said about a question
fn props(question: &Question, answer: &Answer) -> Vec<Prop> {
    let score = |s: f32| format!("{:.2}", s.max(-99.0));
    let scores = |all: &mut dyn Iterator<Item = f32>| all.map(score).collect::<Vec<_>>().join(" ");
    let mut props = Vec::new();
    if !question.words.is_empty() {
        // The words again, as some may have been left out
        props.push(lines("words", &question.words, String::clone));
        props.push(val("scores", scores(&mut answer.scores.iter().copied())));
    }
    if !answer.next.is_empty() {
        props.push(lines("next", &answer.next, |(w, _)| w.clone()));
        props.push(val(
            "next-scores",
            scores(&mut answer.next.iter().map(|(_, s)| *s)),
        ));
    }
    props.extend(answer.phrase.iter().map(|p| val("phrase", &**p)));
    props
}

struct Worker {
    out: SharedOut,
    path: PathBuf,
    waiting: Arc<AtomicUsize>,
    load: Load,
    loaded: Option<Box<dyn Predicts>>,
}

impl Worker {
    fn run(mut self, questions: &Receiver<Work>) {
        loop {
            let work = match &self.loaded {
                Some(_) => questions.recv_timeout(IDLE),
                None => questions.recv().map_err(RecvTimeoutError::from),
            };
            match work {
                Ok(Work::Answer(seq, question)) => {
                    self.waiting.fetch_sub(1, Ordering::Relaxed);
                    let is_old = self.waiting.load(Ordering::Relaxed) > 0;
                    let answer = match if is_old {
                        Ok(None)
                    } else {
                        self.answer(&question)
                    } {
                        Ok(Some(answer)) => props(&question, &answer),
                        Ok(None) => vec![val("error", "stopped")],
                        Err(e) => {
                            tracing::warn!("can't predict: {e}");
                            vec![val("error", "failed")]
                        }
                    };
                    self.out.batch(|em| em.response("predict", seq, &answer));
                }
                Ok(Work::Forget) | Err(RecvTimeoutError::Timeout) => self.loaded = None,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn answer(&mut self, question: &Question) -> Result<Option<Answer>, String> {
        let loaded = match &mut self.loaded {
            Some(loaded) => loaded,
            None => self.loaded.insert((self.load)(&self.path)?),
        };
        let waiting = &self.waiting;
        loaded.answer(question, &|| waiting.load(Ordering::Relaxed) > 0)
    }
}
