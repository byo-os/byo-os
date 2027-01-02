//! Saying what is in a picture on the screen, for people who can't see it. There is no panel, as the screen reader reads the answer.
//! Nothing is sent, and no picture is taken, before someone has agreed to who gets it. That is a question of its own: who may have
//! texts may not have pictures yet.

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::out::{flag, val};
use byo_kit::props::get;
use byo_kit::tr;

use super::{Writing, new_mark, who_does};
use crate::prompts::{Prompt, clean};
use crate::provider::{Job, OLLAMA_CLOUD, Progress, Task, Who, ollama_cloud};
use crate::tools::{is_never, read_picture};
use crate::web::Stop;

/// What is before who may have pictures in the setting `allowed`
pub const PICTURES: &str = "pictures:";
const QUESTION: &str = "describe";
/// More pixels on a side say little more, and cost more.
const LARGEST: u32 = 1024;
/// Smaller ones have nothing in them that could be described.
const LEAST: u32 = 8;

#[derive(Debug, Clone, PartialEq)]
enum State {
    Asking(Who),
    /// The compositor takes the picture.
    Taking,
    Working,
}

/// There is one at a time.
pub struct Description {
    seq: u64,
    seat: String,
    view: String,
    area: Option<String>,
    language: String,
    state: State,
    /// Of the job, or of the question for the picture
    number: u64,
    stop: Stop,
    mark: String,
    who: String,
    picture: Vec<u8>,
}

impl Writing {
    fn may_have_pictures(&self, who: &str) -> bool {
        self.may_have(&format!("{PICTURES}{who}"))
    }

    pub(super) fn describe(&mut self, seq: u64, props: &[Prop]) {
        self.end_description("cancelled");
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let (app, window) = (text("app"), text("window"));
        let owner = window.split(':').next().unwrap_or_default();
        let error = match self.provider() {
            None => Some("off"),
            _ if text("view").is_empty() => Some("empty"),
            // What has passwords never goes anywhere, even if someone wants that.
            _ if is_never(&app, owner, &[]) => Some("secret"),
            _ => None,
        };
        if let Some(error) = error {
            return self.refuse("describe", seq, error);
        }
        self.description = Some(Description {
            seq,
            seat: text("seat"),
            view: text("view"),
            area: get(props, "area").map(str::to_owned),
            language: text("language"),
            state: State::Taking,
            number: 0,
            stop: Stop::default(),
            mark: new_mark(),
            who: String::new(),
            picture: Vec::new(),
        });
        let who = self.provider().and_then(|p| p.who());
        match who.filter(|who| !self.may_have_pictures(&who.id)) {
            Some(who) => self.ask_for_pictures(who),
            None => self.take_picture(),
        }
    }

    fn ask_for_pictures(&mut self, who: Who) {
        let Some(description) = &mut self.description else {
            return;
        };
        let text = format!(
            "{} {}\n{} {}",
            tr!(
                "To describe an image, the part of the screen where it is will be sent to {name}.",
                name = who.name
            ),
            who.how,
            tr!("It’s only sent when you ask for a description."),
            tr!(
                "To keep images on this computer, choose a model that can see images in an app such as Ollama or LM Studio."
            ),
        );
        let mut alert = Alert::new(&tr!("Send images to {name}?", name = who.name))
            .text(&text)
            .button("send", tr!("Send Images"))
            .cancel()
            .with("only-people", "true")
            .with("icon", "sf:hand.raised fd:security-high");
        if !description.seat.is_empty() {
            alert = alert.with("seat", &description.seat);
        }
        description.state = State::Asking(who);
        self.page(|page| alert.put(QUESTION, page));
    }

