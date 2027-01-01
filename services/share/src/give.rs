//! Giving what is shared to whoever was chosen. The sheet is over by then, so nothing here needs it any more.

use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo::memory::{self, Stash};
use byo::{Prop, mime};
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has};
use byo_kit::types::TEXT;
use byo_kit::uri;
use byo_kit::{tr, trc, trn};

use crate::choices::Person;
use crate::content::{self, Content, Given, LINK};
use crate::jobs::{self, Source};
use crate::target::{self, Does, Target};
use crate::{Answer, Ask, Input, Share, local};

const SESSION: &str = "orchestrator:session";

/// So much goes through the pipe. More is given as a file.
const MOST_TEXT: usize = 64 * 1024;

/// What is over sooner isn't worth a `task`.
const SOON: Duration = Duration::from_secs(1);

/// Something that goes on after the sheet. Its objects are `j`, its number, and `-task`.
pub enum Job {
    /// Someone chooses where.
    Choosing(Vec<(String, Source)>),
    Saving {
        name: String,
        /// How many there are. If it isn't one, `name` is only the first.
        count: usize,
        total: u64,
        since: Instant,
        has_task: bool,
    },
    Printing,
}

/// What was copied
pub struct Clip {
    pub id: String,
    types: Vec<String>,
    text: Option<String>,
    files: Vec<PathBuf>,
    /// For those who still have to open it
    open: Option<std::fs::File>,
}

/// Whether a mail can have files in it. A link to write one can't, as websites have those, too.
pub fn can_attach() -> bool {
    cfg!(target_os = "macos") || target::exists("xdg-email")
}

fn joined(paths: &[PathBuf]) -> String {
    let paths: Vec<_> = paths.iter().map(|p| p.to_string_lossy()).collect();
    paths.join("\n")
}

/// What an app gets as props
fn props_of(given: &Given) -> Vec<Prop> {
    let mut props = Vec::new();
    if !given.paths.is_empty() {
        props.push(val("paths", joined(&given.paths)));
    }
    let texts = [("text", &given.text), ("url", &given.url)];
    props.extend(texts.iter().filter_map(|(k, t)| Some(val(k, t.as_ref()?))));
    if !given.title.is_empty() {
        props.push(val("title", given.title.as_str()));
    }
    props
}

/// What to save, by names
fn sources(content: &Content) -> Vec<(String, Source)> {
    if !content.files.is_empty() {
        let files = content.files.iter();
        let files = files.map(|f| (f.name(), Source::File(f.path.clone())));
        return files.collect();
    }
    let text = content.give(&[TEXT.to_owned()]).ok().and_then(|g| g.text);
    let name = content::file_name(&format!("{}.txt", content.name()));
    text.map(|text| (name, Source::Text(text)))
        .into_iter()
        .collect()
}

impl Share {
    pub fn give(&mut self, number: u64, target: &Target, person: Option<Person>) {
        let Some(sheet) = self.sheets.get(&number).filter(|s| !s.is_over) else {
            return;
        };
        let (content, parent) = (sheet.content.clone(), sheet.parent.clone());
        let seat = sheet.seat.clone();
        match &person {
            Some(person) => self.recent.use_person(person),
            None if !target.is_action() => self.recent.use_target(&target.id),
            None => {}
        }
        // From here on, the app may take the sheet away, and doesn't hear anything else.
        self.finish(number, "done");
        let to = person.map(|p| p.address).unwrap_or_default();
        let given = match content.give(&target.types) {
            Ok(given) => given,
            Err(e) => {
                return self.failed(
                    tr!("The file couldn’t be read"),
                    &tr!("An error occurred: {error}", error = e),
                );
            }
        };
        match &target.does {
            Does::Share(app) => {
                let mut props = props_of(&given);
                props.extend((!to.is_empty()).then(|| val("to", to)));
                self.hand(target, "share", app, props, &seat);
            }
            Does::Open(app) => {
                let given = Given {
                    title: String::new(),
                    text: None,
                    ..given
                };
                self.hand(target, "launch", app, props_of(&given), &seat);
            }
            Does::Mail => self.mail(target, &given, &to, &seat),
            Does::Send(to) => {
                let mut props = props_of(&given);
                props.push(val("to", to.as_str()));
                self.hand(target, "send", "transfer:files", props, &seat);
            }
            Does::WebLink => self.hand(
                target,
                "web-link",
                "transfer:files",
                props_of(&given),
                &seat,
            ),
            Does::ShareFolder => {
                let path = content.files.first().and_then(|f| f.path.to_str());
                // Devices asks with whom, and for what.
                let path = byo_kit::uri::encode_part(path.unwrap_or_default());
                let url = val("url", format!("byo-devices:share-folder?path={path}"));
                self.hand(target, "open", "apps:opener", vec![url], &seat);
            }
            Does::Address(template) => {
                let url = val("url", target::address(template, &given));
                self.hand(target, "open", "apps:opener", vec![url], &seat);
            }
            Does::Command { words, has_stdin } => {
                let text = given.text.as_deref().or(given.url.as_deref());
                let text = text.filter(|_| *has_stdin);
                let words = target::words(words, &given);
                let words = words.and_then(|w| match text {
                    Some(text) => self.fed(text, w),
                    None => Ok(w),
                });
                self.run(target, words);
            }
            Does::Shortcut(name) => {
                let words = self.shortcut(name, &given);
                self.run(target, words);
            }
            Does::Copy => self.copy(&content, &seat),
            Does::CopyLink => {
                let link = Content {
                    url: content.url,
                    ..Content::default()
                };
                self.copy(&link, &seat);
            }
            Does::Save => self.ask_where(&content, parent),
            Does::Print => self.print(&content, parent),
            Does::Wallpaper => self.fetch_wallpaper(&content),
        }
    }

