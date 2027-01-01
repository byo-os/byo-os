//! People, and how to reach them.
//!
//! They are in files, which `byo-contacts` takes care of, see `CONTACTS.md`. This shows them, and has
//! forms to change them (`card.rs`). Writing to someone, calling them or finding their house is up to
//! the apps for that, which the `opener` knows.

mod card;
mod draw;
mod settings;

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::io;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::drags::Drags;
use byo_kit::linked;
use byo_kit::objects::{is, local, text};
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::ranges;
use byo_kit::routes;
use byo_kit::settings::{Heard, Settings};
use byo_kit::{tr, trn};
use jiff::Zoned;
use jiff::civil::Date;

use card::{Card, KINDS, Person, Row};

const APP: &str = "org.byo.Contacts";
/// The kinds of objects that say something to us
const OBSERVED: [&str; 4] = ["contacts", "address-book", "opener", linked::PERSON];
const VCARD: &str = "text/vcard";
const FILES: &str = "text/uri-list";
const TEXT: &str = "text/plain;charset=utf-8";

/// Sizes of pictures, in the list and on the card. Screens can have more pixels than they say.
const SMALL: u32 = 64;
const LARGE: u32 = 192;

/// How many pictures to have at once, so that those of thousands don't fill the memory
const PICTURES: usize = 200;

/// Lists of files that are dropped aren't longer than that.
const LONGEST: u64 = 4 << 20;

#[derive(Debug, Clone, PartialEq)]
struct Book {
    id: String,
    label: String,
    order: f64,
    is_read_only: bool,
}

/// What is chosen at the left
#[derive(Debug, Clone, PartialEq)]
enum Place {
    All,
    Group(String),
    Book(String),
    Duplicates,
}

/// One at the left
#[derive(Debug, Clone, PartialEq)]
enum Side {
    Heading(&'static str),
    Place(Place),
}

/// What is shown if there isn't enough space for everything
#[derive(Debug, Clone, Copy, PartialEq)]
enum Step {
    Groups,
    List,
    Card,
}

/// Someone who is being changed
struct Form {
    /// As they were, or nothing for someone new
    old: Option<Card>,
    card: Card,
    /// The path of a new picture, or an empty one to remove it
    photo: Option<String>,
    /// Whether names are there that few people have
    has_more: bool,
    /// The entry whose label is being written
    naming: Option<(usize, usize)>,
    /// Counts forms, so that fields don't keep what was typed in another one
    number: u64,
    /// What fields got first. What is typed since then is only theirs.
    first: Card,
}

impl Form {
    /// All of it, to have it again after a crash
    fn keep(&self) -> Vec<Prop> {
        let mut props = self.card.write(None);
        props.push(val("book", &*self.card.book));
        props.extend(self.photo.as_ref().map(|p| val("new-photo", &**p)));
        props
    }
}

struct Picture {
    image: Image,
    /// What it was made of, to know whether it is another one
    data: String,
}

/// Something of ours that others can have: what is dragged or copied
struct Given {
    id: String,
    /// A vCard, once it is there, or a text
    text: Option<String>,
    kind: &'static str,
    /// Who has asked for it before that
    waiting: Vec<u64>,
    /// The people, if it is dragged
    people: Vec<String>,
}

/// What was asked for
enum Asked {
    Everyone,
    /// Which of them are in a group, or are found
    Some,
    Duplicates,
    Card(String),
    Photo(String, u32),
    /// What was in a form, to have it again if it can't be saved, and whether to show the card then
    Saved(Vec<Prop>, bool),
    /// Someone who will be in a group, or not
    Group(String, bool),
    /// The vCard for what is dragged or copied
    Export(String),
    /// The vCard to share, what to call it, and who does
    Share(String, String),
    Merged,
    /// Another name for a group: the old one and the new one
    Renamed(String, String),
    /// An address that something should have opened
    Open(String),
    /// Files that were dropped: who has them, and the group
    Dropped(String),
    Other,
}

/// What an error means to people
fn in_words(error: &str) -> &str {
    match error {
        // Nobody has answered.
        "unhandled" => {
            tr!("The contacts service isn’t running, or Contacts isn’t allowed to use it.")
        }
        "permission denied" => tr!("You don’t have permission to make this change."),
        error => error,
    }
}

struct Contacts {
    out: SharedOut,
    client: String,
    today: Date,
    is_open: bool,
    is_full: bool,
    width: f64,
    /// The service, once it is there, and the version of what it knows
    service: Option<(String, String)>,
    /// Files to import, until it is there
    arrived: Vec<PathBuf>,
    /// Counts versions, for pictures
    version: u64,
    opener: Option<String>,
    /// The people that this computer is connected with, by the contacts chosen for them
    linked: BTreeMap<String, String>,
    tree: ObjectTree,
    books: Vec<Book>,
    people: Vec<Person>,
    groups: Vec<String>,
    /// Groups that nobody is in yet, so only we know about them
    new_groups: Vec<String>,
    place: Place,
    step: Step,
    /// What is searched for
    text: String,
    /// Those in the group, or that were found. Without that, it is everyone.
    some: Option<HashSet<String>>,
    /// Those who are probably the same
    sets: Vec<Vec<String>>,
    sort: String,
    rows: Vec<Row>,
    chosen: Vec<String>,
    /// All about the one that is chosen
    card: Option<Card>,
    form: Option<Form>,
    /// Forms from before a crash, or that couldn't be saved, until they can be shown
    unsaved: VecDeque<Vec<Prop>>,
    pictures: HashMap<(String, u32), Picture>,
    /// Those that were asked for, and for which version
    wanted: HashMap<(String, u32), u64>,
    renaming: Option<String>,
    /// The name that it was given, but couldn't have
    refused: Option<String>,
    /// The number or address with an open menu
    menu: Option<(usize, usize)>,
    drags: Drags<Given>,
    copied: Option<Given>,
    over: Option<usize>,
    action: Option<&'static str>,
    /// Whether everyone is exported, or only those that are chosen
    exports_all: bool,
    finder: u64,
    side_range: (usize, usize),
    range: (usize, usize),
    asked: HashMap<u64, Asked>,
    next: u64,
    /// The questions whose answers are shown. Older ones don't matter any more.
    latest: (u64, u64),
    drawn: draw::Drawn,
    settings: Settings,
}

fn index_of(id: &str, start: &str) -> Option<usize> {
    let id = local(id).strip_prefix(start)?;
    id.split('-').next()?.parse().ok()
}

/// The two numbers in IDs such as `call-1-0`
fn two(id: &str) -> Option<(usize, usize)> {
    let (kind, at) = id.split_once('-')?;
    let at = at.split('-').next()?;
    Some((kind.parse().ok()?, at.parse().ok()?))
}

impl Contacts {
    fn new(out: SharedOut, client: String, today: Date) -> Self {
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe_many(&OBSERVED)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            settings::DOMAIN,
            APP,
            byo_kit::tr_later!("Contacts"),
            &settings::CARDS,
        );
        settings.start(&out);
        Self {
            out,
            client,
            today,
            is_open: false,
            is_full: false,
            width: 0.0,
            service: None,
            arrived: Vec::new(),
            version: 0,
            opener: None,
            linked: BTreeMap::new(),
            tree: ObjectTree::new(),
            books: Vec::new(),
            people: Vec::new(),
            groups: Vec::new(),
            new_groups: Vec::new(),
            place: Place::All,
            step: Step::List,
            text: String::new(),
            some: None,
            sets: Vec::new(),
            sort: "family".to_owned(),
            rows: Vec::new(),
            chosen: Vec::new(),
            card: None,
            form: None,
            unsaved: VecDeque::new(),
            pictures: HashMap::new(),
            wanted: HashMap::new(),
            renaming: None,
            refused: None,
            menu: None,
            drags: Drags::default(),
            copied: None,
            over: None,
            action: None,
            exports_all: false,
            finder: 0,
            side_range: (0, 0),
            range: (0, 0),
            asked: HashMap::new(),
            next: 0,
            latest: (0, 0),
            drawn: draw::Drawn::default(),
            settings,
        }
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn show(&mut self) {
        if self.is_open {
            return self.page(|page| page.message("activate", "w", &[]));
        }
        self.is_open = true;
        self.page(draw::window);
        self.load();
        self.draw();
    }

