//! Which mails there are, what is in them, and what people do with them.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use byo::Prop;
use byo_kit::find::simplify;
use byo_kit::out::{flag, val};
use byo_kit::page::flag_if;
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};

use crate::live::Live;
use crate::mime::{Attachment, Message, Person, oddities};
use crate::store::{ANSWERED, FLAGGED, FORWARDED, Mail, Role, SEEN};
use crate::{
    Answer, Asked, Before, Mailer, Searching, Step, UNDOS, ids, lines, split, split_folder,
};

/// A folder that someone looks at is read again if that is longer ago.
const FRESH: Duration = Duration::from_secs(60);

/// What starts programs, or can, on one of the systems that people use
const PROGRAMS: [&str; 44] = [
    "apk",
    "app",
    "appimage",
    "bash",
    "bat",
    "cmd",
    "com",
    "command",
    "cpl",
    "deb",
    "desktop",
    "dll",
    "dmg",
    "exe",
    "flatpakref",
    "hta",
    "htm",
    "html",
    "inf",
    "iso",
    "jar",
    "js",
    "jse",
    "lnk",
    "msi",
    "msp",
    "pkg",
    "pl",
    "ps1",
    "py",
    "rb",
    "reg",
    "rpm",
    "run",
    "scpt",
    "scr",
    "sh",
    "svg",
    "terminal",
    "url",
    "vbs",
    "wsf",
    "xhtml",
    "zsh",
];

/// Whether opening a file could do something else than show it
fn is_risky(file: &Attachment, start: &[u8]) -> bool {
    let end = file
        .name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase());
    let has_end = end.is_some_and(|e| PROGRAMS.contains(&&*e));
    let found = byo_kit::types::by_content(start);
    let is_program = |kind: &str| {
        kind.contains("executable")
            || kind.contains("script")
            || kind.contains("x-elf")
            || kind.contains("html")
    };
    has_end || is_program(found) || is_program(&file.kind) || start.starts_with(b"MZ")
}

fn marks(mail: &Mail) -> String {
    let all = [
        (!mail.is(SEEN), "unread"),
        (mail.is(FLAGGED), "flagged"),
        (mail.is(ANSWERED), "answered"),
        (mail.is(FORWARDED), "forwarded"),
    ];
    let all: Vec<_> = all.iter().filter(|(is, _)| *is).map(|(_, n)| *n).collect();
    all.join(" ")
}