    fn hand(&mut self, target: &Target, kind: &str, to: &str, mut props: Vec<Prop>, seat: &str) {
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.ask(kind, to, &props, Ask::Taken(couldnt(target)));
    }

    fn mail(&mut self, target: &Target, given: &Given, to: &str, seat: &str) {
        if !given.paths.is_empty() {
            let words = target::mail_with_files(given, to);
            return self.run(
                target,
                words.ok_or(tr!("No app is installed that can do this.").into()),
            );
        }
        let url = target::mailto(given, to);
        if cfg!(target_os = "macos") {
            return self.run(target, Ok(vec!["/usr/bin/open".into(), url]));
        }
        self.hand(target, "open", "apps:opener", vec![val("url", url)], seat);
    }

    /// Start a program. Only the orchestrator can give it a screen.
    fn run(&mut self, target: &Target, words: Result<Vec<String>, String>) {
        let command = words.and_then(|words| {
            let words = words.iter().map(String::as_str);
            shlex::try_join(words)
                .map_err(|e| tr!("The app couldn’t be opened: {error}", error = e))
        });
        match command {
            Ok(command) => {
                let props = [
                    val("name", "share"),
                    val("command", command),
                    flag("foreign"),
                ];
                self.ask("start", SESSION, &props, Ask::Taken(couldnt(target)));
            }
            Err(e) => self.failed(&couldnt(target), &e),
        }
    }

    /// The words that start a program with a text as its stdin
    fn fed(&self, text: &str, words: Vec<String>) -> Result<Vec<String>, String> {
        let failed = |e: io::Error| tr!("An error occurred: {error}", error = e);
        let own = std::env::current_exe().map_err(failed)?;
        let file = content::write(&self.cache, "text", text).map_err(failed)?;
        let path = |path: PathBuf| path.to_string_lossy().into_owned();
        let start = [path(own), "--feed".into(), path(file), "--".into()];
        Ok(start.into_iter().chain(words).collect())
    }

    fn shortcut(&self, name: &str, given: &Given) -> Result<Vec<String>, String> {
        let mut paths = given.paths.clone();
        if let Some(text) = given.text.as_ref().or(given.url.as_ref()) {
            let file = content::write(&self.cache, "Shared.txt", text);
            paths.push(file.map_err(|e| tr!("An error occurred: {error}", error = e))?);
        }
        let start = ["/usr/bin/shortcuts", "run", name].map(str::to_owned);
        let paths = paths.iter().map(|p| p.to_string_lossy().into_owned());
        let paths = paths.flat_map(|p| ["--input-path".to_owned(), p]);
        Ok(start.into_iter().chain(paths).collect())
    }

    /// Say that something went wrong. Codes are for programs, so only sentences are shown.
    pub fn failed(&mut self, summary: &str, error: &str) {
        tracing::warn!("{summary}: {error}");
        self.next += 1;
        let mut props = vec![
            // Translators: The name of the service, above a message that something couldn’t be shared
            val("app", trc!("noun", "Share")),
            val("icon", "sf:square.and.arrow.up fd:document-send"),
            val("summary", summary),
        ];
        let is_code = error
            .chars()
            .all(|c| matches!(c, 'a'..='z' | '0'..='9' | '-' | '.'));
        props.extend((!is_code).then(|| val("body", error)));
        let id = format!("n{}", self.next);
        self.page(|page| page.put("notification", &id, &props));
    }

