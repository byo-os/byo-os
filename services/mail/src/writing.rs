//! Mails that someone writes: keeping them while they do, and sending them.

use std::path::PathBuf;

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::flag_if;
use byo_kit::props::get;
use byo_kit::types;
use byo_kit::{tr, tr_later, tr_now};

use crate::answer::{How, begin};
use crate::compose::new_id;
use crate::drafts::{self, Draft, State, UNSURE};
use crate::live::Health;
use crate::mime::{Headers, Message, Person};
use crate::net::Trouble;
use crate::smtp::Failure;
use crate::store::{ANSWERED, FORWARDED};
use crate::{Answer, Asked, Input, Mailer, ids, lines, local, now, plain, split};

/// How often a server may say “later” before that is too often. The last times are half an hour apart.
const TRIES: u32 = 50;

/// Smaller mails are gone before one could look at how far they are.
const LARGE: u64 = 1 << 20;

fn show_files(draft: &Draft) -> Vec<Prop> {
    vec![
        lines("files", &draft.files, |f| f.name.clone()),
        lines("numbers", &draft.files, |f| f.number.to_string()),
        lines("kinds", &draft.files, |f| f.kind.clone()),
        lines("sizes", &draft.files, |f| f.size.to_string()),
    ]
}

fn id_of(props: &[Prop]) -> String {
    ids(props).into_iter().next().unwrap_or_default()
}

const GONE: &str = tr_later!("This draft no longer exists.");

impl Mailer {
    pub fn list_drafts(&self) -> Vec<Prop> {
        // Empty ones only have a window, and go away with it.
        let mut all: Vec<_> = self.drafts.all().filter(|(_, d)| !d.is_empty()).collect();
        all.sort_by_key(|(_, d)| std::cmp::Reverse(d.modified));
        let to = |d: &Draft| crate::codec::line(&d.to, 200);
        vec![
            val("count", all.len().to_string()),
            lines("ids", &all, |(id, _)| id.clone()),
            lines("tos", &all, |(_, d)| to(d)),
            lines("subjects", &all, |(_, d)| d.subject.clone()),
            lines("snippets", &all, |(_, d)| plain::snippet(&d.text, 200)),
            lines("dates", &all, |(_, d)| d.modified.to_string()),
            lines("states", &all, |(_, d)| d.state.name().to_owned()),
            lines("errors", &all, |(_, d)| d.error.clone()),
            lines("accounts", &all, |(_, d)| d.account.clone()),
            lines("ats", &all, |(_, d)| d.at.to_string()),
            lines("files", &all, |(_, d)| {
                String::from(if d.files.is_empty() { "" } else { "yes" })
            }),
        ]
    }

    pub fn draft(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        let draft = self.drafts.get(&id).ok_or(tr_now!(GONE))?;
        let mut all = vec![
            val("id", id),
            val("account", &*draft.account),
            val("to", &*draft.to),
            val("cc", &*draft.cc),
            val("bcc", &*draft.bcc),
            val("subject", &*draft.subject),
            val("text", &*draft.text),
            val("spans", &*draft.spans),
            val("paragraphs", &*draft.paragraphs),
            val("state", draft.state.name()),
            val("trouble", &*draft.error),
            val("about", &*draft.about),
        ];
        flag_if(&mut all, "rich", draft.is_rich);
        flag_if(&mut all, "is-sent", draft.is_sent);
        all.extend(show_files(draft));
        Ok(all)
    }

    /// The account to write with: the one that is wanted, or else the first one
    fn account_for(&self, wanted: Option<&str>) -> Result<String, String> {
        let wanted = wanted.map(local).filter(|w| self.accounts.contains_key(*w));
        let first = || self.accounts.keys().next().map(String::as_str);
        let id = wanted
            .or_else(first)
            .ok_or(tr!("There’s no account to send from."))?;
        Ok(id.to_owned())
    }

