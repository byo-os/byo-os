//! Translations for an app that shows them itself, such as `byo-translate`. There is no panel, but the same provider and the same
//! consent as for everything else.

use byo::Prop;
use byo_kit::alert::Answer;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};
use byo_kit::tr;

use super::{State, Writing, new_mark, who_does};
use crate::prompts::{Action, LONGEST, Prompt, clean, fit};
use crate::provider::{Job, OLLAMA_CLOUD, Progress, Provider, Task, Who, ollama_cloud};
use crate::web::Stop;

pub struct Translation {
    /// Where the answer goes
    seq: u64,
    /// The object that hears how far it is. Each has one at a time.
    to: String,
    seat: String,
    text: String,
    language: String,
    from: String,
    /// What the app knows about the text, such as terms of a glossary
    notes: String,
    /// It may only be done on this computer, and nobody is asked anything.
    is_local: bool,
    state: State,
    job: u64,
    stop: Stop,
    mark: String,
    who: String,
    /// Someone has agreed that a model of Ollama gets it that isn't here.
    may_leave: bool,
    /// What there is so far, if nobody was told yet
    new: Option<String>,
}

impl Writing {
    pub(super) fn translate(&mut self, seq: u64, props: &[Prop]) {
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let (to, language) = (text("for"), text("language"));
        // What was asked for before doesn't matter any more, even if this is wrong.
        if !to.is_empty() {
            self.stop_translation(&to);
        }
        let error = match self.provider() {
            None => Some("off"),
            _ if text("text").trim().is_empty() => Some("empty"),
            _ if text("text").chars().count() > LONGEST => Some("too-long"),
            _ if language.trim().is_empty() => Some("no-language"),
            _ => None,
        };
        if let Some(error) = error {
            return self.refuse("translate", seq, error);
        }
        let number = self.number();
        let new = Translation {
            seq,
            to,
            seat: text("seat"),
            text: text("text"),
            language,
            from: text("from"),
            notes: text("notes"),
            is_local: has(props, "local"),
            state: State::Working,
            job: 0,
            stop: Stop::default(),
            mark: new_mark(),
            who: String::new(),
            may_leave: false,
            new: None,
        };
        self.translations.insert(number, new);
        self.begin_translation(number);
    }

    /// Ask whether it may be sent, or have it done.
    fn begin_translation(&mut self, number: u64) {
        let Some(provider) = self.provider() else {
            return self.end_translation(number, &[val("error", "off")]);
        };
        let Some(is_local) = self.translations.get(&number).map(|t| t.is_local) else {
            return;
        };
        match provider.who() {
            Some(_) if is_local => self.end_translation(number, &[val("error", "leaves")]),
            Some(who) if !self.may_have(&who.id) => {
                self.translation_job(number, State::Looking(who), Task::FindHere);
            }
            _ => self.run_translation(number, provider),
        }
    }

    fn run_translation(&mut self, number: u64, provider: Provider) {
        let model = self.setting("model").to_owned();
        let effort = self.setting("effort").to_owned();
        let is_cloud_allowed = self.may_have(OLLAMA_CLOUD);
        let Some(translation) = self.translations.get_mut(&number) else {
            return;
        };
        translation.who = who_does(&provider);
        let task = Task::Write {
            provider,
            model,
            effort,
            may_leave: !translation.is_local && (translation.may_leave || is_cloud_allowed),
            prompt: Prompt::new(
                Action::Translate,
                &translation.text,
                &translation.language,
                &translation.from,
                &translation.mark,
            )
            .with_notes(&translation.notes),
        };
        self.translation_job(number, State::Working, task);
    }

    fn translation_job(&mut self, number: u64, state: State, task: Task) {
        let job = self.number();
        let Some(translation) = self.translations.get_mut(&number) else {
            return;
        };
        translation.stop.stop();
        translation.stop = Stop::default();
        (translation.job, translation.state) = (job, state);
        let stop = translation.stop.clone();
        (self.start)(Job {
            number: job,
            stop,
            task,
        });
    }