    // -- Files ----------------------------------------------------------------

    fn begin(&mut self, kind: &str, mut props: Vec<Prop>, parent: Option<String>, job: Job) {
        self.next += 1;
        props.extend(parent.map(|p| val("parent", p)));
        self.jobs.insert(self.next, job);
        let id = format!("j{}", self.next);
        self.page(|page| page.put(kind, &id, &props));
    }

    fn ask_where(&mut self, content: &Content, parent: Option<String>) {
        let sources = sources(content);
        let props = match &sources[..] {
            [] => return,
            [(name, _)] => vec![
                val("mode", "save"),
                val("title", tr!("Save")),
                val("name", name.as_str()),
            ],
            many => vec![
                val("mode", "folder"),
                val(
                    "title",
                    trn!("Save {count} File", "Save {count} Files", many.len()),
                ),
                val("accept", tr!("Save Here")),
            ],
        };
        self.begin("file-dialog", props, parent, Job::Choosing(sources));
    }

    fn print(&mut self, content: &Content, parent: Option<String>) {
        let paths = content.paths();
        let is_document = |f: &content::File| f.kind() == "application/pdf";
        let name = if content.files.iter().any(is_document) {
            "path"
        } else {
            "paths"
        };
        let props = vec![val(name, joined(&paths)), val("title", content.name())];
        self.begin("print-dialog", props, parent, Job::Printing);
    }

    pub fn job_event(&mut self, kind: &str, id: &str, props: &[Prop]) -> Answer {
        if id.starts_with('n') {
            if matches!(kind, "close" | "activate") {
                self.page(|page| page.remove("notification", id));
            }
            return Answer::Yes;
        }
        let Some(number) = id.strip_prefix('j').and_then(|n| n.parse::<u64>().ok()) else {
            return Answer::No;
        };
        let object = match self.jobs.get(&number) {
            Some(Job::Choosing(_)) => "file-dialog",
            Some(Job::Printing) => "print-dialog",
            _ => return Answer::No,
        };
        if !matches!(kind, "select" | "close" | "print") {
            return Answer::No;
        }
        let job = self.jobs.remove(&number);
        self.page(|page| page.remove(object, id));
        let place = get(props, "paths").and_then(|p| p.lines().next());
        if let (Some(Job::Choosing(sources)), Some(place), "select") = (job, place, kind) {
            self.save(number, sources, place.into());
        }
        Answer::Yes
    }

    fn save(&mut self, number: u64, sources: Vec<(String, Source)>, to: PathBuf) {
        let is_folder = sources.len() > 1;
        let job = Job::Saving {
            name: sources.first().map(|(n, _)| n.clone()).unwrap_or_default(),
            count: sources.len(),
            total: sources.iter().map(|(_, s)| s.size()).sum(),
            since: Instant::now(),
            has_task: false,
        };
        self.jobs.insert(number, job);
        let sender: Sender<Input> = self.sender.clone();
        std::thread::spawn(move || {
            // Nobody listens any more if everything ends.
            let tell = |done| drop(sender.send(Input::Progress(number, done)));
            let result = jobs::save(&sources, &to, is_folder, &tell);
            let result = result.map_err(|e| tr!("An error occurred: {error}", error = e));
            drop(sender.send(Input::Saved(number, result)));
        });
    }

    pub fn progress(&mut self, number: u64, done: u64) {
        let Some(Job::Saving {
            name,
            count,
            total,
            since,
            has_task,
        }) = self.jobs.get_mut(&number)
        else {
            return;
        };
        if since.elapsed() < SOON {
            return;
        }
        let id = format!("j{number}-task");
        let done = val("done", done.to_string());
        let is_new = !std::mem::replace(has_task, true);
        let props = [
            val(
                "title",
                match *count {
                    1 => tr!("Saving “{name}”", name),
                    count => trn!("Saving {count} file", "Saving {count} files", count),
                },
            ),
            val("total", total.to_string()),
            val("unit", "bytes"),
            val("icon", "sf:square.and.arrow.down fd:document-save"),
            done.clone(),
        ];
        self.page(|page| match is_new {
            true => page.put("task", &id, &props),
            false => page.patch("task", &id, &[done]),
        });
    }

    pub fn saved(&mut self, number: u64, result: Result<(), String>) {
        let Some(Job::Saving {
            name,
            count,
            has_task,
            ..
        }) = self.jobs.remove(&number)
        else {
            return;
        };
        if has_task {
            self.page(|page| page.remove("task", &format!("j{number}-task")));
        }
        if let Err(e) = result {
            let summary = match count {
                1 => tr!("“{name}” couldn’t be saved", name),
                count => trn!(
                    "{count} file couldn’t be saved",
                    "{count} files couldn’t be saved",
                    count
                ),
            };
            self.failed(&summary, &e);
        }
    }

