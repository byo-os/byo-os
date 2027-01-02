//! Knows everyone in the address books, for whoever shows them, writes to them or changes them. See
//! `CONTACTS.md`.

mod contact;
mod picture;
mod store;
mod vcard;

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::find::{rank, simplify};
use byo_kit::findable::{Findable, Item};
use byo_kit::objects::local;
use byo_kit::out::{SharedOut, base64, flag, lines, val};
use byo_kit::props::{get, number};
use byo_kit::tr;
use byo_kit::undo::History;
use byo_kit::uri::{decode, encode};
use byo_kit::watch::Watch;
use contact::{Change, Contact, Day, Entry, TEXTS};
use jiff::civil::Date;
use store::Store;

/// Who gets the requests
const ALL: &str = "all";

/// What is larger isn't a photo of someone.
const LARGEST_PHOTO: u64 = 64 << 20;

enum Input {
    Commands(Vec<Command>),
    /// Something in the folder
    Changed,
    End,
}

struct Contacts {
    out: SharedOut,
    store: Store,
    /// What others know about the address books
    told: BTreeMap<String, Vec<Prop>>,
    version: u64,
    /// For `byo-search`
    findable: Findable,
    history: History,
}

/// `mobile=%2B351%20912`: a label and a value in each line, in which anything can be
fn show_entries(name: &str, all: &[Entry]) -> Prop {
    let line = |e: &Entry| {
        let label = encode(e.label.as_bytes());
        format!("{label}={}", encode(e.value.as_bytes()))
    };
    val(name, all.iter().map(line).collect::<Vec<_>>().join("\n"))
}

fn read_entries(text: &str) -> Vec<Entry> {
    let one = |line: &str| {
        let (label, value) = line.split_once('=').unwrap_or(("", line));
        // Neither can have more than one line, except for what is in an address.
        let clean = |text: &str| decode(text).replace(['\n', '\r'], " ").trim().to_owned();
        Entry {
            label: clean(label),
            value: clean(value),
        }
    };
    text.lines().map(one).collect()
}

/// The IDs in a prop, with a line for each
fn ids(props: &[Prop]) -> Vec<String> {
    let all = get(props, "ids").or(get(props, "id")).unwrap_or_default();
    let all = all.lines().filter(|l| !l.is_empty());
    all.map(str::to_owned).collect()
}

fn book(props: &[Prop]) -> Option<&str> {
    get(props, "book").map(local)
}

/// Read what someone wants a contact to be like.
fn change(props: &[Prop]) -> Result<Change, String> {
    let texts = TEXTS
        .iter()
        .filter_map(|name| Some((*name, get(props, name)?.to_owned())));
    let entries = |name| get(props, name).map(read_entries);
    let birthday = match get(props, "birthday") {
        Some("") => Some(None),
        Some(text) => {
            let day = Day::parse(text)
                .ok_or(tr!("The birthday must look like 1985-04-12 or --04-12."))?;
            Some(Some(day))
        }
        None => None,
    };
    let groups = get(props, "groups").map(|all| {
        let all = all.lines().map(str::trim).filter(|g| !g.is_empty());
        all.map(str::to_owned).collect()
    });
    let photo = match get(props, "photo") {
        Some("") => Some(None),
        Some(path) => {
            let size = std::fs::metadata(path).map_err(|e| e.to_string())?.len();
            if size > LARGEST_PHOTO {
                return Err(tr!("This image is too large.").into());
            }
            let data = std::fs::read(path).map_err(|e| e.to_string())?;
            let photo = picture::to_keep(&data).ok_or(tr!("This file isn’t a supported image."))?;
            Some(Some(photo))
        }
        None => None,
    };
    Ok(Change {
        texts: texts.collect(),
        phones: entries("phones"),
        emails: entries("emails"),
        addresses: entries("addresses"),
        urls: entries("urls"),
        birthday,
        groups,
        photo,
        book: book(props).map(str::to_owned),
    })
}

/// When someone has their birthday in a year. For the 29th of February, that is the 28th in most.
fn birthday_in(day: Day, year: i16) -> Option<Date> {
    let date = Date::new(year, day.month, day.day);
    date.or_else(|_| Date::new(year, day.month, 28)).ok()
}

impl Contacts {
    fn new(out: SharedOut, store: Store) -> Self {
        Self {
            findable: Findable::new(
                out.clone(),
                byo_kit::here!(),
                byo_kit::tr_later!("Contacts"),
                "byo-address-book",
            ),
            out,
            store,
            told: BTreeMap::new(),
            version: 0,
            history: History::default(),
        }
    }

