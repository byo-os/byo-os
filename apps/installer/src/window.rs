//! The window of the installer. It asks for everything first, and only then starts `byo-install-system`, so nothing is changed before
//! the last question.

mod devices;
mod draw;
mod look;
mod work;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_devices_pages::{Home, Pages, Place as DevicesPlace};
use byo_kit::alert::{Alert, Answer};
use byo_kit::formats::{self, Since};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts, Sent};
use byo_kit::props::get;
use byo_kit::{device, language, lists, live, opening, plain};

use byo_kit::{tr, tr_later, tr_now};

use crate::disks::{self, Disk};
use crate::flavor;
use crate::places::{self, Language};
use crate::plan::{self, Files, Place, Plan};
use crate::{layouts, live_marker};

const APP: &str = "org.byo.Installer";
/// The service for connected devices
const LINK: &str = "devices:link";
/// How long it may take to let go of the account
const PATIENCE: Duration = Duration::from_secs(20);

/// The pages, in their order
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Welcome,
    Keyboard,
    Zone,
    Disk,
    Account,
    /// The account for connected devices, which isn't the one of this computer
    Devices,
    Summary,
    /// It is being installed, and there is no way back.
    Work,
    Done,
    Failed,
}

impl Step {
    /// Those that ask something, with what they are called at the side. The first one only says what this is.
    const ASKED: [(Self, &str); 7] = [
        (Self::Welcome, tr_later!("Welcome")),
        (Self::Keyboard, tr_later!("Keyboard")),
        (Self::Zone, tr_later!("Time Zone")),
        (Self::Disk, tr_later!("Disk")),
        (Self::Account, tr_later!("Your Account")),
        (Self::Devices, tr_later!("Your Devices")),
        (Self::Summary, tr_later!("Summary")),
    ];

    fn is_asked(self) -> bool {
        Self::ASKED.iter().any(|(step, _)| *step == self)
    }

    /// The one before or after it. Without the service for devices, nothing is asked about them.
    fn by(self, more: isize, has_devices: bool) -> Self {
        let mut steps = Self::ASKED.iter().map(|(step, _)| *step);
        let at = steps.position(|s| s == self);
        let next = at.and_then(|at| at.checked_add_signed(more));
        match next.and_then(|at| Self::ASKED.get(at)) {
            Some((Self::Devices, _)) if !has_devices => Self::Devices.by(more, has_devices),
            Some((step, _)) => *step,
            None => self,
        }
    }
}

/// A disk, and what to do with it
#[derive(Debug, Clone, PartialEq)]
struct Target {
    disk: Disk,
    place: Place,
}

/// What someone has chosen and typed
#[derive(Debug, Clone, Default, PartialEq)]
struct Choices {
    language: String,
    keyboard: String,
    zone: String,
    target: usize,
    files: Files,
    is_encrypted: bool,
    encryption: String,
    encryption_again: String,
    full_name: String,
    user: String,
    computer: String,
    password: String,
    password_again: String,
    logs_in: bool,
}

/// A list that is too long to look through
#[derive(Default)]
struct Search {
    words: String,
    /// The items that it has asked for
    range: Range<usize>,
    /// The places of those that are found
    found: Vec<usize>,
    items: Parts,
}

pub(crate) enum Input {
    Commands(Vec<Command>),
    Step(String),
    Percent(Option<u8>),
    /// The installation has ended.
    Ended(Result<(), String>),
    /// The keyboard couldn't be changed. If it could, this program ends with the session.
    Keyboard(String),
}

struct App {
    out: SharedOut,
    /// The language and formats that everything was drawn with
    language: Since,
    inputs: Sender<Input>,
    step: Step,
    choices: Choices,
    /// What someone has changed by themselves, so it no longer follows from something else
    own: HashMap<&'static str, bool>,
    targets: Vec<Target>,
    /// Why there is no list of disks
    problem: String,
    /// The step that was drawn last
    shown: Option<Step>,
    search: Search,
    sent: Sent,
    actions: byo_kit::dialog::Actions,
    /// Who did something here last
    seat: String,
    doing: String,
    /// None if nobody knows
    percent: Option<u8>,
    error: String,
    /// The number of the next request
    asked: u64,
    look: look::Look,
    /// The account for connected devices, and what of it is shown
    pages: Pages,
    devices: Parts,
    /// What to install, and until when to wait, once the service has been told to let go of the account
    leaving: Option<(Plan, Instant)>,
    /// It has let go of it.
    has_left: bool,
}