    fn fetch_wallpaper(&self, content: &Content) {
        let [file] = &content.files[..] else {
            return;
        };
        let (path, folder) = (file.path.clone(), self.data.join("wallpapers"));
        let sender: Sender<Input> = self.sender.clone();
        std::thread::spawn(move || {
            let kept = jobs::keep_picture(&path, &folder);
            let kept = kept.map_err(|e| tr!("An error occurred: {error}", error = e));
            drop(sender.send(Input::Picture(kept)));
        });
    }

    pub fn set_wallpaper(&mut self, result: Result<PathBuf, String>) {
        match result {
            Ok(path) => self.page(|page| {
                let props = [val("domain", "desktop"), val("key", "wallpaper")];
                page.put("setting", "set-wallpaper", &props);
                let props = [val("value", path.to_string_lossy()), val("type", "string")];
                page.message("set", "set-wallpaper", &props);
            }),
            Err(e) => self.failed(tr!("The wallpaper couldn’t be changed"), &e),
        }
    }

    // -- The clipboard --------------------------------------------------------

    fn copy(&mut self, content: &Content, seat: &str) {
        let files = content.paths();
        let mut types = Vec::new();
        if !files.is_empty() {
            types.push(LINK.to_owned());
        }
        if let [file] = &content.files[..]
            && !file.is_folder()
        {
            types.push(file.kind().to_owned());
        }
        // With the address at its end, if there is one, too
        let is_text = content.text.is_some() || content.url.is_some();
        let text = Content {
            files: Vec::new(),
            ..content.clone()
        };
        let text = text.give(&[TEXT.to_owned()]).ok().and_then(|g| g.text);
        if is_text {
            types.extend(["text/plain;charset=utf-8".to_owned(), TEXT.to_owned()]);
        }
        types.dedup();
        self.next += 1;
        let id = format!("copy{}", self.next);
        let mut props = vec![val("types", types.join(","))];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        let clip = Clip {
            id: id.clone(),
            types,
            text,
            files,
            open: None,
        };
        let old = self.clips.insert(seat.to_owned(), clip);
        self.page(|page| {
            page.put("clipboard", &id, &props);
            if let Some(old) = old {
                page.remove("clipboard", &old.id);
            }
        });
    }

    /// Someone else has copied something. There is only one at a time.
    pub fn someone_copied(&mut self, id: &str, props: &[Prop]) {
        let is_own = id
            .split_once(':')
            .is_none_or(|(client, _)| client == self.client);
        if is_own || has(props, "primary") {
            return;
        }
        let seat = get(props, "seat").unwrap_or_default();
        if let Some(old) = self.clips.remove(seat) {
            self.page(|page| page.remove("clipboard", &old.id));
        }
    }

    pub fn paste(&mut self, id: &str, wanted: &str) -> Vec<Prop> {
        let clip = self.clips.values_mut().find(|c| c.id == local(id));
        let Some(clip) = clip else {
            return vec![val("error", "unhandled")];
        };
        let Some(kind) = mime::choose(&clip.types, wanted).map(str::to_owned) else {
            return vec![val("error", "no-such-type")];
        };
        let data = match (&clip.files[..], &clip.text) {
            (files @ [_, ..], _) if kind == LINK => val("text", uri::of_paths(files)),
            (_, Some(text)) if kind.starts_with(TEXT) => {
                if text.len() <= MOST_TEXT {
                    return vec![val("type", kind), val("text", text.as_str())];
                }
                match stash(text) {
                    Ok(file) => {
                        let path = memory::path_of(&file);
                        clip.open = Some(file);
                        val("path", path)
                    }
                    Err(e) => return vec![val("error", e.to_string())],
                }
            }
            ([file, ..], _) => val("path", file.to_string_lossy()),
            _ => return vec![val("error", "no-such-type")],
        };
        vec![val("type", kind), data]
    }
}

fn stash(text: &str) -> io::Result<std::fs::File> {
    let mut stash = Stash::new()?;
    stash.write_all(text.as_bytes())?;
    stash.into_file()
}

/// What a notification says if that fails
fn couldnt(target: &Target) -> String {
    match target.id.starts_with("do:") {
        // Translators: {action} is “Copy Link” and so on
        true => tr!(
            "“{action}” couldn’t be completed",
            action = target.name.trim_end_matches('…')
        ),
        false => tr!("Couldn’t share with “{name}”", name = target.name),
    }
}