    fn start(&mut self) {
        byo_kit::formats::observe(&self.out);
        self.out
            .batch(|em| em.upsert("contacts", ALL, &[val("version", "0")]));
        self.tell();
    }

    /// Something is different. Whoever shows it asks again.
    fn tell(&mut self) {
        let mut new = BTreeMap::new();
        for (i, book) in self.store.books.iter().enumerate() {
            let mut props = vec![
                val("label", &*book.label),
                val("order", i.to_string()),
                val("path", book.path.to_string_lossy()),
            ];
            props.extend(book.is_read_only.then(|| flag("read-only")));
            new.insert(book.id.clone(), props);
        }
        self.version += 1;
        let version = [val("version", self.version.to_string())];
        self.out.batch(|em| {
            for (id, props) in &new {
                if self.told.get(id) != Some(props) {
                    em.upsert("address-book", id, props)?;
                }
            }
            for id in self.told.keys().filter(|id| !new.contains_key(*id)) {
                em.destroy("address-book", id)?;
            }
            em.patch("contacts", ALL, &version)
        });
        self.told = new;
        self.findable
            .set(self.store.all().into_iter().map(|(_, c)| item(c)));
    }

    fn contacts(&self, props: &[Prop]) -> Vec<Prop> {
        let mut all = self.store.all();
        if let Some(book) = book(props) {
            all.retain(|c| c.0 == book);
        }
        if let Some(group) = get(props, "group") {
            all.retain(|c| c.1.groups.iter().any(|g| g == group));
        }
        let by_given = get(props, "sort") == Some("given");
        let key = |c: &Contact| simplify(&c.sort_key(by_given));
        all.sort_by_cached_key(|c| (key(&c.1), c.1.id.clone()));
        let text = get(props, "text").unwrap_or_default().trim();
        if !text.is_empty() {
            all.retain(|c| finds(&c.1, text));
        }
        if let Some(most) = get(props, "limit").and_then(|l| l.parse().ok()) {
            all.truncate(most);
        }
        vec![
            val("count", all.len().to_string()),
            lines("ids", &all, |c| c.1.id.clone()),
            lines("names", &all, |c| c.1.name.clone()),
            lines("sorts", &all, |c| c.1.sort_key(by_given)),
            lines("companies", &all, |c| c.1.company.clone()),
            lines("emails", &all, |c| c.1.email.clone()),
            lines("phones", &all, |c| c.1.phone.clone()),
            lines("books", &all, |c| c.0.to_owned()),
            lines("photos", &all, |c| {
                let has = if c.1.has_photo { "yes" } else { "" };
                has.to_owned()
            }),
            val("groups", self.store.groups().join("\n")),
        ]
    }

    fn contact(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = get(props, "id").unwrap_or_default();
        let (book, c) = self
            .store
            .get(id)
            .ok_or(tr!("The contact doesn’t exist."))?;
        let mut all = vec![
            val("id", &*c.id),
            val("book", book),
            val("name", &*c.name),
            val("given", &*c.given),
            val("family", &*c.family),
            val("middle", &*c.middle),
            val("prefix", &*c.prefix),
            val("suffix", &*c.suffix),
            val("nickname", &*c.nickname),
            val("company", &*c.company),
            val("department", &*c.department),
            val("job", &*c.job),
            show_entries("phones", &c.phones),
            show_entries("emails", &c.emails),
            show_entries("addresses", &c.addresses),
            show_entries("urls", &c.urls),
            val("birthday", c.birthday.map(Day::show).unwrap_or_default()),
            val("notes", &*c.notes),
            val("groups", c.groups.join("\n")),
        ];
        all.extend(c.has_photo.then(|| flag("photo")));
        all.extend(c.is_company.then(|| flag("is-company")));
        Ok(all)
    }

    /// Who someone means while they write an address
    fn complete(&self, props: &[Prop]) -> Vec<Prop> {
        let text = get(props, "text").unwrap_or_default().trim();
        let is_phone = get(props, "kind") == Some("phone");
        let limit = number(props, "limit").unwrap_or(8.0) as usize;
        let mut found = Vec::new();
        for (_, c) in self.store.all() {
            let (entries, best) = match is_phone {
                true => (&c.phones, &c.phone),
                false => (&c.emails, &c.email),
            };
            for entry in entries {
                let texts = [&*c.name, &c.nickname, &entry.value, &c.company];
                let Some(score) = rank(&texts, text).filter(|_| !text.is_empty()) else {
                    continue;
                };
                // Their best address first
                let is_other = entry.value != *best;
                found.push((score, is_other, c.name.clone(), entry.clone(), c.id.clone()));
            }
        }
        found.sort_by(|a, b| {
            let order = b.0.cmp(&a.0).then_with(|| a.2.cmp(&b.2));
            order.then(a.1.cmp(&b.1))
        });
        found.truncate(limit);
        vec![
            val("count", found.len().to_string()),
            lines("ids", &found, |f| f.4.clone()),
            lines("names", &found, |f| f.2.clone()),
            lines("values", &found, |f| f.3.value.clone()),
            lines("labels", &found, |f| f.3.label.clone()),
        ]
    }