/// What can be chosen: whole disks and free space on them
fn targets_of(disks: &[Disk]) -> Vec<Target> {
    let usable = disks.iter().filter(|d| d.problem().is_none());
    let of_disk = |disk: &Disk| {
        // Space that nobody uses comes first, as nothing is lost there.
        let free = disk.gap().filter(|_| !disk.parts.is_empty());
        let places = free.map(Place::Free).into_iter().chain([Place::Whole]);
        let disk = disk.clone();
        let targets = places.map(|place| Target {
            disk: disk.clone(),
            place,
        });
        targets.collect::<Vec<_>>()
    };
    usable.flat_map(of_disk).collect()
}

/// Where a choice is in a new list. If the disk has changed, it is still meant, but never another one instead: that could be
/// erased then.
fn find_again(before: Option<&Target>, now: &[Target]) -> usize {
    let Some(before) = before else { return 0 };
    let is_same = |t: &Target| {
        let (a, b) = (&t.disk, &before.disk);
        (&a.path, &a.model, &a.serial, a.size) == (&b.path, &b.model, &b.serial, b.size)
    };
    let is_whole = |t: &Target| t.place == Place::Whole;
    let kind = |t: &&Target| is_same(t) && is_whole(t) == is_whole(before);
    let found = now.iter().find(kind);
    let at = found.and_then(|found| now.iter().position(|t| t == found));
    at.unwrap_or(usize::MAX)
}

impl Choices {
    /// Why one can't go on from this page, if it is something that one should be told
    fn problem(&self, step: Step, has_target: bool) -> Option<&'static str> {
        let passwords = |one: &str, other: &str| match (one, other) {
            ("", _) => Some(tr!("Enter a password")),
            (one, other) if one != other => Some(tr!("The passwords don’t match")),
            _ => None,
        };
        match step {
            Step::Disk if !has_target => Some(""),
            Step::Disk if self.is_encrypted => passwords(&self.encryption, &self.encryption_again),
            Step::Account => {
                let wrong_name = self.full_name.contains([':', ',', '=']);
                wrong_name
                    .then_some(tr!("The name can’t contain “:”, “,” or “=”"))
                    .or_else(|| plan::wrong_user(&self.user))
                    .or_else(|| plan::wrong_computer(&self.computer))
                    .or_else(|| passwords(&self.password, &self.password_again))
            }
            _ => None,
        }
    }

    fn plan(&self, target: &Target) -> Plan {
        let text = |text: &str| text.trim().to_owned();
        Plan {
            disk: target.disk.clone(),
            place: target.place.clone(),
            files: self.files,
            encryption: match self.is_encrypted {
                true => self.encryption.clone(),
                false => String::new(),
            },
            language: self.language.clone(),
            keyboard: self.keyboard.clone(),
            time_zone: self.zone.clone(),
            computer: text(&self.computer),
            full_name: text(&self.full_name),
            user: text(&self.user),
            password: self.password.clone(),
            logs_in: self.logs_in,
            taken: Vec::new(),
        }
    }

    fn follow(&mut self, language: &Language) {
        language.id.clone_into(&mut self.language);
        language.keyboard.clone_into(&mut self.keyboard);
        language.zone.clone_into(&mut self.zone);
    }
}

