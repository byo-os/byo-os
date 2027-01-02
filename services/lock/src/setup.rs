//! The sheet of Settings in which someone sets up another way to unlock. It is ours, so that what they enter stays here. Nothing can be
//! set up without the password, or whoever finds the computer unlocked for a moment could add their own finger.

use byo::Prop;
use byo_kit::component::{Heard, Installer, News, list};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, Sheet, flag_if};
use byo_kit::props::{get, has};
use byo_kit::random;
use byo_kit::{tr, tr_now};

use crate::fingers::{self, FINGERS};
use crate::pattern::{Drawn, Pattern};
use crate::readers::{Read, Reader, Task};
use crate::talk::{Say, Secret, Talk};
use crate::ways::{DOTS, Hash, Way, problem_with_pin};
use crate::{Input, Mode, Screen, face, tokens};

/// Whose sheet it is, as people see it
const APP: &str = "org.byo.Preferences";
const WIDTH: u32 = 400;

/// What there is on this computer
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Around {
    pub fingers: fingers::There,
    pub has_tokens: bool,
    pub has_camera: bool,
    pub has_models: bool,
}

impl Around {
    /// This asks others, so it can take a moment.
    pub fn look(user: &str) -> Self {
        Self {
            fingers: fingers::there(user),
            has_tokens: tokens::is_there(),
            has_camera: face::has_camera(),
            has_models: face::models().is_some(),
        }
    }

    /// The component that is missing for it
    fn missing(&self, way: Way) -> Option<&'static str> {
        match way {
            Way::Fingerprint if self.fingers == fingers::There::NoService => Some("fprintd"),
            Way::Key if !self.has_tokens => Some("libfido2"),
            Way::Face if self.has_camera && !self.has_models => Some(face::MODELS),
            _ => None,
        }
    }

    /// Why it can't be used, for people
    fn trouble(&self, way: Way) -> Option<&'static str> {
        match way {
            Way::Fingerprint if self.fingers == fingers::There::NoReader => {
                Some(tr!("No fingerprint reader was found."))
            }
            Way::Face if !self.has_camera => Some(tr!("No camera was found.")),
            _ => None,
        }
    }
}

#[derive(Default)]
enum Step {
    /// The password, or whatever else PAM asks for
    #[default]
    Password,
    /// It finds out what there is.
    Looks,
    Missing(Box<Installer>),
    Trouble(String),
    /// The second time, it is the same as this.
    Pin(Option<Secret>),
    Pattern(Option<Secret>),
    Finger,
    Key,
    /// The PIN of the security key
    KeyPin,
    Face,
    Done,
}

pub struct Setup {
    way: Way,
    step: Step,
    /// What PAM asks for, if it isn't the password
    ask: Option<String>,
    /// The number of the conversation
    talk: Option<(u64, Talk)>,
    /// The password, until it is asked for
    early: Option<Secret>,
    has_asked: bool,
    is_busy: bool,
    typed: Secret,
    /// Each step has a new one, which gets the focus.
    field: u64,
    message: String,
    pattern: Pattern,
    /// The name for fprintd
    finger: String,
    reader: Option<(u64, Reader)>,
    progress: u8,
    hint: String,
    /// News are about the component with this number.
    installer: u64,
    parts: Parts,
}

/// What someone sees at the top
fn title(way: Way) -> &'static str {
    match way {
        Way::Password | Way::Pin => tr!("Set PIN"),
        Way::Pattern => tr!("Set Pattern"),
        Way::Fingerprint => tr!("Add Fingerprint"),
        Way::Key => tr!("Add Security Key"),
        Way::Face => tr!("Set Up Face Recognition"),
    }
}

fn finger_label(name: &str) -> &str {
    let known = FINGERS.iter().find(|f| f.0 == name);
    known.map_or(name, |f| tr_now!(f.1))
}

