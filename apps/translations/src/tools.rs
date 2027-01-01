//! What others do for us: the writing tools translate and proofread, and an agent gets the whole file. Nothing is sent before someone
//! has asked for it here, and the assistant asks whether its provider may have it.

use std::collections::VecDeque;
use std::time::Duration;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::task::Task;
use byo_kit::{language, tr, trn};
use byo_strings::checks::{self, What};
use byo_strings::document::Entry;

use crate::doc::{Group, State, state_of};
use crate::{APP, App, Ask, Then, words};

/// How often a text is tried if an argument is missing
const TRIES: usize = 2;

/// Something that is being translated
pub struct Work {
    /// What is taken back together
    id: u64,
    left: VecDeque<usize>,
    pub total: usize,
    pub done: usize,
    /// How many are left out, as the answers were wrong
    left_out: usize,
    now: Option<Now>,
    task: Task,
    seat: String,
    /// Someone wanted only this one, and replaces what is there.
    is_one: bool,
}

/// The entry that it is at
struct Now {
    seq: u64,
    i: usize,
    /// As it was when it began
    entry: Entry,
    texts: Vec<String>,
    tries: usize,
    wrong: Vec<String>,
}

pub struct Proof {
    seq: u64,
    i: usize,
    form: usize,
    text: String,
}

/// What a model calls a language
fn name_for_model(code: &str) -> String {
    match code {
        "en-GB" => "British English".to_owned(),
        "es-419" => "Latin American Spanish".to_owned(),
        "pt-BR" => "Brazilian Portuguese".to_owned(),
        "pt-PT" => "European Portuguese".to_owned(),
        "zh-Hans" | "zh-CN" => "Simplified Chinese".to_owned(),
        "zh-Hant" | "zh-TW" => "Traditional Chinese".to_owned(),
        code => language::name(code),
    }
}

/// What is wrong with an answer so that it can't be used at all, for a model
fn mistakes(entry: &Entry, text: &str, language: &str) -> Vec<String> {
    let entry = Entry {
        texts: vec![text.to_owned()],
        ..entry.clone()
    };
    let all = checks::check(language, 1, &entry).into_iter();
    let all = all.filter(|p| {
        matches!(
            p.what,
            What::Braces | What::Missing(_) | What::NotInSource(_) | What::Lines
        )
    });
    all.map(|p| p.what.to_string()).collect()
}

impl App {
    /// What “Translate Untranslated” is for: those that are selected if there are several, or else all in the file
    pub fn untranslated(&self) -> Vec<usize> {
        let Some(doc) = &self.doc else {
            return Vec::new();
        };
        let is_wanted = |i: &usize| {
            let entry = doc.entry(*i).filter(|e| !e.is_obsolete);
            entry.is_some_and(|e| state_of(e) == State::Untranslated)
        };
        match self.selected.len() {
            0 | 1 => (0..doc.document.entries.len()).filter(is_wanted).collect(),
            _ => {
                let all = self.selected.iter().filter_map(|p| self.shown.get(*p));
                all.copied().filter(is_wanted).collect()
            }
        }
    }

    pub fn suggest(&mut self, seat: &str) {
        if let Some(i) = self.current {
            self.begin_work([i].into(), true, seat);
        }
    }

    pub fn translate(&mut self, seat: &str) {
        let all = self.untranslated();
        self.begin_work(all.into(), false, seat);
    }

    fn begin_work(&mut self, left: VecDeque<usize>, is_one: bool, seat: &str) {
        let Some(doc) = &self.doc else {
            return;
        };
        let title = tr!("Translating “{name}”", name = doc.name());
        // One of them is over soon.
        let task = Task::new("job").after(Duration::from_secs(2)).with([
            val("title", title),
            val("app-id", APP),
            val("can", "cancel"),
        ]);
        self.work = Some(Work {
            id: self.number(),
            total: left.len(),
            left,
            done: 0,
            left_out: 0,
            now: None,
            task,
            seat: seat.to_owned(),
            is_one,
        });
        self.next_text();
        self.draw();
    }

