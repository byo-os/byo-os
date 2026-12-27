//! The address books, and who is in them.
//!
//! Each is a folder with a file per contact, as `vdirsyncer`, `khard` and others have them. A file
//! can also have several.

use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use jiff::Timestamp;

use crate::contact::{self, Change, Contact, categories, is_group, members, without_urn};
use crate::vcard::{self, Card, Line, escape};

/// Files that are larger aren't contacts.
const LARGEST: u64 = 256 << 20;

/// A card in a file
struct Entry {
    id: String,
    card: Card,
    contact: Contact,
    /// It is a group, and not someone.
    is_group: bool,
}

/// A file as it was last read
struct File {
    changed: Option<SystemTime>,
    size: u64,
    entries: Vec<Entry>,
}

pub struct Book {
    pub id: String,
    /// The folder
    pub path: PathBuf,
    pub label: String,
    pub is_read_only: bool,
    files: BTreeMap<PathBuf, File>,
}

/// What files were like before a change. Those that weren't there have nothing.
pub type Before = Vec<(PathBuf, Option<Vec<u8>>)>;

pub struct Store {
    root: PathBuf,
    /// Before what was changed since it was last taken
    pub before: Before,
    pub books: Vec<Book>,
}

/// Write a file so that it is either the old or the new one, even if the power fails.
pub fn write(path: &Path, data: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!(".{name}.new"));
    let mut file = std::fs::File::create(&new)?;
    file.write_all(data)?;
    file.sync_all()?;
    std::fs::rename(&new, path)
}

/// An ID for something that nobody else has made. iCloud only takes those that look like this.
fn new_id() -> String {
    let mut bytes = [0; 16];
    let read = std::fs::File::open("/dev/urandom").and_then(|mut f| {
        use std::io::Read;
        f.read_exact(&mut bytes)
    });
    if read.is_err() {
        bytes = Timestamp::now().as_nanosecond().to_le_bytes();
    }
    bytes[6] = bytes[6] & 0x0f | 0x40;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    let text: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let parts = [
        &text[..8],
        &text[8..12],
        &text[12..16],
        &text[16..20],
        &text[20..],
    ];
    parts.join("-")
}

fn not_found(what: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::NotFound,
        format!("The {what} doesn’t exist."),
    )
}

fn is_vcf(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    end.eq_ignore_ascii_case("vcf") || end.eq_ignore_ascii_case("vcard")
}

fn entries(folder: &Path) -> Vec<PathBuf> {
    let is_hidden = |p: &PathBuf| {
        let name = p.file_name().unwrap_or_default();
        name.to_string_lossy().starts_with('.')
    };
    let all = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let mut all: Vec<_> = all.map(|e| e.path()).filter(|p| !is_hidden(p)).collect();
    all.sort();
    all
}

/// What someone has in common with themselves elsewhere
fn words(name: &str) -> Vec<String> {
    let name = byo_kit::find::simplify(name);
    let words = name.split(|c: char| !c.is_alphanumeric());
    let mut words: Vec<_> = words.filter(|w| !w.is_empty()).map(str::to_owned).collect();
    words.sort_unstable();
    words
}

impl File {
    fn read(path: &Path) -> Option<Self> {
        let info = path
            .metadata()
            .ok()
            .filter(|i| i.is_file() && i.len() <= LARGEST)?;
        let data = std::fs::read(path).ok()?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let mut entries: Vec<Entry> = Vec::new();
        for (i, card) in vcard::parse(&data).into_iter().enumerate() {
            // Google doesn't give them any. The file stays the same, so its name will do.
            let id = match without_urn(&card.content("UID")) {
                id if !id.is_empty() => id,
                _ if i == 0 => stem.to_string(),
                _ => format!("{stem}-{i}"),
            };
            entries.push(Entry {
                contact: Contact::read(&card, &id),
                is_group: is_group(&card),
                card,
                id,
            });
        }
        Some(Self {
            changed: info.modified().ok(),
            size: info.len(),
            entries,
        })
    }

    fn is_current(&self, path: &Path) -> bool {
        let info = path.metadata();
        info.is_ok_and(|i| i.modified().ok() == self.changed && i.len() == self.size)
    }
}