    /// Begin a new mail, or an answer to one.
    pub fn begin(&mut self, asked: &Asked) -> Answer {
        let props = &asked.props;
        let about = id_of(props);
        let text = |name: &str| get(props, name).unwrap_or_default().to_owned();
        let how = get(props, "how").and_then(How::from_name);
        let mut draft = Draft::default();
        let mut files = Vec::new();
        if let Some(how) = how {
            let Some(data) = self.read_mail(&about, asked)? else {
                return Ok(None);
            };
            let (account, _) = split(&about).ok_or(tr_now!(GONE))?;
            draft.account = self.account_for(Some(account))?;
            let own: Vec<Person> = self
                .accounts
                .values()
                .map(|l| l.mailbox.account.person.clone())
                .collect();
            let (headers, _) = Headers::parse(&data);
            let message = Message::read(&data);
            let start = begin(how, &headers, &message, &own);
            draft.to = start.to;
            draft.cc = start.cc;
            draft.subject = start.subject;
            draft.text = start.text;
            draft.answers = start.answers;
            draft.references = start.references;
            draft.is_answer = how != How::Forward;
            draft.about = about;
            if how == How::Forward {
                let all = (0..message.attachments.len()).filter_map(|i| Message::file(&data, i));
                files.extend(all);
            }
        } else {
            draft.account = self.account_for(get(props, "account"))?;
            draft.to = crate::codec::line(&text("to"), 5000);
            draft.cc = crate::codec::line(&text("cc"), 5000);
            draft.bcc = crate::codec::line(&text("bcc"), 5000);
            draft.subject = crate::codec::line(&text("subject"), 1000);
            draft.text = crate::codec::lines(&text("text"));
        }
        let signature = self.accounts.get(&draft.account);
        let signature = signature.map_or("", |l| l.mailbox.account.signature.trim_end());
        if !signature.is_empty() {
            // Programs know that what comes after such a line isn't part of the text.
            draft.text = format!("{}\n\n-- \n{signature}", draft.text.trim_end_matches('\n'));
        }
        draft.start.clone_from(&draft.text);
        // What a link or another app has put there is more than nothing.
        if how.is_none() && !text("text").trim().is_empty() {
            draft.start.clear();
        }
        draft.modified = now();
        let failed = |e: std::io::Error| tr!("Couldn’t write to the disk: {error}", error = e);
        let id = self.drafts.add(draft).map_err(failed)?;
        let mut problem = String::new();
        for (file, data) in files {
            if let Err(e) = self.drafts.attach(&id, &file.name, &file.kind, &data) {
                problem = e.to_string();
            }
        }
        self.tell();
        let mut answer = self.draft(&[val("id", id)])?;
        if !problem.is_empty() {
            answer.push(val("problem", problem));
        }
        Ok(Some(answer))
    }

    /// A draft that can still be changed
    fn editable(&self, id: &str) -> Result<&Draft, String> {
        let draft = self.drafts.get(id).ok_or(tr_now!(GONE))?;
        match draft.state {
            State::Draft => Ok(draft),
            State::Failed if !draft.is_sent => Ok(draft),
            _ => Err(tr!("This message is already being sent.").into()),
        }
    }

    pub fn put_draft(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        let mut draft = self.editable(&id)?.clone();
        let old = draft.clone();
        for (name, place) in [
            ("to", &mut draft.to),
            ("cc", &mut draft.cc),
            ("bcc", &mut draft.bcc),
            ("subject", &mut draft.subject),
            ("text", &mut draft.text),
            ("spans", &mut draft.spans),
            ("paragraphs", &mut draft.paragraphs),
        ] {
            if let Some(text) = get(props, name) {
                text.clone_into(place);
            }
        }
        if let Some(is_rich) = get(props, "rich") {
            draft.is_rich = is_rich == "true";
        }
        if let Some(account) = get(props, "account").map(local)
            && self.accounts.contains_key(account)
        {
            account.clone_into(&mut draft.account);
        }
        if draft == old {
            return Ok(Vec::new());
        }
        draft.modified = now();
        draft.state = State::Draft;
        draft.error.clear();
        let put = self.drafts.put(&id, draft);
        put.map_err(|e| tr!("Couldn’t write to the disk: {error}", error = e))?;
        self.is_changed = true;
        Ok(Vec::new())
    }

    pub fn remove_draft(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        for id in ids(props) {
            if self.sending.contains_key(&id) {
                return Err(tr!("This message is being sent.").into());
            }
            self.drafts.remove(&id).map_err(|_| tr_now!(GONE))?;
        }
        self.tell();
        Ok(Vec::new())
    }