impl Screen {
    /// Tell the settings what there is, and what is set up.
    pub fn tell_ways(&self) {
        if !matches!(self.mode, Mode::Lock) {
            return;
        }
        let state = |way: Way| match way {
            way if self.ways.has(way) => "set",
            _ if self.is_broken || self.around.trouble(way).is_some() => "unavailable",
            way if self.around.missing(way).is_some() => "missing",
            _ => "none",
        };
        let ways = Way::OTHERS.map(|w| format!("{}={}", w.name(), state(w)));
        let keys = self.ways.keys.iter();
        let keys: Vec<_> = keys
            .map(|k| format!("{}={}", random::hex(&k.id), k.name))
            .collect();
        let props = [val("ways", ways.join("\n")), val("keys", keys.join("\n"))];
        self.page(|page| page.patch("locker", "screen", &props));
    }

    /// Find out what there is, on another thread.
    pub fn look_around(&mut self) {
        let look = self.look.clone();
        self.work(move || Input::Around(look()));
    }

    pub fn is_around(&mut self, around: Around) {
        self.around = around;
        self.tell_ways();
        if let Some(Setup {
            step: Step::Looks, ..
        }) = self.setup
        {
            self.setup_way();
        }
    }

    /// `.forget`. It needs no password, as it only makes things safer.
    pub fn forget_way(&mut self, props: &[Prop]) {
        let Some(way) = get(props, "way").and_then(Way::of_name) else {
            return;
        };
        self.ways.forget(way, get(props, "key"));
        if let Err(e) = self.ways.save() {
            tracing::warn!("can't forget a way to unlock: {e}");
        }
        self.tell_ways();
    }

    /// `.set-up`
    pub fn set_up(&mut self, props: &[Prop]) {
        let way = get(props, "way").and_then(Way::of_name);
        let (Some(way), Some(parent)) = (way, get(props, "parent")) else {
            return;
        };
        if self.is_shown || !matches!(self.mode, Mode::Lock) {
            return;
        }
        self.end_setup();
        let step = match self.is_broken {
            true => Step::Trouble(tr!("Passwords can’t be checked on this computer.").into()),
            false => Step::Password,
        };
        self.setup = Some(Setup {
            way,
            step,
            ask: None,
            talk: None,
            early: None,
            has_asked: false,
            is_busy: false,
            typed: Secret::default(),
            field: 0,
            message: String::new(),
            pattern: Pattern::default(),
            finger: FINGERS[0].0.to_owned(),
            reader: None,
            progress: 0,
            hint: String::new(),
            installer: 0,
            parts: Parts::default(),
        });
        let sheet = Sheet {
            id: "setup",
            parent,
            only_people: true,
            ..Sheet::new(APP, title(way), WIDTH)
        };
        self.page(|page| sheet.window(page, |_| ()));
        self.draw_setup();
    }

    pub fn end_setup(&mut self) {
        let Some(mut setup) = self.setup.take() else {
            return;
        };
        if let Step::Missing(installer) = &mut setup.step {
            installer.act("stop-component", &self.out);
        }
        self.stop_setup_reader(&mut setup);
        self.page(|page| page.remove("app-window", "setup"));
    }

    fn stop_setup_reader(&self, setup: &mut Setup) {
        if setup.reader.take().is_some() && setup.way == Way::Face {
            self.camera_is_off();
        }
    }