impl App {
    fn new(out: SharedOut, inputs: Sender<Input>) -> Self {
        let look = look::Look::new(&out);
        // This is enough to know whether there is the service. The rest comes when someone is at that step.
        out.batch(|em| em.observe("link-account"));
        let pages = Pages::new(out.clone(), "w", Home::Settings).within(APP);
        let mut choices = Choices::default();
        let mut step = Step::Welcome;
        match work::remembered() {
            // The session has started again with another keyboard.
            Some(language) => {
                choices.follow(places::language_of(&language));
                step = Step::Zone;
            }
            None => choices.follow(&places::LANGUAGES[0]),
        }
        if layouts::current() != "us" || step == Step::Zone {
            choices.keyboard = layouts::current();
        }
        let mut app = Self {
            out,
            language: Since::now(),
            inputs,
            step,
            choices,
            own: HashMap::new(),
            targets: Vec::new(),
            problem: String::new(),
            shown: None,
            search: Search::default(),
            sent: Sent::default(),
            actions: byo_kit::dialog::Actions::new(),
            seat: String::new(),
            doing: String::new(),
            percent: Some(0),
            error: String::new(),
            asked: 0,
            look,
            pages,
            devices: Parts::default(),
            leaving: None,
            has_left: false,
        };
        app.page(|page| draw::window(&app.look, page));
        app.show();
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn target(&self) -> Option<&Target> {
        self.targets.get(self.choices.target)
    }

    fn problem(&self) -> Option<&'static str> {
        self.choices.problem(self.step, self.target().is_some())
    }

    /// The page as a whole, whenever there is another one
    fn show(&mut self) {
        // If this page is drawn again, such as in another language, its list is still the same one, and doesn't ask for its items again.
        let range = match self.shown == Some(self.step) {
            true => std::mem::take(&mut self.search.range),
            false => 0..0,
        };
        self.shown = Some(self.step);
        self.search = Search {
            range,
            ..Search::default()
        };
        self.sent = Sent::default();
        self.find();
        let mut page = Page::new(());
        draw::page(self, &mut page);
        page.send(&self.out);
        self.update();
    }

    /// Only what changes while someone is on it, so nothing that they type into goes away
    fn update(&mut self) {
        let mut page = Page::new(());
        draw::update(self, &mut page);
        page.send(&self.out);
    }

    fn has_devices(&self) -> bool {
        self.has_left || self.leaving.is_some() || self.pages.model().account.is_some()
    }

    /// What is at the side, and where it is now
    fn steps(&self) -> (Vec<&'static str>, Option<usize>) {
        let asked = Step::ASKED.iter().skip(1);
        let asked = asked.filter(|(step, _)| *step != Step::Devices || self.has_devices());
        let (mut steps, mut names): (Vec<_>, Vec<_>) = asked.copied().unzip();
        steps.push(Step::Work);
        names.push(tr_later!("Installation"));
        let names = names.into_iter().map(|name| tr_now!(name)).collect();
        let at = match self.step {
            // All of them are done.
            Step::Done => Some(steps.len()),
            Step::Failed => Some(steps.len() - 1),
            step => steps.iter().position(|s| *s == step),
        };
        (names, at)
    }

    fn go(&mut self, step: Step) {
        if step == Step::Devices {
            let name = self.choices.full_name.trim();
            self.pages.name = Some(name.to_owned()).filter(|n| !n.is_empty());
            self.pages.show(DevicesPlace::Account);
        } else if self.step == Step::Devices {
            self.pages.close();
        }
        if step == Step::Disk && self.step != Step::Disk {
            self.look_for_disks();
        }
        self.step = step;
        self.show();
        self.focus();
    }

    /// Have keys go to the window. What had the focus is gone with its page.
    fn focus(&self) {
        self.page(|page| page.focus("body", &self.seat));
    }

    fn look_for_disks(&mut self) {
        let before = self.target().cloned();
        match disks::list() {
            Ok(all) => {
                self.targets = targets_of(&all);
                self.problem.clear();
            }
            Err(why) => {
                self.targets.clear();
                self.problem = why;
            }
        }
        self.choices.target = find_again(before.as_ref(), &self.targets);
    }

    /// Something else could have changed the disks, such as Disk Utility. What someone types stays if nothing has.
    fn look_again(&mut self) {
        let before = (self.targets.clone(), self.problem.clone());
        self.look_for_disks();
        if before != (self.targets.clone(), self.problem.clone()) {
            self.show();
        }
    }

    /// Open the app that can make space on a disk, or show what is on it.
    fn open_disk_utility(&mut self, event: &[Prop]) {
        let (seq, props) = (self.asked, opening::asked_by(event));
        self.asked += 1;
        self.out
            .batch(|em| em.request("launch", seq, "apps:byo-disk-utility", &props));
    }

