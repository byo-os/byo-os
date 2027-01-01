//! Writing mails, each in a window of its own.
//!
//! The service keeps the drafts. Whatever is typed goes there a moment later, so nobody has to save anything. Only
//! if it can't, a `state` object has it, in case this program crashes, too.

use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};
use byo_kit::tr;

use super::letter::{self, Drawn};
use super::{Asked, FILES, Mail, Toast, Wish, dropped_paths, words};

pub const FIELDS: [&str; 4] = ["to", "cc", "bcc", "subject"];

/// How long to wait for more that is typed
const PAUSE: Duration = Duration::from_millis(400);

/// How long until it is tried again, if the draft couldn't be kept
const AGAIN: Duration = Duration::from_secs(5);

/// How many people to suggest
const PEOPLE: usize = 6;

/// What is in a mail. The order is that of `FIELDS`.
#[derive(Debug, Clone, Default, PartialEq)]
struct Content {
    fields: [String; 4],
    text: String,
    spans: String,
    paragraphs: String,
}

/// How that which is selected looks
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Format {
    pub styles: Vec<String>,
    pub paragraph: String,
    pub link: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct File {
    pub number: u64,
    pub name: String,
    pub size: u64,
}

/// People who may be meant
pub struct Found {
    pub field: &'static str,
    /// Names and what to put into the field
    pub people: Vec<(String, String)>,
    pub at: usize,
}

/// A window with a draft
pub struct Composer {
    pub number: u64,
    /// The ID of the draft
    pub id: String,
    pub account: String,
    /// What is in the fields now, and what was the last thing that we have put there
    now: Content,
    first: Content,
    pub is_rich: bool,
    /// Counts how often it was changed to rich and back, as that needs another field
    turn: usize,
    pub has_copies: bool,
    pub files: Vec<File>,
    pub is_attaching: bool,
    pub format: Format,
    /// The address that is typed for a link
    pub link: Option<String>,
    pub found: Option<Found>,
    /// Counts questions for people. Answers to older ones don't matter.
    question: u64,
    pub problem: String,
    pub is_sending: bool,
    /// Nobody got it at first, so that is the first thing to write.
    pub is_new: bool,
    is_changed: bool,
    /// Someone has done something with it, or it was there before.
    is_worth: bool,
    /// The text that it began with, such as the signature
    start: String,
    /// When it is saved
    due: Option<Instant>,
    /// The `state` object has what the service doesn't.
    is_held: bool,
    drawn: Drawn,
}

/// The number of a window for writing, and what of it an ID stands for: `c4-to`
pub fn window_of(id: &str) -> Option<(u64, &str)> {
    let id = id.rsplit(':').next().unwrap_or(id).strip_prefix('c')?;
    let (number, name) = id.split_once('-').unwrap_or((id, ""));
    Some((number.parse().ok()?, name))
}

fn read_files(props: &[Prop]) -> Vec<File> {
    let (numbers, sizes) = (words::split(props, "numbers"), words::split(props, "sizes"));
    let files = words::split(props, "files")
        .into_iter()
        .zip(numbers)
        .enumerate();
    let files = files.filter_map(|(i, (name, number))| {
        Some(File {
            number: number.parse().ok()?,
            name,
            size: sizes.get(i).and_then(|s| s.parse().ok()).unwrap_or(0),
        })
    });
    files.collect()
}

impl Composer {
    /// The ID of something in its window, or that of the window
    pub fn name(&self, name: &str) -> String {
        match name {
            "" => format!("c{}", self.number),
            name => format!("c{}-{name}", self.number),
        }
    }

    pub fn body(&self) -> String {
        self.name(&format!("text-{}", self.turn))
    }

    pub fn first(&self, name: &str) -> &str {
        match FIELDS.iter().position(|f| *f == name) {
            Some(at) => &self.first.fields[at],
            None => &self.first.text,
        }
    }

    pub fn first_styles(&self) -> (&str, &str) {
        (&self.first.spans, &self.first.paragraphs)
    }

    pub fn subject(&self) -> &str {
        &self.now.fields[3]
    }

    /// Nobody has written anything into it, or it is all gone again.
    fn is_empty(&self) -> bool {
        let text = self.now.text.trim();
        self.now.fields.iter().all(|f| f.trim().is_empty())
            && (text.is_empty() || text == self.start.trim())
            && self.files.is_empty()
            && !self.is_attaching
    }

    fn all(&self) -> Vec<Prop> {
        let fields = FIELDS.iter().zip(&self.now.fields);
        let mut all: Vec<_> = fields.map(|(name, text)| val(name, &**text)).collect();
        all.extend([
            val("text", &*self.now.text),
            val("spans", &*self.now.spans),
            val("paragraphs", &*self.now.paragraphs),
            val("rich", self.is_rich.to_string()),
            val("account", &*self.account),
        ]);
        all
    }

    fn change(&mut self) {
        self.is_changed = true;
        self.is_worth = true;
        self.problem.clear();
        self.due.get_or_insert_with(|| Instant::now() + PAUSE);
    }

    /// Put what was there before a crash into it.
    fn restore(&mut self, props: &[Prop]) {
        for (name, place) in FIELDS.iter().zip(&mut self.now.fields) {
            if let Some(text) = get(props, name) {
                text.clone_into(place);
            }
        }
        let content = &mut self.now;
        for (name, place) in [
            ("text", &mut content.text),
            ("spans", &mut content.spans),
            ("paragraphs", &mut content.paragraphs),
        ] {
            if let Some(text) = get(props, name) {
                text.clone_into(place);
            }
        }
        self.is_rich = get(props, "rich") == Some("true");
        self.first = self.now.clone();
        self.change();
    }
}

impl Mail {
    // -- Beginning --------------------------------------------------------------

    /// Write a new mail.
    pub fn write(&mut self, mail: &words::Mailto) {
        let mut props = vec![
            val("to", &*mail.to),
            val("cc", &*mail.cc),
            val("bcc", &*mail.bcc),
            val("subject", &*mail.subject),
            val("text", &*mail.text),
        ];
        // With the account whose folder someone looks at
        if let super::Place::Folder(id) = &self.place
            && let Some(folder) = self.folder(id)
        {
            props.push(val("account", &*folder.account));
        }
        self.ask("begin", &props, Asked::Begin(Vec::new()));
    }

    /// Another app shares something. That only makes a draft: people see it, and send it themselves.
    pub fn receive(&mut self, props: &[Prop]) {
        if self.service.is_none() {
            return self.wishes.push(Wish::Share(props.to_vec()));
        }
        let of = |name: &str| get(props, name).unwrap_or_default();
        let (text, url) = (of("text"), of("url"));
        let text = match () {
            () if url.is_empty() || text.contains(url) => text.to_owned(),
            () if text.is_empty() => url.to_owned(),
            () => format!("{text}\n\n{url}"),
        };
        let paths = of("paths").lines().filter(|p| p.starts_with('/'));
        let draft = [
            val("to", of("to")),
            val("subject", of("title")),
            val("text", text),
        ];
        let asked = Asked::Begin(paths.map(str::to_owned).collect());
        self.ask("begin", &draft, asked);
    }

    /// Put files into a draft that was just made.
    pub fn attach_to(&mut self, id: &str, paths: &[String]) {
        let composer = self.composers.values().find(|c| c.id == id);
        if let Some(number) = composer.map(|c| c.number) {
            self.attach(number, paths);
        }
    }

    /// Open a draft again. If it is about to be sent, that is stopped first.
    pub fn edit_draft(&mut self, id: &str) {
        if let Some(composer) = self.composers.values().find(|c| c.id == id) {
            let window = composer.name("");
            return self.page(|page| page.message("activate", &window, &[]));
        }
        let is_waiting = self.line(id).is_some_and(|l| l.state == "waiting");
        match is_waiting {
            true => self.ask("unsend", &[val("id", id)], Asked::Unsent),
            false => self.ask("draft", &[val("id", id)], Asked::Draft(id.to_owned())),
        };
    }

    /// A draft from before a crash may be gone, but not what was typed into it.
    pub fn lost_draft(&mut self, id: &str, error: &str) {
        let kept = self.kept.iter().position(|p| get(p, "draft") == Some(id));
        let kept = kept.map(|at| self.kept.remove(at));
        match kept.filter(|p| get(p, "text").is_some()) {
            Some(props) => _ = self.ask("begin", &props, Asked::Begin(Vec::new())),
            None => self.tell(tr!("The draft couldn’t be opened"), error),
        }
    }

    /// Show a draft that the service has told us about.
    pub fn compose(&mut self, props: &[Prop], is_begun: bool) {
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let id = text("id");
        if id.is_empty() || self.composers.values().any(|c| c.id == id) {
            return;
        }
        if has(props, "is-sent") {
            // Only putting it into the folder has failed. Nobody should send it twice.
            self.tell(
                tr!("This message was already sent"),
                tr!("Mail is trying again to add it to the Sent folder."),
            );
            self.ask("send", &[val("id", &*id)], Asked::Other);
            return;
        }
        self.next += 1;
        let content = Content {
            fields: FIELDS.map(text),
            text: text("text"),
            spans: text("spans"),
            paragraphs: text("paragraphs"),
        };
        let mut problem = text("problem");
        if problem.is_empty() {
            problem = text("trouble");
        }
        let mut composer = Composer {
            number: self.next,
            id: id.clone(),
            account: text("account"),
            has_copies: !content.fields[1].is_empty() || !content.fields[2].is_empty(),
            first: content.clone(),
            now: content.clone(),
            is_rich: has(props, "rich"),
            turn: 0,
            files: read_files(props),
            is_attaching: false,
            format: Format::default(),
            link: None,
            found: None,
            question: 0,
            problem,
            is_sending: false,
            is_new: content.fields[0].is_empty(),
            is_changed: false,
            is_worth: !is_begun,
            start: if is_begun {
                content.text.clone()
            } else {
                String::new()
            },
            due: None,
            is_held: false,
            drawn: Drawn::default(),
        };
        let kept = self.kept.iter().position(|p| get(p, "draft") == Some(&*id));
        if let Some(at) = kept {
            let kept = self.kept.remove(at);
            if get(&kept, "text").is_some() {
                composer.restore(&kept);
            }
        }
        let number = composer.number;
        self.page(|page| {
            // The window opens again after a crash.
            page.put("state", &format!("s{number}"), &[val("draft", &*id)]);
            letter::window(&composer, page);
        });
        self.composers.insert(number, composer);
        self.draw_composer(number);
    }

    pub fn draw_composers(&mut self) {
        let all: Vec<_> = self.composers.keys().copied().collect();
        all.into_iter()
            .for_each(|number| self.draw_composer(number));
    }

    fn draw_composer(&mut self, number: u64) {
        let Some(composer) = self.composers.get_mut(&number) else {
            return;
        };
        let mut page = byo_kit::page::Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut composer.drawn);
        drawn.update(composer, &self.accounts, &mut page);
        composer.drawn = drawn;
        page.send(&self.out);
    }

    // -- Keeping ----------------------------------------------------------------

    /// Save what has changed. Returns when there is more to do.
    pub fn keep_drafts(&mut self, now: Instant) -> Duration {
        let is_due = |c: &&Composer| c.due.is_some_and(|due| due <= now);
        let due: Vec<_> = self
            .composers
            .values()
            .filter(is_due)
            .map(|c| c.number)
            .collect();
        due.into_iter().for_each(|number| self.keep(number));
        let left = self.composers.values().filter_map(|c| c.due);
        let left = left.map(|due| due.saturating_duration_since(now));
        left.min().unwrap_or(Duration::from_secs(60))
    }

    fn keep(&mut self, number: u64) {
        let Some(composer) = self.composers.get_mut(&number) else {
            return;
        };
        composer.due = None;
        if !composer.is_changed {
            return;
        }
        let mut props = vec![val("id", &*composer.id)];
        props.extend(composer.all());
        composer.is_changed = false;
        if self.ask("put-draft", &props, Asked::PutDraft(number)) == 0 {
            self.not_kept(number, "unhandled");
        }
    }

    /// The service has it now, so nothing else has to.
    pub fn is_kept(&mut self, number: u64) {
        let Some(composer) = self.composers.get_mut(&number).filter(|c| c.is_held) else {
            return;
        };
        composer.is_held = false;
        composer.problem.clear();
        let draft = [val("draft", &*composer.id)];
        self.page(|page| page.put("state", &format!("s{number}"), &draft));
        self.draw_composer(number);
    }

    pub fn not_kept(&mut self, number: u64, error: &str) {
        let Some(composer) = self.composers.get_mut(&number) else {
            return self.tell(tr!("The draft couldn’t be saved"), error);
        };
        composer.is_changed = true;
        composer.is_held = true;
        composer.is_sending = false;
        composer.due = Some(Instant::now() + AGAIN);
        composer.problem = match error {
            "unhandled" => {
                tr!("The mail service isn’t running. Changes will be saved when it’s available.")
                    .to_owned()
            }
            error => tr!("Changes couldn’t be saved. {error}", error),
        };
        let mut props = vec![val("draft", &*composer.id)];
        props.extend(composer.all());
        self.page(|page| page.put("state", &format!("s{number}"), &props));
        self.draw_composer(number);
    }

    // -- Ending -----------------------------------------------------------------

    /// Its window goes away, and what happens to the draft is up to others.
    pub fn forget_composer(&mut self, number: u64) {
        let Some(composer) = self.composers.remove(&number) else {
            return;
        };
        byo_kit::device::forget(&composer.name(""));
        self.page(|page| {
            page.remove("menu", &composer.name("menus"));
            page.remove("app-window", &composer.name(""));
            page.remove("state", &format!("s{number}"));
        });
        self.close_settings();
    }

    fn close_composer(&mut self, number: u64) {
        let is_nothing = |c: &&Composer| c.is_empty() || !c.is_worth;
        if let Some(composer) = self.composers.get(&number).filter(is_nothing) {
            let ids = [val("ids", &*composer.id)];
            self.ask("remove-draft", &ids, Asked::Other);
            return self.forget_composer(number);
        }
        self.keep(number);
        let Some(composer) = self.composers.get(&number) else {
            return;
        };
        // While nobody else has it, it has to stay.
        if composer.is_held {
            return;
        }
        self.forget_composer(number);
    }

    pub fn close_composers(&mut self) {
        let all: Vec<_> = self.composers.keys().copied().collect();
        all.into_iter()
            .for_each(|number| self.close_composer(number));
    }

    fn send(&mut self, number: u64) {
        self.keep(number);
        let Some(composer) = self.composers.get_mut(&number).filter(|c| !c.is_held) else {
            return;
        };
        if composer.now.fields[..3].iter().all(|f| f.trim().is_empty()) {
            composer.problem = tr!("Enter at least one recipient.").to_owned();
            return self.draw_composer(number);
        }
        composer.is_sending = true;
        let id = [val("id", &*composer.id)];
        self.ask("send", &id, Asked::Sent(number));
        self.draw_composer(number);
    }

    pub fn is_sent(&mut self, number: u64, props: &[Prop]) {
        let Some(composer) = self.composers.get(&number) else {
            return;
        };
        let id = composer.id.clone();
        let text = match composer.subject().trim() {
            "" => tr!("Sending…").to_owned(),
            subject => tr!(
                "Sending “{subject}”…",
                subject = byo_kit::page::cut(subject, 60)
            ),
        };
        self.forget_composer(number);
        // The draft had only to be put into a folder.
        let delay = get(props, "delay")
            .and_then(|d| d.parse().ok())
            .unwrap_or(0);
        if delay == 0 {
            return;
        }
        // Without the window, the button is in a notification.
        if !self.is_open {
            let note = [
                val("app", tr!("Mail")),
                val("app-id", super::APP),
                val("summary", &*text),
                flag("transient"),
            ];
            self.page(|page| {
                page.put_with("notification", "sending", &note, |page| {
                    page.put("action", "unsend", &[val("label", tr!("Undo Send"))]);
                });
            });
        }
        self.toast = Some(Toast {
            text,
            draft: Some(id),
            until: Instant::now() + Duration::from_secs(delay.min(600)),
        });
    }

    pub fn not_sent(&mut self, number: u64, error: &str) {
        let Some(composer) = self.composers.get_mut(&number) else {
            return self.tell(tr!("The message couldn’t be sent"), error);
        };
        composer.is_sending = false;
        error.clone_into(&mut composer.problem);
        self.draw_composer(number);
    }

    // -- Files ------------------------------------------------------------------

    fn attach(&mut self, number: u64, paths: &[String]) {
        let Some(composer) = self
            .composers
            .get_mut(&number)
            .filter(|_| !paths.is_empty())
        else {
            return;
        };
        composer.is_attaching = true;
        composer.is_worth = true;
        let props = [val("id", &*composer.id), val("paths", paths.join("\n"))];
        self.ask("attach", &props, Asked::Attach(number));
        self.draw_composer(number);
    }

    pub fn attached(&mut self, number: u64, props: &[Prop]) {
        if let Some(composer) = self.composers.get_mut(&number) {
            composer.is_attaching = false;
            composer.files = read_files(props);
            self.draw_composer(number);
        }
    }

    /// Some may have been attached before one couldn't be.
    pub fn reload_files(&mut self, number: u64) {
        if let Some(composer) = self.composers.get(&number) {
            let id = [val("id", &*composer.id)];
            self.ask("draft", &id, Asked::Files(number));
        }
    }

    pub fn take_dropped(&mut self, number: u64, drag: &str, props: &[Prop]) {
        let paths = dropped_paths(props);
        let action = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", drag, action.as_slice()));
        let paths = paths.iter().filter_map(|p| p.to_str().map(str::to_owned));
        self.attach(number, &paths.collect::<Vec<_>>());
    }

    // -- Completing addresses ---------------------------------------------------

    fn complete(&mut self, number: u64, field: &'static str) {
        let contacts = self.contacts.clone();
        let Some(composer) = self.composers.get_mut(&number) else {
            return;
        };
        composer.question += 1;
        let question = composer.question;
        let at = FIELDS.iter().position(|f| *f == field).unwrap_or(0);
        let part = words::last_part(&composer.now.fields[at]).1.to_owned();
        let is_done = part.contains('<') || part.chars().count() < 2;
        let Some(contacts) = contacts.filter(|_| !is_done) else {
            composer.found = None;
            return;
        };
        let props = [val("text", part), val("limit", PEOPLE.to_string())];
        self.ask_who(
            &contacts,
            "complete",
            &props,
            Asked::Complete(number, question, field),
        );
    }

    pub fn completed(&mut self, number: u64, question: u64, field: &'static str, props: &[Prop]) {
        let current = self
            .composers
            .get_mut(&number)
            .filter(|c| c.question == question);
        let Some(composer) = current else { return };
        let names = words::split(props, "names").into_iter();
        let mut people: Vec<_> = names.zip(words::split(props, "values")).collect();
        people.truncate(PEOPLE);
        composer.found = (!people.is_empty()).then_some(Found {
            field,
            people,
            at: 0,
        });
        self.draw_composer(number);
    }

    /// Put one of those that were found into the field.
    fn pick(&mut self, number: u64, at: usize, seat: &str) -> bool {
        let Some(composer) = self.composers.get_mut(&number) else {
            return false;
        };
        let Some(found) = composer.found.take() else {
            return false;
        };
        let Some((name, address)) = found.people.get(at) else {
            return false;
        };
        composer.question += 1;
        let row = FIELDS.iter().position(|f| *f == found.field).unwrap_or(0);
        let typed = composer.now.fields[row].clone();
        let start = words::last_part(&typed).0;
        let new = format!("{}{}, ", &typed[..start], words::show_person(name, address));
        composer.now.fields[row].clone_from(&new);
        composer.first.fields[row].clone_from(&new);
        composer.change();
        let field = composer.name(found.field);
        // A value only counts if it is another one than the last that we gave, so it has to be what was typed first.
        self.page(|page| page.patch("text-field", &field, &[val("value", typed)]));
        self.page(|page| page.patch("text-field", &field, &[val("value", new)]));
        self.draw_composer(number);
        let mut end = vec![val("by", "all"), val("to", "forward")];
        end.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.message("move", &field, &end));
        true
    }

    // -- What people do ---------------------------------------------------------

    fn format(&mut self, number: u64, prop: &str, value: &str, seat: &str) {
        if let Some(composer) = self.composers.get(&number).filter(|c| c.is_rich) {
            let mut props = vec![val(prop, value)];
            props.extend((!seat.is_empty()).then(|| val("seat", seat)));
            let field = composer.body();
            self.page(|page| page.message("format", &field, &props));
        }
    }

    fn set_link(&mut self, number: u64, seat: &str) {
        let composer = self.composers.get_mut(&number);
        let Some(link) = composer.and_then(|c| c.link.take()) else {
            return;
        };
        let link = link.trim();
        let is_bare = link.contains('.') && !link.contains([':', ' ']);
        let link = match is_bare && !link.starts_with(['/', '.', '#']) {
            true => format!("https://{link}"),
            false => link.to_owned(),
        };
        // The text still has the focus below that of the card.
        self.format(number, "link", &link, seat);
        self.draw_composer(number);
    }

    fn composer_act(&mut self, number: u64, name: &str, seat: &str) -> bool {
        let is_possible = |c: &&mut Composer| letter::can(c, name);
        let Some(composer) = self.composers.get_mut(&number).filter(is_possible) else {
            return false;
        };
        if let Some(file) = name.strip_prefix("detach-") {
            let props = [val("id", &*composer.id), val("file", file)];
            self.ask("detach", &props, Asked::Attach(number));
            return true;
        }
        match name {
            "send" => self.send(number),
            "keep" => self.keep(number),
            "close" => self.close_composer(number),
            "discard" => {
                let ids = [val("ids", &*composer.id)];
                self.ask("remove-draft", &ids, Asked::Other);
                self.forget_composer(number);
            }
            "attach" => {
                let dialog = [
                    val("mode", "open"),
                    val("parent", composer.name("")),
                    // Translators: The verb, on a button: attach files to a message
                    val("accept", tr!("Attach")),
                    flag("multiple"),
                ];
                let id = composer.name("open");
                self.page(|page| page.put("file-dialog", &id, &dialog));
            }
            "rich" => {
                composer.is_rich = !composer.is_rich;
                composer.turn += 1;
                composer.first = composer.now.clone();
                composer.format = Format::default();
                composer.link = None;
                composer.change();
                let field = composer.body();
                self.draw_composer(number);
                self.page(|page| page.focus(&field, seat));
            }
            "copies" => {
                let is_used = composer.now.fields[1..3].iter().any(|f| !f.is_empty());
                composer.has_copies = !composer.has_copies || is_used;
                composer.first = composer.now.clone();
                composer.found = None;
                self.draw_composer(number);
            }
            "bold" | "italic" | "underline" => self.format(number, "style", name, seat),
            "bullets" => self.format(number, "paragraph", "bullet", seat),
            "numbers" => self.format(number, "paragraph", "number", seat),
            "quote" => self.format(number, "paragraph", "quote", seat),
            "unlink" => self.format(number, "link", "", seat),
            "link" => {
                composer.link = Some(composer.format.link.clone());
                let field = composer.name("link");
                self.draw_composer(number);
                self.page(|page| page.focus(&field, seat));
            }
            "linkset" => self.set_link(number, seat),
            "linkcancel" => {
                composer.link = None;
                self.draw_composer(number);
            }
            _ => return false,
        }
        true
    }

    /// Returns whether it was handled.
    pub fn composer_event(&mut self, number: u64, name: &str, kind: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let Some(composer) = self.composers.get_mut(&number) else {
            return false;
        };
        let act = name
            .strip_prefix("do-")
            .or_else(|| name.strip_prefix("menu-"));
        match (name, kind) {
            ("", "close") => self.close_composer(number),
            ("", "configure") => {
                let window = composer.name("");
                if byo_kit::device::configured(&window, props) {
                    self.draw_composer(number);
                }
                self.resize(&window, props);
            }
            ("body", "keydown") => return self.composer_key(number, props, seat),
            ("open", "select" | "close") => {
                let id = composer.name("open");
                self.page(|page| page.remove("file-dialog", &id));
                let paths = get(props, "paths")
                    .filter(|_| kind == "select")
                    .unwrap_or_default();
                let paths: Vec<_> = paths.lines().map(str::to_owned).collect();
                self.attach(number, &paths);
            }
            ("from", "change") => {
                value.clone_into(&mut composer.account);
                composer.change();
                self.draw_composer(number);
            }
            ("link", "input" | "change") => {
                composer.link = composer.link.take().map(|_| value.to_owned());
                if has(props, "entered") {
                    self.set_link(number, seat);
                }
            }
            ("people", "select" | "open") => {
                let at = get(props, "selected").or(get(props, "index"));
                let at = at.and_then(|at| at.parse().ok());
                return at.is_some_and(|at| self.pick(number, at, seat));
            }
            (_, "pointerdown") => {
                let at = name
                    .strip_prefix("person-")
                    .and_then(|at| at.strip_suffix("-in"));
                let at = at.and_then(|at| at.parse().ok());
                return at.is_some_and(|at| self.pick(number, at, seat));
            }
            (_, "dragover") => {
                let types = get(props, "types").unwrap_or_default();
                let has_files = types.split(',').any(|t| t.trim() == FILES);
                self.action = has_files.then_some("copy");
                return has_files;
            }
            (_, "dragleave") => {}
            (_, "drop") => {
                let Some(drag) = get(props, "drag").map(str::to_owned) else {
                    return false;
                };
                let asked = Asked::Dropped(number, drag.clone());
                self.ask_who(&drag, "paste", &[val("type", FILES)], asked);
            }
            (_, "press" | "activate") if act.is_some() => {
                return self.composer_act(number, act.unwrap_or_default(), seat);
            }
            (_, "input" | "change") => return self.typed(number, name, kind, props),
            (_, "format") => {
                let is_on = |style: &&str| has(props, style);
                let styles = ["bold", "italic", "underline"].into_iter().filter(is_on);
                let text = |name| get(props, name).unwrap_or_default().to_owned();
                composer.format = Format {
                    styles: styles.map(str::to_owned).collect(),
                    paragraph: text("paragraph"),
                    link: text("link"),
                };
                self.draw_composer(number);
            }
            _ => return false,
        }
        true
    }

    fn typed(&mut self, number: u64, name: &str, kind: &str, props: &[Prop]) -> bool {
        let Some(composer) = self.composers.get_mut(&number) else {
            return false;
        };
        let value = get(props, "value").unwrap_or_default();
        let seat = get(props, "seat").unwrap_or_default();
        let Some(at) = FIELDS.iter().position(|f| *f == name) else {
            if !composer.body().ends_with(&format!("-{name}")) || kind != "input" {
                return false;
            }
            let text = |name| get(props, name).unwrap_or_default().to_owned();
            composer.now.text = text("value");
            // A plain field has none, and those from before don't fit any more.
            composer.now.spans = text("spans");
            composer.now.paragraphs = text("paragraphs");
            let had_problem = !composer.problem.is_empty();
            composer.change();
            if had_problem {
                self.draw_composer(number);
            }
            return true;
        };
        if kind == "change" {
            // Enter takes the one that is chosen in the list. If the focus went elsewhere, nobody wants any of them.
            let chosen = composer.found.as_ref().map(|f| f.at);
            match chosen.filter(|_| has(props, "entered")) {
                Some(at) => _ = self.pick(number, at, seat),
                None => {
                    composer.found = None;
                    composer.question += 1;
                    self.draw_composer(number);
                }
            }
            return true;
        }
        if composer.now.fields[at] != value {
            value.clone_into(&mut composer.now.fields[at]);
            composer.change();
            if at < 3 {
                self.complete(number, FIELDS[at]);
            }
            self.draw_composer(number);
        }
        true
    }

    fn composer_key(&mut self, number: u64, props: &[Prop], seat: &str) -> bool {
        let Some(composer) = self.composers.get_mut(&number) else {
            return false;
        };
        let key = get(props, "key").unwrap_or_default();
        let is_plain = !["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m));
        if let Some(found) = composer.found.as_mut().filter(|_| is_plain) {
            let last = found.people.len() - 1;
            match key {
                "ArrowDown" => found.at = (found.at + 1).min(last),
                "ArrowUp" => found.at = found.at.saturating_sub(1),
                "Enter" | "Tab" => {
                    let at = found.at;
                    return self.pick(number, at, seat);
                }
                "Escape" => composer.found = None,
                _ => return false,
            }
            self.draw_composer(number);
            return true;
        }
        if composer.link.is_some() && matches!(key, "Escape" | "Enter") {
            let name = if key == "Enter" {
                "linkset"
            } else {
                "linkcancel"
            };
            return self.composer_act(number, name, seat);
        }
        let found = byo_kit::menus::pressed(&letter::MENUS, props);
        found.is_some_and(|name| self.composer_act(number, name, seat))
    }
}