    fn close(&mut self) {
        self.save(false);
        self.settings.close(&self.out);
        self.is_open = false;
        self.drawn = draw::Drawn::default();
        self.page(|page| {
            page.remove("menu", "bar");
            page.remove("app-window", "w");
        });
    }

    fn draw(&mut self) {
        if !self.is_open {
            return;
        }
        self.rows = self.all_rows();
        self.want_pictures();
        let mut page = Page::new(());
        // It is only away while someone looks at the rest.
        let mut drawn = std::mem::take(&mut self.drawn);
        drawn.update(self, &mut page);
        self.drawn = drawn;
        page.send(&self.out);
    }

    fn tell(&self, summary: &str, body: &str) {
        let note = [
            val("app", tr!("Contacts")),
            val("app-id", APP),
            val("summary", summary),
            val("body", in_words(body)),
            flag("transient"),
        ];
        self.page(|page| page.put("notification", "note", &note));
    }

    // -- What there is ----------------------------------------------------------

    fn all_rows(&self) -> Vec<Row> {
        if self.place == Place::Duplicates && self.text.is_empty() {
            let mut rows = Vec::new();
            for (i, set) in self.sets.iter().enumerate() {
                let at = |id: &String| self.people.iter().position(|p| p.id == *id);
                let own: Vec<_> = set.iter().filter_map(at).collect();
                if own.len() > 1 {
                    rows.push(Row::Same(i, own.len()));
                    rows.extend(own.into_iter().map(Row::Person));
                }
            }
            return rows;
        }
        let is_here = |p: &Person| match &self.place {
            Place::Book(book) if self.text.is_empty() => p.book == *book,
            _ => self.some.as_ref().is_none_or(|some| some.contains(&p.id)),
        };
        card::rows(&self.people, self.text.is_empty(), is_here)
    }

    fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    fn person_at(&self, row: usize) -> Option<&Person> {
        match self.rows.get(row)? {
            Row::Person(at) => self.people.get(*at),
            _ => None,
        }
    }

    /// The rows of those who are chosen
    fn at(&self) -> Vec<usize> {
        let is_chosen = |p: &Person| self.chosen.contains(&p.id);
        let rows = 0..self.rows.len();
        rows.filter(|row| self.person_at(*row).is_some_and(is_chosen))
            .collect()
    }

    fn is_locked(&self, book: &str) -> bool {
        let book = self.books.iter().find(|b| b.id == book);
        book.is_some_and(|b| b.is_read_only)
    }

    /// Whether those who are chosen can be changed
    fn can_change(&self) -> bool {
        let mut people = self.chosen.iter().filter_map(|id| self.person(id));
        !self.chosen.is_empty() && people.all(|p| !self.is_locked(&p.book))
    }

    fn all_groups(&self) -> Vec<String> {
        let new = self.new_groups.iter().filter(|g| !self.groups.contains(g));
        let mut all: Vec<_> = self.groups.iter().chain(new).cloned().collect();
        all.sort_by(|a, b| byo_kit::find::compare_names(a, b));
        all
    }

    fn sides(&self) -> Vec<Side> {
        let mut all = vec![Side::Place(Place::All)];
        let groups = self.all_groups();
        if !groups.is_empty() {
            all.push(Side::Heading(tr!("Groups")));
        }
        all.extend(groups.into_iter().map(Place::Group).map(Side::Place));
        // With only one, it would be the same as everyone.
        if self.books.len() > 1 {
            all.push(Side::Heading(tr!("Address books")));
            let books = self.books.iter().map(|b| Place::Book(b.id.clone()));
            all.extend(books.map(Side::Place));
        }
        if self.sets.iter().any(|s| s.len() > 1) || self.place == Place::Duplicates {
            all.push(Side::Heading(tr!("Cleanup")));
            all.push(Side::Place(Place::Duplicates));
        }
        all
    }

    fn is_narrow(&self) -> bool {
        self.width > 0.0 && self.width < draw::NARROW
    }

    /// There isn't space for the groups next to the rest.
    fn is_stepping(&self) -> bool {
        self.width > 0.0 && self.width < draw::WIDE
    }

    // -- The service ------------------------------------------------------------

    fn ask_who(&mut self, who: &str, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        self.next += 1;
        self.asked.insert(self.next, asked);
        let seq = self.next;
        self.out.batch(|em| em.request(kind, seq, who, props));
        seq
    }

    fn ask(&mut self, kind: &str, props: &[Prop], asked: Asked) -> u64 {
        match self.service.clone() {
            Some((service, _)) => self.ask_who(&service, kind, props, asked),
            None => 0,
        }
    }

    fn load(&mut self) {
        let sort = [val("sort", &*self.sort)];
        self.latest.0 = self.ask("contacts", &sort, Asked::Everyone);
        self.ask("duplicates", &[], Asked::Duplicates);
        self.load_some();
        self.load_card();
    }

    /// Ask who of them is to be shown.
    fn load_some(&mut self) {
        let mut props = Vec::new();
        if !self.text.is_empty() {
            props.push(val("text", &*self.text));
        } else if let Place::Group(group) = &self.place {
            props.push(val("group", &**group));
        }
        match props.is_empty() {
            true => {
                self.latest.1 = 0;
                self.some = None;
            }
            false => self.latest.1 = self.ask("contacts", &props, Asked::Some),
        }
    }

    fn load_card(&mut self) {
        if let [id] = &self.chosen[..] {
            let id = id.clone();
            self.ask("contact", &[val("id", &*id)], Asked::Card(id));
        }
    }

    /// Ask for the pictures of those who can be seen, and forget others if there are too many.
    fn want_pictures(&mut self) {
        let rows = self.range.0..self.range.1.min(self.rows.len());
        let shown = rows.filter_map(|row| self.person_at(row));
        let shown = shown.filter(|p| p.has_photo);
        let mut wanted: Vec<_> = shown.map(|p| (p.id.clone(), SMALL)).collect();
        if let Some(card) = self.card.as_ref().filter(|c| c.has_photo) {
            wanted.push((card.id.clone(), LARGE));
        }
        for key in &wanted {
            if self.wanted.get(key) == Some(&self.version) {
                continue;
            }
            let props = [val("id", &*key.0), val("size", key.1.to_string())];
            if self.ask("photo", &props, Asked::Photo(key.0.clone(), key.1)) > 0 {
                self.wanted.insert(key.clone(), self.version);
            }
        }
        if self.pictures.len() > PICTURES {
            let old = self.pictures.keys().filter(|key| !wanted.contains(key));
            for key in old.cloned().collect::<Vec<_>>() {
                self.forget_picture(&key);
            }
        }
    }

    fn forget_picture(&mut self, key: &(String, u32)) {
        self.wanted.remove(key);
        if let Some(old) = self.pictures.remove(key) {
            self.out.lock().forget(old.image);
        }
    }