impl Book {
    /// Read what has changed.
    fn update(&mut self) {
        let mut paths = entries(&self.path);
        paths.retain(|p| is_vcf(p));
        self.files.retain(|path, _| paths.contains(path));
        for path in paths {
            if !self.files.get(&path).is_some_and(|f| f.is_current(&path))
                && let Some(file) = File::read(&path)
            {
                self.files.insert(path, file);
            }
        }
        let label = std::fs::read_to_string(self.path.join("displayname")).unwrap_or_default();
        if !label.trim().is_empty() {
            label.trim().clone_into(&mut self.label);
        }
        let meta = self.path.metadata();
        self.is_read_only = meta.is_ok_and(|m| m.permissions().readonly());
    }

    fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.files.values().flat_map(|f| &f.entries)
    }

    fn find(&self, id: &str) -> Option<&PathBuf> {
        let has = |f: &File| f.entries.iter().any(|e| e.id == id);
        self.files.iter().find(|(_, f)| has(f)).map(|(p, _)| p)
    }
}

impl Store {
    /// Where contacts are: where other programs that use such folders have them, if that is there
    pub fn folder() -> PathBuf {
        let home = byo_kit::folders::home();
        let common = home.join(".contacts");
        if common.is_dir() {
            return common;
        }
        let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
        let data = data.filter(|d| d.is_absolute());
        data.unwrap_or_else(|| home.join(".local/share"))
            .join("contacts")
    }