    /// Have the service for connected devices end here, so that nothing changes while the account is copied. The name of this
    /// computer is still that of the live system until then.
    fn leave(&mut self, plan: Plan) {
        let seq = self.asked;
        self.asked += 2;
        let this = self.pages.model().this().map(|d| d.id.clone());
        let name = plan.computer.replace('-', " ");
        self.out.batch(|em| {
            if let Some(this) = &this {
                let props = [val("device", &**this), val("name", &*name)];
                em.request("rename", seq, LINK, &props)?;
            }
            em.request("hand-over", seq + 1, LINK, &[])
        });
        self.leaving = Some((plan, Instant::now() + PATIENCE));
    }

    /// The service has answered, or hasn't in time.
    fn left(&mut self, is_fine: bool) {
        let Some((plan, _)) = self.leaving.take() else {
            return;
        };
        if is_fine {
            self.has_left = true;
            return work::install(&plan, self.inputs.clone());
        }
        let why =
            tr!("Nothing was installed, as your devices account couldn’t be prepared for it.");
        self.fail(why.to_owned());
    }

    fn fail(&mut self, why: String) {
        // The account is used here again, so that someone can try again with it.
        if std::mem::take(&mut self.has_left) || self.pages.model().is_ready() {
            let seq = self.asked;
            self.asked += 1;
            self.out
                .batch(|em| em.request("hand-over", seq, LINK, &[flag("back")]));
        }
        self.error = why;
        self.step = Step::Failed;
        self.show();
    }

    fn tick(&mut self) {
        self.pages.now = byo_devices_pages::now();
        self.pages.tick();
        if matches!(&self.leaving, Some((_, until)) if *until <= Instant::now()) {
            self.left(false);
        }
        if self.step == Step::Work && self.look.tick() {
            self.update();
        }
        self.follow_pages();
    }

    /// Show what has changed about connected devices.
    fn follow_pages(&mut self) {
        let has_changed = self.pages.has_changed();
        // There is no other page here that they could go to.
        let _ = self.pages.take_move();
        if has_changed {
            self.update();
        }
    }

    /// How long nothing changes by itself
    fn wait(&self) -> Duration {
        let turn = self.look.wait().filter(|_| self.step == Step::Work);
        let left = self.leaving.as_ref();
        let left = left.map(|(_, until)| until.saturating_duration_since(Instant::now()));
        let all = [turn, left, self.pages.wait()];
        let least = all.into_iter().flatten().min();
        least.unwrap_or(Duration::from_secs(60))
    }

    /// The names of what is in the list of this page
    fn found_names(&self) -> Option<(Vec<usize>, usize)> {
        let words = &self.search.words;
        match self.step {
            Step::Keyboard => {
                let all = layouts::all();
                let at = all.iter().position(|l| l.id == self.choices.keyboard);
                Some((places::find(all, |l| &l.name, words), at?))
            }
            Step::Zone => {
                let all = places::zones();
                let at = all.iter().position(|z| z.id == self.choices.zone);
                Some((places::find(all, |z| &z.name, words), at?))
            }
            _ => None,
        }
    }

    fn find(&mut self) {
        self.search.found = self.found_names().unwrap_or_default().0;
    }

    /// The place of what is chosen in the list
    fn selected(&self) -> Option<usize> {
        let (_, at) = self.found_names()?;
        self.search.found.iter().position(|i| *i == at)
    }

    fn handle(&mut self, input: Input) -> bool {
        match input {
            Input::Commands(commands) => {
                if formats::is_new(&commands) && self.language.has_changed() {
                    self.look.draw_again();
                    self.page(|page| draw::window(&self.look, page));
                    self.show();
                }
                return commands.into_iter().all(|command| self.command(command));
            }
            Input::Step(name) => self.doing = name,
            Input::Percent(percent) => self.percent = percent,
            Input::Ended(Ok(())) => {
                self.step = Step::Done;
                self.show();
                return true;
            }
            Input::Ended(Err(why)) => {
                self.fail(why);
                return true;
            }
            Input::Keyboard(why) => {
                work::forget();
                self.alert(
                    Alert::new(tr!("The keyboard layout couldn’t be changed.")).text(&why),
                    "said",
                );
            }
        }
        self.update();
        true
    }