    fn take_picture(&mut self, key: (String, u32), props: &[Prop]) {
        let data = get(props, "data").unwrap_or_default();
        if self.pictures.get(&key).is_some_and(|old| old.data == data) {
            return;
        }
        let picture = BASE64_STANDARD.decode(data).ok();
        let picture = picture.and_then(|d| byo_kit::icons::decode(&d, key.1));
        let old = match picture {
            Some(picture) => {
                let new = Picture {
                    image: self.out.lock().upload(&picture),
                    data: data.to_owned(),
                };
                self.pictures.insert(key, new)
            }
            None => self.pictures.remove(&key),
        };
        self.draw();
        // Only now, as it was shown until then
        if let Some(old) = old {
            self.out.lock().forget(old.image);
        }
    }

    fn picture(&self, id: &str, size: u32) -> Option<&Image> {
        let key = (id.to_owned(), size);
        self.pictures.get(&key).map(|p| &p.image)
    }

    /// Look at what the service says about address books.
    fn learn(&mut self) {
        let opener = self.tree.objects_of_type("opener").pop();
        self.opener = opener.map(|o| o.id.clone());
        let people = self.tree.objects_of_type(linked::PERSON).into_iter();
        let people = people.filter(|p| text(p, "state") == "accepted");
        let people = people.map(|p| (text(p, "contact").to_owned(), local(&p.id).to_owned()));
        self.linked = people.filter(|(contact, _)| !contact.is_empty()).collect();
        let service = self.tree.objects_of_type("contacts").pop();
        let service = service.map(|s| (s.id.clone(), text(s, "version").to_owned()));
        let books = self.tree.objects_of_type("address-book").into_iter();
        let books = books.map(|b| Book {
            id: local(&b.id).to_owned(),
            label: text(b, "label").to_owned(),
            order: text(b, "order").parse().unwrap_or(0.0),
            is_read_only: is(b, "read-only"),
        });
        self.books = books.collect();
        self.books.sort_by(|a, b| a.order.total_cmp(&b.order));
        let books = self.books.iter().filter(|b| !b.is_read_only);
        let books = books.map(|b| (&*b.id, &*b.label));
        self.settings.offer("book", books, &self.out);
        if let Place::Book(id) = &self.place
            && !self.books.iter().any(|b| b.id == *id)
        {
            self.place = Place::All;
        }
        if service != self.service {
            self.service = service;
            self.version += 1;
            self.load();
            self.recover();
            if self.service.is_some() {
                let arrived = std::mem::take(&mut self.arrived);
                self.import(&arrived);
            }
        }
        self.draw();
    }

    fn answer(&mut self, seq: u64, asked: Asked, props: &[Prop]) {
        if let Some(error) = get(props, "error") {
            return self.failed(asked, error);
        }
        match asked {
            Asked::Everyone if seq == self.latest.0 => {
                self.people = Person::read_all(props);
                let groups = get(props, "groups").unwrap_or_default().lines();
                self.groups = groups.map(str::to_owned).collect();
                self.new_groups.retain(|g| !self.groups.contains(g));
                let ids: HashSet<_> = self.people.iter().map(|p| &p.id).collect();
                self.chosen.retain(|id| ids.contains(id));
                if self.chosen.is_empty() {
                    self.card = None;
                }
                if let Place::Group(group) = &self.place
                    && !self.all_groups().contains(group)
                {
                    self.place = Place::All;
                    self.load_some();
                }
            }
            Asked::Some if seq == self.latest.1 => {
                let ids = Person::read_all(props).into_iter().map(|p| p.id);
                self.some = Some(ids.collect());
            }
            Asked::Duplicates => {
                let sets = get(props, "sets").unwrap_or_default().lines();
                let read = |set: &str| set.split(' ').map(byo_kit::uri::decode).collect();
                self.sets = sets.map(read).collect();
            }
            Asked::Card(id) if self.chosen[..] == [id.as_str()] => {
                self.card = Some(Card::read(props));
            }
            Asked::Photo(id, size) => return self.take_picture((id, size), props),
            Asked::Saved(_, true) | Asked::Merged if self.form.is_none() => {
                let id = get(props, "id").unwrap_or_default().to_owned();
                self.choose(vec![id]);
                self.recover();
            }
            Asked::Saved(..) => self.recover(),
            Asked::Group(group, is_in) => self.set_group(&Card::read(props), &group, is_in),
            Asked::Export(id) => return self.exported(&id, get(props, "text")),
            Asked::Share(title, seat) => self.share_card(&title, get(props, "text"), &seat),
            Asked::Dropped(drag) => return self.take_dropped(&drag, props),
            _ => {}
        }
        self.draw();
    }

    fn failed(&mut self, asked: Asked, error: &str) {
        match asked {
            // The picture may be broken, or someone is gone by now.
            Asked::Photo(..) | Asked::Everyone | Asked::Some | Asked::Duplicates => {
                tracing::warn!("the contacts say: {error}");
            }
            Asked::Card(id) => {
                if self.chosen[..] == [id.as_str()] {
                    self.chosen.clear();
                    self.card = None;
                }
            }
            Asked::Open(url) => match card::map_website(&url) {
                Some(site) => self.open_url(&site),
                None => {
                    let error = match error {
                        "unhandled" => {
                            tr!(
                                "No app can open links, or Contacts isn’t allowed to open other apps."
                            )
                        }
                        error => error,
                    };
                    self.tell(tr!("This item couldn’t be opened"), error);
                }
            },
            Asked::Export(id) => return self.exported(&id, None),
            Asked::Dropped(drag) => {
                self.page(|page| page.message("dropped", &drag, &[]));
            }
            Asked::Saved(typed, _) => {
                self.tell(tr!("The contact couldn’t be saved"), error);
                // What was typed is still there, to try it again.
                self.unsaved.push_back(typed);
                self.recover();
            }
            Asked::Renamed(old, new) => {
                self.tell(tr!("The group couldn’t be renamed"), error);
                self.new_groups.retain(|g| *g != new);
                if self.place == Place::Group(new.clone()) {
                    self.place = Place::Group(old.clone());
                    self.load_some();
                }
                if self.renaming.is_none() {
                    self.refused = Some(new);
                    self.rename(old, "");
                }
            }
            _ => self.tell(tr!("The action couldn’t be completed"), error),
        }
        self.draw();
    }

    // -- Choosing ---------------------------------------------------------------

    /// It has no names of people, only their IDs, as addresses are kept, and others can see them.
    fn route(&self) -> String {
        let list = match &self.place {
            _ if self.step == Step::Groups => return routes::of(["groups"]),
            Place::All => vec!["all"],
            Place::Group(name) => vec!["groups", name],
            Place::Book(id) => vec!["books", id],
            Place::Duplicates => vec!["duplicates"],
        };
        let person = match &self.chosen[..] {
            [id] if self.step == Step::Card || !self.is_stepping() => Some(id.as_str()),
            _ => None,
        };
        routes::of(list.into_iter().chain(person))
    }

    /// Go to a route that anyone can have written. Returns whether there is such a place.
    fn go_to(&mut self, route: &str) -> bool {
        let Some(parts) = routes::parts(route) else {
            return false;
        };
        let parts: Vec<_> = parts.iter().map(String::as_str).collect();
        let has_group = |name: &str| {
            let mut all = self.groups.iter().chain(&self.new_groups);
            all.any(|g| g == name)
        };
        let has_book = |id: &str| self.books.iter().any(|b| b.id == id);
        let (place, person) = match parts.as_slice() {
            ["groups"] => {
                self.save(false);
                self.step = Step::Groups;
                self.draw();
                return true;
            }
            [] => (Place::All, None),
            ["all", person @ ..] if person.len() < 2 => (Place::All, person.first()),
            ["duplicates", person @ ..] if person.len() < 2 => (Place::Duplicates, person.first()),
            ["groups", name, person @ ..] if person.len() < 2 && has_group(name) => {
                (Place::Group((*name).to_owned()), person.first())
            }
            ["books", id, person @ ..] if person.len() < 2 && has_book(id) => {
                (Place::Book((*id).to_owned()), person.first())
            }
            _ => return false,
        };
        if person.is_some_and(|id| self.people.iter().all(|p| p.id != *id)) {
            return false;
        }
        self.go(place);
        if person.is_some() {
            self.step = Step::Card;
        }
        self.choose(person.map(|id| (*id).to_owned()).into_iter().collect());
        true
    }