    fn birthdays(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let day = |name: &str| {
            let day = get(props, name).and_then(|d| d.parse::<Date>().ok());
            day.ok_or_else(|| format!("{name} should be a day"))
        };
        let (from, to) = (day("from")?, day("to")?);
        let mut found = Vec::new();
        // Nobody looks at more than this at once.
        let last = to.year().min(from.year().saturating_add(10));
        for (_, c) in self.store.all() {
            let Some(birthday) = c.birthday else { continue };
            for year in from.year()..=last {
                let date = birthday_in(birthday, year).filter(|d| *d >= from && *d < to);
                let was_born = birthday.year.is_none_or(|born| born <= year);
                if let Some(date) = date.filter(|_| was_born) {
                    let age = birthday.year.map(|born| year - born);
                    found.push((date, c.name.clone(), age, c.id.clone()));
                }
            }
        }
        found.sort();
        Ok(vec![
            val("count", found.len().to_string()),
            lines("ids", &found, |f| f.3.clone()),
            lines("names", &found, |f| f.1.clone()),
            lines("dates", &found, |f| f.0.to_string()),
            lines("ages", &found, |f| {
                f.2.map(|a| a.to_string()).unwrap_or_default()
            }),
        ])
    }

    fn photo(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let id = get(props, "id").unwrap_or_default();
        let size = number(props, "size").unwrap_or(128.0).clamp(16.0, 1024.0);
        let photo = self
            .store
            .photo(id)
            .ok_or(tr!("This contact has no photo."))?;
        let photo = picture::square(&photo, size as u32).and_then(|p| p.to_png());
        let photo = photo.ok_or(tr!("The photo couldn’t be read."))?;
        Ok(vec![val("type", "image/png"), val("data", base64(&photo))])
    }

    fn export(&self, props: &[Prop]) -> Result<Vec<Prop>, String> {
        let mut ids = ids(props);
        if ids.is_empty() {
            ids = self.store.all().into_iter().map(|c| c.1.id).collect();
        }
        let text = self.store.export(&ids);
        match get(props, "path") {
            Some(path) => {
                byo_kit::files::write(Path::new(path), text).map_err(|e| e.to_string())?;
                Ok(vec![val("count", ids.len().to_string())])
            }
            None => Ok(vec![val("type", "text/vcard"), val("text", text)]),
        }
    }

    fn request(&mut self, kind: &str, props: &[Prop]) -> Result<Vec<Prop>, String> {
        match kind {
            "contacts" => return Ok(self.contacts(props)),
            "contact" => return self.contact(props),
            "complete" => return Ok(self.complete(props)),
            "birthdays" => return self.birthdays(props),
            "photo" => return self.photo(props),
            "export" => return self.export(props),
            "duplicates" => {
                let all = self.store.duplicates();
                let line = |ids: &Vec<String>| {
                    let ids: Vec<_> = ids.iter().map(|i| encode(i.as_bytes())).collect();
                    ids.join(" ")
                };
                let count = val("count", all.len().to_string());
                return Ok(vec![count, lines("sets", &all, line)]);
            }
            _ => {}
        }
        self.store.before.clear();
        let done = match kind {
            "put" => {
                let id = get(props, "id").filter(|id| !id.is_empty());
                let id = self.store.put(id, &change(props)?);
                id.map(|id| vec![val("id", id)])
            }
            "remove" => {
                let all = ids(props);
                let mut all = all.iter().map(|id| self.store.remove(id));
                all.try_for_each(|r| r).map(|()| Vec::new())
            }
            "merge" => {
                let id = self.store.merge(&ids(props));
                id.map(|id| vec![val("id", id)])
            }
            "import" => {
                let path = Path::new(get(props, "path").unwrap_or_default());
                let ids = self.store.import(path, book(props));
                ids.map(|ids| {
                    let count = val("count", ids.len().to_string());
                    vec![count, val("ids", ids.join("\n"))]
                })
            }
            "rename-group" => {
                let name = |name| get(props, name).unwrap_or_default().trim();
                let to = Some(name("to")).filter(|n| !n.is_empty());
                let done = self.store.rename_group(name("group"), to);
                done.map(|()| Vec::new())
            }
            "create" => {
                let label = get(props, "label").unwrap_or_default().trim();
                self.store.create(label).map(|id| vec![val("id", id)])
            }
            "undo" | "redo" => {
                let restore = |before| self.store.restore(before);
                let done = self.history.take_back(kind == "redo", restore);
                self.store.before.clear();
                done.map(|()| Vec::new())
            }
            _ => return Err("unhandled".into()),
        };
        // Also what was done before something went wrong
        self.history.add(std::mem::take(&mut self.store.before));
        self.tell();
        done.map_err(|e| e.to_string())
    }