    /// Returns whether it goes on.
    fn command(&mut self, command: Command) -> bool {
        if self.pages.hear(&command) {
            self.follow_pages();
            return true;
        }
        if let Command::Response { kind, props, .. } = &command {
            let error = get(props, "error");
            match (kind.as_str(), error) {
                ("hand-over", _) => self.left(error.is_none()),
                ("launch", Some(why)) => {
                    let alert = Alert::new(tr!("Disk Utility couldn’t be opened."));
                    self.alert(alert.text(&plain::line(why, 200)), "said");
                }
                _ => {}
            }
            return true;
        }
        let Command::Event {
            kind,
            seq,
            id,
            props,
        } = command
        else {
            return true;
        };
        let (kind, id) = (kind.as_str(), id.as_ref());
        let is_handled = self.event(kind, id, &props);
        let handled = [val("handled", is_handled.to_string())];
        self.out.batch(|em| em.ack(kind, seq, &handled));
        // The disk would be half done.
        let is_busy = self.step == Step::Work;
        is_busy
            || !matches!(
                (kind, id),
                ("quit", "main") | ("close", "w") | ("press", "leave")
            )
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        if let Some(seat) = get(props, "seat") {
            seat.clone_into(&mut self.seat);
        }
        match (id, kind) {
            ("main", "quit") | ("w", "close") => return true,
            ("w", "activate") => {
                if self.step == Step::Disk {
                    self.look_again();
                }
                self.focus();
                return true;
            }
            ("w", "configure") => {
                device::configured("w", props);
                self.page(|page| page.resize("w", props));
                return true;
            }
            ("body", "keydown") => match (get(props, "key"), self.step) {
                (Some("Enter"), Step::Done) => self.press("restart"),
                (Some("Enter"), step) if step.is_asked() => self.press("next"),
                _ => return false,
            },
            // A double click, or Enter
            ("list", "open") => self.press("next"),
            ("list", "range") => {
                let at = |name| get(props, name).and_then(|n| n.parse().ok()).unwrap_or(0);
                let before = std::mem::replace(&mut self.search.range, at("first")..at("last") + 1);
                // What is chosen can be far below. The list has no size before this, so it couldn't scroll.
                if let Some(at) = self.selected().filter(|_| before.is_empty()) {
                    // With a few of those after it, so that it isn't at the very end
                    let last = self.search.found.len().saturating_sub(1);
                    let to = [val("index", (at + 3).min(last).to_string())];
                    self.page(|page| page.message("reveal", "list", &to));
                }
            }
            ("list", "select") => {
                let index = get(props, "current").and_then(|i| i.parse::<usize>().ok());
                let index = index.and_then(|i| self.search.found.get(i));
                match (self.step, index) {
                    (Step::Keyboard, Some(i)) => {
                        layouts::all()[*i].id.clone_into(&mut self.choices.keyboard);
                    }
                    (Step::Zone, Some(i)) => {
                        places::zones()[*i].id.clone_into(&mut self.choices.zone);
                    }
                    _ => {}
                }
            }
            ("find", "input") => {
                value.clone_into(&mut self.search.words);
                self.find();
                self.update();
                // What was found is seen from the start, and not where the list was before.
                let to = [val("index", self.selected().unwrap_or(0).to_string())];
                self.page(|page| page.message("reveal", "list", &to));
                return true;
            }
            ("language", "change") => {
                let keyboard = std::mem::take(&mut self.choices.keyboard);
                self.choices.follow(places::language_of(value));
                // This session speaks it from now on, too, and with it these pages.
                let code = language::plain(value);
                self.page(|page| page.message("set", "settings:region", &[val("language", code)]));
                // A keyboard that someone has chosen is the one that they have.
                if layouts::current() != "us" {
                    self.choices.keyboard = keyboard;
                }
            }
            // These only show what we say.
            ("target", "change") => {
                self.choices.target = value.parse().unwrap_or(usize::MAX);
                self.page(|page| page.patch("radio-group", id, &[val("value", value)]));
            }
            ("files", "change") => {
                self.choices.files = Files::parse(value);
                self.page(|page| page.patch("select", id, &[val("value", value)]));
            }
            ("encrypt", "change") => {
                self.choices.is_encrypted = get(props, "checked") == Some("true");
                // There are two more rows.
                self.show();
                return true;
            }
            ("logs-in", "change") => {
                self.choices.logs_in = get(props, "checked") == Some("true");
                let checked = val("checked", self.choices.logs_in.to_string());
                self.page(|page| page.patch("switch", id, &[checked]));
            }
            ("ask-install", "press") => {
                let is_sure = Answer::of(props).button == "install";
                self.page(|page| page.remove("alert", "ask-install"));
                if is_sure {
                    self.install();
                }
            }
            ("ask-keyboard", "press") => {
                let is_sure = Answer::of(props).button == "use";
                self.page(|page| page.remove("alert", "ask-keyboard"));
                if is_sure {
                    work::remember(&self.choices.language);
                    work::set_keyboard(&self.choices.keyboard, self.inputs.clone());
                }
            }
            ("said", "press") => self.page(|page| page.remove("alert", "said")),
            (_, "input") => self.typed(id, value),
            (_, "submit") if self.problem().is_none() => self.next(),
            ("utility", "press") => self.open_disk_utility(props),
            (_, "press") => self.press(id),
            _ => return false,
        }
        self.update();
        true
    }