    /// A button in that question
    pub(super) fn answered_pictures(&mut self, props: &[Prop]) -> bool {
        let Some(State::Asking(who)) = self.description.as_ref().map(|d| d.state.clone()) else {
            return false;
        };
        if Answer::of(props).button != "send" {
            self.end_description("cancelled");
            return true;
        }
        self.page(|page| page.remove("alert", QUESTION));
        self.allow(&Who {
            id: format!("{PICTURES}{}", who.id),
            ..who
        });
        let has_picture = self
            .description
            .as_ref()
            .is_some_and(|d| !d.picture.is_empty());
        match has_picture {
            true => self.have_described(),
            false => self.take_picture(),
        }
        true
    }

    fn take_picture(&mut self) {
        let number = self.number();
        let Some(description) = &mut self.description else {
            return;
        };
        (description.state, description.number) = (State::Taking, number);
        let mut props = vec![flag("alone"), flag("bare")];
        props.extend(description.area.as_ref().map(|a| val("area", a.as_str())));
        let view = description.view.clone();
        (self.out).batch(|em| em.request("screenshot", number, &view, &props));
    }

    /// The answer to `?screenshot`
    pub fn picture_came(&mut self, number: u64, props: &[Prop]) {
        let description = self.description.as_mut();
        let waits = |d: &&mut Description| d.state == State::Taking && d.number == number;
        let Some(description) = description.filter(waits) else {
            return;
        };
        let picture = read_picture(props).ok().map(|(picture, _)| picture);
        let picture = picture.filter(|p| p.width.min(p.height) >= LEAST);
        match picture.and_then(|p| p.shrink(LARGEST).to_png()) {
            Some(png) => {
                description.picture = png;
                self.have_described();
            }
            None => self.end_description("no-picture"),
        }
    }

    fn have_described(&mut self) {
        let Some(provider) = self.provider() else {
            return self.end_description("off");
        };
        // Someone may have chosen another one in the meantime.
        if let Some(who) = (provider.who()).filter(|who| !self.may_have_pictures(&who.id)) {
            return self.ask_for_pictures(who);
        }
        let (model, effort) = (
            self.setting("model").to_owned(),
            self.setting("effort").to_owned(),
        );
        let may_leave = self.may_have_pictures(OLLAMA_CLOUD);
        let number = self.number();
        let Some(description) = &mut self.description else {
            return;
        };
        (description.state, description.number) = (State::Working, number);
        description.stop = Stop::default();
        description.who = who_does(&provider);
        let prompt = Prompt::picture(
            description.picture.clone(),
            &description.language,
            &description.mark,
        );
        let stop = description.stop.clone();
        (self.start)(Job {
            number,
            stop,
            task: Task::Write {
                provider,
                model,
                effort,
                may_leave,
                prompt,
            },
        });
    }

    /// Returns what comes from a job if it isn't about this.
    pub(super) fn hear_description(&mut self, job: u64, progress: Progress) -> Option<Progress> {
        let description = self.description.as_mut();
        let is_it = |d: &&mut Description| d.state == State::Working && d.number == job;
        let Some(description) = description.filter(is_it) else {
            return Some(progress);
        };
        match progress {
            Progress::Sent { model, is_remote } => {
                description.who = match is_remote {
                    true => format!("{model} · Ollama Cloud"),
                    false => format!("{model} · {}", description.who),
                };
            }
            Progress::Done(text) => {
                let text = clean(&text, &description.mark);
                match text.is_empty() {
                    true => self.end_description(tr!("The answer was empty.")),
                    false => {
                        let props = [val("text", text), val("who", description.who.as_str())];
                        let seq = description.seq;
                        self.respond("describe", seq, &props);
                        self.description = None;
                    }
                }
            }
            Progress::Leaves => self.ask_for_pictures(ollama_cloud()),
            Progress::Failed(why) => self.end_description(&why),
            _ => {}
        }
        None
    }

    /// Nobody wants it any more, or it isn't possible.
    pub fn end_description(&mut self, error: &str) {
        let Some(description) = self.description.take() else {
            return;
        };
        description.stop.stop();
        if matches!(description.state, State::Asking(_)) {
            self.page(|page| page.remove("alert", QUESTION));
        }
        self.refuse("describe", description.seq, error);
    }
}