    pub fn attach(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        self.editable(&id)?;
        let mut result = Ok(());
        for path in get(props, "paths")
            .unwrap_or_default()
            .lines()
            .map(PathBuf::from)
        {
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let attached = drafts::read(&path).and_then(|data| {
                let kind = types::by_name(&name).unwrap_or_else(|| types::by_content(&data));
                self.drafts.attach(&id, &name, kind, &data)
            });
            if let Err(e) = attached {
                result = Err(tr!(
                    "“{name}” couldn’t be attached: {error}",
                    name,
                    error = e
                ));
            }
        }
        self.is_changed = true;
        result?;
        self.drafts
            .get(&id)
            .map(show_files)
            .ok_or_else(|| tr_now!(GONE).into())
    }

    pub fn detach(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        self.editable(&id)?;
        let file = get(props, "file")
            .and_then(|f| f.parse().ok())
            .ok_or(tr!("No file was specified."))?;
        self.drafts.detach(&id, file).map_err(|e| e.to_string())?;
        self.is_changed = true;
        self.drafts
            .get(&id)
            .map(show_files)
            .ok_or_else(|| tr_now!(GONE).into())
    }

    // Sending

    pub fn send(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        let draft = self.drafts.get(&id).ok_or(tr_now!(GONE))?;
        if draft.is_sent {
            // Only putting it into the folder has failed.
            let changed = self.drafts.change(&id, |d| d.state = State::Sent);
            changed.map_err(|e| e.to_string())?;
            self.tell();
            return Ok(Vec::new());
        }
        self.editable(&id)?.people()?;
        let account = self.account_for(Some(&draft.account))?;
        let address = self.accounts.get(&account);
        let address = address.map_or(String::new(), |l| l.mailbox.account.person.address.clone());
        let at = now() + self.settings.delay;
        let changed = self.drafts.change(&id, |d| {
            d.account = account;
            d.state = State::Waiting;
            d.at = at;
            d.tries = 0;
            d.error.clear();
            if d.message_id.is_empty() {
                d.message_id = new_id(&address);
            }
        });
        changed.map_err(|e| tr!("Couldn’t write to the disk: {error}", error = e))?;
        self.tell();
        Ok(vec![
            val("at", at.to_string()),
            val("delay", self.settings.delay.to_string()),
        ])
    }

    /// Someone has thought better of it.
    pub fn unsend(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = id_of(props);
        let draft = self
            .drafts
            .get(&id)
            .ok_or(tr!("This message has already been sent."))?;
        if draft.state != State::Waiting {
            return Err(tr!("This message is already being sent.").into());
        }
        let changed = self.drafts.change(&id, |d| d.state = State::Draft);
        changed.map_err(|e| e.to_string())?;
        self.tell();
        Ok(vec![val("id", id)])
    }

    /// Send what is due. Returns when there is more.
    pub fn send_due(&mut self, now: i64) -> Option<i64> {
        let mut next = None;
        let mut due = Vec::new();
        let mut kept = Vec::new();
        for (id, draft) in self.drafts.all() {
            match draft.state {
                State::Waiting if draft.at <= now => due.push(id),
                State::Waiting => {
                    next = Some(next.map_or(draft.at, |n: i64| n.min(draft.at)));
                }
                State::Sent => kept.push((id, draft.account.clone())),
                _ => {}
            }
        }
        for id in due {
            self.send_now(&id, now);
        }
        for (id, account) in kept {
            let Some(live) = self.accounts.get_mut(&account).filter(|l| !l.keeps(&id)) else {
                continue;
            };
            match self.drafts.mail(&id) {
                Ok(data) => live.keep(id, data),
                Err(e) => self.kept(&id, Err(e.to_string())),
            }
        }
        next
    }

    fn postpone(&mut self, id: &str, at: i64, why: &str) {
        let changed = self.drafts.change(id, |d| {
            d.state = State::Waiting;
            d.at = at;
            why.clone_into(&mut d.error);
        });
        if let Err(e) = changed {
            tracing::error!("a mail can't be written to the disk: {e}");
        }
        self.is_changed = true;
    }

    /// It won't be sent, unless someone does something about it.
    fn give_up(&mut self, id: &str, why: &str) {
        let subject = self
            .drafts
            .get(id)
            .map(|d| d.subject.clone())
            .unwrap_or_default();
        let changed = self.drafts.change(id, |d| {
            d.state = State::Failed;
            why.clone_into(&mut d.error);
        });
        if let Err(e) = changed {
            tracing::error!("a mail can't be written to the disk: {e}");
        }
        self.is_changed = true;
        self.complain(&tr!("“{subject}” couldn’t be sent", subject), why);
    }