    fn typed(&mut self, id: &str, value: &str) {
        let choices = &mut self.choices;
        let field = match id {
            "full-name" => &mut choices.full_name,
            "user" => &mut choices.user,
            "computer" => &mut choices.computer,
            "password" => &mut choices.password,
            "password-again" => &mut choices.password_again,
            "encryption" => &mut choices.encryption,
            "encryption-again" => &mut choices.encryption_again,
            _ => return,
        };
        value.clone_into(field);
        for name in ["user", "computer"] {
            if id == name {
                self.own.insert(name, !value.is_empty());
            }
        }
        let is_own = |name| self.own.get(name).copied().unwrap_or(false);
        let user = plan::user_for(&choices.full_name);
        let mut follow = Vec::new();
        if id == "full-name" && !is_own("user") {
            choices.user = user.clone();
            follow.push(("user", user.clone()));
        }
        if matches!(id, "full-name" | "user") && !is_own("computer") {
            choices.computer = match choices.user.as_str() {
                "" => String::new(),
                user => format!("{}-computer", user.replace('_', "-")),
            };
            follow.push(("computer", choices.computer.clone()));
        }
        self.page(|page| {
            for (id, value) in follow {
                page.patch("text-field", id, &[val("value", value)]);
            }
        });
    }

    fn alert(&self, alert: Alert, id: &str) {
        self.page(|page| alert.parent("w").put(id, page));
    }

    fn press(&mut self, id: &str) {
        match id {
            "back" => self.go(self.step.by(-1, self.has_devices())),
            "earlier" | "later" => self.look.turn(id == "later"),
            "next" if self.problem().is_none() => self.next(),
            "again" => self.go(Step::Disk),
            "look" => {
                self.look_for_disks();
                self.show();
            }
            "restart" => work::restart(),
            _ => {}
        }
    }

    fn next(&mut self) {
        let is_new = self.choices.keyboard != layouts::current();
        if self.step == Step::Keyboard && is_new && live::is_live() {
            let text = tr!(
                "The desktop starts again with this layout. Save your work in other apps first. The installer then continues from here."
            );
            let alert = Alert::new(tr!("Use this keyboard layout?")).text(text);
            self.alert(
                alert.button("use", tr!("Use Layout")).cancel(),
                "ask-keyboard",
            );
            return;
        }
        if self.step != Step::Summary {
            self.go(self.step.by(1, self.has_devices()));
            return;
        }
        let Some(target) = self.target() else { return };
        let name = target.disk.name();
        let alert = match target.place {
            Place::Whole => Alert::new(&tr!(
                "Erase “{name}” and install {system}?",
                name,
                system = live::system_name()
            ))
            .text(&format!(
                "{}\n\n{}",
                draw::what_is_there(target),
                tr!("You can’t undo this action.")
            ))
            .danger("install", tr!("Erase and Install")),
            Place::Free(_) => Alert::new(&tr!(
                "Install {system} on “{name}”?",
                system = live::system_name(),
                name
            ))
            .text(tr!(
                "New partitions are made in the free space. What else is on the disk stays there."
            ))
            .button("install", tr!("Install")),
        };
        self.alert(alert.with("only-people", "true").cancel(), "ask-install");
    }