    pub fn new(root: PathBuf) -> Self {
        let mut store = Self {
            root,
            before: Vec::new(),
            books: Vec::new(),
        };
        store.update();
        store
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Everything that may be an address book: folders in the folder, or one deeper, as
    /// `vdirsyncer` has them by account. If there are contacts in the folder itself, it is one, too.
    fn find(&self) -> Vec<PathBuf> {
        let all = entries(&self.root);
        let mut found = Vec::new();
        found.extend(all.iter().any(|p| is_vcf(p)).then(|| self.root.clone()));
        for path in all.into_iter().filter(|p| p.is_dir()) {
            let inside = entries(&path);
            let folders: Vec<_> = inside.iter().filter(|p| p.is_dir()).cloned().collect();
            let is_account = !folders.is_empty() && !inside.iter().any(|p| is_vcf(p));
            match is_account {
                true => found.extend(folders),
                false => found.push(path),
            }
        }
        if found.is_empty() {
            // It is made once there is someone in it.
            found.push(self.root.join("personal"));
        }
        found
    }

    /// Read what has changed.
    pub fn update(&mut self) {
        let paths = self.find();
        self.books.retain(|b| paths.contains(&b.path));
        for path in paths {
            if self.books.iter().any(|b| b.path == path) {
                continue;
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = name.trim_start_matches('.');
            let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
            let plain: String = name
                .chars()
                .map(|c| if is_plain(c) { c } else { '-' })
                .collect();
            let is_new = |id: &String| !self.books.iter().any(|b| b.id == *id);
            let mut ids = (1..).map(|n| match n {
                1 => format!("in-{plain}"),
                n => format!("in-{plain}-{n}"),
            });
            let mut label: Vec<char> = name.chars().collect();
            if let Some(first) = label.first_mut() {
                *first = first.to_ascii_uppercase();
            }
            self.books.push(Book {
                id: ids.find(is_new).unwrap_or_default(),
                label: label.into_iter().collect(),
                is_read_only: false,
                files: BTreeMap::new(),
                path,
            });
        }
        self.books.iter_mut().for_each(Book::update);
    }

    /// Names of groups that are cards, by the IDs of those in them
    fn group_cards(&self) -> HashMap<String, Vec<String>> {
        let mut found: HashMap<String, Vec<String>> = HashMap::new();
        for group in self.books.iter().flat_map(Book::entries) {
            if !group.is_group || group.contact.name.is_empty() {
                continue;
            }
            for id in members(&group.card) {
                let names = found.entry(id).or_default();
                if !names.contains(&group.contact.name) {
                    names.push(group.contact.name.clone());
                }
            }
        }
        found
    }

    /// Everyone, with the ID of the book that they are in
    pub fn all(&self) -> Vec<(&str, Contact)> {
        let cards = self.group_cards();
        let mut found = Vec::new();
        for book in &self.books {
            for entry in book.entries().filter(|e| !e.is_group) {
                let mut contact = entry.contact.clone();
                for group in cards.get(&entry.id).into_iter().flatten() {
                    if !contact.groups.contains(group) {
                        contact.groups.push(group.clone());
                    }
                }
                found.push((&*book.id, contact));
            }
        }
        found
    }

    /// All groups, also those with nobody in them, if they are cards
    pub fn groups(&self) -> Vec<String> {
        let all = self.books.iter().flat_map(Book::entries);
        let mut found: Vec<String> = Vec::new();
        for entry in all {
            match entry.is_group {
                true => found.push(entry.contact.name.clone()),
                false => found.extend(entry.contact.groups.iter().cloned()),
            }
        }
        found.retain(|g| !g.is_empty());
        found.sort_by(|a, b| byo_kit::find::compare_names(a, b));
        found.dedup();
        found
    }

    fn entry(&self, id: &str) -> Option<(usize, &PathBuf, &Entry)> {
        self.books.iter().enumerate().find_map(|(i, book)| {
            let path = book.find(id)?;
            let mut all = book.files.get(path)?.entries.iter();
            Some((i, path, all.find(|e| e.id == id)?))
        })
    }

    pub fn get(&self, id: &str) -> Option<(&str, Contact)> {
        let mut contact = self.entry(id).filter(|e| !e.2.is_group)?.2.contact.clone();
        let cards = self.group_cards();
        for group in cards.get(id).into_iter().flatten() {
            if !contact.groups.contains(group) {
                contact.groups.push(group.clone());
            }
        }
        let place = self.entry(id)?.0;
        Some((&self.books[place].id, contact))
    }

    pub fn photo(&self, id: &str) -> Option<Vec<u8>> {
        contact::photo(&self.entry(id)?.2.card)
    }

    /// Cards of these as text, for others
    pub fn export(&self, ids: &[String]) -> String {
        let cards = ids.iter().filter_map(|id| self.entry(id));
        let cards = cards.map(|(_, _, entry)| {
            let mut card = entry.card.clone();
            card.upgrade();
            card.write()
        });
        cards.collect()
    }

    /// Those that can be changed, by ID, or the first one
    fn writable(&self, id: Option<&str>) -> io::Result<usize> {
        let mut all = self.books.iter();
        let found = all.position(|b| !b.is_read_only && id.is_none_or(|id| b.id == id));
        found.ok_or_else(|| {
            let why = "There’s no address book that can be changed.";
            io::Error::new(io::ErrorKind::NotFound, why)
        })
    }

    /// Write the cards of a file, or remove it if there are none.
    fn save(&mut self, book: usize, path: &Path, cards: Vec<Card>) -> io::Result<()> {
        let book = &mut self.books[book];
        if book.is_read_only {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let old = std::fs::read(path).ok();
        match cards.is_empty() {
            true if old.is_some() => std::fs::remove_file(path)?,
            true => return Ok(()),
            false => {
                let text = cards.into_iter().map(|mut c| {
                    c.upgrade();
                    c.write()
                });
                write(path, text.collect::<String>().as_bytes())?;
            }
        }
        self.before.push((path.to_owned(), old));
        // One that was written twice within a moment has the same time.
        book.files.remove(path);
        book.update();
        Ok(())
    }

    /// The cards in the file that one is in
    fn cards(&self, id: &str) -> io::Result<(usize, PathBuf, Vec<(String, Card)>)> {
        let (book, path, _) = self.entry(id).ok_or_else(|| not_found("contact"))?;
        let all = &self.books[book].files[path].entries;
        let cards = all.iter().map(|e| (e.id.clone(), e.card.clone()));
        Ok((book, path.clone(), cards.collect()))
    }

    /// Change a card wherever it is.
    fn edit(&mut self, id: &str, f: impl FnOnce(&mut Card)) -> io::Result<()> {
        let (book, path, mut cards) = self.cards(id)?;
        let mut f = Some(f);
        for (own, card) in &mut cards {
            if *own == id
                && let Some(f) = f.take()
            {
                card.upgrade();
                if card.content("UID").is_empty() {
                    // From now on, it doesn't depend on the name of the file.
                    card.lines.insert(1, Line::text("UID", id));
                }
                f(card);
            }
        }
        self.save(book, &path, cards.into_iter().map(|c| c.1).collect())
    }

    /// Put a card into a book, in a file of its own if it is a folder.
    fn insert(&mut self, book: usize, id: &str, card: Card) -> io::Result<()> {
        let to = &self.books[book];
        let is_plain = |c: char| c.is_ascii_alphanumeric() || "-_.@".contains(c);
        let is_name =
            !id.is_empty() && id.len() < 200 && id.chars().all(is_plain) && !id.starts_with('.');
        let name = if is_name { id.to_owned() } else { new_id() };
        let mut path = to.path.join(name + ".vcf");
        if path.exists() {
            path = to.path.join(new_id() + ".vcf");
        }
        self.save(book, &path, vec![card])
    }

    /// Have someone be in exactly these groups. Those that are cards are changed there, and the
    /// others are in the contact. Returns which these are.
    fn set_groups(&mut self, id: &str, groups: &[String]) -> io::Result<Vec<String>> {
        let place = self.entry(id).map(|e| e.0);
        let mut cards: Vec<(usize, String, String, bool)> = Vec::new();
        for (i, book) in self.books.iter().enumerate() {
            for entry in book.entries().filter(|e| e.is_group) {
                let has = members(&entry.card).iter().any(|m| m == id);
                cards.push((i, entry.id.clone(), entry.contact.name.clone(), has));
            }
        }
        let mut own = groups.to_vec();
        for (book, card, name, has) in cards {
            let wants = groups.contains(&name);
            if has && wants {
                own.retain(|g| *g != name);
            }
            if self.books[book].is_read_only {
                continue;
            }
            if has && !wants {
                self.edit(&card, |c| {
                    contact::remove_member(c, id);
                    contact::touch(c);
                })?;
            }
            // A group only knows those in its own book.
            if !has && wants && Some(book) == place {
                self.edit(&card, |c| {
                    contact::add_member(c, id);
                    contact::touch(c);
                })?;
                own.retain(|g| *g != name);
            }
        }
        Ok(own)
    }

    /// Make a new contact, or change one. Returns its ID.
    pub fn put(&mut self, id: Option<&str>, change: &Change) -> io::Result<String> {
        let id = match id {
            Some(id) => id.to_owned(),
            None => {
                let book = self.writable(change.book.as_deref())?;
                let id = new_id();
                let mut card = Card::new(&id);
                let first = Change {
                    groups: None,
                    ..change.clone()
                };
                contact::change(&mut card, &first);
                self.insert(book, &id, card)?;
                if change.groups.is_none() {
                    return Ok(id);
                }
                let only = Change {
                    groups: change.groups.clone(),
                    ..Change::default()
                };
                self.put_groups(&id, only)?;
                return Ok(id);
            }
        };
        if self.entry(&id).is_none_or(|e| e.2.is_group) {
            return Err(not_found("contact"));
        }
        self.put_groups(&id, change.clone())?;
        if let Some(book) = &change.book {
            self.move_to(&id, book)?;
        }
        Ok(id)
    }

    fn put_groups(&mut self, id: &str, mut change: Change) -> io::Result<()> {
        if let Some(groups) = change.groups.take() {
            change.groups = Some(self.set_groups(id, &groups)?);
        }
        self.edit(id, |card| contact::change(card, &change))
    }

    fn move_to(&mut self, id: &str, book: &str) -> io::Result<()> {
        let to = self.writable(Some(book))?;
        let (from, _, cards) = self.cards(id)?;
        if from == to {
            return Ok(());
        }
        let card = cards.into_iter().find(|c| c.0 == id).map(|c| c.1);
        let card = card.ok_or_else(|| not_found("contact"))?;
        // First there, so that it is never nowhere
        self.insert(to, id, card)?;
        self.delete_from(from, id)
    }

    fn delete_from(&mut self, book: usize, id: &str) -> io::Result<()> {
        let path = self.books[book].find(id).cloned();
        let path = path.ok_or_else(|| not_found("contact"))?;
        let all = self.books[book].files[&path].entries.iter();
        let mut is_gone = false;
        let mut cards = Vec::new();
        for entry in all {
            // Only one, if a file has the same several times
            if entry.id == id && !std::mem::replace(&mut is_gone, true) {
                continue;
            }
            cards.push(entry.card.clone());
        }
        self.save(book, &path, cards)
    }

    pub fn remove(&mut self, id: &str) -> io::Result<()> {
        let (book, ..) = self.entry(id).ok_or_else(|| not_found("contact"))?;
        if self.books[book].is_read_only {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        self.set_groups(id, &[])?;
        self.delete_from(book, id)
    }

    /// Put all of these into the first one.
    pub fn merge(&mut self, ids: &[String]) -> io::Result<String> {
        let Some((first, rest)) = ids.split_first().filter(|(_, rest)| !rest.is_empty()) else {
            return Err(io::Error::other("Select at least two contacts to merge."));
        };
        let mut groups = self
            .get(first)
            .ok_or_else(|| not_found("contact"))?
            .1
            .groups;
        let mut others = Vec::new();
        for id in rest.iter().filter(|id| *id != first) {
            let (book, _, entry) = self.entry(id).ok_or_else(|| not_found("contact"))?;
            // Otherwise it would be there twice afterwards, without anyone having been told.
            if self.books[book].is_read_only {
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            others.push((id.clone(), entry.card.clone()));
            let theirs = self.get(id).map(|c| c.1.groups).unwrap_or_default();
            groups.extend(theirs);
        }
        self.edit(first, |card| {
            for (id, other) in &others {
                contact::merge(card, first, other, id);
            }
        })?;
        for (id, _) in &others {
            self.remove(id)?;
        }
        let mut found: Vec<String> = Vec::new();
        for group in groups {
            if !found.contains(&group) {
                found.push(group);
            }
        }
        let change = Change {
            groups: Some(found),
            ..Change::default()
        };
        self.put_groups(first, change)?;
        Ok(first.clone())
    }

    /// Those who are probably the same: with the same name or address, or with the same number if
    /// there is something in their names that is, too. Families share numbers.
    pub fn duplicates(&self) -> Vec<Vec<String>> {
        let all: Vec<_> = self.all().into_iter().map(|c| c.1).collect();
        let names: Vec<_> = all.iter().map(|c| words(&c.name)).collect();
        let mut group: Vec<usize> = (0..all.len()).collect();
        fn root(group: &[usize], mut i: usize) -> usize {
            while group[i] != i {
                i = group[i];
            }
            i
        }
        let mut keys: HashMap<String, Vec<usize>> = HashMap::new();
        for (i, contact) in all.iter().enumerate() {
            let mut own = Vec::new();
            if !names[i].is_empty() {
                own.push(format!("name {}", names[i].join(" ")));
            }
            let mails = contact.emails.iter();
            own.extend(mails.map(|m| format!("mail {}", m.value.to_lowercase())));
            let numbers = contact.phones.iter();
            let numbers = numbers.map(|p| contact::plain_number(&p.value));
            own.extend(numbers.filter(|n| n.len() > 5).map(|n| format!("tel {n}")));
            for key in own {
                keys.entry(key).or_default().push(i);
            }
        }
        for (key, same) in keys {
            for (n, a) in same.iter().enumerate() {
                for b in &same[n + 1..] {
                    let shares = names[*a].is_empty()
                        || names[*b].is_empty()
                        || names[*a].iter().any(|w| names[*b].contains(w));
                    if key.starts_with("tel ") && !shares {
                        continue;
                    }
                    let (a, b) = (root(&group, *a), root(&group, *b));
                    group[a.max(b)] = a.min(b);
                }
            }
        }
        let mut found: BTreeMap<usize, Vec<String>> = BTreeMap::new();
        for (i, contact) in all.iter().enumerate() {
            let place = found.entry(root(&group, i)).or_default();
            if !place.contains(&contact.id) {
                place.push(contact.id.clone());
            }
        }
        found.into_values().filter(|g| g.len() > 1).collect()
    }

    /// Give a group another name, or none to remove it. Those in it stay.
    pub fn rename_group(&mut self, old: &str, new: Option<&str>) -> io::Result<()> {
        let mut cards = Vec::new();
        for book in self.books.iter().filter(|b| !b.is_read_only) {
            for entry in book.entries() {
                let is_it = match entry.is_group {
                    true => entry.contact.name == old,
                    false => entry.contact.groups.iter().any(|g| g == old),
                };
                if is_it {
                    cards.push((entry.id.clone(), entry.is_group));
                }
            }
        }
        if cards.is_empty() {
            return Err(not_found("group"));
        }
        for (id, is_group) in cards {
            match (is_group, new) {
                (true, None) => {
                    let (book, ..) = self.entry(&id).ok_or_else(|| not_found("group"))?;
                    self.delete_from(book, &id)?;
                }
                (true, Some(new)) => self.edit(&id, |card| {
                    card.set(Line::text("FN", new));
                    card.set(Line::new("N", format!("{};;;;", escape(new))));
                    contact::touch(card);
                })?,
                (false, _) => self.edit(&id, |card| {
                    let mut groups = categories(card);
                    let at = groups.iter().position(|g| g == old);
                    groups.retain(|g| g != old && Some(&**g) != new);
                    if let (Some(at), Some(new)) = (at, new) {
                        groups.insert(at.min(groups.len()), new.to_owned());
                    }
                    let change = Change {
                        groups: Some(groups),
                        ..Change::default()
                    };
                    contact::change(card, &change);
                })?,
            }
        }
        Ok(())
    }

    /// Copy who is in a file into a book. Those with the same ID are replaced. Returns the IDs.
    pub fn import(&mut self, path: &Path, book: Option<&str>) -> io::Result<Vec<String>> {
        let place = self.writable(book)?;
        let file = File::read(path).ok_or_else(|| not_found("file"))?;
        let mut ids = Vec::new();
        let mut new = Vec::new();
        for entry in file.entries {
            let mut card = entry.card;
            card.upgrade();
            let mut id = without_urn(&card.content("UID"));
            if id.is_empty() || ids.contains(&id) {
                id = new_id();
                card.set(Line::text("UID", &id));
            }
            ids.push(id.clone());
            new.push((id, card, entry.is_group));
        }
        for (id, card, _) in &new {
            match self.books[place].find(id).is_some() {
                true => self.replace(place, id, card)?,
                false => self.insert(place, id, card.clone())?,
            }
        }
        let people = new.into_iter().filter(|n| !n.2).map(|n| n.0);
        Ok(people.collect())
    }

    /// Have another card instead of one in a book.
    fn replace(&mut self, book: usize, id: &str, new: &Card) -> io::Result<()> {
        let path = self.books[book].find(id).cloned().unwrap_or_default();
        let all = self.books[book].files[&path].entries.iter();
        let cards = all.map(|e| match e.id == id {
            true => new.clone(),
            false => e.card.clone(),
        });
        let cards = cards.collect();
        self.save(book, &path, cards)
    }

    /// Have files be as they were. Returns what they were like until now.
    pub fn restore(&mut self, before: Before) -> io::Result<Before> {
        let mut now = Vec::new();
        for (path, content) in before.into_iter().rev() {
            now.push((path.clone(), std::fs::read(&path).ok()));
            match content {
                Some(content) => {
                    if let Some(folder) = path.parent() {
                        std::fs::create_dir_all(folder)?;
                    }
                    write(&path, &content)?;
                }
                None if path.exists() => std::fs::remove_file(&path)?,
                None => {}
            }
            self.books.iter_mut().for_each(|b| {
                b.files.remove(&path);
            });
        }
        self.update();
        Ok(now)
    }

    /// Make a new address book. Returns its ID.
    pub fn create(&mut self, label: &str) -> io::Result<String> {
        let is_plain = |c: char| c.is_ascii_alphanumeric();
        let name: String = label
            .to_lowercase()
            .chars()
            .map(|c| if is_plain(c) { c } else { '-' })
            .collect();
        let name = match name.trim_matches('-') {
            "" => "contacts",
            name => name,
        };
        let mut paths = (1..).map(|n| match n {
            1 => self.root.join(name),
            n => self.root.join(format!("{name}-{n}")),
        });
        let path = paths.find(|p| !p.exists()).unwrap_or_default();
        // The one that was only there because there were none stays.
        let first = self.books.first();
        let first = first.filter(|b| !b.path.exists());
        if let Some(first) = first.map(|b| b.path.clone()).filter(|f| *f != path) {
            std::fs::create_dir_all(first)?;
        }
        std::fs::create_dir_all(&path)?;
        write(&path.join("displayname"), label.as_bytes())?;
        self.update();
        let made = self.books.iter().find(|b| b.path == path);
        Ok(made.map(|b| b.id.clone()).unwrap_or_default())
    }

    pub fn set_label(&mut self, id: &str, label: &str) -> io::Result<()> {
        let mut all = self.books.iter_mut();
        let book = all
            .find(|b| b.id == id)
            .ok_or_else(|| not_found("address book"))?;
        std::fs::create_dir_all(&book.path)?;
        write(&book.path.join("displayname"), label.as_bytes())?;
        book.update();
        Ok(())
    }
}

#[cfg(test)]
#[path = "store_tests.rs"]
mod tests;