    /// Go to another step, with a new field.
    fn setup_goes_to(&mut self, step: Step) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        setup.step = step;
        setup.field += 1;
        setup.typed = Secret::default();
        setup.pattern.clear();
        setup.message.clear();
        setup.hint.clear();
        (setup.is_busy, setup.progress) = (false, 0);
        self.draw_setup();
    }

    /// The same step again, as something was wrong
    fn setup_says(&mut self, message: &str) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        setup.field += 1;
        setup.typed = Secret::default();
        setup.pattern.clear();
        setup.is_busy = false;
        message.clone_into(&mut setup.message);
        self.draw_setup();
    }

    /// The password was right, so it is about what someone wanted.
    fn setup_way(&mut self) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        let way = setup.way;
        let step = match (self.around.trouble(way), self.around.missing(way)) {
            (Some(trouble), _) => Step::Trouble(trouble.to_owned()),
            (_, Some(missing)) => {
                let mut installer = Installer::new(list::component(missing), APP);
                self.reads += 1;
                setup.installer = self.reads;
                if let Some(inputs) = self.inputs.clone() {
                    let number = self.reads;
                    installer.tell(move |news| drop(inputs.send(Input::News(number, news))));
                }
                Step::Missing(Box::new(installer))
            }
            _ => match way {
                Way::Password | Way::Pin => Step::Pin(None),
                Way::Pattern => Step::Pattern(None),
                Way::Fingerprint => {
                    let known = self.around.fingers.known();
                    let mut new = FINGERS.iter().filter(|f| !known.iter().any(|k| k == f.0));
                    if let Some(new) = new.next() {
                        new.0.clone_into(&mut setup.finger);
                    }
                    Step::Finger
                }
                Way::Key => Step::Key,
                Way::Face => Step::Face,
            },
        };
        let is_key = matches!(step, Step::Key);
        self.setup_goes_to(step);
        if is_key {
            self.setup_reads(Task::AddKey(self.ways.keys.clone(), None));
        }
    }

    fn setup_reads(&mut self, task: Task) {
        self.reads += 1;
        let number = self.reads;
        let reader = (self.read)(task, number);
        let Some(setup) = &mut self.setup else {
            return;
        };
        match reader {
            Some(reader) => {
                setup.reader = Some((number, reader));
                setup.message.clear();
                setup.hint.clear();
                setup.progress = 0;
            }
            None => tr!("It doesn’t work on this computer.").clone_into(&mut setup.message),
        }
        self.draw_setup();
    }

    /// Returns whether the reader with this number is that of the sheet.
    pub fn setup_has_read(&mut self, number: u64, read: &Read) -> bool {
        let Some(mut setup) = self.setup.take() else {
            return false;
        };
        if setup.reader.as_ref().is_none_or(|r| r.0 != number) {
            self.setup = Some(setup);
            return false;
        }
        let goes_on = matches!(
            read,
            Read::Waits | Read::Camera(_) | Read::Hint(_) | Read::Step(_)
        );
        if !goes_on {
            self.stop_setup_reader(&mut setup);
        }
        self.setup = Some(setup);
        let ways = self.ways.clone();
        match read.clone() {
            Read::Camera(name) => {
                self.camera_is_on(&name);
                return true;
            }
            Read::Waits | Read::Right | Read::Wrong | Read::Nobody => {}
            Read::Hint(hint) => {
                if let Some(setup) = &mut self.setup {
                    setup.hint = hint;
                }
            }
            Read::Step(percent) => {
                if let Some(setup) = &mut self.setup {
                    (setup.progress, setup.hint) = (percent, String::new());
                }
            }
            Read::Ended(why) => {
                self.setup_says(&why);
                return true;
            }
            Read::NeedsPin(is_wrong) => {
                self.setup_goes_to(Step::KeyPin);
                if is_wrong {
                    self.setup_says(tr!("Incorrect PIN"));
                }
                return true;
            }
            Read::Fingers => {
                self.ways.fingerprint = true;
                self.setup_saves(ways);
                // It knows one more now.
                self.look_around();
                return true;
            }
            Read::Key(key) => {
                self.ways.keys.push(key);
                self.setup_saves(ways);
                return true;
            }
            Read::Face(looks) => {
                self.ways.face = Some(looks);
                self.setup_saves(ways);
                return true;
            }
        }
        self.draw_setup();
        true
    }

    /// `ways` is what there was before.
    fn setup_saves(&mut self, ways: crate::ways::Ways) {
        let Some(way) = self.setup.as_ref().map(|s| s.way) else {
            return;
        };
        self.ways.renew(way);
        if let Err(e) = self.ways.save() {
            tracing::warn!("can't save a way to unlock: {e}");
            self.ways = ways;
            let why = tr!("This couldn’t be saved ({reason}).", reason = e.to_string());
            return self.setup_goes_to(Step::Trouble(why));
        }
        self.tell_ways();
        match way {
            // There is nothing more to say.
            Way::Password | Way::Pin | Way::Pattern => self.end_setup(),
            _ => self.setup_goes_to(Step::Done),
        }
    }

    /// A PIN or pattern was entered twice.
    pub fn setup_hashed(&mut self, number: u64, hash: Hash) {
        let way = match &self.setup {
            Some(setup) if setup.field == number && setup.is_busy => setup.way,
            _ => return,
        };
        let ways = self.ways.clone();
        match way {
            Way::Pattern => self.ways.pattern = Some(hash),
            _ => self.ways.pin = Some(hash),
        }
        self.setup_saves(ways);
    }

    fn setup_hashes(&mut self, text: Secret) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        setup.is_busy = true;
        let number = setup.field;
        self.draw_setup();
        self.work(move || Input::Hashed(number, Hash::of(&text)));
    }

    /// What PAM says. Returns whether it was for the sheet.
    pub fn setup_heard(&mut self, number: u64, say: &Say) -> bool {
        let Some(setup) = &mut self.setup else {
            return false;
        };
        let Some((_, talk)) = setup.talk.as_ref().filter(|t| t.0 == number) else {
            return false;
        };
        match say {
            Say::Ask { text, is_secret } => {
                let is_first = !std::mem::replace(&mut setup.has_asked, true);
                match setup.early.take() {
                    Some(early) if is_first && *is_secret => talk.answer(early),
                    _ => {
                        let text = text.trim().trim_end_matches(':');
                        setup.ask = Some(byo_kit::plain::line(text, 80));
                        self.setup_says("");
                    }
                }
            }
            Say::Tell { text, .. } => {
                setup.message = byo_kit::plain::line(text, 200);
                self.draw_setup();
            }
            Say::End(result) => {
                (setup.talk, setup.early, setup.ask) = (None, None, None);
                match result {
                    // Anyone could open it after some wrong PINs, as only the password counts then.
                    Ok(()) if !setup.has_asked => {
                        let why = tr!("Your account has no password. Set one first.");
                        self.setup_goes_to(Step::Trouble(why.into()));
                    }
                    Ok(()) if setup.way.is_entered() => self.setup_way(),
                    Ok(()) => {
                        self.setup_goes_to(Step::Looks);
                        self.look_around();
                    }
                    Err(why) if why.is_empty() => self.setup_says(tr!("Incorrect password")),
                    Err(why) => self.setup_says(&byo_kit::plain::line(why, 200)),
                }
            }
        }
        true
    }

    /// Someone goes on, with what is in the field.
    fn setup_goes_on(&mut self) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        if setup.is_busy {
            return;
        }
        let typed = std::mem::take(&mut setup.typed);
        match &mut setup.step {
            Step::Password => {
                setup.message.clear();
                setup.is_busy = true;
                if let Some((_, talk)) = &setup.talk {
                    talk.answer(typed);
                    return self.draw_setup();
                }
                (setup.early, setup.has_asked) = (Some(typed), false);
                if let Some(person) = self.people.first() {
                    self.talks += 1;
                    setup.talk = Some((self.talks, (self.begin)(person, None, self.talks)));
                }
                self.draw_setup();
            }
            Step::Pin(None) => match problem_with_pin(&typed) {
                Some(problem) => self.setup_says(problem),
                None => self.setup_goes_to(Step::Pin(Some(typed))),
            },
            Step::Pin(Some(first)) => match *first == typed {
                true => self.setup_hashes(typed),
                false => {
                    self.setup_goes_to(Step::Pin(None));
                    self.setup_says(tr!("The PINs don’t match. Try again."));
                }
            },
            Step::Finger => {
                let finger = setup.finger.clone();
                self.setup_reads(Task::AddFinger(finger));
            }
            Step::KeyPin if !typed.is_empty() => {
                self.setup_goes_to(Step::Key);
                self.setup_reads(Task::AddKey(self.ways.keys.clone(), Some(typed)));
            }
            Step::Key => self.setup_reads(Task::AddKey(self.ways.keys.clone(), None)),
            Step::Face => self.setup_reads(Task::LearnFace),
            Step::Trouble(_) | Step::Done => self.end_setup(),
            _ => {}
        }
    }

    fn setup_draws_pattern(&mut self, kind: &str, props: &[Prop]) {
        let Some(setup) = &mut self.setup else {
            return;
        };
        let Step::Pattern(first) = &mut setup.step else {
            return;
        };
        if setup.is_busy {
            return;
        }
        let drawn = setup.pattern.event(kind, props);
        let text = setup.pattern.text();
        match (drawn, first.take()) {
            (Drawn::Done, None) if setup.pattern.count() < DOTS => {
                self.setup_says(tr!("Connect at least 4 dots."));
            }
            (Drawn::Done, None) => self.setup_goes_to(Step::Pattern(Some(text))),
            (Drawn::Done, Some(first)) if first == text => self.setup_hashes(text),
            (Drawn::Done, Some(_)) => self.setup_says(tr!("The patterns don’t match. Try again.")),
            (_, before) => {
                *first = before;
                if kind == "pointerdown" && drawn == Drawn::Changed {
                    setup.message.clear();
                    self.page(|page| capture("setup-pattern", props, page));
                }
                self.draw_setup();
            }
        }
    }

    /// Returns whether it was for the sheet.
    pub fn setup_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let Some(setup) = &mut self.setup else {
            return false;
        };
        if let Step::Missing(installer) = &mut setup.step {
            let is_ours = installer.event(kind, id, &self.out)
                || kind == "press"
                    && match id.strip_prefix("do-") {
                        Some("again") => {
                            installer.look_again();
                            true
                        }
                        Some(name) => installer.act(name, &self.out),
                        None => false,
                    };
            if is_ours {
                self.draw_setup();
                return true;
            }
        }
        if let Some(number) = id.strip_prefix("setup-field-") {
            if number == setup.field.to_string() && matches!(kind, "input" | "change") {
                setup.typed = get(props, "value").unwrap_or_default().to_owned().into();
                if kind == "change" && has(props, "entered") {
                    self.setup_goes_on();
                }
            }
            return true;
        }
        match (kind, id) {
            ("configure", "setup") => self.page(|page| page.resize("setup", props)),
            ("activate", "setup") => {}
            ("close", "setup") | ("press", "setup-no") => self.end_setup(),
            ("keydown", "setup-body") if get(props, "key") == Some("Escape") => self.end_setup(),
            ("press", "setup-yes") => self.setup_goes_on(),
            ("press", "setup-known") if matches!(setup.step, Step::Finger) => {
                let ways = self.ways.clone();
                self.ways.fingerprint = true;
                self.setup_saves(ways);
            }
            ("press", "setup-more") if matches!(setup.step, Step::Done) => self.setup_way(),
            ("change", "setup-finger") => {
                let chosen = get(props, "value").unwrap_or_default();
                if let Some(finger) = FINGERS.iter().find(|f| f.0 == chosen) {
                    finger.0.clone_into(&mut setup.finger);
                    self.draw_setup();
                }
            }
            (_, "setup-pattern") => self.setup_draws_pattern(kind, props),
            _ => return false,
        }
        true
    }

    /// About the component that is on its way
    pub fn setup_news(&mut self, number: u64, news: News) {
        let Some(setup) = self.setup.as_mut().filter(|s| s.installer == number) else {
            return;
        };
        let Step::Missing(installer) = &mut setup.step else {
            return;
        };
        match installer.hear(news, &self.out) {
            Heard::Nothing => {}
            Heard::Changed => self.draw_setup(),
            Heard::Installed => {
                self.setup_goes_to(Step::Looks);
                self.look_around();
            }
        }
    }

    // How it looks

    fn draw_setup(&mut self) {
        let Some(mut setup) = self.setup.take() else {
            return;
        };
        let known = self.around.fingers.known();
        let content = Part::new("view", "setup-content", |id, page| {
            page.view(id, "w-full flex-col items-center gap-3", |page| {
                setup.draw(known, page);
            });
        });
        let dialog = Dialog::new("setup-dialog", title(setup.way), setup.actions(known));
        let all = vec![dialog.part(vec![content])];
        self.page(|page| setup.parts.update("setup-body", all, page));
        self.setup = Some(setup);
    }
}

