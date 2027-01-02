//! Translates what apps say. See `LOCALIZATION.md`.
//!
//! It draws each `t` as a `text`, which the orchestrator also puts wherever `$t(…)` refers to it.

mod catalog;

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::mpsc;

use byo::pipes::Io;
use byo::tree::props_to_patch;
use byo::{Command, Prop};
use byo_kit::language::{self, main_part};
use byo_kit::objects::owner;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::props::get;

use byo_kit::formats;
use byo_kit::localized::message::{Filling, fill};
use byo_kit::localized::numbers::Numbers;
use byo_kit::localized::po::Po;
use byo_kit::localized::{self, closest};

use catalog::Catalog;

/// Only this one counts, as anyone can make objects.
const REGION: &str = "settings:region";

/// A `t`
struct Text {
    props: Vec<Prop>,
    /// What we have said that it is
    shown: String,
}

pub struct Localization {
    out: SharedOut,
    /// Those that someone wants, with the best first
    languages: Vec<String>,
    /// By the ID of the object
    texts: HashMap<String, Text>,
    /// The same, so the last one of a program counts last
    catalogs: Vec<(String, Catalog)>,
}

/// `app:save` → `app_-save`, which no other ID can become
fn safe(id: &str) -> String {
    id.replace('_', "__").replace(':', "_-")
}

/// Where the texts of a program come from in one language
struct Source {
    language: String,
    own: Vec<Rc<Po>>,
    has_common: bool,
}

/// The best languages for a program, and its translations for those. What the first one doesn't have comes from the next. Common words only
/// count if the rest is in the same language, or there is no rest.
fn choose(languages: &[String], catalogs: &mut [(String, Catalog)], client: &str) -> Vec<Source> {
    let mut all = Vec::new();
    let mut own: Vec<&mut Catalog> = Vec::new();
    for (id, catalog) in catalogs.iter_mut() {
        if owner(id) == client {
            own.push(catalog);
        }
    }
    let source = own.first().map_or("en".to_owned(), |c| c.source.clone());
    for wanted in languages {
        if main_part(wanted) == main_part(&source) {
            let has_own = own.iter().any(|c| c.languages().any(|l| l == wanted));
            // Such as British English for a text in American English
            if !has_own {
                all.push(Source {
                    language: wanted.clone(),
                    own: Vec::new(),
                    has_common: false,
                });
                return all;
            }
        }
        let mut found = Vec::new();
        for catalog in &mut own {
            let language = closest(wanted, catalog.languages()).map(str::to_owned);
            found.extend(language.and_then(|l| catalog.po(&l)));
        }
        if !found.is_empty() || (own.is_empty() && localized::common(wanted).is_some()) {
            all.push(Source {
                language: wanted.clone(),
                own: found,
                has_common: true,
            });
        }
    }
    all
}

impl Localization {
    pub fn new(out: SharedOut) -> Self {
        Self {
            out,
            languages: language::wanted(""),
            texts: HashMap::new(),
            catalogs: Vec::new(),
        }
    }

    pub fn start(&self) {
        self.out.batch(|em| {
            em.claim_many(&["catalog", "t"])?;
            em.observe("region")?;
            em.handle("t?text")
        });
    }

    fn say(&mut self, id: &str, props: &[Prop]) -> String {
        let sources = choose(&self.languages, &mut self.catalogs, owner(id));
        let message = get(props, "message").unwrap_or_default();
        let context = get(props, "context");
        let argument = |name: &str| get(props, &format!("arg-{name}"));
        let count: Option<f64> = argument("count").and_then(|c| c.trim().parse().ok());

        let has_plural = get(props, "plural").is_some();
        let amount = count.filter(|_| has_plural);
        let translation = sources.iter().find_map(|source| {
            let language = &*source.language;
            let common = source.has_common.then(|| localized::common(language));
            // What was added last is likely to be newer.
            let own = source.own.iter().rev().map(|po| &**po);
            let mut all = own.chain(common.flatten());
            Some((
                all.find_map(|po| po.find(context, message, amount))?,
                language,
            ))
        });
        let source = match get(props, "plural") {
            Some(plural) if count != Some(1.0) => plural,
            _ => message,
        };
        let heard = formats::heard();
        let fill = |message: &str, language: &str| {
            let arguments = &argument;
            let numbers = heard.map_or_else(|| Numbers::of(language), |f| f.numbers);
            fill(
                message,
                &Filling {
                    language,
                    numbers,
                    arguments,
                },
            )
        };
        if let Some((translation, language)) = translation {
            if let Some(text) = fill(translation, language) {
                return text;
            }
            tracing::warn!(
                "{id}: there is a mistake in the translation for {language}: {translation}"
            );
        }
        fill(source, "en").unwrap_or_else(|| source.to_owned())
    }