    fn install(&mut self) {
        let Some(target) = self.target() else { return };
        let mut plan = self.choices.plan(target);
        self.doing.clear();
        self.percent = Some(0);
        self.look.begin();
        self.step = Step::Work;
        match self.pages.model().is_ready() {
            true => {
                plan.taken = devices::files();
                self.leave(plan);
            }
            false => work::install(&plan, self.inputs.clone()),
        }
        self.show();
        self.focus();
    }

    /// Something in the summary: what it is, and what was chosen
    fn summary(&self) -> Vec<(&'static str, String)> {
        let choices = &self.choices;
        let layout = layouts::all().iter().find(|l| l.id == choices.keyboard);
        let zone = places::zones().iter().find(|z| z.id == choices.zone);
        let target = self.target();
        let disk = target.map_or(String::new(), |t| draw::name_of(t, false));
        let encryption = if choices.is_encrypted {
            tr!("On")
        } else {
            tr!("Off")
        };
        let account = match choices.full_name.trim() {
            "" => choices.user.clone(),
            name => format!("{name} ({})", choices.user),
        };
        let mut all = vec![
            (
                tr!("Language"),
                places::language_of(&choices.language).name.to_owned(),
            ),
            (
                tr!("Keyboard"),
                layout.map_or(&choices.keyboard, |l| &l.name).clone(),
            ),
            (
                tr!("Time zone"),
                zone.map_or(&choices.zone, |z| &z.name).clone(),
            ),
            (tr!("Disk"), disk),
            (tr!("File system"), choices.files.name().to_owned()),
            (tr!("Encryption"), encryption.to_owned()),
            (tr!("Account"), account),
            (tr!("Computer name"), choices.computer.clone()),
        ];
        if self.has_devices() {
            let account = devices::account(&self.pages);
            let account = account.unwrap_or_else(|| tr!("Not set up").to_owned());
            all.push((tr!("Devices"), account));
        }
        all
    }

    fn items(&self) -> Vec<byo_kit::page::Part> {
        let selected = self.selected();
        let range = self.search.range.clone();
        let found = self.search.found.iter().enumerate();
        let shown = found.skip(range.start).take(range.len());
        let name = |i: usize| match self.step {
            Step::Keyboard => layouts::all()[i].name.clone(),
            _ => places::zones()[i].name.clone(),
        };
        shown
            .map(|(at, i)| draw::item(at, &name(*i), lists::label(selected == Some(at))))
            .collect()
    }
}

/// Whether it can do anything here, and why not
fn obstacle() -> Option<String> {
    if !live_marker().exists() {
        return Some(
            tr!("Start the computer from a disc or USB drive to install the system.").to_owned(),
        );
    }
    flavor::find().err()
}

