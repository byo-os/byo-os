//! Translations of an app on another computer. Its `catalog` names a folder there, which nobody here can read. So the files for the languages that
//! people here want are read there over SFTP, and become `text-<language>` of the same object. See “Apps on other computers” in `LOCALIZATION.md`.
//!
//! [`Catalogs`] knows what is missing, without reading anything itself. [`read`] does that, in a thread of `run.rs`.

use std::collections::{BTreeMap, HashMap};

use byo::tree::props_to_patch;
use byo::{Command, Prop};
use byo_kit::language::{self, main_part, plain};
use byo_kit::localized::closest;
use byo_kit::out::val;
use byo_kit::props::get;

use crate::sftp::{Kind, Sftp, Trouble};

/// Only this one counts, as in `byo-localization`.
const REGION: &str = "settings:region";

/// How large a file can be, and all of a catalog
const LARGEST: u64 = 4 << 20;
const LARGEST_ALL: u64 = 16 << 20;
/// How many files of a folder count
const MOST: usize = 500;
/// How many languages an app can ask for besides those of people here
const MOST_ASKED: usize = 40;
/// How many catalogs it can have, and requests that wait for them
const MOST_CATALOGS: usize = 50;
const MOST_HELD: usize = 1000;

/// What a file was like when it was read: its size and time
type Stamp = (Option<u64>, Option<u64>);

struct Catalog {
    /// On the other computer, cleaned
    path: String,
    source: String,
    texts: BTreeMap<String, (Stamp, String)>,
    /// For which languages it was read last, or `None` if the folder has to be looked at again
    read_for: Option<Vec<String>>,
    /// Whether that didn't work. It is tried again with the next connection.
    has_failed: bool,
}

/// A folder to read
pub struct Job {
    id: String,
    path: String,
    source: String,
    languages: Vec<String>,
    known: BTreeMap<String, Stamp>,
}

/// What is in the folder now for those languages. `None` is a file that hasn't changed.
pub type Found = BTreeMap<String, (Stamp, Option<String>)>;

#[derive(Default)]
pub struct Catalogs {
    all: HashMap<String, Catalog>,
    /// What people here want, with the best first, once `region` has said it
    languages: Option<Vec<String>>,
    /// What the app has asked for
    asked: Vec<String>,
    is_listening: bool,
    /// Requests for texts, which would be answered in the source
    held: Vec<Command>,
}

/// Those in a list such as `pt-BR en`
fn codes(list: &str) -> impl Iterator<Item = String> {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-';
    let all = list.split([' ', ',', '\n']).map(plain);
    all.filter(move |c| !c.is_empty() && c != "auto" && c.chars().all(is_fine))
}

fn key(language: &str) -> String {
    format!("text-{language}")
}

impl Catalogs {
    // -- The app ----------------------------------------------------------------------

    /// The app has made a `catalog`, or changed it. `path` is `Some(None)` if it has none any more. Returns what has to be added to its props.
    pub fn changed(
        &mut self,
        id: &str,
        path: Option<Option<String>>,
        source: Option<&str>,
        is_new: bool,
    ) -> Vec<Prop> {
        let old = self.all.remove(id);
        let same = match &path {
            None if is_new => None,
            None => old.as_ref().map(|o| o.path.clone()),
            Some(path) => path.clone(),
        };
        let gone = |old: Option<Catalog>| {
            // What `+` doesn't mention is gone by itself.
            let old = old.filter(|_| !is_new);
            let texts = old.into_iter().flat_map(|o| o.texts.into_keys());
            texts.map(|l| Prop::remove(key(&l))).collect()
        };
        let Some(path) = same.filter(|_| self.all.len() < MOST_CATALOGS) else {
            return gone(old);
        };
        let source = match (source, &old) {
            (Some(source), _) => plain(source),
            (None, Some(old)) if !is_new => old.source.clone(),
            _ => "en".to_owned(),
        };
        let mut new = Catalog {
            path,
            source,
            texts: BTreeMap::new(),
            read_for: None,
            has_failed: false,
        };
        let mut props = Vec::new();
        match old {
            Some(old) if old.path == new.path => {
                // The files may be others now, but these are better than nothing until we know.
                if is_new {
                    props.extend(old.texts.iter().map(|(l, (_, text))| val(&key(l), &**text)));
                }
                new.texts = old.texts;
            }
            old => props = gone(old),
        }
        self.all.insert(id.to_owned(), new);
        props
    }