    fn go(&mut self, place: Place) {
        self.step = Step::List;
        if self.place != place || !self.text.is_empty() {
            self.end_search();
            self.place = place;
            self.some = None;
            if matches!(self.place, Place::Group(_)) {
                // Until the answer is there
                self.some = Some(HashSet::new());
            }
            self.load_some();
        }
        self.draw();
    }

    fn end_search(&mut self) {
        if !self.text.is_empty() {
            self.text.clear();
            self.finder += 1;
        }
    }

    fn search(&mut self, text: &str) {
        text.trim().clone_into(&mut self.text);
        if self.is_narrow() {
            self.step = Step::List;
        }
        self.load_some();
        self.draw();
    }

    fn choose(&mut self, ids: Vec<String>) {
        // What is typed about someone is saved, as nobody has said that it shouldn't be.
        self.save(false);
        let is_same = self
            .card
            .as_ref()
            .is_some_and(|c| ids[..] == [c.id.as_str()]);
        if !is_same {
            self.card = None;
        }
        self.chosen = ids;
        self.load_card();
        self.draw();
    }

    /// Say again what is selected, as the lists have something else now.
    fn reselect(&self) {
        let here = Side::Place(self.place.clone());
        let side = self.sides().iter().position(|s| *s == here);
        let side = side.map_or(String::new(), |i| i.to_string());
        let rows = ranges::show(&self.at());
        self.page(|page| {
            page.message("select", "places", &[val("selected", side)]);
            page.message("select", "people", &[val("selected", rows)]);
        });
    }

    // -- Forms ------------------------------------------------------------------

    fn fill(&mut self, old: Option<Card>, mut card: Card, photo: Option<String>, seat: &str) {
        card.add_lines();
        self.next += 1;
        let has_rare =
            |(name, _, is_usual): &(&str, &str, bool)| !is_usual && !card.text(name).is_empty();
        self.form = Some(Form {
            old,
            has_more: card::NAMES.iter().any(has_rare),
            first: card.clone(),
            card,
            photo,
            naming: None,
            number: self.next,
        });
        self.step = Step::Card;
        self.draw();
        let field = format!("in{}-given", self.next);
        self.page(|page| page.focus(&field, seat));
    }

    fn edit(&mut self, seat: &str) -> bool {
        let Some(card) = self.card.clone().filter(|c| !self.is_locked(&c.book)) else {
            return false;
        };
        if self.form.is_none() {
            self.fill(Some(card.clone()), card, None, seat);
        }
        true
    }

    fn add(&mut self, seat: &str) {
        self.choose(Vec::new());
        let mut card = Card::read(&[]);
        match &self.place {
            Place::Group(group) => card.groups.push(group.clone()),
            Place::Book(book) if !self.is_locked(book) => card.book.clone_from(book),
            _ => {
                let book = self.settings.get("book");
                if self.books.iter().any(|b| b.id == book && !b.is_read_only) {
                    book.clone_into(&mut card.book);
                }
            }
        }
        self.fill(None, card, None, seat);
    }

    /// Something in it is different. If this crashes, the next one gets it.
    fn typed(&mut self) {
        let Some(form) = &mut self.form else { return };
        form.card.add_lines();
        let props = form.keep();
        self.page(|page| page.put("state", "form", &props));
        self.draw();
    }

    /// Have a form again that `keep` was about, unless there is another one.
    fn recover(&mut self) {
        if self.form.is_some() || self.service.is_none() {
            return;
        }
        let Some(props) = self.unsaved.pop_front() else {
            return;
        };
        let card = Card::read(&props);
        let photo = get(&props, "new-photo").map(str::to_owned);
        let id = Some(card.id.clone()).filter(|id| !id.is_empty());
        self.chosen = id.into_iter().collect();
        self.load_card();
        // It is compared to nothing, so all of it is written, whatever is there by now.
        self.fill(None, card, photo, "");
        // It may crash again.
        self.page(|page| page.put("state", "form", &props));
    }

    /// Save what is in the form, and show the card again. Returns whether there was something.
    fn save(&mut self, shows_it: bool) -> bool {
        let Some(form) = self.form.take() else {
            return false;
        };
        let mut props = form.card.write(form.old.as_ref());
        if let Some(photo) = &form.photo {
            props.push(val("photo", &**photo));
        }
        let is_new = form.card.id.is_empty();
        // A form that nobody has written anything into isn't someone.
        if (is_new && form.card.is_empty()) || (!is_new && props.len() < 2) {
            self.page(|page| page.remove("state", "form"));
            return false;
        }
        if self.service.is_none() {
            // It is shown again once someone can save it.
            self.tell(tr!("The contact couldn’t be saved"), "unhandled");
            self.unsaved.push_back(form.keep());
            return true;
        }
        self.page(|page| page.remove("state", "form"));
        if is_new && !form.card.book.is_empty() {
            props.push(val("book", &*form.card.book));
        }
        let asked = Asked::Saved(form.keep(), shows_it);
        self.ask("put", &props, asked);
        true
    }

    fn finish(&mut self) {
        if self.service.is_none() {
            return self.tell(tr!("The contact couldn’t be saved"), "unhandled");
        }
        let is_saved = self.save(true);
        if !is_saved && self.chosen.is_empty() && self.is_narrow() {
            self.step = Step::List;
        }
        if !is_saved {
            self.recover();
        }
        self.draw();
    }

    /// Nobody wants to have what is in the form, but maybe in the next one.
    fn dismiss(&mut self) {
        self.cancel();
        self.recover();
    }

    fn cancel(&mut self) {
        if self.form.take().is_some() {
            self.page(|page| page.remove("state", "form"));
            if self.chosen.is_empty() && self.is_narrow() {
                self.step = Step::List;
            }
            self.draw();
        }
    }

    /// Something in a field of the form
    fn typed_in(&mut self, name: &str, kind: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_over = kind == "change";
        let Some(form) = self.form.as_mut().filter(|_| is_over || kind == "input") else {
            return false;
        };
        match (name.split_once('-'), kind) {
            (None, "input" | "change") if name == "notes" => value.clone_into(&mut form.card.notes),
            (None, "change") if name == "birthday" => match card::read_birthday(value) {
                Some(day) => form.card.birthday = day,
                None if value.trim().is_empty() => form.card.birthday.clear(),
                None => {
                    // It shows what is true again.
                    self.next += 1;
                    form.number = self.next;
                    form.first = form.card.clone();
                }
            },
            (None, "change") if name == "book" => value.clone_into(&mut form.card.book),
            (None, "input" | "change") if name != "birthday" && name != "book" => {
                form.card.set_text(name, value);
            }
            (Some((field @ ("value" | "label" | "name" | "part"), at)), _) => {
                let Some((kind, at)) = two(at).map(|(kind, i)| (kind, (kind, i))) else {
                    return false;
                };
                let entries = form.card.entries.get_mut(kind);
                let Some(entry) = entries.and_then(|e| e.get_mut(at.1)) else {
                    return false;
                };
                match field {
                    "value" => value.clone_into(&mut entry.value),
                    "part" => {
                        let part = name.rsplit('-').next().and_then(|p| p.parse().ok());
                        entry.value = card::set_part(&entry.value, part.unwrap_or(0), value);
                    }
                    "label" if value == draw::OWN => form.naming = Some(at),
                    "label" => value.clone_into(&mut entry.label),
                    _ if is_over => {
                        form.naming = None;
                        if !value.trim().is_empty() {
                            value.trim().clone_into(&mut entry.label);
                        }
                    }
                    _ => return true,
                }
            }
            _ => return false,
        }
        self.typed();
        true
    }