    /// Returns what comes from a job if it isn't about one of these.
    pub(super) fn hear_translation(&mut self, job: u64, progress: Progress) -> Option<Progress> {
        let mut all = self.translations.iter_mut();
        let Some((number, translation)) = all.find(|(_, t)| t.job == job) else {
            return Some(progress);
        };
        let number = *number;
        match (progress, translation.state.clone()) {
            (Progress::Sent { model, is_remote }, State::Working) => {
                translation.who = match is_remote {
                    true => format!("{model} · Ollama Cloud"),
                    false => format!("{model} · {}", translation.who),
                };
            }
            (Progress::Text(text), State::Working) => {
                let text = clean(&text, &translation.mark);
                translation.new = (!text.is_empty()).then_some(text);
            }
            (Progress::Done(text), State::Working) => {
                let text = clean(&text, &translation.mark);
                let props = match text.is_empty() {
                    true => vec![val("error", tr!("The answer was empty."))],
                    false => vec![
                        val("text", fit(&text, &translation.text)),
                        val("who", translation.who.as_str()),
                    ],
                };
                self.end_translation(number, &props);
            }
            (Progress::Leaves, State::Working) if translation.is_local => {
                self.end_translation(number, &[val("error", "leaves")]);
            }
            (Progress::Leaves, State::Working) => {
                self.translation_job(number, State::Looking(ollama_cloud()), Task::FindHere);
            }
            (Progress::Here(here), State::Looking(who)) => {
                let seat = translation.seat.clone();
                translation.state = State::Asking(who.clone(), here);
                self.ask(&format!("translate-{number}"), &who, here, &seat);
            }
            (Progress::Failed(why), State::Working) => {
                self.end_translation(number, &[val("error", why)]);
            }
            _ => {}
        }
        None
    }

    /// A button in the question
    pub(super) fn answered_translation(&mut self, id: &str, props: &[Prop]) -> bool {
        let number = id.strip_prefix("translate-").and_then(|n| n.parse().ok());
        let Some(number) = number else {
            return false;
        };
        let state = self.translations.get(&number).map(|t| t.state.clone());
        let Some(State::Asking(who, here)) = state else {
            return false;
        };
        self.page(|page| page.remove("alert", id));
        match (Answer::of(props).button, here) {
            ("send", _) => {
                self.allow(&who);
                self.agreed_to(number, &who);
            }
            ("here", Some(engine)) => {
                self.use_here(engine);
                self.begin_translation(number);
            }
            _ => {
                if let Some(translation) = self.translations.get_mut(&number) {
                    translation.state = State::Over;
                }
                self.end_translation(number, &[val("error", "cancelled")]);
            }
        }
        true
    }

    fn agreed_to(&mut self, number: u64, who: &Who) {
        if let Some(translation) = self.translations.get_mut(&number) {
            translation.may_leave = who.id == OLLAMA_CLOUD;
        }
        self.begin_translation(number);
    }

    fn end_translation(&mut self, number: u64, props: &[Prop]) {
        let Some(translation) = self.translations.remove(&number) else {
            return;
        };
        translation.stop.stop();
        if matches!(translation.state, State::Asking(..)) {
            self.page(|page| page.remove("alert", &format!("translate-{number}")));
        }
        self.respond("translate", translation.seq, props);
    }

    /// Whoever this is for wants none any more, or another one.
    pub fn stop_translation(&mut self, to: &str) {
        let numbers = self.translations.iter().filter(|(_, t)| t.to == to);
        let numbers: Vec<_> = numbers.map(|(number, _)| *number).collect();
        for number in numbers {
            self.end_translation(number, &[val("error", "cancelled")]);
        }
    }

    /// Say what is new.
    pub(super) fn tell_translations(&mut self) {
        for translation in self.translations.values_mut() {
            let Some(text) = translation.new.take() else {
                continue;
            };
            if translation.to.is_empty() {
                continue;
            }
            let props = [
                val("request", translation.seq.to_string()),
                val("text", text),
                val("who", translation.who.as_str()),
                flag("unfinished"),
            ];
            let seq = self.told_translations;
            self.told_translations += 1;
            (self.out).batch(|em| em.event("translating", seq, &translation.to, &props));
        }
    }

    pub(super) fn has_new_translations(&self) -> bool {
        self.translations.values().any(|t| t.new.is_some())
    }

    pub(super) fn end_translations(&self) {
        self.translations.values().for_each(|t| t.stop.stop());
    }
}