    fn send_now(&mut self, id: &str, now: i64) {
        let account = self
            .drafts
            .get(id)
            .map(|d| d.account.clone())
            .unwrap_or_default();
        let Some(live) = self.accounts.get(&account) else {
            return self.give_up(id, tr!("The account it was written with no longer exists."));
        };
        let Some(password) = live.password.clone() else {
            let why = live.why();
            let is_waiting = matches!(live.health, Health::Starting);
            return self.postpone(id, now + if is_waiting { 2 } else { 60 }, &why);
        };
        let account = live.mailbox.account.clone();
        let (letter, envelope) = match self.drafts.letter(id, &account.person) {
            Ok(both) => both,
            Err(why) => return self.give_up(id, &why),
        };
        // From now on, nobody knows whether it has arrived, until the server says it.
        if let Err(e) = self.drafts.change(id, |d| d.state = State::Sending) {
            return self.postpone(
                id,
                now + 60,
                &tr!("Couldn’t write to the disk: {error}", error = e),
            );
        }
        let (going, sent) = (self.input.clone(), self.input.clone());
        let (own, copy) = (id.to_owned(), id.to_owned());
        let on_progress = move |done, total| {
            if total > LARGE {
                let _ = going.send(Input::Going(own.clone(), done, total));
            }
        };
        let done = move |result| drop(sent.send(Input::Sent(copy, result)));
        let progress = Box::new(on_progress);
        let sending = crate::work::send(&account, &password, letter, envelope, progress, done);
        self.sending.insert(id.to_owned(), sending);
        self.is_changed = true;
    }

    /// The server has taken it, or not.
    pub fn sent(&mut self, id: &str, result: Result<Vec<u8>, Failure>) {
        self.end_task(&format!("send-{id}"));
        let is_cancelled = self.sending.remove(id).is_some_and(|s| s.is_cancelled);
        let Some(draft) = self.drafts.get(id) else {
            return;
        };
        let (tries, about, is_answer) = (draft.tries, draft.about.clone(), draft.is_answer);
        match result {
            Ok(data) => {
                if let Err(e) = self.drafts.keep_mail(id, &data) {
                    tracing::error!("a mail can't be written to the disk: {e}");
                }
                let changed = self.drafts.change(id, |d| {
                    d.state = State::Sent;
                    d.is_sent = true;
                    d.error.clear();
                });
                if let Err(e) = changed {
                    tracing::error!("a mail can't be written to the disk: {e}");
                }
                if let Some((account, key)) = split(&about)
                    && let Some(live) = self.accounts.get_mut(account)
                {
                    let flag = if is_answer { ANSWERED } else { FORWARDED };
                    live.mailbox.mark(key, flag, true);
                }
                self.is_changed = true;
            }
            Err(Failure::Unsure) => self.give_up(id, tr_now!(UNSURE)),
            Err(_) if is_cancelled => {
                if let Err(e) = self.drafts.change(id, |d| d.state = State::Draft) {
                    tracing::error!("a mail can't be written to the disk: {e}");
                }
                self.is_changed = true;
            }
            Err(Failure::Never(why)) => self.give_up(id, &why),
            Err(Failure::Later(trouble)) => {
                let why = trouble.to_string();
                // Trying it again and again could lock the account.
                let is_final = matches!(trouble, Trouble::Login(_) | Trouble::Certificate { .. });
                if is_final || tries >= TRIES {
                    return self.give_up(id, &why);
                }
                let wait = (30_i64 << tries.min(6)).min(1800);
                if let Err(e) = self.drafts.change(id, |d| d.tries += 1) {
                    tracing::error!("a mail can't be written to the disk: {e}");
                }
                self.postpone(id, now() + wait, &why);
            }
        }
    }

    /// A mail that was sent is in the folder for that, or can't be put there.
    pub fn kept(&mut self, id: &str, result: Result<(), String>) {
        let Err(why) = result else {
            if let Err(e) = self.drafts.remove(id) {
                tracing::warn!("a mail that was sent can't be removed: {e}");
            }
            self.is_changed = true;
            return;
        };
        let why = tr!(
            "The message was sent, but couldn’t be added to the Sent folder: {reason}",
            reason = why
        );
        let changed = self.drafts.change(id, |d| {
            d.state = State::Failed;
            d.is_sent = true;
            d.error = why;
        });
        if let Err(e) = changed {
            tracing::error!("a mail can't be written to the disk: {e}");
        }
        self.is_changed = true;
    }
}