    // -- Changing them ----------------------------------------------------------

    fn set_group(&mut self, card: &Card, group: &str, is_in: bool) {
        let mut groups = card.groups.clone();
        groups.retain(|g| g != group);
        if is_in {
            groups.push(group.to_owned());
        }
        if groups != card.groups {
            let props = [val("id", &*card.id), val("groups", groups.join("\n"))];
            self.ask("put", &props, Asked::Other);
        }
    }

    /// Have them be in a group, or not. Which ones they are in already has to be known first.
    fn group(&mut self, ids: &[String], group: &str, is_in: bool) {
        for id in ids {
            let asked = Asked::Group(group.to_owned(), is_in);
            self.ask("contact", &[val("id", &**id)], asked);
        }
    }

    fn add_group(&mut self) {
        let all = self.all_groups();
        let names = (1..).map(|n| match n {
            1 => tr!("New Group").to_owned(),
            n => tr!("New Group {n}", n),
        });
        let mut names = names.filter(|name| !all.contains(name));
        let Some(name) = names.next() else { return };
        self.new_groups.push(name.clone());
        self.refused = None;
        self.rename(name, "");
    }

    fn rename(&mut self, group: String, seat: &str) {
        self.renaming = Some(group);
        if self.is_stepping() {
            self.step = Step::Groups;
        }
        self.draw();
        self.page(|page| {
            page.focus("place-name", seat);
            page.message("select", "place-name", &[val("by", "all")]);
        });
    }

    fn renamed(&mut self, name: &str) {
        let Some(old) = self.renaming.take() else {
            return;
        };
        self.refused = None;
        let name = name.trim();
        if !name.is_empty() && name != old {
            if self.place == Place::Group(old.clone()) {
                self.place = Place::Group(name.to_owned());
            }
            self.new_groups.retain(|g| *g != old);
            // It is kept as a new one until the service knows it.
            self.new_groups.push(name.to_owned());
            if self.groups.contains(&old) {
                let props = [val("group", &*old), val("to", name)];
                let asked = Asked::Renamed(old, name.to_owned());
                self.ask("rename-group", &props, asked);
            }
        }
        self.draw();
    }

    fn remove_group(&mut self) -> bool {
        let Place::Group(group) = self.place.clone() else {
            return false;
        };
        self.new_groups.retain(|g| *g != group);
        if self.groups.contains(&group) {
            self.ask("rename-group", &[val("group", group)], Asked::Other);
        }
        self.go(Place::All);
        true
    }

    fn remove(&mut self) -> bool {
        if !self.can_change() {
            return false;
        }
        self.cancel();
        let ids = [val("ids", self.chosen.join("\n"))];
        // The next one, so that one can go on with the keyboard
        let last = self.at().last().copied().unwrap_or(0);
        let mut next = (last + 1..self.rows.len()).chain((0..last).rev());
        let next = next.find_map(|row| {
            let id = &self.person_at(row)?.id;
            (!self.chosen.contains(id)).then(|| id.clone())
        });
        self.ask("remove", &ids, Asked::Other);
        self.choose(next.into_iter().collect());
        if self.is_narrow() {
            self.step = Step::List;
            self.draw();
        }
        true
    }

    fn merge(&mut self, ids: &[String]) -> bool {
        if ids.len() < 2 {
            return false;
        }
        self.save(false);
        self.ask("merge", &[val("ids", ids.join("\n"))], Asked::Merged);
        true
    }

    fn merge_all(&mut self) {
        for set in self.sets.clone() {
            if set.len() > 1 {
                self.ask("merge", &[val("ids", set.join("\n"))], Asked::Other);
            }
        }
    }

    // -- Reaching them ----------------------------------------------------------

    fn open_url(&mut self, url: &str) {
        let Some(opener) = self.opener.clone() else {
            return self.tell(
                tr!("This item couldn’t be opened"),
                tr!("The service that opens files and links isn’t running."),
            );
        };
        let asked = Asked::Open(url.to_owned());
        self.ask_who(&opener, "open", &[val("url", url)], asked);
    }

    fn reach(&mut self, kind: usize, at: usize) -> bool {
        let entry = self
            .card
            .as_ref()
            .and_then(|c| c.entries.get(kind)?.get(at));
        let url = entry.and_then(|e| card::url_of(KINDS[kind].0, &e.value));
        let Some(url) = url else { return false };
        self.open_url(&url);
        true
    }

    /// The person that the contact shown stands for, if this computer is connected with them
    fn linked(&self) -> Option<&str> {
        let card = self.card.as_ref()?;
        self.linked.get(&card.id).map(String::as_str)
    }

    /// Write to all of those who are chosen, or in the list.
    fn write_to(&mut self) -> bool {
        let addresses: Vec<_> = match (&self.card, self.chosen.len()) {
            (Some(card), 1) => {
                let first = card.entries[1].first();
                first.map(|e| e.value.clone()).into_iter().collect()
            }
            (_, 0) => {
                let rows = (0..self.rows.len()).filter_map(|row| self.person_at(row));
                rows.map(|p| p.email.clone()).collect()
            }
            _ => {
                let chosen = self.chosen.iter().filter_map(|id| self.person(id));
                chosen.map(|p| p.email.clone()).collect()
            }
        };
        let urls = addresses.iter().filter_map(|a| card::url_of("emails", a));
        let all: Vec<_> = urls.map(|u| u["mailto:".len()..].to_owned()).collect();
        if all.is_empty() {
            return false;
        }
        self.open_url(&format!("mailto:{}", all.join(",")));
        true
    }

    // -- Copying and dragging ---------------------------------------------------

    fn copy_text(&mut self, text: String, seat: &str) {
        self.next += 1;
        let id = format!("copy{}", self.next);
        self.set_copied(
            Given {
                id,
                text: Some(text),
                kind: TEXT,
                waiting: Vec::new(),
                people: Vec::new(),
            },
            seat,
        );
    }

    fn copy_cards(&mut self, seat: &str) -> bool {
        if self.chosen.is_empty() {
            return false;
        }
        self.next += 1;
        let id = format!("copy{}", self.next);
        let ids = [val("ids", self.chosen.join("\n"))];
        self.ask("export", &ids, Asked::Export(id.clone()));
        self.set_copied(
            Given {
                id,
                text: None,
                kind: VCARD,
                waiting: Vec::new(),
                people: Vec::new(),
            },
            seat,
        );
        true
    }

    /// Ask for the cards of those that are chosen, to share them.
    fn share(&mut self, seat: &str) {
        let title = match &self.chosen[..] {
            [] => return,
            [id] => self.person(id).map_or("", Person::title).to_owned(),
            all => trn!("{count} contact", "{count} contacts", all.len()),
        };
        let ids = [val("ids", self.chosen.join("\n"))];
        self.ask("export", &ids, Asked::Share(title, seat.to_owned()));
    }

    fn share_card(&self, title: &str, card: Option<&str>, seat: &str) {
        let Some(card) = card.filter(|_| self.is_open) else {
            return;
        };
        let mut props = vec![
            val("parent", "w"),
            val("title", title),
            val("name", format!("{}.vcf", title.replace('/', "-"))),
            val("type", VCARD),
            val("text", card),
        ];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| page.put("share", "share", &props));
    }