    pub fn removed(&mut self, id: &str) {
        self.all.remove(id);
    }

    /// Whether `region` has to be observed from now on
    pub fn has_to_listen(&mut self) -> bool {
        let has_to = !self.is_listening && !self.all.is_empty();
        self.is_listening |= has_to;
        has_to
    }

    /// A `?text` of the app. It is given back if nothing is missing for it.
    pub fn ask(&mut self, request: Command) -> Option<Command> {
        if let Command::Request { props, .. } = &request {
            for name in ["language", "fallback"] {
                for code in codes(get(props, name).unwrap_or_default()) {
                    if !self.asked.contains(&code) && self.asked.len() < MOST_ASKED {
                        self.asked.push(code);
                    }
                }
            }
        }
        if !self.is_waiting() || self.held.len() >= MOST_HELD {
            return Some(request);
        }
        self.held.push(request);
        None
    }

    // -- This computer ------------------------------------------------------------------

    /// What `region` says. The app doesn't get to hear it.
    pub fn hear(&mut self, command: &Command) -> bool {
        match command {
            Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                if &**kind == "region" =>
            {
                let (set, _) = props_to_patch(props);
                let chosen = match set.get("language") {
                    Some(byo::tree::PropValue::Str(chosen)) => chosen,
                    _ if self.languages.is_none() => "",
                    _ => return true,
                };
                if &**id == REGION {
                    self.languages = Some(language::wanted(chosen));
                }
                true
            }
            Command::Destroy { kind, .. } => &**kind == "region",
            _ => false,
        }
    }

    pub fn knows_languages(&self) -> bool {
        self.languages.is_some()
    }

    /// Nobody says which language it is, so it is that of the system.
    pub fn assume(&mut self) {
        self.languages.get_or_insert_with(|| language::wanted(""));
    }

    // -- Reading ------------------------------------------------------------------------

    fn wanted(&self) -> Vec<String> {
        let mut all = self.languages.clone().unwrap_or_default();
        for code in &self.asked {
            if !all.contains(code) {
                all.push(code.clone());
            }
        }
        all
    }

    fn missing(&self) -> Option<&String> {
        let wanted = self.wanted();
        let is_missing = |c: &Catalog| !c.has_failed && c.read_for.as_ref() != Some(&wanted);
        self.all.iter().find(|(_, c)| is_missing(c)).map(|(i, _)| i)
    }

    pub fn is_waiting(&self) -> bool {
        self.missing().is_some()
    }

    pub fn next(&self) -> Option<Job> {
        let id = self.missing()?;
        let catalog = &self.all[id];
        let known = catalog.texts.iter().map(|(l, (s, _))| (l.clone(), *s));
        Some(Job {
            id: id.clone(),
            path: catalog.path.clone(),
            source: catalog.source.clone(),
            languages: self.wanted(),
            known: known.collect(),
        })
    }

    /// What is to be said once a folder was read, or couldn't be
    pub fn done(&mut self, job: Job, found: Option<Found>) -> Vec<Command> {
        let mut commands = Vec::new();
        // It may be about another folder meanwhile.
        let catalog = self.all.get_mut(&job.id).filter(|c| c.path == job.path);
        if let Some(catalog) = catalog {
            let Some(found) = found else {
                catalog.has_failed = true;
                return self.released();
            };
            let mut props = Vec::new();
            for language in catalog.texts.keys() {
                if !found.contains_key(language) {
                    props.push(Prop::remove(key(language)));
                }
            }
            catalog.texts.retain(|l, _| found.contains_key(l));
            for (language, (stamp, text)) in found {
                if let Some(text) = text {
                    let old = catalog
                        .texts
                        .insert(language.clone(), (stamp, text.clone()));
                    if old.is_none_or(|(_, old)| old != text) {
                        props.push(val(&key(&language), text));
                    }
                }
            }
            catalog.read_for = Some(job.languages);
            if !props.is_empty() {
                commands.push(Command::Patch {
                    kind: "catalog".into(),
                    id: job.id.into(),
                    props,
                });
            }
        }
        commands.extend(self.released());
        commands
    }

