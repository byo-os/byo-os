//! Lists of what has to be translated, and putting the results back, for whoever works with many files at once.

use std::collections::{BTreeMap, HashMap};
use std::io;

use serde_json::{Value, json};

use crate::checks::{self, Kind};
use crate::document::{Entry, Key};
use crate::project::{Project, name, write};

/// A text that has to be translated, and the catalogs that have it
struct Wanted {
    entry: Entry,
    domains: Vec<String>,
}

fn wanted(project: &Project, language: &str, domains: &[String]) -> Vec<Wanted> {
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
    let missing = order.into_iter().filter(|k| !memory.contains_key(k));
    missing
        .filter_map(|key| all.remove(&key))
        .map(|(entry, domains)| Wanted { entry, domains })
        .collect()
}

/// A short name for a text, which stays the same as long as the text does
fn short_id(key: &Key, has_plural: bool) -> String {
    let (context, id) = key;
    // FNV-1a
    let all = context.as_deref().unwrap_or_default().bytes();
    let all = all.chain([4, u8::from(has_plural)]).chain(id.bytes());
    let mut hash = all.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    hash ^= hash >> 32;
    let digit =
        |i: u32| b"0123456789abcdefghijklmnopqrstuvwxyz"[(hash / 36_u64.pow(i) % 36) as usize];
    (0..6).map(|i| digit(i) as char).collect()
}

fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('\n', "\\n")
        .replace('\t', "\\t")
}

fn unescaped(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        match (c, c == '\\') {
            (_, true) => match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            },
            (c, false) => out.push(c),
        }
    }
    out
}

/// The same as [`list`] in few characters, for those who pay for each of them: the name of the text, the text, its plural if it has one, and `# context; comments`, with
/// tabs between them. A line with `== program` comes before those of a program.
pub fn table(project: &Project, language: &str, domains: &[String]) -> String {
    let mut out = String::new();
    let mut last = String::new();
    for Wanted { entry, domains } in wanted(project, language, domains) {
        if domains[0] != last {
            last.clone_from(&domains[0]);
            out += &format!("== {last}\n");
        }
        out += &format!(
            "{}\t{}",
            short_id(&entry.key(), entry.plural.is_some()),
            escaped(&entry.id)
        );
        if let Some(plural) = &entry.plural {
            out += &format!("\t{}", escaped(plural));
        }
        let context = entry.context.as_ref().map(|c| format!("[{c}]"));
        let about: Vec<String> = context
            .into_iter()
            .chain(entry.comments.iter().cloned())
            .collect();
        if !about.is_empty() {
            out += &format!("\t# {}", escaped(&about.join(" ")));
        }
        out.push('\n');
    }
    out
}

/// Lines with the name of a text in [`table`] and its translation, or one for each form, with tabs between them
pub fn take_table(
    project: &Project,
    language: &str,
    lines: &str,
    replaces: bool,
) -> io::Result<(usize, Vec<String>)> {
    let mut known: HashMap<String, (Key, bool)> = HashMap::new();
    for domain in project.domains() {
        for entry in project.read(&project.template(&domain)).entries {
            let key = (entry.key(), entry.plural.is_some());
            known.insert(short_id(&key.0, key.1), key);
        }
    }
    let mut problems = Vec::new();
    let mut new = HashMap::new();
    for line in lines
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with("=="))
    {
        let mut parts = line.split('\t');
        let id = parts.next().unwrap_or_default().trim();
        let texts: Vec<String> = parts
            .take_while(|p| !p.starts_with("# "))
            .map(unescaped)
            .collect();
        match known.get(id) {
            Some(key) if !texts.is_empty() => {
                new.insert(key.clone(), texts);
            }
            Some(_) => problems.push(format!("{id}: no translation after a tab")),
            None => problems.push(format!("{id}: no such text")),
        }
    }
    let (count, more) = put(project, language, &new, replaces)?;
    problems.extend(more);
    Ok((count, problems))
}

/// A line of JSON for each text that isn't translated in some of `domains` (all, if there are none), once for each text. `n` is its
/// number in the file, which the answer repeats.
pub fn list(project: &Project, language: &str, domains: &[String]) -> String {
    let mut out = String::new();
    for Wanted { entry, domains } in wanted(project, language, domains) {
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
    let (count, more) = put(project, language, &new, replaces)?;
    problems.extend(more);
    Ok((count, problems))
}

fn put(
    project: &Project,
    language: &str,
    new: &HashMap<(Key, bool), Vec<String>>,
    replaces: bool,
) -> io::Result<(usize, Vec<String>)> {
    let mut problems = Vec::new();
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
                let what: Vec<String> = errors.map(|p| p.what.to_string()).collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_lines() {
        for text in ["a\nb", "C:\\new\tx", "\\", ""] {
            assert_eq!(unescaped(&escaped(text)), text);
        }
        let key = |context: Option<&str>| (context.map(str::to_owned), "Open".to_owned());
        let ids = [
            short_id(&key(None), false),
            short_id(&key(None), true),
            short_id(&key(Some("state")), false),
        ];
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids.iter().all(|i| i.len() == 6));
    }
}