/// All that a finger or pointer does goes to this view until it is released.
pub fn capture(id: &str, props: &[Prop], page: &mut Page) {
    if let Some(pointer) = get(props, "pointer-id") {
        page.message("capture", id, &[val("pointer-id", pointer)]);
    }
}

impl Setup {
    fn actions(&self, known: &[String]) -> Actions {
        let all = Actions::new();
        let is_reading = self.reader.is_some();
        let yes = |all: Actions, label: &str| all.confirm("setup-yes", label);
        match &self.step {
            Step::Trouble(_) => yes(all, tr!("Done")),
            Step::Done => {
                let more = match self.way {
                    Way::Fingerprint => Some(tr!("Add Another Finger…")),
                    Way::Key => Some(tr!("Add Another Key…")),
                    _ => None,
                };
                yes(all, tr!("Done")).when(more.is_some(), |all| {
                    all.also("setup-more", more.unwrap_or_default())
                })
            }
            step => {
                let all = all.cancel("setup-no", tr!("Cancel"));
                match step {
                    Step::Password | Step::Pin(None) | Step::KeyPin => {
                        yes(all, tr!("Continue")).disabled_if(self.is_busy)
                    }
                    Step::Pin(Some(_)) => yes(all, tr!("Set PIN")).disabled_if(self.is_busy),
                    Step::Finger if !known.is_empty() && !is_reading => {
                        yes(all, tr!("Add Finger")).also("setup-known", tr!("Use Known Fingers"))
                    }
                    Step::Finger => yes(all, tr!("Add Finger")).disabled_if(is_reading),
                    Step::Face => yes(all, tr!("Start")).disabled_if(is_reading),
                    // It starts by itself, and has ended.
                    Step::Key if !is_reading => yes(all, tr!("Try Again")),
                    _ => all,
                }
            }
        }
    }