    /// Go on with the next one, or end it.
    fn next_text(&mut self) {
        let (Some(work), Some(doc)) = (&mut self.work, &self.doc) else {
            return;
        };
        work.now = None;
        while let Some(i) = work.left.pop_front() {
            let Some(entry) = doc.entry(i) else {
                continue;
            };
            // Someone was faster.
            if !work.is_one && entry.is_translated() {
                work.done += 1;
                continue;
            }
            work.now = Some(Now {
                seq: 0,
                i,
                entry: entry.clone(),
                texts: Vec::new(),
                tries: 0,
                wrong: Vec::new(),
            });
            break;
        }
        let (done, total) = (work.done as u64, work.total as u64);
        if work.now.is_some() {
            if !work.is_one {
                let mut page = Page::new(());
                work.task.at(done, total, &mut page);
                page.send(&self.out);
            }
            return self.ask_for_text();
        }
        let left_out = work.left_out;
        self.end_work();
        if left_out > 0 {
            self.tell(
                &trn!(
                    "{count} text couldn’t be translated",
                    "{count} texts couldn’t be translated",
                    left_out
                ),
                tr!("The answers didn’t keep what the program puts into the text."),
            );
        }
    }

    /// Ask for one form of the text that it is at.
    fn ask_for_text(&mut self) {
        let seq = self.number();
        let Some(place) = self.tools.writer().map(str::to_owned) else {
            self.end_work();
            return self.ask(Ask::NoTools);
        };
        let (Some(work), Some(doc)) = (&mut self.work, &self.doc) else {
            return;
        };
        let Some(now) = &mut work.now else {
            return;
        };
        now.seq = seq;
        let form = now.texts.len();
        let (numbers, _) = doc.numbers_of(form);
        let text = match &now.entry.plural {
            Some(plural) if numbers != [1] => plural,
            _ => &now.entry.id,
        };
        let similar = self.memory.suggest(&doc.document, now.i);
        let glossary = self.glossary.as_ref().map(|(_, g)| g);
        let notes = words::notes(&now.entry, &numbers, glossary, &similar, &now.wrong);
        let mut props = vec![
            val("text", text.as_str()),
            val("language", name_for_model(&doc.language)),
            val("from", "English"),
            val("for", format!("{}:main", self.client)),
            val("notes", notes),
        ];
        props.extend((!work.seat.is_empty()).then(|| val("seat", work.seat.as_str())));
        self.out
            .batch(|em| em.request("translate", seq, &place, &props));
    }

    /// The answer to that
    pub fn translated(&mut self, seq: u64, props: &[Prop]) {
        let (Some(work), Some(doc)) = (&mut self.work, &mut self.doc) else {
            return;
        };
        let Some(now) = work.now.as_mut().filter(|n| n.seq == seq) else {
            return;
        };
        let text = get(props, "text").unwrap_or_default();
        match get(props, "error") {
            None => {}
            Some("too-long" | "empty") => {
                work.left_out += 1;
                work.done += 1;
                self.next_text();
                return self.draw();
            }
            Some(error) => {
                let error = error.to_owned();
                self.end_work();
                match &*error {
                    "cancelled" => {}
                    "off" | "unhandled" => self.ask(Ask::NoTools),
                    why => self.tell(tr!("The text couldn’t be translated"), why),
                }
                return self.draw();
            }
        }
        let wrong = mistakes(&now.entry, text, &doc.language);
        if !wrong.is_empty() {
            now.tries += 1;
            if now.tries < TRIES {
                now.wrong = wrong;
                return self.ask_for_text();
            }
            work.left_out += 1;
        } else {
            now.texts.push(text.to_owned());
            (now.tries, now.wrong) = (0, Vec::new());
            let count = match now.entry.plural {
                Some(_) => doc.document.forms(),
                None => 1,
            };
            if now.texts.len() < count {
                return self.ask_for_text();
            }
            // What someone has written since then counts more.
            if doc.entry(now.i) == Some(&now.entry) {
                let texts = std::mem::take(&mut now.texts);
                doc.change(now.i, Group::Batch(work.id), |e| {
                    e.texts = texts;
                    // Nobody has looked at it yet.
                    e.is_fuzzy = true;
                    e.previous = None;
                });
            }
        }
        work.done += 1;
        self.next_text();
        self.draw();
    }