    fn set_copied(&mut self, new: Given, seat: &str) {
        let mut props = vec![val("types", new.kind)];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| {
            page.put("clipboard", &new.id, &props);
            if let Some(old) = &self.copied {
                page.remove("clipboard", &old.id);
            }
        });
        self.copied = Some(new);
    }

    fn start_drag(&mut self, row: usize, seat: &str) {
        let Some(id) = self.person_at(row).map(|p| p.id.clone()) else {
            return;
        };
        // All that are chosen come along if it is one of them.
        let ids = match self.chosen.contains(&id) {
            true => self.chosen.clone(),
            false => vec![id],
        };
        self.next += 1;
        let drag = format!("drag{}", self.next);
        let title = match &ids[..] {
            [id] => self.person(id).map_or("", Person::title).to_owned(),
            all => trn!("{count} contact", "{count} contacts", all.len()),
        };
        self.page(|page| draw::dragged(&drag, &title, seat, page));
        let props = [val("ids", ids.join("\n"))];
        self.ask("export", &props, Asked::Export(drag.clone()));
        let given = Given {
            id: drag.clone(),
            text: None,
            kind: VCARD,
            waiting: Vec::new(),
            people: ids,
        };
        self.drags.add(drag, given);
    }

    fn end_drag(&mut self, id: &str) {
        if let Some((id, drag)) = self.drags.remove(id, &self.client) {
            self.page(|page| page.remove("drag", &id));
            self.refuse(drag.waiting);
        }
    }

    fn refuse(&self, waiting: Vec<u64>) {
        let error = [val("error", "failed")];
        for seq in waiting {
            self.out.batch(|em| em.response("paste", seq, &error));
        }
    }

    /// The vCard for something that others may be waiting for
    fn exported(&mut self, id: &str, text: Option<&str>) {
        let given = self.drags.iter_mut().map(|(_, g)| g);
        let mut given = given.chain(&mut self.copied);
        let Some(given) = given.find(|g| g.id == id) else {
            return;
        };
        given.text = Some(text.unwrap_or_default().to_owned());
        let waiting = std::mem::take(&mut given.waiting);
        match text {
            Some(text) => {
                let answer = [val("type", VCARD), val("text", text)];
                for seq in waiting {
                    self.out.batch(|em| em.response("paste", seq, &answer));
                }
            }
            None => self.refuse(waiting),
        }
    }

    /// Someone wants what is copied or dragged. Returns nothing if they have to wait.
    fn give(&mut self, seq: u64, target: &str, props: &[Prop]) -> Option<Vec<Prop>> {
        let id = local(target);
        let given = self.drags.iter_mut().map(|(_, g)| g);
        let mut given = given.chain(&mut self.copied);
        let Some(given) = given.find(|g| g.id == id) else {
            return Some(vec![val("error", "failed")]);
        };
        let wanted = get(props, "type").unwrap_or("*/*");
        if byo::mime::choose(&[given.kind], wanted).is_none() {
            return Some(vec![val("error", "no-such-type")]);
        }
        match &given.text {
            Some(text) => Some(vec![val("type", given.kind), val("text", &**text)]),
            None => {
                given.waiting.push(seq);
                None
            }
        }
    }

    fn is_own_drag(&self, props: &[Prop]) -> bool {
        let drag = get(props, "drag").unwrap_or_default();
        self.drags.get(drag, &self.client).is_some()
    }

    /// Where something would be dropped: one of the groups, or the list. Returns whether it can be.
    fn dragged_over(&mut self, id: &str, props: &[Prop]) -> bool {
        let is_own = self.is_own_drag(props);
        let types = get(props, "types").unwrap_or_default();
        let has_files = types.split(',').any(|t| t.trim() == FILES);
        let side = index_of(id, "place-");
        let place = side.and_then(|at| self.sides().into_iter().nth(at));
        let is_right = match place {
            Some(Side::Place(Place::Group(_))) => is_own,
            Some(Side::Place(Place::Book(book))) => is_own && !self.is_locked(&book),
            _ => !is_own && has_files && side.is_none(),
        };
        self.action = is_right.then_some(if is_own { "move" } else { "copy" });
        let over = side.filter(|_| is_right);
        if self.over != over {
            self.over = over;
            self.draw();
        }
        is_right
    }

    fn drop(&mut self, id: &str, props: &[Prop]) {
        let is_right = self.dragged_over(id, props);
        self.action = None;
        self.over = None;
        if !is_right {
            return self.draw();
        }
        if self.is_own_drag(props) {
            let drag = get(props, "drag").unwrap_or_default();
            let own = self.drags.get(drag, &self.client);
            let ids = own.map(|d| d.people.clone()).unwrap_or_default();
            self.end_drag(drag);
            let at = index_of(id, "place-");
            match at.and_then(|at| self.sides().into_iter().nth(at)) {
                Some(Side::Place(Place::Group(group))) => self.group(&ids, &group, true),
                Some(Side::Place(Place::Book(book))) => {
                    for id in ids {
                        let props = [val("id", id), val("book", &*book)];
                        self.ask("put", &props, Asked::Other);
                    }
                }
                _ => {}
            }
        } else if let Some(drag) = get(props, "drag") {
            let asked = Asked::Dropped(drag.to_owned());
            self.ask_who(drag, "paste", &[val("type", FILES)], asked);
        }
        self.draw();
    }

    /// The files that someone has dropped here
    fn take_dropped(&mut self, drag: &str, props: &[Prop]) {
        let list = match (get(props, "text"), get(props, "path")) {
            (Some(text), _) => text.to_owned(),
            (_, Some(path)) => match byo::memory::read(path, LONGEST) {
                Ok(data) => String::from_utf8_lossy(&data).into_owned(),
                Err(e) => {
                    tracing::warn!("can't read what was dropped: {e}");
                    String::new()
                }
            },
            _ => String::new(),
        };
        let paths = byo_kit::uri::to_paths(&list);
        let done = (!paths.is_empty()).then(|| val("action", "copy"));
        self.page(|page| page.message("dropped", drag, done.as_slice()));
        self.import(&paths);
    }

    fn import(&mut self, paths: &[PathBuf]) {
        if self.service.is_none() {
            // It may only just have started, as we have.
            return self.arrived.extend_from_slice(paths);
        }
        let book = match &self.place {
            Place::Book(book) => Some(val("book", &**book)),
            _ => None,
        };
        for path in paths {
            let mut props = vec![val("path", path.to_string_lossy())];
            props.extend(book.clone());
            self.ask("import", &props, Asked::Other);
        }
    }

    // -- What people do ---------------------------------------------------------

    /// Something from a menu, the toolbar or a key. Returns whether there was something to do.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        // Buttons for several people have the same names as those in the toolbar.
        let name = name.strip_prefix("several-").unwrap_or(name);
        if !draw::can(self, name) {
            return false;
        }
        match name.split_once('-') {
            Some(("sort", sort)) => {
                let sort = if sort == "given" { "given" } else { "family" };
                self.settings.set("sort", sort, &self.out);
                self.set("sort");
                return true;
            }
            Some(("in", at)) => {
                let groups = self.all_groups();
                let group = at.parse().ok().and_then(|at: usize| groups.get(at));
                let Some(group) = group else { return false };
                let is_in = self.card.as_ref().is_some_and(|c| c.groups.contains(group));
                let ids = self.chosen.clone();
                self.group(&ids, group, !is_in);
                return true;
            }
            Some(("same", set)) => {
                let set = set.parse().ok().and_then(|at: usize| self.sets.get(at));
                let set = set.cloned().unwrap_or_default();
                return self.merge(&set);
            }
            Some(("reach", at)) => {
                return two(at).is_some_and(|(kind, at)| self.reach(kind, at));
            }
            Some(("remove", "photo")) => {
                if let Some(form) = &mut self.form {
                    form.photo = Some(String::new());
                    form.card.has_photo = false;
                }
                self.typed();
                return true;
            }
            _ => {}
        }
        match name {
            "new" => self.add(seat),
            "newgroup" => self.add_group(),
            "import" | "photo" => {
                let filters = match name {
                    "import" => format!("{}:*.vcf *.vcard;{}:*", tr!("Contacts"), tr!("All")),
                    _ => format!(
                        "{}:*.png *.jpg *.jpeg *.webp *.gif;{}:*",
                        tr!("Images"),
                        tr!("All")
                    ),
                };
                let mut props = vec![
                    val("mode", "open"),
                    val("parent", "w"),
                    val("filters", filters),
                ];
                props.extend((name == "import").then(|| flag("multiple")));
                self.page(|page| page.put("file-dialog", name, &props));
            }
            "export" | "exportall" => {
                self.exports_all = name == "exportall";
                let one = self.card.as_ref().filter(|_| !self.exports_all);
                let name = one.map_or(tr!("Contacts").to_owned(), |c| c.title().replace('/', "-"));
                let props = [
                    val("mode", "save"),
                    val("parent", "w"),
                    val("filters", format!("{}:*.vcf", tr!("Contacts"))),
                    val("name", format!("{name}.vcf")),
                ];
                self.page(|page| page.put("file-dialog", "export", &props));
            }
            "share" => self.share(seat),
            "settings" => self.settings.show(seat, &self.out),
            "close" => self.close(),
            "undo" | "redo" => {
                self.ask(name, &[], Asked::Other);
            }
            "copy" => return self.copy_cards(seat),
            "edit" => return self.edit(seat),
            "done" => self.finish(),
            "cancel" => self.dismiss(),
            "more" => {
                if let Some(form) = &mut self.form {
                    form.has_more = true;
                }
                self.draw();
            }
            "delete" => return self.remove(),
            "merge" => {
                let ids = self.chosen.clone();
                return self.merge(&ids);
            }
            "mergeall" => self.merge_all(),
            "duplicates" => self.go(Place::Duplicates),
            "write" => return self.write_to(),
            "message" | "linked" => {
                let Some(person) = self.linked() else {
                    return false;
                };
                let url = match name {
                    "message" => format!("byo-chat:p-{person}"),
                    _ => {
                        let id = byo_kit::uri::encode_part(&format!("person:{person}"));
                        format!("byo-settings:people?id={id}")
                    }
                };
                self.open_url(&url);
            }
            "copyvalue" | "openvalue" => {
                let Some((kind, at)) = self.menu else {
                    return false;
                };
                if name == "openvalue" {
                    return self.reach(kind, at);
                }
                let entry = self
                    .card
                    .as_ref()
                    .and_then(|c| c.entries.get(kind)?.get(at));
                let Some(value) = entry.map(|e| e.value.clone()) else {
                    return false;
                };
                let text = match KINDS[kind].0 {
                    "addresses" => card::show_address(&value).join("\n"),
                    _ => value,
                };
                self.copy_text(text, seat);
            }
            "renamegroup" => {
                let Place::Group(group) = self.place.clone() else {
                    return false;
                };
                self.refused = None;
                self.rename(group, seat);
            }
            "deletegroup" => return self.remove_group(),
            "groups" => {
                self.step = Step::Groups;
                self.draw();
            }
            "find" => {
                if self.is_narrow() && self.step != Step::List {
                    // It is above the list there.
                    self.save(false);
                    self.step = Step::List;
                    self.draw();
                }
                let field = format!("find-{}", self.finder);
                self.page(|page| page.focus(&field, seat));
            }
            "toolbar" => {
                self.page(|page| page.message("customize", "bar-top", &[val("seat", seat)]));
            }
            "full" => {
                let is_full = self.is_full;
                self.page(|page| page.toggle_full("w", is_full));
            }
            _ => return false,
        }
        true
    }

    /// Something is set to another value.
    fn set(&mut self, key: &str) {
        // The others only matter once they are needed.
        if key != "sort" {
            return;
        }
        let sort = match self.settings.get(key) {
            "given" => "given",
            _ => "family",
        };
        if self.sort != sort {
            sort.clone_into(&mut self.sort);
            self.load();
        }
        self.draw();
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0).max(0.0) as usize;
        let paths = || {
            let paths = get(props, "paths").unwrap_or_default().lines();
            paths.map(PathBuf::from).collect::<Vec<_>>()
        };
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return true,
            Heard::Changed { key, .. } => {
                self.set(key);
                return true;
            }
        }
        match (id, kind) {
            ("main", "activate") => self.show(),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.show();
                return self.act("settings", seat);
            }
            ("main", "open" | "share") => {
                self.show();
                self.import(&paths());
                if let Some(id) = get(props, "url").and_then(id_of) {
                    self.reveal(id);
                }
            }
            ("main", "quit") => self.close(),
            ("share", "done" | "close") => self.page(|page| page.remove("share", "share")),
            ("note", "close") => self.page(|page| page.remove("notification", "note")),
            ("w", "close") => self.close(),
            ("w", "configure") => {
                byo_kit::device::configured("w", props);
                self.is_full = get(props, "mode") == Some("fullscreen");
                self.page(|page| page.resize("w", props));
            }
            ("w", "activate") => {
                if self.form.is_none() {
                    self.page(|page| page.focus("people", seat));
                }
            }
            ("body", "keydown") => return self.key(props, seat),
            ("split", "back") => return self.act("groups", seat),
            ("body", "resize") => {
                let was_narrow = self.is_narrow();
                self.width = number(props, "width").unwrap_or(0.0);
                if was_narrow != self.is_narrow() && !self.text.is_empty() {
                    // There is another field for it now, which is empty.
                    self.end_search();
                    self.load_some();
                }
                self.draw();
            }
            ("nav", "navigate") => {
                return self.go_to(get(props, "route").unwrap_or_default());
            }
            ("nav", "back") => {
                self.save(false);
                self.step = Step::List;
                self.draw();
            }
            ("places", "range") => {
                self.side_range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("people", "range") => {
                self.range = (at("first"), at("last") + 1);
                self.draw();
            }
            ("places", "select") => {
                let side = get(props, "selected").and_then(|s| s.parse().ok());
                match side.and_then(|at| self.sides().into_iter().nth(at)) {
                    Some(Side::Place(place)) => self.go(place),
                    _ => self.reselect(),
                }
            }
            ("people", "select") => {
                let rows = get(props, "selected").unwrap_or_default();
                let rows = ranges::read(rows, self.rows.len());
                let has_headings = rows.iter().any(|row| self.person_at(*row).is_none());
                let ids = rows.iter().filter_map(|row| self.person_at(*row));
                let ids: Vec<_> = ids.map(|p| p.id.clone()).collect();
                // A press on a heading alone changes nothing.
                if !ids.is_empty() || !has_headings {
                    if ids.len() == 1 && self.is_narrow() {
                        self.step = Step::Card;
                    }
                    self.choose(ids);
                }
                if has_headings {
                    self.reselect();
                }
            }
            ("places", "open") => self.page(|page| page.focus("people", seat)),
            ("people", "open") => return self.edit(seat),
            ("people", "dragstart") => self.start_drag(at("index"), seat),
            ("place-name", "change") => self.renamed(value),
            ("popup", "close") => self.page(|page| page.remove("popup", "popup")),
            ("import" | "photo" | "export", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", id));
                let paths = paths();
                match (id, paths.first()) {
                    (_, None) => {}
                    ("import", _) => self.import(&paths),
                    ("photo", Some(path)) => {
                        if let Some(form) = &mut self.form {
                            form.photo = Some(path.to_string_lossy().into_owned());
                        }
                        self.typed();
                    }
                    (_, Some(path)) => {
                        let mut props = vec![val("path", path.to_string_lossy())];
                        if !self.exports_all {
                            props.push(val("ids", self.chosen.join("\n")));
                        }
                        self.ask("export", &props, Asked::Other);
                    }
                }
            }
            (_, "dragend") if self.drags.get(id, &self.client).is_some() => {
                // Whoever has taken it says so later.
                if get(props, "action").is_none_or(str::is_empty) {
                    self.end_drag(id);
                }
            }
            (_, "dragover") => return self.dragged_over(id, props),
            (_, "dragleave") => {
                self.over = None;
                self.draw();
            }
            (_, "drop") => self.drop(id, props),
            (_, "pointerdown") => return self.menu_for(id, props),
            _ if id.starts_with("find-") && kind == "input" => self.search(value),
            _ => match (id.split_once('-'), kind) {
                (Some(("do" | "menu" | "pop", name)), "press" | "activate") => {
                    return self.act(name, seat);
                }
                (Some((form, name)), _) => {
                    let number = self.form.as_ref().map(|f| format!("in{}", f.number));
                    return number.as_deref() == Some(form) && self.typed_in(name, kind, props);
                }
                _ => return false,
            },
        }
        true
    }

    fn reveal(&mut self, id: String) {
        self.go(Place::All);
        self.step = Step::Card;
        self.choose(vec![id]);
    }

    /// The menu of the right button
    fn menu_for(&mut self, id: &str, props: &[Prop]) -> bool {
        if get(props, "button") != Some("2") {
            return false;
        }
        let mut page = Page::new(());
        if let Some(at) = index_of(id, "place-") {
            let Some(Side::Place(place @ Place::Group(_))) = self.sides().into_iter().nth(at)
            else {
                return false;
            };
            // The menu is about the one that is shown.
            let step = self.step;
            self.go(place);
            self.step = step;
            self.draw();
            draw::popup(self, &draw::FOR_GROUP, props, &mut page);
        } else if let Some(row) = index_of(id, "row-") {
            let Some(id) = self.person_at(row).map(|p| p.id.clone()) else {
                return false;
            };
            if !self.chosen.contains(&id) {
                self.choose(vec![id]);
            }
            draw::popup(self, &draw::FOR_PERSON, props, &mut page);
        } else if let Some(at) = id.strip_prefix("entry-").and_then(two) {
            self.menu = Some(at);
            draw::popup(self, &draw::FOR_ENTRY, props, &mut page);
        } else {
            return false;
        }
        page.send(&self.out);
        true
    }

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let target = get(props, "target").unwrap_or_default();
        let target = local(target);
        let is_finding = target.starts_with("find-");
        let is_in_field = is_finding || index_of(target, "in").is_some() || target == "place-name";
        let key = get(props, "key").unwrap_or_default();
        if self.renaming.is_some() && matches!(key, "Escape" | "Enter") {
            // Its field only says so if it is another name than at first.
            if key == "Enter"
                && let Some(name) = self.refused.take()
            {
                self.renamed(&name);
                return true;
            }
            (self.renaming, self.refused) = (None, None);
            self.draw();
            return true;
        }
        if let Some(name) = byo_kit::menus::pressed(&draw::MENUS, props) {
            // In a field, these are about its text.
            let is_about_text = matches!(name, "delete" | "undo" | "redo" | "copy");
            return !(is_in_field && is_about_text) && self.act(name, seat);
        }
        match key {
            "Delete" | "Backspace" if !is_in_field => return self.act("delete", seat),
            "Enter" | "ArrowDown" if is_finding => self.page(|page| page.focus("people", seat)),
            "Escape" if is_finding => {
                self.end_search();
                self.load_some();
                self.draw();
                self.page(|page| page.focus("people", seat));
            }
            "Escape" if self.form.is_some() => self.dismiss(),
            "Escape" if self.is_narrow() && self.step == Step::Card => {
                self.step = Step::List;
                self.draw();
            }
            _ => return false,
        }
        true
    }

    /// Returns whether to go on.
    fn command(&mut self, command: Command) -> bool {
        match command {
            // From before a crash
            Command::Upsert { kind, id, props } if kind == "state" => {
                self.page(|page| page.remove("state", &id));
                if id == "form" {
                    self.unsaved.push_back(props);
                    self.recover();
                }
            }
            Command::Response { seq, props, .. } => {
                if let Some(asked) = self.asked.remove(&seq) {
                    self.answer(seq, asked, &props);
                }
            }
            Command::Request {
                kind,
                seq,
                targets,
                props,
            } => {
                let target = targets.first().map_or("", |t| t.as_ref());
                let answer = match kind.as_str() {
                    "paste" => self.give(seq, target, &props),
                    _ => Some(vec![val("error", "unhandled")]),
                };
                if let Some(answer) = answer {
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &answer));
                }
            }
            Command::Message { kind, target, .. } if kind.as_str() == "dropped" => {
                self.end_drag(&target);
            }
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let handled = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", handled.to_string())];
                answer.extend(self.action.take().map(|a| val("action", a)));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                return self.is_open;
            }
            _ => {}
        }
        true
    }

    /// Returns whether to go on.
    fn commands(&mut self, commands: Vec<Command>) -> bool {
        if byo_kit::formats::is_new(&commands) && self.is_open {
            self.page(draw::translate);
            self.draw();
        }
        let is_ours = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => OBSERVED.contains(&&**kind),
            _ => false,
        };
        if commands.iter().any(is_ours) {
            let objects =
                |c: &Command| is_ours(c) || matches!(c, Command::Push { .. } | Command::Pop);
            let objects: Vec<_> = commands.iter().filter(|c| objects(c)).cloned().collect();
            self.tree.apply(&objects, str::to_owned, |_, _| ());
            self.learn();
        }
        commands.into_iter().all(|c| self.command(c))
    }
}

