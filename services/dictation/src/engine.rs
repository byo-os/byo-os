//! What turns speech into text. All of them get what someone says while they say it, and can say what it is so far. What is
//! said once a sentence is over counts.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::Receiver;

use byo_kit::address::Address;

/// Says what the sentence is, as far as it was heard. Each one takes the place of the last.
pub type Tell<'a> = &'a mut dyn FnMut(String);

/// All of this may take long. Errors are for people.
pub trait Engine {
    /// Someone will soon say something.
    fn prepare(&mut self) -> Result<(), String> {
        Ok(())
    }

    /// More of a sentence. If it `is_behind`, there is more to do already, so nothing should be done that isn't necessary.
    fn hear(&mut self, samples: &[f32], is_behind: bool, tell: Tell) -> Result<(), String>;

    /// The sentence is over. `said` is all of it, also what [`hear`](Self::hear) got. Returns the text, which can be empty.
    fn end(&mut self, said: Vec<f32>, tell: Tell) -> Result<String, String>;

    /// Nobody wants to know any more what this sentence was.
    fn forget(&mut self);
}

/// Which engine, and what it needs
#[derive(Debug, Clone, PartialEq)]
pub enum With {
    /// whisper.cpp
    Whisper {
        program: PathBuf,
        model: PathBuf,
        language: String,
    },
    /// A model for speech that doesn't wait for the end, with sherpa-onnx
    Live {
        library: PathBuf,
        model: PathBuf,
        language: String,
    },
    /// A server, which hears what is said
    Online {
        address: Address,
        key: String,
        model: String,
        language: String,
    },
}

/// The sentences have numbers.
#[derive(Debug, Clone, PartialEq)]
pub enum ToDo {
    Prepare(With),
    Begin(u64, With),
    More(u64, Vec<f32>),
    End(u64, Vec<f32>),
    Forget(u64),
    /// Nobody dictates any more, so nothing has to be kept in memory.
    Rest,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// What it seems to be so far
    Part(String),
    Whole(Result<String, String>),
}

struct Worker<'a> {
    make: &'a mut dyn FnMut(&With) -> Box<dyn Engine>,
    engine: Option<(With, Box<dyn Engine>)>,
    /// The sentence that is being said. There is none after an error either.
    now: Option<u64>,
}

impl Worker<'_> {
    fn engine(&mut self, with: With) -> &mut dyn Engine {
        if self.engine.as_ref().is_none_or(|(old, _)| *old != with) {
            // The old one ends first, as both could need much memory.
            self.engine = None;
            let new = (self.make)(&with);
            self.engine = Some((with, new));
        }
        let (_, engine) = self.engine.as_mut().expect("there is one now");
        &mut **engine
    }

    fn act(&mut self, what: ToDo, is_behind: bool, tell: &mut dyn FnMut(u64, Said)) {
        let is_now = |index| self.now == Some(index);
        match what {
            ToDo::Prepare(with) => {
                // It says so again if someone says something.
                if let Err(why) = self.engine(with).prepare() {
                    tracing::warn!("the speech recognizer isn't ready: {why}");
                }
            }
            ToDo::Begin(index, with) => {
                self.engine(with).forget();
                self.now = Some(index);
            }
            ToDo::More(index, samples) if is_now(index) => {
                if let Some((_, engine)) = &mut self.engine {
                    let mut part = |text| tell(index, Said::Part(text));
                    if let Err(why) = engine.hear(&samples, is_behind, &mut part) {
                        self.now = None;
                        tell(index, Said::Whole(Err(why)));
                    }
                }
            }
            ToDo::End(index, samples) if is_now(index) => {
                self.now = None;
                if let Some((_, engine)) = &mut self.engine {
                    let mut part = |text| tell(index, Said::Part(text));
                    let result = engine.end(samples, &mut part);
                    tell(index, Said::Whole(result));
                }
            }
            ToDo::Forget(index) if is_now(index) => {
                self.now = None;
                if let Some((_, engine)) = &mut self.engine {
                    engine.forget();
                }
            }
            ToDo::Rest => (self.engine, self.now) = (None, None),
            ToDo::More(..) | ToDo::End(..) | ToDo::Forget(_) => {}
        }
    }
}

/// Do all that there is to do, one after the other, until nobody can say anything any more.
pub fn work(
    to_do: &Receiver<ToDo>,
    make: &mut dyn FnMut(&With) -> Box<dyn Engine>,
    tell: &mut dyn FnMut(u64, Said),
) {
    let mut worker = Worker {
        make,
        engine: None,
        now: None,
    };
    let mut waiting = VecDeque::new();
    loop {
        if waiting.is_empty() {
            match to_do.recv() {
                Ok(what) => waiting.push_back(what),
                Err(_) => return,
            }
        }
        waiting.extend(to_do.try_iter());
        let Some(mut what) = waiting.pop_front() else {
            continue;
        };
        if let ToDo::More(index, samples) = &mut what {
            // What has come meanwhile is heard at once.
            while let Some(ToDo::More(next, _)) = waiting.front()
                && *next == *index
                && let Some(ToDo::More(_, more)) = waiting.pop_front()
            {
                samples.extend(more);
            }
        }
        worker.act(what, !waiting.is_empty(), tell);
    }
}