    /// Stop it. What is there already stays.
    pub fn end_work(&mut self) {
        let Some(mut work) = self.work.take() else {
            return;
        };
        let to = format!("{}:main", self.client);
        let place = self.tools.writer().map(str::to_owned);
        self.page(|page| {
            work.task.end(page);
            if let Some(place) = place.filter(|_| work.now.is_some()) {
                page.message("stop", &place, &[val("for", to)]);
            }
        });
    }

    // -- Proofreading --------------------------------------------------------------------------

    /// The writing tools show what they would change, and someone says whether to take it.
    pub fn proofread(&mut self, seat: &str) {
        let Some(i) = self.current else {
            return;
        };
        let form = self.form;
        let entry = self.doc.as_ref().and_then(|d| d.entry(i));
        let Some(text) = entry.and_then(|e| e.texts.get(form)).cloned() else {
            return;
        };
        let Some((place, mut props)) = self.tools.write("proofread", &text, seat) else {
            return;
        };
        props.extend([
            val("at", format!("{}:text-{i}-{form}", self.client)),
            byo_kit::out::flag("can-replace"),
        ]);
        let seq = self.number();
        self.out
            .batch(|em| em.request("write", seq, &place, &props));
        self.proof = Some(Proof { seq, i, form, text });
    }

    pub fn proofed(&mut self, seq: u64, props: &[Prop]) {
        let Some(proof) = self.proof.take_if(|p| p.seq == seq) else {
            return;
        };
        if let Some(error) = get(props, "error") {
            if let Some((title, text)) = byo_kit::text_tools::problem(error) {
                self.tell(title, text);
            }
            return;
        }
        let Some(new) = get(props, "text") else {
            return;
        };
        let Some(doc) = &mut self.doc else {
            return;
        };
        let old = doc.entry(proof.i).and_then(|e| e.texts.get(proof.form));
        if old != Some(&proof.text) {
            let (title, text) = byo_kit::text_tools::changed();
            return self.tell(title, text);
        }
        doc.change(proof.i, Group::Alone, |e| {
            new.clone_into(&mut e.texts[proof.form]);
            e.is_fuzzy = true;
        });
        self.draw();
    }

    // -- Agents --------------------------------------------------------------------------------

    /// What an agent should know. People see and send it.
    fn message(&self) -> Option<(String, String)> {
        let doc = self.doc.as_ref()?;
        let path = doc.path.as_ref()?;
        let parent = path.parent()?;
        // In our repository, all of it is needed for the tool that checks the file.
        let root = path.ancestors().find(|f| f.join("libs/strings").is_dir());
        let (done, total) = doc.progress();
        let mut lines = vec![
            tr!(
                "Translate the file {path} into {language}.",
                path = path.display(),
                language = language::shown(&doc.language)
            ),
            trn!(
                "{count} text in it is not done yet: those without a translation, and those marked as fuzzy.",
                "{count} texts in it are not done yet: those without a translation, and those marked as fuzzy.",
                total - done
            ),
            tr!("Keep arguments in braces and all other texts as they are.").to_owned(),
        ];
        if let Some((glossary, _)) = &self.glossary {
            lines.push(tr!(
                "Use the terms and the style of the glossary {path}.",
                path = glossary.display()
            ));
        }
        let check = match root {
            Some(_) => format!("cargo run -p byo-strings -- check {}", doc.language),
            None => format!("msgfmt --check -o /dev/null \"{}\"", path.display()),
        };
        lines.push(tr!(
            "Check the result with this command: {command}",
            command = check
        ));
        lines.push(tr!("Mark what you aren’t sure about as fuzzy.").to_owned());
        let folder = root.unwrap_or(parent).to_string_lossy().into_owned();
        Some((lines.join("\n"), folder))
    }

    pub fn hand_over(&mut self) {
        let Some((text, folder)) = self.message() else {
            // It needs a file first.
            self.then = Then::HandOver;
            return self.save();
        };
        let seq = self.number();
        let props = [val("text", text), val("paths", folder)];
        self.out
            .batch(|em| em.request("share", seq, "apps:byo-agents", &props));
        self.handing = Some(seq);
    }

    pub fn handed(&mut self, seq: u64, props: &[Prop]) {
        if self.handing.take_if(|s| *s == seq).is_some() && get(props, "error").is_some() {
            self.tell(
                tr!("Agents can’t be opened"),
                tr!("Make sure that the app Agents is installed."),
            );
        }
    }
}
