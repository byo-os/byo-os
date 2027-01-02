//! Looking at what a source has, with small pictures, and choosing one of them.

use std::collections::VecDeque;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::phobias::Avoided;
use jiff::Timestamp;
use jiff::civil::Date;

use crate::source::{Entry, Picture, Source, Trouble};
use crate::web::{Answer, Question};

/// How many pictures come at once
const COUNT: usize = 12;
/// How many requests there are at most for these. The Met has to be asked about each.
const MOST: u32 = 40;

/// A picture that someone can choose
pub struct Choice {
    pub picture: Picture,
    /// Where the small one is
    pub file: PathBuf,
}

#[derive(Debug, Clone)]
enum Step {
    List(String),
    Details(String),
    Small(Picture),
}

pub struct Browse {
    pub source: &'static dyn Source,
    pub topic: &'static str,
    /// How many pixels the picture will need
    size: (u32, u32),
    /// For small pictures
    folder: PathBuf,
    /// What is still to come from the last part of the list
    left: VecDeque<Entry>,
    next: Option<String>,
    pub choices: Vec<Choice>,
    wanted: usize,
    asked: u32,
    /// What was asked for last, and the number of that question
    step: Option<(u64, Step)>,
    trouble: Option<Trouble>,
    /// Nothing with a title about these
    pub avoided: Avoided,
}

impl Browse {
    pub fn new(
        source: &'static dyn Source,
        topic: &'static str,
        size: (u32, u32),
        folder: PathBuf,
        today: Date,
    ) -> Self {
        Self {
            source,
            topic,
            size,
            folder,
            left: Default::default(),
            next: Some(source.first(topic, today)),
            choices: Vec::new(),
            wanted: COUNT,
            asked: 0,
            step: None,
            trouble: None,
            avoided: Avoided::default(),
        }
    }

    pub fn is_loading(&self) -> bool {
        self.step.is_some()
    }

    /// Someone wants to see more, or again what didn't work.
    pub fn more(&mut self) {
        if !self.is_loading() {
            (self.wanted, self.asked) = (self.choices.len() + COUNT, 0);
            self.trouble = None;
        }
    }

    /// What has to be asked next, if anything
    pub fn ask(&mut self, number: u64) -> Option<Question> {
        if self.is_loading() || self.trouble.is_some() || self.choices.len() >= self.wanted {
            return None;
        }
        let step = loop {
            if self.asked >= MOST {
                return None;
            }
            let Some(entry) = self.left.pop_front() else {
                break Step::List(self.next.take()?);
            };
            match entry.picture {
                None => break Step::Details(entry.id),
                Some(picture) if picture.fits(self.size) => break Step::Small(picture),
                Some(_) => {}
            }
        };
        let (url, file) = match &step {
            Step::List(from) => (self.source.list(self.topic, from, self.size), None),
            Step::Details(id) => (self.source.details(id), None),
            Step::Small(picture) => {
                let file = self.folder.join(&picture.id);
                (self.source.small(picture), Some(file))
            }
        };
        self.asked += 1;
        self.step = Some((number, step));
        Some(Question {
            number,
            url,
            family: self.source.family(),
            header: self.source.header(),
            is_small: file.is_some(),
            file,
        })
    }

    /// Returns whether it was for this.
    pub fn answer(&mut self, answer: &Answer, now: Timestamp) -> bool {
        let Some((_, step)) = self.step.take_if(|(number, _)| *number == answer.number) else {
            return false;
        };
        if let Err(trouble) = self.learn(step, answer, now) {
            self.trouble = Some(trouble);
        }
        true
    }

    fn learn(&mut self, step: Step, answer: &Answer, now: Timestamp) -> Result<(), Trouble> {
        let again = |this: &mut Self| {
            // It may work the next time.
            match &step {
                Step::List(from) => this.next = Some(from.clone()),
                Step::Details(id) => this.left.push_front(Entry {
                    id: id.clone(),
                    picture: None,
                }),
                Step::Small(picture) => this.left.push_front(Entry {
                    id: picture.id.clone(),
                    picture: Some(picture.clone()),
                }),
            }
        };
        let Some(reply) = &answer.reply else {
            again(self);
            return Err(Trouble::Offline);
        };
        match (reply.status, &step) {
            (200, _) => {}
            (429 | 503, _) => {
                again(self);
                return Err(Trouble::Busy(reply.wait(now)));
            }
            (401 | 403, _) => return Err(Trouble::Refused),
            (_, Step::List(_)) => return Err(Trouble::Broken),
            // One that is gone doesn't matter.
            _ => return Ok(()),
        }
        match &step {
            Step::List(from) => match self.source.read_list(self.topic, from, &reply.body) {
                Ok(part) => {
                    let avoided = &self.avoided;
                    let is_wanted = |e: &Entry| {
                        let picture = e.picture.as_ref();
                        picture.is_none_or(|p| !avoided.is_about(&p.title))
                    };
                    self.left.extend(part.entries.into_iter().filter(is_wanted));
                    self.next = part.next;
                }
                Err(trouble) => {
                    again(self);
                    return Err(trouble);
                }
            },
            Step::Details(id) => {
                // Without anything, it isn't for us. Otherwise it comes next.
                let id = id.clone();
                let picture = self.source.read_details(&reply.body)?;
                let is_wanted = |p: &Picture| !self.avoided.is_about(&p.title);
                if picture.as_ref().is_some_and(is_wanted) {
                    self.left.push_front(Entry { id, picture });
                }
            }
            Step::Small(picture) => {
                let is_new = !self.choices.iter().any(|c| c.picture.id == picture.id);
                if let Some(checked) = answer.checked.as_ref().filter(|_| is_new) {
                    self.choices.push(Choice {
                        picture: picture.clone(),
                        file: checked.file.clone(),
                    });
                }
            }
        }
        Ok(())
    }

    /// What is said about it in the object of this program
    pub fn props(&self, explain: impl Fn(Trouble) -> String) -> Vec<Prop> {
        let has_more = self.next.is_some() || !self.left.is_empty();
        let state = match (self.is_loading(), self.trouble) {
            (true, _) => "loading",
            (_, Some(_)) => "trouble",
            _ => "ok",
        };
        let mut props = vec![
            val("browse-source", self.source.name()),
            val("browse-label", self.source.label()),
            val("browse-host", self.source.host()),
            val("browse-topics", crate::topics(self.source)),
            val("browse-topic", self.topic),
            val("browse-state", state),
        ];
        props.extend(has_more.then(|| flag("browse-more")));
        props.extend(self.trouble.map(|t| val("browse-trouble", explain(t))));
        props
    }
}