/// Only what was said, without what models write about other sounds, such as `[BLANK_AUDIO]`, `(music)` or `*coughs*`
pub fn clean(text: &str) -> String {
    let mut out = String::new();
    // What ends the one that we are in
    let mut until: Option<char> = None;
    for c in text.chars() {
        match (until, c) {
            (Some(end), c) if c == end => until = None,
            (Some(_), _) => {}
            (None, '[') => until = Some(']'),
            (None, '(') => until = Some(')'),
            (None, '*') => until = Some('*'),
            (None, '♪' | '♫') => {}
            (None, c) if c.is_control() => out.push(' '),
            (None, c) => out.push(c),
        }
    }
    let words: Vec<&str> = out.split_whitespace().collect();
    let out = words.join(" ");
    match out.chars().any(char::is_alphanumeric) {
        true => out,
        false => String::new(),
    }
}

#[cfg(test)]
pub mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::mpsc;

    use super::*;

    pub fn whisper(language: &str) -> With {
        With::Whisper {
            program: "/w".into(),
            model: "/m".into(),
            language: language.to_owned(),
        }
    }

    /// Hears a letter for each sample, and says what it is asked to.
    struct Fake {
        heard: String,
        did: Rc<RefCell<Vec<String>>>,
    }

    impl Fake {
        fn did(&self, what: &str) {
            self.did.borrow_mut().push(what.to_owned());
        }
    }

    impl Engine for Fake {
        fn prepare(&mut self) -> Result<(), String> {
            self.did("prepare");
            Err("not now".into())
        }

        fn hear(&mut self, samples: &[f32], is_behind: bool, tell: Tell) -> Result<(), String> {
            let letters = samples.iter().map(|s| char::from(*s as u8));
            self.heard.extend(letters);
            if self.heard.contains('!') {
                return Err("broken".into());
            }
            if !is_behind {
                tell(self.heard.clone());
            }
            Ok(())
        }

        fn end(&mut self, said: Vec<f32>, _: Tell) -> Result<String, String> {
            assert_eq!(said.len(), self.heard.len());
            Ok(std::mem::take(&mut self.heard).to_uppercase())
        }

        fn forget(&mut self) {
            self.heard.clear();
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            self.did("gone");
        }
    }

    fn samples(text: &str) -> Vec<f32> {
        text.bytes().map(f32::from).collect()
    }

    /// All that is said if all of this waits already, and what engines did
    fn all(what: Vec<ToDo>) -> (Vec<(u64, Said)>, Vec<String>) {
        let (sender, to_do) = mpsc::channel();
        what.into_iter().for_each(|w| sender.send(w).unwrap());
        drop(sender);
        let did = Rc::new(RefCell::new(Vec::new()));
        let mut make = |with: &With| -> Box<dyn Engine> {
            if let With::Whisper { language, .. } = with {
                did.borrow_mut().push(format!("make {language}"));
            }
            Box::new(Fake {
                heard: String::new(),
                did: did.clone(),
            })
        };
        let mut said = Vec::new();
        work(&to_do, &mut make, &mut |index, what| {
            said.push((index, what));
        });
        let did = did.borrow().clone();
        (said, did)
    }

    fn whole(text: &str) -> Said {
        Said::Whole(Ok(text.to_owned()))
    }

    #[test]
    fn sentences_one_after_the_other() {
        let more = |index, text| ToDo::More(index, samples(text));
        let (said, did) = all(vec![
            ToDo::Prepare(whisper("en")),
            ToDo::Begin(0, whisper("en")),
            more(0, "a"),
            more(0, "b"),
            ToDo::End(0, samples("ab")),
            ToDo::Begin(1, whisper("en")),
            more(1, "c"),
            ToDo::Forget(1),
            // It is too late for these.
            more(1, "d"),
            ToDo::End(1, samples("cd")),
            ToDo::Begin(2, whisper("de")),
            more(2, "e"),
            more(2, "f"),
        ]);
        // There is time for parts only at the end.
        let part = Said::Part("ef".to_owned());
        assert_eq!(said, [(0, whole("AB")), (2, part)]);
        assert_eq!(did, ["make en", "prepare", "gone", "make de", "gone"]);
    }

    #[test]
    fn an_error_ends_a_sentence() {
        let (said, did) = all(vec![
            ToDo::Begin(0, whisper("en")),
            ToDo::More(0, samples("!")),
            ToDo::End(0, samples("!")),
            ToDo::Rest,
            ToDo::Begin(1, whisper("en")),
            ToDo::More(1, samples("a")),
            ToDo::End(1, samples("a")),
        ]);
        let error = Said::Whole(Err("broken".to_owned()));
        assert_eq!(said, [(0, error), (1, whole("A"))]);
        assert_eq!(did, ["make en", "gone", "make en", "gone"]);
    }

    #[test]
    fn what_was_said() {
        assert_eq!(
            clean("\n And so, my fellow\n Americans.\n"),
            "And so, my fellow Americans."
        );
        for nothing in [
            " [BLANK_AUDIO]",
            "(upbeat music)\n",
            " *coughs*",
            " ♪ ♪",
            " ...",
            "",
        ] {
            assert_eq!(clean(nothing), "", "{nothing}");
        }
        assert_eq!(clean(" Hello [noise] there."), "Hello there.");
        assert_eq!(clean(" 東京です。"), "東京です。");
        assert_eq!(clean("a\u{1b}[31m b"), "a");
    }
}
