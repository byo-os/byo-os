//! What is done with a connection to a server: each [`Job`] is one thing, and what is found is told while it goes on.
//!
//! Nothing here knows what is on the disk. The job has all that is needed, so that it can run in another
//! thread, and can be tried without one.

use std::io::{Read, Write};

use jiff::fmt::strtime;

use crate::codec;
use crate::imap::{Client, Data, Fetched, Listed, Selected, show_set};
use crate::mime::{Headers, may_have_files};
use crate::net::Trouble;
use crate::store::{Mail, read_flags};
use byo_kit::tr;

/// How many mails of a folder are known here, beginning with the newest ones
pub const MOST: usize = 20_000;

/// How many are asked for at once. The first ones should be there soon.
const FIRST: usize = 50;
const CHUNK: usize = 250;

/// The headers that a list needs
const WANTED: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE BODY.PEEK[HEADER.FIELDS \
                      (DATE FROM TO CC SUBJECT MESSAGE-ID REFERENCES IN-REPLY-TO CONTENT-TYPE)])";

/// A folder on the server
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Place {
    pub id: u32,
    pub name: String,
    /// If it is another one now, its numbers mean something else.
    pub validity: u32,
}

/// What is known of a folder
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Known {
    pub place: Place,
    pub next: u32,
    pub modseq: u64,
    pub uids: Vec<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Job {
    /// Which folders are there?
    Folders,
    /// What is in a folder?
    Sync(Known),
    /// Get whole mails, by their keys and numbers.
    Bodies(Place, Vec<(u32, u32)>),
    Flag(Place, Vec<u32>, &'static str, bool),
    Move(Place, Vec<u32>, String),
    Delete(Place, Vec<u32>),
    /// Put a mail that was sent into a folder.
    Keep(String, Vec<u8>),
    Create(String),
    /// Find a text in all mails of a folder.
    Search(Place, String),
}

/// What comes out of a job
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    Folders(Vec<Listed>),
    /// A folder counts anew.
    Reset(u32),
    /// All that are in a folder
    Uids(u32, Vec<u32>),
    Gone(u32, Vec<(u32, u32)>),
    Flags(u32, Vec<(u32, u8)>),
    New(u32, Vec<Mail>),
    /// All of a folder was told.
    Read(u32, Selected),
    Body(u32, Vec<u8>),
    Moved(Vec<(u32, u32)>),
    Found(u32, Vec<u32>),
}

type Result<T> = std::result::Result<T, Trouble>;
type Say<'a> = &'a mut dyn FnMut(Said);

/// The date that a server gives: `17-Jul-2026 02:44:25 -0700`
fn received(text: &str) -> Option<i64> {
    let time = strtime::parse("%d-%b-%Y %H:%M:%S %z", text).ok()?;
    Some(time.to_timestamp().ok()?.as_second())
}

/// What a list shows of a mail
fn mail(fetched: Fetched) -> Option<Mail> {
    let uid = fetched.uid?;
    let (headers, _) = Headers::parse(&fetched.body?);
    let received = fetched.date.as_deref().and_then(received);
    let sent = headers.date().map(|d| d.as_second());
    // Some say that they are from the future, to be at the top. The server knows better.
    let date = match (sent, received) {
        (Some(sent), Some(received)) if sent > received + 86_400 => received,
        (sent, received) => sent.or(received).unwrap_or(0),
    };
    let mut refs = headers.ids("references");
    for id in headers.ids("in-reply-to") {
        if !refs.contains(&id) {
            refs.push(id);
        }
    }
    let mut to = headers.people("to");
    to.extend(headers.people("cc"));
    to.truncate(20);
    Some(Mail {
        uid,
        there: read_flags(&fetched.flags.unwrap_or_default()),
        date,
        size: fetched.size.unwrap_or(0),
        from: headers
            .people("from")
            .into_iter()
            .next()
            .unwrap_or_default(),
        to,
        subject: headers.text("subject", 300),
        message_id: headers
            .ids("message-id")
            .into_iter()
            .next()
            .unwrap_or_default(),
        refs,
        has_files: may_have_files(&headers.raw("content-type")),
        ..Mail::default()
    })
}

fn open<S: Read + Write>(client: &mut Client<S>, place: &Place, writes: bool) -> Result<Selected> {
    let now = client.select(&place.name, writes)?;
    match now.validity == place.validity {
        true => Ok(now),
        false => Err(Trouble::Refused(
            tr!("The folder has changed on the server.").into(),
        )),
    }
}

/// Find out what is different in a folder.
fn sync<S: Read + Write>(client: &mut Client<S>, known: &Known, say: Say) -> Result<()> {
    let id = known.place.id;
    // Then, it says which ones are gone.
    let tells_gone = client.enable_resync()?;
    let mut now = client.select(&known.place.name, false)?;
    let is_same = now.validity == known.place.validity;
    if !is_same && known.place.validity != 0 {
        say(Said::Reset(id));
    }
    let uids = if is_same { &known.uids[..] } else { &[] };
    let modseq = if is_same { known.modseq } else { 0 };
    let is_first = known.next == 0 || !is_same;
    if modseq > 0 && now.modseq == modseq && now.next == known.next {
        say(Said::Read(id, now));
        return Ok(());
    }
    let mut new = Vec::new();
    if tells_gone && modseq > 0 && !is_first {
        let since = format!("(UID FLAGS) (CHANGEDSINCE {modseq} VANISHED)");
        let (flags, gone) = changes(client, "1:*", &since)?;
        // Older ones that aren't known were left out on purpose.
        new.extend(flags.iter().map(|f| f.0).filter(|u| *u >= known.next));
        say(Said::Gone(id, gone));
        say(Said::Flags(id, flags));
    } else {
        let mut all = client.search(None)?;
        all.sort_unstable();
        all.dedup();
        now.count = all.len() as u32;
        new.extend_from_slice(&all[all.len().saturating_sub(MOST)..]);
        say(Said::Uids(id, all));
        if let Some(first) = uids.iter().min() {
            let what = match modseq > 0 && now.modseq > 0 {
                true => format!("(UID FLAGS) (CHANGEDSINCE {modseq})"),
                false => "(UID FLAGS)".to_owned(),
            };
            let (flags, _) = changes(client, &format!("{first}:*"), &what)?;
            say(Said::Flags(id, flags));
        }
    }
    let known: std::collections::HashSet<_> = uids.iter().collect();
    new.retain(|u| !known.contains(u));
    new.sort_unstable();
    fetch_new(client, id, new, say)?;
    say(Said::Read(id, now));
    Ok(())
}

/// Flags of mails, and those that are gone
type Changes = (Vec<(u32, u8)>, Vec<(u32, u32)>);

fn changes<S: Read + Write>(client: &mut Client<S>, set: &str, what: &str) -> Result<Changes> {
    let mut flags = Vec::new();
    let mut gone = Vec::new();
    client.fetch(set, what, |data| {
        match data {
            Data::Fetch(Fetched {
                uid: Some(uid),
                flags: Some(all),
                ..
            }) => flags.push((uid, read_flags(&all))),
            Data::Vanished(ranges) => gone.extend(ranges),
            _ => {}
        }
        Ok(())
    })?;
    Ok((flags, gone))
}

/// The newest ones first, as someone may be waiting for them
fn fetch_new<S: Read + Write>(
    client: &mut Client<S>,
    folder: u32,
    mut uids: Vec<u32>,
    say: Say,
) -> Result<()> {
    let mut count = FIRST;
    while !uids.is_empty() {
        let some = uids.split_off(uids.len().saturating_sub(count));
        count = CHUNK;
        let mut found = Vec::new();
        client.fetch(&show_set(&some), WANTED, |data| {
            if let Data::Fetch(fetched) = data {
                found.extend(mail(fetched));
            }
            Ok(())
        })?;
        // Servers may say things about others in between.
        found.retain(|m: &Mail| some.binary_search(&m.uid).is_ok());
        found.sort_by_key(|m| m.uid);
        found.dedup_by_key(|m| m.uid);
        say(Said::New(folder, found));
    }
    Ok(())
}

/// Do one thing. What it finds is told in between.
pub fn run<S: Read + Write>(client: &mut Client<S>, job: &Job, say: Say) -> Result<()> {
    match job {
        Job::Folders => say(Said::Folders(client.folders()?)),
        Job::Sync(known) => sync(client, known, say)?,
        Job::Bodies(place, all) => {
            open(client, place, false)?;
            for (key, uid) in all {
                match client.message(*uid)? {
                    Some(data) => say(Said::Body(*key, data)),
                    None => say(Said::Gone(place.id, vec![(*uid, *uid)])),
                }
            }
        }
        Job::Flag(place, uids, flag, is_on) => {
            open(client, place, true)?;
            client.store(uids, flag, *is_on)?;
        }
        Job::Move(place, uids, to) => {
            open(client, place, true)?;
            let moved = client.move_to(uids, to)?;
            say(Said::Moved(moved));
        }
        Job::Delete(place, uids) => {
            open(client, place, true)?;
            client.delete(uids)?;
        }
        Job::Keep(folder, data) => {
            // Gmail does that by itself, and would have it twice.
            if !client.can("X-GM-EXT-1")? {
                client.append(folder, "\\Seen", data)?;
            }
        }
        Job::Create(name) => client.create(name)?,
        Job::Search(place, text) => {
            open(client, place, false)?;
            // Servers don't like line breaks, and people don't mean them.
            let found = client.search(Some(&codec::line(text, 200)))?;
            say(Said::Found(place.id, found));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates() {
        assert_eq!(received("17-Jul-1996 02:44:25 -0700"), Some(837_596_665));
        assert_eq!(received("1-Jul-1996 02:44:25 +0000"), Some(836_189_065));
        assert_eq!(received("yesterday"), None);
    }

    #[test]
    fn what_a_list_shows() {
        let head = "Date: Fri, 1 Jan 2100 00:00:00 +0000\r\nFrom: Ana <a@x.org>\r\nTo: b@x.org\r\nCc: c@x.org\r\n\
                    Subject: =?utf-8?Q?T=C3=A9a?=\r\nMessage-ID: <3@x>\r\nReferences: <1@x> <2@x>\r\n\
                    In-Reply-To: <2@x>\r\nContent-Type: multipart/mixed; boundary=x\r\n\r\n";
        let fetched = Fetched {
            uid: Some(5),
            flags: Some(vec!["\\seen".into()]),
            date: Some("1-Jul-1996 02:44:25 +0000".into()),
            size: Some(900),
            body: Some(head.into()),
            ..Fetched::default()
        };
        let one = mail(fetched).unwrap();
        // Nobody can write from the future.
        assert_eq!(one.date, 836_189_065);
        assert_eq!(
            (&*one.subject, one.to.len(), one.has_files),
            ("Téa", 2, true)
        );
        assert_eq!(
            (one.refs, one.message_id),
            (vec!["1@x".to_owned(), "2@x".into()], "3@x".into())
        );
        assert_eq!(mail(Fetched::default()), None);
    }
}