    /// Requests that don't have to wait any more
    pub fn released(&mut self) -> Vec<Command> {
        match self.is_waiting() {
            true => Vec::new(),
            false => std::mem::take(&mut self.held),
        }
    }

    /// There is another connection.
    pub fn retry(&mut self) {
        for catalog in self.all.values_mut() {
            catalog.has_failed = false;
        }
    }
}

/// The languages of a folder that count for someone who wants `wanted`, as `byo-localization` chooses them
fn choose<'a>(job: &Job, there: impl Iterator<Item = &'a str> + Clone) -> Vec<&'a str> {
    let mut all = Vec::new();
    for wanted in &job.languages {
        if let Some(found) = closest(wanted, there.clone())
            && !all.contains(&found)
            // The source is better than British English for someone who wants American.
            && (main_part(wanted) != main_part(&job.source) || found == wanted)
        {
            all.push(found);
        }
    }
    all
}

/// Read what is in the folder. Files that can't be read are left out. An error means that the connection is gone.
pub fn read(sftp: &Sftp, job: &Job) -> Result<Found, Trouble> {
    let listed = match sftp.list(&job.path) {
        Err(Trouble::Offline) => return Err(Trouble::Offline),
        Err(e) => {
            tracing::warn!("can't read the translations in {}: {e:?}", job.path);
            return Ok(Found::new());
        }
        Ok(listed) => listed,
    };
    let mut files = BTreeMap::new();
    for (name, _) in listed {
        if let Some(language) = name.strip_suffix(".po")
            && !name.contains('/')
            && codes(language).next() == Some(plain(language))
            && files.len() < MOST
        {
            files.insert(plain(language), name);
        }
    }
    let mut found = Found::new();
    let mut left = LARGEST_ALL;
    for language in choose(job, files.keys().map(String::as_str)) {
        let path = crate::place::join(&job.path, &files[language]);
        let facts = match sftp.facts(&path, true) {
            Err(Trouble::Offline) => return Err(Trouble::Offline),
            Err(_) => continue,
            Ok(facts) => facts,
        };
        // Something else may never end.
        let limit = LARGEST.min(left);
        if facts.kind != Kind::File || facts.size.is_none_or(|s| s > limit) {
            continue;
        }
        let stamp = (facts.size, facts.time);
        if job.known.get(language) == Some(&stamp) {
            left -= facts.size.unwrap_or_default();
            found.insert(language.to_owned(), (stamp, None));
            continue;
        }
        let (mut data, mut count) = (Vec::new(), 0);
        let mut tell = |more: u64| {
            count += more;
            count <= limit
        };
        match sftp.read(&path, &mut data, &mut tell) {
            Err(Trouble::Offline) => return Err(Trouble::Offline),
            Err(e) => tracing::warn!("can't read {path}: {e:?}"),
            Ok(()) => {
                left -= data.len() as u64;
                let text = String::from_utf8_lossy(&data).into_owned();
                found.insert(language.to_owned(), (stamp, Some(text)));
            }
        }
    }
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sftp::tests::{files, server};

    fn text(commands: &[Command]) -> String {
        let mut out = Vec::new();
        let mut em = byo::emitter::Emitter::new(&mut out);
        em.commands(commands).unwrap();
        String::from_utf8(out).unwrap().replace('\n', " ")
    }

    fn parse(payload: &str) -> Command {
        byo::parser::parse(payload).unwrap().remove(0)
    }

    fn work(catalogs: &mut Catalogs, sftp: &Sftp) -> String {
        let mut all = Vec::new();
        while let Some(job) = catalogs.next() {
            let found = read(sftp, &job).ok();
            all.extend(catalogs.done(job, found));
        }
        text(&all)
    }

    #[test]
    fn only_what_is_wanted_is_read() {
        let there = files(&[
            ("/po", None),
            ("/po/pt_BR.po", Some(b"brasil")),
            ("/po/ja.po", Some(b"nihon")),
            ("/po/de.po", Some(b"deutsch")),
            ("/po/en_GB.po", Some(b"british")),
            ("/po/fr.po", None),
            ("/po/notes.txt", Some(b"x")),
        ]);
        let sftp = server(there.clone(), 32 * 1024);
        let mut all = Catalogs::default();
        assert!(!all.has_to_listen());
        assert!(
            all.changed("main", Some(Some("/po".into())), None, true)
                .is_empty()
        );
        assert!(all.has_to_listen() && !all.has_to_listen());
        assert!(all.hear(&parse("+region settings:region language=\"pt fr en\"")));
        assert_eq!(
            work(&mut all, &sftp).trim(),
            "@catalog main text-pt-BR=brasil"
        );
        assert!(!all.is_waiting());

        // One that someone else has made doesn't count.
        all.hear(&parse("+region x:region language=de"));
        assert!(!all.is_waiting());
        all.hear(&parse("@region settings:region language=ja"));
        assert_eq!(
            work(&mut all, &sftp).trim(),
            "@catalog main ~text-pt-BR text-ja=nihon"
        );

        // The same again has the texts at once, and hears of changes.
        let props = all.changed("main", Some(Some("/po".into())), None, true);
        assert_eq!(props, [val("text-ja", "nihon")]);
        assert_eq!(work(&mut all, &sftp), "");
        there
            .lock()
            .unwrap()
            .insert("/po/ja.po".into(), Some(b"nippon".to_vec()));
        all.changed("main", Some(Some("/po".into())), None, false);
        assert_eq!(work(&mut all, &sftp).trim(), "@catalog main text-ja=nippon");

        // Another folder
        let props = all.changed("main", Some(Some("/none".into())), None, false);
        assert_eq!(props, [Prop::remove("text-ja")]);
        assert_eq!(work(&mut all, &sftp), "");
    }

    #[test]
    fn requests_wait() {
        let there = files(&[("/po", None), ("/po/ja.po", Some(b"nihon"))]);
        let sftp = server(there, 32 * 1024);
        let mut all = Catalogs::default();
        let ask = || parse("?text 0 main message=a");
        // Without a catalog, nothing is missing.
        assert_eq!(all.ask(ask()), Some(ask()));
        all.changed("main", Some(Some("/po".into())), None, true);
        all.assume();
        assert_eq!(all.ask(ask()), None);
        assert!(work(&mut all, &sftp).contains("?text 0 main message=a"));
        assert_eq!(all.ask(ask()), Some(ask()));
        let other = || parse("?text 1 main message=a language=\"auto ja\" fallback=\"x/y\"");
        assert_eq!(all.ask(other()), None);
        let said = work(&mut all, &sftp);
        let (texts, asked) = (said.find("text-ja=nihon"), said.find("?text 1"));
        assert!(texts.is_some() && texts < asked, "{said}");

        // Without a connection, it gets the source.
        all.changed("more", Some(Some("/po".into())), None, true);
        assert_eq!(all.ask(ask()), None);
        let job = all.next().unwrap();
        assert!(text(&all.done(job, None)).contains("?text 0"));
        assert!(!all.is_waiting());
        all.retry();
        assert!(all.is_waiting());
    }

    #[test]
    fn files_that_are_too_large() {
        let large = vec![b'x'; LARGEST as usize + 1];
        let there = files(&[("/po", None), ("/po/ja.po", Some(&large))]);
        let sftp = server(there, 32 * 1024);
        let mut all = Catalogs::default();
        all.changed("main", Some(Some("/po".into())), None, true);
        all.hear(&parse("+region settings:region language=ja"));
        assert_eq!(work(&mut all, &sftp), "");
    }
}