fn titles(people: &[Person]) -> String {
    people
        .iter()
        .map(Person::title)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The words that someone looks for
fn words(text: &str) -> Vec<String> {
    let text = simplify(text);
    text.split_whitespace().map(str::to_owned).collect()
}

fn cache() -> PathBuf {
    byo_kit::folders::cache().join("byo-os/mail")
}

impl Mailer {
    fn live(&self, account: &str) -> Result<&Live, String> {
        self.accounts
            .get(account)
            .ok_or_else(|| tr!("The account doesn’t exist.").into())
    }

    pub fn list(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let folder =
            get(props, "folder").map(|f| split_folder(f).ok_or(tr!("The folder doesn’t exist.")));
        let folder = folder.transpose()?;
        let view = get(props, "view").unwrap_or("inbox");
        if let Some((account, id)) = folder
            && let Some(live) = self.accounts.get_mut(account)
        {
            live.look_at(id, FRESH);
        }
        let wanted = words(get(props, "text").unwrap_or_default());
        let mut all: Vec<(&str, &Mail, u32)> = Vec::new();
        for (account, live) in &self.accounts {
            if folder.is_some_and(|f| f.0 != account) {
                continue;
            }
            let inbox = live.mailbox.role(Role::Inbox).map(|f| f.id);
            let hidden = [Role::Junk, Role::Trash].map(|r| live.mailbox.role(r).map(|f| f.id));
            let is_here = |m: &Mail| match (folder, view) {
                (Some((_, id)), _) => m.folder == id,
                (None, "flagged") => m.is(FLAGGED) && !hidden.contains(&Some(m.folder)),
                (None, "all") => !hidden.contains(&Some(m.folder)),
                _ => Some(m.folder) == inbox,
            };
            let mails = live.mailbox.mails().filter(|m| m.is_shown() && is_here(m));
            let found = mails.filter(|m| wanted.is_empty() || m.has_words(&wanted));
            all.extend(found.map(|m| (&**account, m, live.mailbox.thread(m.key))));
        }
        all.sort_by_key(|(account, m, _)| (std::cmp::Reverse((m.date, m.key)), *account));
        if has(props, "unread") {
            all.retain(|(_, m, _)| !m.is(SEEN));
        }
        if let Some(id) = get(props, "message-id") {
            all.retain(|(_, m, _)| !id.is_empty() && m.message_id == id);
        }
        let mut answer = Vec::new();
        if has(props, "threads") {
            // The newest one stands for all. How many there are, and whether someone has read them
            let mut threads: HashMap<(&str, u32), (usize, bool)> = HashMap::new();
            for (account, mail, thread) in &all {
                let entry = threads.entry((*account, *thread)).or_default();
                entry.0 += 1;
                entry.1 |= !mail.is(SEEN);
            }
            let mut seen = HashSet::new();
            all.retain(|(account, _, thread)| seen.insert((*account, *thread)));
            let get =
                |m: &(&str, &Mail, u32)| threads.get(&(m.0, m.2)).copied().unwrap_or_default();
            answer.push(lines("counts", &all, |m| get(m).0.to_string()));
            answer.push(lines("unread", &all, |m| {
                String::from(if get(m).1 { "yes" } else { "" })
            }));
        }
        answer.push(val("count", all.len().to_string()));
        let limit = get(props, "limit").and_then(|l| l.parse().ok());
        all.truncate(limit.unwrap_or(usize::MAX));
        let ids = lines("ids", &all, |(account, m, _)| {
            format!("{account}-{}", m.key)
        });
        match has(props, "summaries") {
            true => answer.extend(self.summaries(&[ids])),
            false => answer.push(ids),
        }
        Ok(answer)
    }

    /// What a list shows of each. Those that are gone have empty lines.
    pub fn summaries(&self, props: &[Prop]) -> Vec<Prop> {
        let ids = ids(props);
        let mails: Vec<_> = ids.iter().map(|id| self.mail(id)).collect();
        let text = |name: &str, f: &dyn Fn(&Live, &Mail) -> String| {
            lines(name, &mails, |m| {
                m.map(|(live, m)| f(live, m)).unwrap_or_default()
            })
        };
        vec![
            val("ids", ids.join("\n")),
            text("froms", &|_, m| m.from.title().to_owned()),
            text("addresses", &|_, m| m.from.address.clone()),
            text("tos", &|_, m| titles(&m.to)),
            text("subjects", &|_, m| m.subject.clone()),
            text("snippets", &|_, m| m.snippet.clone()),
            text("dates", &|_, m| m.date.to_string()),
            text("marks", &|_, m| marks(m)),
            text("files", &|_, m| {
                String::from(if m.has_files { "yes" } else { "" })
            }),
            text("folders", &|live, m| {
                format!("{}-f{}", live.mailbox.account.id, m.folder)
            }),
            text("roles", &|live, m| {
                live.mailbox.role_of(m).name().to_owned()
            }),
        ]
    }

    /// All mails that belong together, from the first to the last
    pub fn thread(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = ids(props).into_iter().next().unwrap_or_default();
        let (live, mail) = self
            .mail(&id)
            .ok_or(tr!("This message no longer exists."))?;
        let thread = live.mailbox.thread(mail.key);
        let is_away = |m: &Mail| matches!(live.mailbox.role_of(m), Role::Junk | Role::Trash);
        let mails = live.mailbox.mails().filter(|m| m.is_shown());
        let mails = mails.filter(|m| live.mailbox.thread(m.key) == thread);
        let mut all: Vec<_> = mails.filter(|m| m.key == mail.key || !is_away(m)).collect();
        all.sort_by_key(|m| (m.date, m.key));
        // With “All mail”, the same one can be there twice.
        let mut seen = HashSet::new();
        all.retain(|m| {
            m.key == mail.key || m.message_id != mail.message_id || m.message_id.is_empty()
        });
        all.retain(|m| m.message_id.is_empty() || seen.insert(&m.message_id));
        let account = &live.mailbox.account.id;
        let count = val("count", all.len().to_string());
        Ok(vec![
            count,
            lines("ids", &all, |m| format!("{account}-{}", m.key)),
        ])
    }

    /// Read a mail from the disk, or ask the server for it and try again later.
    pub fn read_mail(&mut self, id: &str, asked: &Asked) -> Result<Option<Vec<u8>>, String> {
        let gone = tr!("This message no longer exists.");
        let (account, key) = split(id).ok_or(gone)?;
        let live = self.accounts.get_mut(account).ok_or(gone)?;
        let mail = live.mailbox.mail(key).ok_or(gone)?;
        if mail.has_body {
            match live.mailbox.body(key) {
                Ok(data) => return Ok(Some(data)),
                Err(e) => {
                    tracing::warn!("{id} should be on the disk: {e}");
                    live.mailbox.lose_body(key);
                }
            }
        }
        live.want(key)?;
        self.waiting.push((id.to_owned(), asked.clone()));
        Ok(None)
    }

    pub fn message(&mut self, asked: &Asked) -> Answer {
        let id = ids(&asked.props).into_iter().next().unwrap_or_default();
        let Some(data) = self.read_mail(&id, asked)? else {
            return Ok(None);
        };
        let (live, mail) = self
            .mail(&id)
            .ok_or(tr!("This message no longer exists."))?;
        let (headers, _) = crate::mime::Headers::parse(&data);
        let message = Message::read(&data);
        let from = headers.people("from");
        let reply_to = headers.people("reply-to");
        let show = |name: &str| {
            let people = headers.people(name);
            people
                .iter()
                .map(Person::show)
                .collect::<Vec<_>>()
                .join("\n")
        };
        let starts: Vec<_> = (0..message.attachments.len())
            .map(|i| Message::file(&data, i).map(|(_, d)| d).unwrap_or_default())
            .collect();
        let risky: Vec<_> = message.attachments.iter().zip(&starts).collect();
        let files = &message.attachments;
        let mut warnings = Vec::new();
        if let Some(from) = from.first() {
            warnings.extend(oddities(from, &reply_to));
        }
        let mut props = vec![
            val("id", &*id),
            val("message-id", &*mail.message_id),
            val("subject", headers.text("subject", 1000)),
            val("from", from.first().map(Person::show).unwrap_or_default()),
            val("from-name", mail.from.title()),
            val("from-address", &*mail.from.address),
            val("reply-to", show("reply-to")),
            val("to", show("to")),
            val("cc", show("cc")),
            val("date", mail.date.to_string()),
            val("marks", marks(mail)),
            val(
                "folder",
                format!("{}-f{}", live.mailbox.account.id, mail.folder),
            ),
            val("role", live.mailbox.role_of(mail).name()),
            val("text", message.text),
            val("warnings", warnings.join("\n")),
            lines("files", files, |f| f.name.clone()),
            lines("kinds", files, |f| f.kind.clone()),
            lines("sizes", files, |f| f.size.to_string()),
            lines("inline", files, |f| {
                String::from(if f.is_inline { "yes" } else { "" })
            }),
            lines("risky", &risky, |(f, d)| {
                String::from(if is_risky(f, d) { "yes" } else { "" })
            }),
        ];
        if let Some(html) = message.html {
            props.push(val("html", html));
        }
        flag_if(&mut props, "encrypted", message.is_encrypted);
        Ok(Some(props))
    }

    /// Write a file that came with a mail to `path`, or to a place where it can be opened.
    pub fn attachment(&mut self, asked: &Asked) -> Answer {
        let id = ids(&asked.props).into_iter().next().unwrap_or_default();
        let number: usize = get(&asked.props, "file")
            .and_then(|f| f.parse().ok())
            .ok_or(tr!("No file was specified."))?;
        let Some(data) = self.read_mail(&id, asked)? else {
            return Ok(None);
        };
        let (file, content) = Message::file(&data, number).ok_or(tr!("The file doesn’t exist."))?;
        let is_risky = is_risky(&file, &content);
        let path = match get(&asked.props, "path") {
            Some(path) => {
                let path = Path::new(path);
                if !path.is_absolute() {
                    return Err(tr!("The path must start with a slash.").into());
                }
                // Whoever saves several has chosen a folder.
                if path.is_dir() {
                    byo_kit::files::free(path, &file.name)
                } else {
                    path.to_owned()
                }
            }
            None if is_risky => {
                return Err(tr!(
                    "This file can run as a program, so it can only be saved, not opened."
                )
                .into());
            }
            None => {
                let folder = cache().join(format!("{id}-{number}"));
                std::fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                folder.join(&file.name)
            }
        };
        crate::store::write(&path, &content)
            .map_err(|e| tr!("The file couldn’t be saved: {error}", error = e))?;
        Ok(Some(vec![
            val("path", path.to_string_lossy()),
            val("name", file.name),
            val("type", file.kind),
        ]))
    }

    /// Change mails, so that it can be undone.
    fn change(
        &mut self,
        ids: &[String],
        label: &str,
        mut f: impl FnMut(&mut Live, u32) -> Result<(), String>,
    ) -> Result<Vec<Prop>, String> {
        let mut before = Vec::new();
        let mut result = Ok(());
        let mut accounts = HashSet::new();
        for id in ids {
            let Some((account, key)) = split(id) else {
                continue;
            };
            let Some(live) = self.accounts.get_mut(account) else {
                continue;
            };
            let Some(old) = live.mailbox.mail(key).cloned() else {
                continue;
            };
            result = result.and(f(live, key));
            accounts.insert(account);
            let Some(new) = live.mailbox.mail(key) else {
                continue;
            };
            if (new.folder, new.flags) != (old.folder, old.flags) {
                before.push(Before {
                    account: account.to_owned(),
                    key,
                    folder: old.folder,
                    flags: old.flags,
                });
            }
        }
        for account in accounts {
            if let Some(live) = self.accounts.get_mut(account)
                && let Err(e) = live.mailbox.flush()
            {
                return Err(tr!("Couldn’t write to the disk: {error}", error = e));
            }
        }
        let count = val("count", before.len().to_string());
        if !before.is_empty() && !label.is_empty() {
            let label = label.to_owned();
            self.undo.push(Step { label, before });
            if self.undo.len() > UNDOS {
                self.undo.remove(0);
            }
        }
        self.tell();
        result.map(|()| vec![count])
    }

    /// The mails that something is about. With `threads`, also what belongs to them in the same folder.
    fn about(&self, props: &[Prop]) -> Vec<String> {
        let ids = ids(props);
        if !has(props, "threads") {
            return ids;
        }
        let mut wanted: HashSet<(&str, u32, u32)> = HashSet::new();
        for id in &ids {
            if let Some((live, mail)) = self.mail(id) {
                let account = &*live.mailbox.account.id;
                wanted.insert((account, mail.folder, live.mailbox.thread(mail.key)));
            }
        }
        let mut all = Vec::new();
        for (account, live) in &self.accounts {
            let is_it = |m: &&Mail| {
                m.is_shown() && wanted.contains(&(&**account, m.folder, live.mailbox.thread(m.key)))
            };
            let found = live.mailbox.mails().filter(is_it);
            all.extend(found.map(|m| format!("{account}-{}", m.key)));
        }
        all
    }

    pub fn mark(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let is_on = get(props, "value") != Some("false");
        let (flag, label) = match (get(props, "flag"), is_on) {
            (Some("seen"), true) => (SEEN, tr!("Mark as Read")),
            (Some("seen"), false) => (SEEN, tr!("Mark as Unread")),
            // Translators: The verb: mark a message with a flag
            (Some("flagged"), true) => (FLAGGED, tr!("Flag")),
            (Some("flagged"), false) => (FLAGGED, tr!("Remove Flag")),
            _ => return Err(tr!("The flag must be “seen” or “flagged”.").into()),
        };
        // Opening a mail marks it, too, and nobody would want to undo that.
        let label = if has(props, "quiet") { "" } else { label };
        let about = self.about(props);
        self.change(&about, label, |live, key| {
            live.mailbox.mark(key, flag, is_on);
            Ok(())
        })
    }

    pub fn move_to(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let ids = self.about(props);
        if let Some(role) = get(props, "role") {
            let role = Role::from_name(role).ok_or(tr!("The folder doesn’t exist."))?;
            let label = match role {
                // Translators: The verb: moves messages to the archive
                Role::Archive => tr!("Archive"),
                Role::Junk => tr!("Move to Junk"),
                Role::Trash => tr!("Delete"),
                // Translators: What was done to messages and can be undone
                _ => trc!("message", "Move"),
            };
            return self.change(&ids, label, |live, key| {
                let folder = live.mailbox.need(role);
                live.mailbox.place(key, folder);
                Ok(())
            });
        }
        let to = get(props, "to").and_then(split_folder);
        let (account, folder) = to.ok_or(tr!("The folder doesn’t exist."))?;
        // Translators: What was done to messages and can be undone
        self.change(&ids, trc!("message", "Move"), |live, key| {
            if live.mailbox.account.id != account {
                return Err(tr!("Messages can’t be moved between accounts.").into());
            }
            live.mailbox.place(key, folder);
            Ok(())
        })
    }

    /// Put mails into the trash. Those that are there already, or in the junk, are deleted for good with `forever`.
    pub fn delete(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let is_forever = has(props, "forever");
        let about = self.about(props);
        self.change(&about, tr!("Delete"), |live, key| {
            let role = live.mailbox.mail(key).map(|m| live.mailbox.role_of(m));
            match role {
                Some(Role::Trash | Role::Junk) if is_forever => live.mailbox.let_go(key),
                Some(Role::Trash) => {
                    return Err(tr!("This message is already in the trash.").into());
                }
                _ => {
                    let folder = live.mailbox.need(Role::Trash);
                    live.mailbox.place(key, folder);
                }
            }
            Ok(())
        })
    }

    pub fn empty(&mut self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let folder = get(props, "folder").and_then(split_folder);
        let (account, id) = folder.ok_or(tr!("The folder doesn’t exist."))?;
        let live = self.live(account)?;
        let role = live.mailbox.folder(id).map(|f| f.role);
        if !matches!(role, Some(Role::Trash | Role::Junk)) {
            return Err(tr!("Only Trash and Junk can be emptied.").into());
        }
        let mails = live.mailbox.mails().filter(|m| m.folder == id);
        let all: Vec<_> = mails.map(|m| format!("{account}-{}", m.key)).collect();
        self.delete(&[val("ids", all.join("\n")), flag("forever")])
    }

    pub fn take_back(&mut self) -> Result<Vec<Prop>, String> {
        let step = self.undo.pop().ok_or(tr!("There’s nothing to undo."))?;
        for before in &step.before {
            let Some(live) = self.accounts.get_mut(&before.account) else {
                continue;
            };
            let Some(flags) = live.mailbox.mail(before.key).map(|m| m.flags) else {
                continue;
            };
            for flag in [SEEN, FLAGGED]
                .iter()
                .filter(|f| (flags ^ before.flags) & **f != 0)
            {
                live.mailbox
                    .mark(before.key, *flag, before.flags & flag != 0);
            }
            live.mailbox.place(before.key, before.folder);
        }
        for live in self.accounts.values_mut() {
            live.mailbox.flush().map_err(|e| e.to_string())?;
        }
        self.tell();
        Ok(vec![val("what", step.label)])
    }

    /// Ask the servers for what isn't here: older mails, and what is in them.
    pub fn search(&mut self, asked: &Asked) -> Answer {
        let text = get(&asked.props, "text")
            .unwrap_or_default()
            .trim()
            .to_owned();
        if text.is_empty() {
            return Err(tr!("No search text was specified.").into());
        }
        let folder = get(&asked.props, "folder").and_then(split_folder);
        let id = self.number();
        let mut search = Searching {
            asked: asked.clone(),
            left: 0,
            found: Vec::new(),
            problem: String::new(),
        };
        for (account, live) in &mut self.accounts {
            if folder.is_some_and(|f| f.0 != account) {
                continue;
            }
            match live.search(id, &text, folder.map(|f| f.1)) {
                Ok(()) => search.left += 1,
                Err(why) => search.problem = why,
            }
        }
        match search.left {
            0 if search.problem.is_empty() => Err(tr!("There are no accounts.").into()),
            0 => Err(search.problem),
            _ => {
                self.searches.insert(id, search);
                Ok(None)
            }
        }
    }

    /// One of the servers has looked for something.
    pub fn found(&mut self, id: u64, result: Result<Vec<String>, String>) {
        let Some(search) = self.searches.get_mut(&id) else {
            return;
        };
        match result {
            Ok(ids) => search.found.extend(ids),
            Err(why) => search.problem = why,
        }
        search.left = search.left.saturating_sub(1);
        if search.left > 0 {
            return;
        }
        let Some(search) = self.searches.remove(&id) else {
            return;
        };
        let mut found = search.found;
        found.retain(|id| self.mail(id).is_some_and(|(_, m)| m.is_shown()));
        found.sort_by_key(|id| std::cmp::Reverse(self.mail(id).map(|(_, m)| (m.date, m.key))));
        found.dedup();
        let mut props = vec![
            val("count", found.len().to_string()),
            val("ids", found.join("\n")),
        ];
        // Some may have answered nevertheless.
        if !search.problem.is_empty() {
            props.push(val("problem", search.problem));
        }
        self.answer(&search.asked, &props);
    }

    pub fn refresh(&mut self, props: &[Prop]) -> Vec<Prop> {
        let wanted = get(props, "account");
        let is_it = |id: &String| wanted.is_none_or(|w| w == id);
        let all: Vec<_> = self
            .accounts
            .keys()
            .filter(|id| is_it(id))
            .cloned()
            .collect();
        for id in all {
            let Some(live) = self.accounts.get_mut(&id) else {
                continue;
            };
            live.refresh();
            for folder in live
                .mailbox
                .folders()
                .iter()
                .map(|f| f.id)
                .collect::<Vec<_>>()
            {
                if live
                    .mailbox
                    .folder(folder)
                    .is_some_and(|f| f.role != Role::All)
                {
                    live.look_at(folder, Duration::from_secs(5));
                }
            }
            if !live.is_connected() {
                self.get_password(&id);
            }
        }
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs() {
        let file = |name: &str, kind: &str| Attachment {
            name: name.into(),
            kind: kind.into(),
            size: 0,
            is_inline: false,
        };
        assert!(is_risky(&file("a.pdf.exe", "application/pdf"), b""));
        assert!(is_risky(&file("a.PS1", ""), b""));
        assert!(is_risky(&file("a.pdf", "application/pdf"), b"\x7fELF..."));
        assert!(is_risky(&file("a", "text/plain"), b"#!/bin/sh\n"));
        assert!(is_risky(&file("a", "text/html"), b""));
        assert!(!is_risky(&file("a.pdf", "application/pdf"), b"%PDF-1.7"));
        assert!(!is_risky(&file("a.txt", "text/plain"), b"hello"));
        assert!(PROGRAMS.is_sorted());
    }
}