    fn draw(&self, known: &[String], page: &mut Page) {
        let note = |id: &str, text: &str, page: &mut Page| {
            page.text(id, text, "w-full text-sm text-fg-muted text-center");
        };
        let say = |text: &str, page: &mut Page| {
            page.text("setup-text", text, "w-full text-base text-fg text-center");
        };
        let is_reading = self.reader.is_some();
        match &self.step {
            Step::Password => {
                say(
                    tr!("Enter your password to change how the screen is unlocked."),
                    page,
                );
                self.field(self.ask.as_deref().unwrap_or(tr!("Password")), page);
            }
            Step::Looks => {
                let class = "w-full text-base text-fg text-center";
                page.busy("setup-text", tr!("Checking this computer…"), class);
            }
            Step::Missing(installer) => installer.shown().draw("", page),
            Step::Trouble(why) => say(why, page),
            Step::Pin(None) => {
                say(tr!("Choose a PIN of 4 to 16 digits."), page);
                self.field(tr!("New PIN"), page);
                let text = tr!("After 5 wrong attempts, only your password unlocks the screen.");
                note("setup-note", text, page);
            }
            Step::Pin(Some(_)) => {
                say(tr!("Enter the PIN again."), page);
                self.field(tr!("New PIN"), page);
            }
            Step::Pattern(first) => {
                let text = match first {
                    None => tr!("Draw a pattern that connects at least 4 dots."),
                    Some(_) => tr!("Draw the pattern again."),
                };
                say(text, page);
                let colors = ("bg-fg-muted", "bg-accent");
                self.pattern
                    .draw("setup-pattern", colors, self.is_busy, page);
                if first.is_none() {
                    let text =
                        tr!("Others can easily see a pattern while you draw it. A PIN is safer.");
                    note("setup-note", text, page);
                }
            }
            Step::Finger if is_reading => {
                let finger = finger_label(&self.finger);
                let text = tr!(
                    "{finger}: touch the fingerprint reader, and lift it again, until this is done.",
                    finger
                );
                say(&text, page);
                self.bar(page);
            }
            Step::Finger => {
                if !known.is_empty() {
                    let names: Vec<_> = known.iter().map(|f| finger_label(f)).collect();
                    let text = tr!(
                        "The reader knows these already: {names}",
                        names = byo_kit::formats::list(&names)
                    );
                    say(&text, page);
                }
                let options = FINGERS.map(|(name, label)| format!("{name}={}", tr_now!(label)));
                let props = [
                    val("options", options.join("\n")),
                    val("value", &*self.finger),
                    val("aria-label", tr!("Finger")),
                    val("class", "w-56"),
                ];
                page.put("select", "setup-finger", &props);
                let text = tr!("All fingers that the reader knows unlock the screen.");
                note("setup-note", text, page);
            }
            Step::Key => {
                say(
                    tr!("Connect your security key, and touch it once it blinks."),
                    page,
                );
                let text = tr!("Whoever has this key can unlock the screen with it.");
                note("setup-note", text, page);
            }
            Step::KeyPin => {
                say(tr!("Enter the PIN of your security key."), page);
                self.field(tr!("PIN"), page);
            }
            Step::Face if is_reading => {
                say(tr!("Look at the camera."), page);
                self.bar(page);
            }
            Step::Face => {
                say(
                    tr!(
                        "The camera looks at your face, and turns it into numbers that stay on this computer. No pictures are kept."
                    ),
                    page,
                );
                let text = tr!(
                    "This is less safe than a PIN: someone who looks like you, or a good photo of you, may unlock the screen."
                );
                note("setup-note", text, page);
            }
            Step::Done => {
                let text = match self.way {
                    Way::Fingerprint => tr!("You can unlock the screen with your fingerprint now."),
                    Way::Key => tr!("You can unlock the screen with your security key now."),
                    _ => tr!("You can unlock the screen with your face now."),
                };
                say(text, page);
            }
        }
        if !self.message.is_empty() {
            let class = "w-full text-sm text-danger text-center";
            page.text("setup-message", &self.message, class);
        }
    }

    fn field(&self, hint: &str, page: &mut Page) {
        let mut props = vec![
            val("placeholder", hint),
            val("aria-label", hint),
            val("purpose", "password"),
            val("events", "input,change"),
            val("spelling", "off"),
            val("class", "w-56"),
            flag("autofocus"),
        ];
        flag_if(&mut props, "disabled", self.is_busy);
        page.put("text-field", &format!("setup-field-{}", self.field), &props);
    }

    fn bar(&self, page: &mut Page) {
        let props = [
            val("class", "w-full max-w-xs"),
            val("value", self.progress.to_string()),
            val("max", "100"),
        ];
        page.put("progress-bar", "setup-bar", &props);
        // There is always space for it, so that nothing jumps.
        let hint = if self.hint.is_empty() {
            "\u{a0}"
        } else {
            &self.hint
        };
        let class = "w-full text-sm text-fg-muted text-center";
        page.text("setup-hint", hint, class);
    }
}