    fn command(&mut self, command: Command) {
        match command {
            Command::Request {
                kind,
                seq,
                targets,
                props,
                ..
            } => {
                let target = targets.first().map(|t| &**t).unwrap_or_default();
                if self.findable.answer(kind.as_str(), seq, target, &props) {
                    return;
                }
                let is_ours = targets.iter().any(|t| local(t) == ALL);
                let answer = match is_ours {
                    true => self.request(kind.as_str(), &props),
                    false => Err("unhandled".into()),
                };
                let answer = answer.unwrap_or_else(|e| vec![val("error", e)]);
                self.out
                    .batch(|em| em.response(kind.as_str(), seq, &answer));
            }
            Command::Message {
                kind,
                target,
                props,
                ..
            } if kind.as_str() == "set" => {
                let id = local(&target).to_owned();
                if let Some(label) = get(&props, "label") {
                    if let Err(e) = self.store.set_label(&id, label.trim()) {
                        tracing::warn!("can't rename {id}: {e}");
                    }
                    self.tell();
                }
            }
            Command::Event { kind, seq, .. } => {
                let handled = [val("handled", (kind.as_str() == "ping").to_string())];
                self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
            }
            _ => {}
        }
    }
}

/// Someone, for `byo-search`
fn item(c: Contact) -> Item {
    let entries = [&c.phones, &c.emails, &c.addresses, &c.urls]
        .into_iter()
        .flatten();
    let mut text: Vec<&str> = vec![&c.nickname, &c.company, &c.department, &c.job];
    text.extend(entries.map(|e| e.value.as_str()));
    text.push(&c.notes);
    text.retain(|t| !t.is_empty());
    Item {
        kind: "contact",
        title: c.name.clone(),
        people: c.email.clone(),
        text: text.join("\n"),
        uri: format!("byo-contacts:{}", encode(c.id.as_bytes())),
        key: c.id,
        date: None,
    }
}

/// Whether someone is meant by a text: by name, address, number or notes
fn finds(contact: &Contact, text: &str) -> bool {
    let mut texts = vec![
        &*contact.name,
        &contact.nickname,
        &contact.company,
        &contact.job,
        &contact.notes,
    ];
    texts.extend(contact.emails.iter().map(|e| &*e.value));
    if rank(&texts, text).is_some() {
        return true;
    }
    // Numbers have spaces anywhere.
    let digits = |t: &str| t.chars().filter(char::is_ascii_digit).collect::<String>();
    let is_number = |c: char| c.is_ascii_digit() || " +-().".contains(c);
    let wanted = digits(text);
    let mut phones = contact.phones.iter();
    if wanted.len() > 2 && text.chars().all(is_number) {
        return phones.any(|p| digits(&p.value).contains(wanted.trim_start_matches('0')));
    }
    let places = contact.addresses.iter();
    let mut places = places.map(|a| contact::split_address(&a.value).join(" "));
    places.any(|p| rank(&[&p], text).is_some())
}

fn watch(root: &Path, sender: Sender<Input>) -> Option<Watch> {
    let _ = std::fs::create_dir_all(root);
    let mut watch = Watch::new(move |_| drop(sender.send(Input::Changed)))?;
    watch.tree(root);
    Some(watch)
}

pub fn run(io: Io, _: Vec<String>) -> i32 {
    let (sender, inputs) = mpsc::channel();
    let store = Store::new(Store::folder());
    let _watcher = watch(store.root(), sender.clone());
    let mut contacts = Contacts::new(SharedOut::new(io.output), store);
    contacts.start();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        let _ = sender.send(Input::End);
    });
    while let Ok(first) = inputs.recv() {
        let mut has_changed = false;
        let mut next = Some(first);
        while let Some(input) = next {
            match input {
                Input::Commands(commands) => {
                    commands.into_iter().for_each(|c| contacts.command(c));
                }
                Input::Changed => {
                    // Whoever synchronizes changes many at once.
                    if !std::mem::replace(&mut has_changed, true) {
                        std::thread::sleep(Duration::from_millis(100));
                    }
                }
                Input::End => return 0,
            }
            next = inputs.try_recv().ok();
        }
        if has_changed {
            contacts.store.update();
            contacts.tell();
        }
    }
    0
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