    fn expand(&mut self, seq: u64, id: &str, props: &[Prop]) {
        let is = |name: &str| get(props, "kind") == Some(name);
        if is("catalog") {
            let catalog = Catalog::new(|name| get(props, name).map(str::to_owned));
            self.catalogs.retain(|(i, _)| i != id);
            self.catalogs.push((id.to_owned(), catalog));
            self.out.batch(|em| em.expanded_with(seq, |_| Ok(())));
            self.say_again(Some(owner(id)));
            return;
        }
        let text = self.say(id, props);
        let mut all = vec![val("content", &*text)];
        all.extend(get(props, "class").map(|class| val("class", class)));
        self.out
            .batch(|em| em.expanded_with(seq, |em| em.upsert("text", &safe(id), &all)));
        let props = props.to_vec();
        self.texts
            .insert(id.to_owned(), Text { props, shown: text });
    }

    /// Everything that is another text now, at once, so nobody sees two languages
    fn say_again(&mut self, client: Option<&str>) {
        let mut all = std::mem::take(&mut self.texts);
        let mut changed = Vec::new();
        for (id, text) in &mut all {
            if client.is_some_and(|c| owner(id) != c) {
                continue;
            }
            let now = self.say(id, &text.props);
            if now != text.shown {
                changed.push((safe(id), now.clone()));
                text.shown = now;
            }
        }
        self.texts = all;
        if changed.is_empty() {
            return;
        }
        changed.sort();
        self.out.batch(|em| {
            for (id, text) in &changed {
                em.patch("text", id, &[val("content", &**text)])?;
            }
            Ok(())
        });
    }

    pub fn input(&mut self, commands: Vec<Command>) {
        let mut formats_changed = false;
        for command in commands {
            match command {
                Command::Upsert { kind, id, props } | Command::Patch { kind, id, props }
                    if kind == "region" && id == REGION =>
                {
                    formats_changed = true;
                    let (set, _) = props_to_patch(&props);
                    if let Some(byo::tree::PropValue::Str(languages)) = set.get("language") {
                        // This has what comes instead of what is missing already.
                        self.languages = language::wanted(languages);
                    }
                }
                Command::Destroy { kind, id } if kind == "t" => {
                    self.texts.remove(&*id);
                }
                Command::Destroy { kind, id } if kind == "catalog" => {
                    self.catalogs.retain(|(i, _)| *i != *id);
                    self.say_again(Some(owner(&id)));
                }
                Command::Request {
                    kind,
                    seq,
                    targets,
                    props,
                } => {
                    let Some(target) = targets.first() else {
                        continue;
                    };
                    if kind.as_str() == "expand" {
                        self.expand(seq, target, &props);
                        continue;
                    }
                    let found = self.texts.get(&**target);
                    let answer = match found {
                        Some(text) => val("text", &*text.shown),
                        None => flag("error"),
                    };
                    self.out
                        .batch(|em| em.response(kind.as_str(), seq, &[answer]));
                }
                _ => {}
            }
        }
        // The language, or how numbers are written
        if formats_changed {
            self.say_again(None);
        }
    }
}

pub fn run(io: Io, _args: Vec<String>) -> i32 {
    let mut localization = Localization::new(SharedOut::new(io.output));
    localization.start();
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        // Nobody listens any more if everything ends.
        byo_kit::input::read_from(io.input, |commands| drop(sender.send(commands)));
    });
    while let Ok(commands) = inputs.recv() {
        localization.input(commands);
    }
    0
}

#[cfg(test)]
mod tests;