pub fn run(io: Io, _: Vec<String>) -> i32 {
    let out = SharedOut::new(io.output);
    let (sender, inputs) = mpsc::channel();
    formats::observe(&out);
    let mut app = App::new(out, sender.clone());
    if let Some(why) = obstacle() {
        app.error = why;
        app.step = Step::Failed;
        app.show();
    }
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)));
        });
        // Nobody is there any more, but what goes on has to end.
        byo::pipes::exit(0);
    });
    loop {
        let input = inputs.recv_timeout(app.wait());
        let goes_on = match input {
            Ok(input) => app.handle(input),
            Err(RecvTimeoutError::Timeout) => true,
            Err(RecvTimeoutError::Disconnected) => false,
        };
        if !goes_on {
            break;
        }
        app.tick();
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disks::{GIB, MIB, Part};

    #[test]
    fn steps_have_an_order() {
        assert_eq!(Step::Welcome.by(1, true), Step::Keyboard);
        assert_eq!(Step::Welcome.by(-1, true), Step::Welcome);
        assert_eq!(Step::Summary.by(1, true), Step::Summary);
        assert_eq!(Step::Account.by(-1, true), Step::Disk);
        // Without the service for it, that one isn't there.
        assert_eq!(Step::Account.by(1, true), Step::Devices);
        assert_eq!(Step::Account.by(1, false), Step::Summary);
        assert_eq!(Step::Summary.by(-1, false), Step::Account);
    }

    #[test]
    fn where_it_can_go() {
        let empty = Disk {
            path: "/dev/a".into(),
            size: 100 * GIB,
            ..Disk::default()
        };
        let part = Part {
            start: MIB,
            size: 50 * GIB,
            ..Part::default()
        };
        let half = Disk {
            table: "gpt".into(),
            parts: vec![part],
            ..empty.clone()
        };
        let small = Disk {
            size: GIB,
            ..empty.clone()
        };
        let all = targets_of(&[empty, half, small]);
        let whole: Vec<bool> = all.iter().map(|t| t.place == Place::Whole).collect();
        assert_eq!(whole, [true, false, true]);
    }

    #[test]
    fn another_disk_is_never_chosen() {
        let disk = |path: &str| Disk {
            path: path.into(),
            size: 100 * GIB,
            ..Disk::default()
        };
        let (a, b) = (disk("/dev/a"), disk("/dev/b"));
        let whole = |disk: &Disk| Target {
            disk: disk.clone(),
            place: Place::Whole,
        };
        let changed = Disk {
            table: "gpt".into(),
            parts: vec![Part::default()],
            ..b.clone()
        };
        let now = [whole(&a), whole(&changed)];
        assert_eq!(find_again(None, &now), 0);
        assert_eq!(find_again(Some(&whole(&b)), &now), 1);
        // It was taken out, so nothing is chosen.
        assert_eq!(now.get(find_again(Some(&whole(&b)), &now[..1])), None);
    }

    #[test]
    fn what_is_missing() {
        let mut choices = Choices::default();
        assert_eq!(choices.problem(Step::Disk, false), Some(""));
        assert_eq!(choices.problem(Step::Disk, true), None);
        choices.is_encrypted = true;
        assert!(choices.problem(Step::Disk, true).is_some());
        choices.encryption = "a".into();
        choices.encryption_again = "a".into();
        assert_eq!(choices.problem(Step::Disk, true), None);

        assert!(choices.problem(Step::Account, true).is_some());
        choices.user = "ana".into();
        choices.computer = "ana-computer".into();
        choices.password = "b".into();
        let why = choices.problem(Step::Account, true);
        assert_eq!(why, Some("The passwords don’t match"));
        choices.password_again = "b".into();
        assert_eq!(choices.problem(Step::Account, true), None);
    }

    #[test]
    fn plans_are_right() {
        let mut choices = Choices {
            full_name: " Ana Silva ".into(),
            user: "ana".into(),
            computer: "ana-computer".into(),
            password: "b".into(),
            encryption: "typed, but switched off again".into(),
            ..Choices::default()
        };
        choices.follow(places::language_of("pt_PT"));
        let target = Target {
            disk: Disk::default(),
            place: Place::Whole,
        };
        let plan = choices.plan(&target);
        assert_eq!(plan.check(), Ok(()));
        assert_eq!(
            (plan.encryption.as_str(), plan.full_name.as_str()),
            ("", "Ana Silva")
        );
        assert_eq!(plan.time_zone, "Europe/Lisbon");
    }

    #[test]
    fn all_pages_can_be_drawn() {
        let (out, take) = byo_kit::out::test_out();
        let (sender, _inputs) = mpsc::channel();
        let mut app = App::new(out, sender);
        let steps = Step::ASKED.map(|(step, _)| step);
        // What is in two places stops this.
        for step in steps
            .into_iter()
            .chain([Step::Work, Step::Done, Step::Failed])
        {
            app.step = step;
            app.show();
        }
        app.step = Step::Work;
        app.show();
        drop(take());
        app.press("later");
        app.update();
        assert!(take().contains("words-title"));
        // Without the service, there is no step for devices.
        assert_eq!(app.steps().0.len(), 6);
    }

    #[test]
    fn a_page_that_is_drawn_again_keeps_its_list() {
        // Only where there is a list of layouts
        if layouts::all().is_empty() {
            return;
        }
        let (out, take) = byo_kit::out::test_out();
        let (sender, _inputs) = mpsc::channel();
        let mut app = App::new(out, sender);
        app.go(Step::Keyboard);
        app.event("range", "list", &[val("first", "0"), val("last", "9")]);
        drop(take());
        // As when the language changes. The list still has its size, so it doesn't ask again.
        app.show();
        assert!(take().contains("+list-item item-9"));
        app.go(Step::Zone);
        assert!(!take().contains("+list-item"));
    }
}
