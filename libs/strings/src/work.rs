//! Lists of what has to be translated, and putting the results back, for whoever works with many files at once.

use std::collections::{BTreeMap, HashMap};
use std::io;

use serde_json::{Value, json};

use crate::checks::{self, Kind};
use crate::document::{Entry, Key};
use crate::project::{Project, name, write};

/// A line of JSON for each text that isn't translated in some of `domains` (all, if there are none), once for each text. `n` is its
/// number in the file, which the answer repeats.
pub fn list(project: &Project, language: &str, domains: &[String]) -> String {
    let mut all: BTreeMap<(Key, bool), (Entry, Vec<String>)> = BTreeMap::new();
    let mut order = Vec::new();
    for domain in chosen(project, domains) {
        for entry in project.read(&project.template(&domain)).entries {
            let key = (entry.key(), entry.plural.is_some());
            if let Some((_, domains)) = all.get_mut(&key) {
                domains.push(domain.clone());
                continue;
            }
            order.push(key.clone());
            all.insert(key, (entry, vec![domain.clone()]));
        }
    }
    let memory = project.memory(language);
    let mut out = String::new();
    for key in order.into_iter().filter(|k| !memory.contains_key(k)) {
        let (entry, domains) = &all[&key];
        let mut line = json!({ "s": entry.id, "in": domains.join(" ") });
        if let Some(plural) = &entry.plural {
            line["p"] = json!(plural);
        }
        if let Some(context) = &entry.context {
            line["c"] = json!(context);
        }
        if !entry.comments.is_empty() {
            line["note"] = json!(entry.comments.join(" / "));
        }
        out.push_str(&line.to_string());
        out.push('\n');
    }
    out
}

fn chosen(project: &Project, domains: &[String]) -> Vec<String> {
    let all = project.domains();
    let is_chosen = |d: &String| domains.is_empty() || domains.contains(d);
    all.into_iter().filter(is_chosen).collect()
}

/// Put translations into all files that have their text. Each line is as in the list, with `t`: the translation, or a list with one
/// for each form. Returns what is wrong, which isn't used.
pub fn take(
    project: &Project,
    language: &str,
    lines: &str,
    replaces: bool,
) -> io::Result<(usize, Vec<String>)> {
    let mut problems = Vec::new();
    let mut new: HashMap<(Key, bool), Vec<String>> = HashMap::new();
    for (i, line) in lines
        .lines()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
    {
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            problems.push(format!("line {}: not JSON", i + 1));
            continue;
        };
        let text = |name: &str| value[name].as_str().map(str::to_owned);
        let texts: Option<Vec<String>> = match &value["t"] {
            Value::String(text) => Some(vec![text.clone()]),
            Value::Array(all) => all.iter().map(|t| t.as_str().map(str::to_owned)).collect(),
            _ => None,
        };
        let (Some(id), Some(texts)) = (text("s"), texts) else {
            problems.push(format!("line {}: no s or t", i + 1));
            continue;
        };
        new.insert(((text("c"), id), value["p"].is_string()), texts);
    }
    let mut used: HashMap<(Key, bool), bool> = new.keys().map(|k| (k.clone(), false)).collect();
    let memory = project.memory(language);
    let mut count = 0;
    for domain in project.domains() {
        let template = project.read(&project.template(&domain));
        let mut document = project.merged(language, &domain, &template, &memory);
        let forms = document.forms();
        // What a variant of the source doesn't have yet
        for entry in &template.entries {
            if !document.entries.iter().any(|e| e.key() == entry.key()) {
                let mut entry = entry.clone();
                entry.texts.clear();
                document.entries.push(entry);
            }
        }
        for entry in document.entries.iter_mut().filter(|e| !e.is_obsolete) {
            let key = (entry.key(), entry.plural.is_some());
            let Some(texts) = new.get(&key) else {
                continue;
            };
            used.insert(key, true);
            if entry.is_done() && !replaces {
                continue;
            }
            let changed = Entry {
                texts: texts.clone(),
                is_fuzzy: false,
                previous: None,
                ..entry.clone()
            };
            let wrong = checks::check(language, forms, &changed);
            let mut errors = wrong.iter().filter(|p| p.kind == Kind::Error).peekable();
            if errors.peek().is_some() {
                let what: Vec<&str> = errors.map(|p| &*p.what).collect();
                let problem = format!("{}: {}", name(&entry.key()), what.join("; "));
                if !problems.contains(&problem) {
                    problems.push(problem);
                }
                continue;
            }
            count += usize::from(entry.texts != changed.texts);
            *entry = changed;
        }
        if crate::project::is_variant(language) {
            document.entries.retain(Entry::is_translated);
        }
        write(&project.translation(language, &domain), &document.write())?;
    }
    let unknown = used.iter().filter(|(_, is_used)| !**is_used);
    problems.extend(unknown.map(|((key, _), _)| format!("{}: no such text", name(key))));
    Ok((count, problems))
}
