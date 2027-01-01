//! Mails that someone writes, and those that are on their way. Each has a folder of its own with copies of
//! the files that go along, so that it doesn't matter what happens to the originals.
//!
//! ```text
//! drafts/d3/draft.json
//! drafts/d3/1          the first file
//! ```

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::compose::{File, Letter};
use crate::mime::{self, Person};
use crate::smtp::Envelope;
use crate::store::write;
use byo_kit::{tr, tr_later, tr_now};

/// Few servers take more than this with one mail.
pub const LARGEST: u64 = 50 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Draft,
    /// It is sent when its time comes.
    Waiting,
    /// The server may have it or not.
    Sending,
    /// It arrived, and has to be put into the folder for that.
    Sent,
    /// It won't be sent unless someone does something.
    Failed,
}

impl State {
    pub fn name(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Waiting => "waiting",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attached {
    /// The name of the copy
    pub number: u32,
    pub name: String,
    pub kind: String,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Draft {
    pub account: String,
    /// As they were typed
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub text: String,
    pub is_rich: bool,
    pub spans: String,
    pub paragraphs: String,
    pub files: Vec<Attached>,
    /// The text that it began with, such as the signature
    pub start: String,
    /// The mail that this is about, and whether it is an answer
    pub about: String,
    pub is_answer: bool,
    pub answers: Option<String>,
    pub references: Vec<String>,
    /// The same if it is tried again, so that nobody shows it twice
    pub message_id: String,
    pub modified: i64,
    pub state: State,
    pub error: String,
    /// When it is sent
    pub at: i64,
    pub tries: u32,
    /// Everyone has it, so it must not be sent again.
    pub is_sent: bool,
}

impl Draft {
    /// Nobody has written anything into it yet, or it is all gone again.
    pub fn is_empty(&self) -> bool {
        let fields = [&self.to, &self.cc, &self.bcc, &self.subject];
        let text = self.text.trim();
        fields.iter().all(|f| f.trim().is_empty())
            && (text.is_empty() || text == self.start.trim())
            && self.files.is_empty()
            && self.about.is_empty()
            && self.state == State::Draft
    }

    /// All who get it, or what is wrong with one of them
    pub fn people(&self) -> Result<Vec<Person>, String> {
        let mut all = Vec::new();
        for text in [&self.to, &self.cc, &self.bcc] {
            let people = mime::people(text);
            if people.is_empty() && !text.trim().is_empty() {
                return Err(tr!(
                    "“{address}” isn’t a valid email address.",
                    address = crate::codec::line(text, 80)
                ));
            }
            all.extend(people);
        }
        match all.iter().find(|p| !mime::is_address(&p.address)) {
            Some(wrong) => Err(tr!(
                "“{address}” isn’t a valid email address.",
                address = crate::codec::line(wrong.title(), 80)
            )),
            None if all.is_empty() => Err(tr!("Enter at least one recipient.").into()),
            None => Ok(all),
        }
    }
}

pub struct Drafts {
    dir: PathBuf,
    all: BTreeMap<u32, Draft>,
    next: u32,
}

fn number(id: &str) -> Option<u32> {
    id.strip_prefix('d')?.parse().ok()
}

impl Drafts {
    pub fn load(dir: PathBuf) -> Self {
        let mut all = BTreeMap::new();
        let mut next = 1;
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let Some(id) = name.to_str().and_then(number) else {
                continue;
            };
            next = next.max(id + 1);
            let text = std::fs::read(entry.path().join("draft.json"));
            let draft = text
                .ok()
                .and_then(|t| serde_json::from_slice::<Draft>(&t).ok());
            let Some(mut draft) = draft else {
                continue;
            };
            // Its window was still open when everything ended. A day later, nobody comes back to it.
            let now = std::time::UNIX_EPOCH
                .elapsed()
                .map_or(0, |t| t.as_secs() as i64);
            if draft.is_empty() && draft.modified < now - 24 * 60 * 60 {
                let _ = std::fs::remove_dir_all(entry.path());
                continue;
            }
            if draft.state == State::Sending {
                draft.state = State::Failed;
                draft.error = tr_now!(UNSURE).into();
            }
            all.insert(id, draft);
        }
        Self { dir, all, next }
    }

    pub fn all(&self) -> impl Iterator<Item = (String, &Draft)> {
        self.all.iter().map(|(id, d)| (format!("d{id}"), d))
    }

    pub fn get(&self, id: &str) -> Option<&Draft> {
        self.all.get(&number(id)?)
    }

    fn folder(&self, id: u32) -> PathBuf {
        self.dir.join(format!("d{id}"))
    }

    pub fn add(&mut self, draft: Draft) -> io::Result<String> {
        let id = self.next;
        self.next += 1;
        std::fs::create_dir_all(self.folder(id))?;
        let id = format!("d{id}");
        self.put(&id, draft)?;
        Ok(id)
    }

    /// Keep it as it is now, on the disk first.
    pub fn put(&mut self, id: &str, draft: Draft) -> io::Result<()> {
        let number = number(id).ok_or(io::ErrorKind::NotFound)?;
        let text = serde_json::to_vec_pretty(&draft)?;
        write(&self.folder(number).join("draft.json"), &text)?;
        self.all.insert(number, draft);
        Ok(())
    }

    pub fn change(&mut self, id: &str, f: impl FnOnce(&mut Draft)) -> io::Result<()> {
        let mut draft = self.get(id).cloned().ok_or(io::ErrorKind::NotFound)?;
        f(&mut draft);
        self.put(id, draft)
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let number = number(id).filter(|n| self.all.contains_key(n));
        let number = number.ok_or(io::ErrorKind::NotFound)?;
        std::fs::remove_dir_all(self.folder(number))?;
        self.all.remove(&number);
        Ok(())
    }

    /// Put a file to it, from the disk or from another mail.
    pub fn attach(&mut self, id: &str, name: &str, kind: &str, data: &[u8]) -> io::Result<()> {
        let draft = self.get(id).ok_or(io::ErrorKind::NotFound)?;
        let size: u64 = draft.files.iter().map(|f| f.size).sum();
        if size + data.len() as u64 > LARGEST {
            return Err(io::Error::other(tr!(
                "Attachments can’t be larger than 50 MB in total."
            )));
        }
        let next = draft.files.iter().map(|f| f.number).max().unwrap_or(0) + 1;
        write(&self.file(id, next), data)?;
        let file = Attached {
            number: next,
            name: mime::file_name(name, kind),
            kind: kind.to_owned(),
            size: data.len() as u64,
        };
        self.change(id, |d| d.files.push(file))
    }

    pub fn detach(&mut self, id: &str, file: u32) -> io::Result<()> {
        self.change(id, |d| d.files.retain(|f| f.number != file))?;
        let _ = std::fs::remove_file(self.file(id, file));
        Ok(())
    }

    pub fn file(&self, id: &str, file: u32) -> PathBuf {
        self.dir.join(id).join(file.to_string())
    }

    /// Keep the mail as it was sent, until it is in a folder.
    pub fn keep_mail(&self, id: &str, data: &[u8]) -> io::Result<()> {
        write(&self.dir.join(id).join("mail.eml"), data)
    }

    pub fn mail(&self, id: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.dir.join(id).join("mail.eml"))
    }

    /// The mail itself, and who gets it
    pub fn letter(&self, id: &str, from: &Person) -> Result<(Letter, Envelope), String> {
        let draft = self.get(id).ok_or(tr!("The draft doesn’t exist."))?;
        let people = draft.people()?;
        let mut files = Vec::new();
        for file in &draft.files {
            let data = std::fs::read(self.file(id, file.number));
            files.push(File {
                name: file.name.clone(),
                kind: file.kind.clone(),
                data: data.map_err(|e| {
                    tr!(
                        "“{file}” can’t be read: {error}",
                        file = file.name,
                        error = e
                    )
                })?,
            });
        }
        let mut to: Vec<String> = Vec::new();
        for person in people {
            if !to.iter().any(|t| person.is(t)) {
                to.push(person.address);
            }
        }
        let looks = (draft.spans.clone(), draft.paragraphs.clone());
        let letter = Letter {
            from: from.clone(),
            to: mime::people(&draft.to),
            cc: mime::people(&draft.cc),
            subject: draft.subject.clone(),
            text: draft.text.clone(),
            looks: draft.is_rich.then_some(looks),
            files,
            answers: draft.answers.clone(),
            references: draft.references.clone(),
            id: draft.message_id.clone(),
        };
        let from = from.address.clone();
        Ok((letter, Envelope { from, to }))
    }
}

pub const UNSURE: &str = tr_later!(
    "The connection was lost before the server confirmed this message, so it \
                          may have been sent. Check the Sent folder or ask the recipient before you \
                          send it again."
);

/// Read a file that someone wants to send.
pub fn read(path: &Path) -> io::Result<Vec<u8>> {
    // Pipes and devices would never end.
    let about = std::fs::metadata(path)?;
    if !about.is_file() {
        return Err(io::Error::other(tr!("Only files can be attached.")));
    }
    if about.len() > LARGEST {
        return Err(io::Error::other(tr!(
            "Attachments can’t be larger than 50 MB in total."
        )));
    }
    std::fs::read(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_sent() {
        let dir = std::env::temp_dir().join(format!("byo-mail-drafts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut all = Drafts::load(dir.clone());
        let id = all.add(Draft::default()).unwrap();
        assert!(all.get(&id).unwrap().is_empty());
        let signature = "\n\n-- \nAna".to_owned();
        let mut signed = Draft {
            text: signature.clone(),
            start: signature,
            ..Draft::default()
        };
        assert!(signed.is_empty());
        signed.text.insert_str(0, "Hi");
        assert!(!signed.is_empty());
        all.change(&id, |d| {
            d.to = "Bo <bo@x.org>".into();
            d.bcc = "cy@x.org, BO@x.org".into();
            d.text = "Hi".into();
            d.message_id = "1@x.org".into();
        })
        .unwrap();
        all.attach(&id, "../../a.txt", "text/plain", b"abc")
            .unwrap();
        all.attach(&id, "b", "text/plain", b"x").unwrap();
        all.detach(&id, 1).unwrap();
        assert!(all.attach(&id, "c", "x/y", &vec![0; 51 << 20]).is_err());
        let mut all = Drafts::load(dir.clone());
        assert_eq!(all.get(&id).unwrap().files.len(), 1);
        let me = Person {
            name: "Ana".into(),
            address: "ana@x.org".into(),
        };
        let (letter, envelope) = all.letter(&id, &me).unwrap();
        assert_eq!(envelope.to, ["bo@x.org", "cy@x.org"]);
        assert_eq!((letter.files.len(), letter.cc.len()), (1, 0));
        // It ends while it sends.
        all.change(&id, |d| d.state = State::Sending).unwrap();
        let mut all = Drafts::load(dir.clone());
        assert_eq!(all.get(&id).unwrap().state, State::Failed);
        assert!(all.remove("d99").is_err() && all.remove("../x").is_err());
        all.remove(&id).unwrap();
        assert_eq!(all.all().count(), 0);
        assert!(all.letter(&id, &me).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn who_gets_it() {
        let to = |to: &str| Draft {
            to: to.into(),
            ..Draft::default()
        };
        assert!(to("").people().is_err());
        assert!(to("bo").people().unwrap_err().contains("“bo”"));
        assert_eq!(to("a@b.c, d@e.f").people().unwrap().len(), 2);
    }
}