/// `byo-contacts:<id>`
fn id_of(url: &str) -> Option<String> {
    let id = url.strip_prefix("byo-contacts:")?;
    (!id.is_empty()).then(|| byo_kit::uri::decode(id))
}

fn main() {
    tracing_subscriber::fmt().with_writer(io::stderr).init();
    let (sender, inputs) = mpsc::channel();
    let client = std::env::var("BYO_CLIENT").unwrap_or_else(|_| "address-book".into());
    let today = Zoned::now().date();
    let mut contacts = Contacts::new(SharedOut::new(io::stdout()), client, today);
    std::thread::spawn(move || byo_kit::input::read(|commands| drop(sender.send(commands))));
    let mut wanted = None;
    let mut files = Vec::new();
    let mut wants_settings = false;
    for arg in std::env::args().skip(1) {
        match id_of(&arg) {
            Some(id) => wanted = Some(id),
            None if arg == "--settings" => wants_settings = true,
            None => files.extend(std::path::absolute(arg)),
        }
    }
    contacts.show();
    if wants_settings {
        contacts.act("settings", "");
    }
    loop {
        // Only how old people are changes with the time.
        match inputs.recv_timeout(Duration::from_secs(60)) {
            Ok(commands) => {
                contacts.today = Zoned::now().date();
                if !contacts.commands(commands) {
                    break;
                }
                if contacts.service.is_some() {
                    contacts.import(&std::mem::take(&mut files));
                    if let Some(id) = wanted.take() {
                        contacts.reveal(id);
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                contacts.today = Zoned::now().date();
                contacts.draw();
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    contacts.save(false);
}

#[cfg(test)]
mod tests;
