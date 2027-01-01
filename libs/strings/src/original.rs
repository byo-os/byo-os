//! Writing a file again so that everything stays as it was, apart from what was changed: how lines are broken, comments that nobody
//! knows, the order of flags, and so on. [`Document::write`] writes everything as we do.

use std::collections::{HashMap, VecDeque};

use crate::document::{Document, Entry, Key, escape, field, fields};

/// How long lines are in files where they are broken
const WIDTH: usize = 79;

/// An entry as it is in the file
#[derive(Debug, Clone)]
struct Block {
    /// The empty lines before it
    lead: String,
    /// All others, with their ends
    lines: Vec<String>,
    entry: Entry,
}

/// What was in the file when it was read
#[derive(Debug, Clone, Default)]
pub struct Original {
    has_mark: bool,
    is_windows: bool,
    is_wrapped: bool,
    header: Option<Block>,
    blocks: Vec<Block>,
    /// What comes after the last entry
    tail: String,
}

/// What a line is about
#[derive(Clone, Copy, PartialEq)]
enum Part {
    Note,
    Flags,
    Previous,
    Source,
    Text(usize),
    Other,
}

/// Each line with what it is about. Lines in quotes belong to the one before.
fn parts(lines: &[String]) -> Vec<Part> {
    let mut last = Part::Other;
    let of = |line: &String| {
        let mut line = line.trim();
        let old = line.strip_prefix("#~").map(str::trim_start);
        line = old.unwrap_or(line);
        if line.starts_with('"') {
            return last;
        }
        last = match line {
            _ if line.starts_with("#|") || (old.is_some() && line.starts_with('|')) => {
                // What is in quotes after it has the same mark.
                Part::Previous
            }
            _ if line.starts_with("#,") => Part::Flags,
            _ if line.starts_with("#.") || line.starts_with("#:") => Part::Other,
            _ if line.starts_with('#') => Part::Note,
            _ if line.starts_with("msgstr") => {
                let number = line[6..].strip_prefix('[').and_then(|n| n.split_once(']'));
                Part::Text(number.and_then(|(n, _)| n.trim().parse().ok()).unwrap_or(0))
            }
            _ if line.starts_with("msg") => Part::Source,
            _ => Part::Other,
        };
        last
    };
    lines.iter().map(of).collect()
}

/// Only what one changes while translating is different.
fn is_same_source(a: &Entry, b: &Entry) -> bool {
    let plain = |e: &Entry| Entry {
        notes: Vec::new(),
        texts: Vec::new(),
        previous: None,
        is_fuzzy: false,
        ..e.clone()
    };
    plain(a) == plain(b)
}

impl Original {
    pub fn read(text: &str) -> (Self, Document) {
        let mut original = Self {
            has_mark: text.starts_with('\u{feff}'),
            is_windows: text.lines().next().is_some() && text.contains("\r\n"),
            ..Self::default()
        };
        let all: Vec<&str> = text
            .trim_start_matches('\u{feff}')
            .split_inclusive('\n')
            .collect();
        let mut start = 0;
        let document = Document::read_with(text, |entry, end| {
            let empty = all[start..end].iter().take_while(|l| l.trim().is_empty());
            let empty = start + empty.count();
            let block = Block {
                lead: all[start..empty].concat(),
                lines: all[empty..end].iter().map(|l| (*l).to_owned()).collect(),
                entry: entry.clone(),
            };
            start = end;
            if entry.id.is_empty() && entry.context.is_none() {
                original.header = Some(block);
            } else {
                original.blocks.push(block);
            }
        });
        original.tail = all[start.min(all.len())..].concat();
        original.is_wrapped = original.blocks.iter().any(Block::is_wrapped);
        (original, document)
    }

    /// The document with everything that is the same as it was in the file
    pub fn write(&self, document: &Document) -> String {
        let mut out = String::new();
        if self.has_mark {
            out.push('\u{feff}');
        }
        let header = Entry {
            notes: document.notes.clone(),
            texts: vec![
                document
                    .header
                    .iter()
                    .map(|(k, v)| format!("{k}: {v}\n"))
                    .collect(),
            ],
            ..Entry::default()
        };
        match &self.header {
            Some(block) => {
                let mut header = header;
                header.flags.clone_from(&block.entry.flags);
                // A template says with it that it has no language yet.
                header.is_fuzzy = block.entry.is_fuzzy && document.field("Language").is_none();
                if fields(&block.entry) == document.header {
                    header.texts.clone_from(&block.entry.texts);
                    header.is_fuzzy = block.entry.is_fuzzy;
                }
                out += &block.lead;
                out += &self.changed(block, &header);
            }
            None if document.header.is_empty() && document.notes.is_empty() => {}
            None => self.add(&mut out, &header),
        }
        let mut known: HashMap<(Key, bool), VecDeque<&Block>> = HashMap::new();
        for block in &self.blocks {
            let key = (block.entry.key(), block.entry.is_obsolete);
            known.entry(key).or_default().push_back(block);
        }
        for entry in &document.entries {
            let key = (entry.key(), entry.is_obsolete);
            let block = known.get_mut(&key).and_then(VecDeque::pop_front);
            if !out.is_empty() && !out.ends_with('\n') {
                out += self.end();
            }
            let lead = block.map_or("", |b| &b.lead);
            // The one before could have been the last one, or the first.
            let is_start = out.trim_start_matches('\u{feff}').is_empty();
            match lead {
                "" if !is_start && block.is_none_or(|b| !b.follows(&self.blocks)) => {
                    out += self.end();
                }
                lead => out += lead,
            }
            match block {
                Some(block) if block.entry == *entry => out.extend(block.lines.iter().cloned()),
                Some(block) if is_same_source(&block.entry, entry) => {
                    out += &self.changed(block, entry);
                }
                _ => self.add(&mut out, entry),
            }
        }
        if !self.tail.is_empty() {
            if !out.is_empty() && !out.ends_with('\n') {
                out += self.end();
            }
            out += &self.tail;
        }
        out
    }

    fn end(&self) -> &'static str {
        if self.is_windows { "\r\n" } else { "\n" }
    }

    /// A new one
    fn add(&self, out: &mut String, entry: &Entry) {
        let mut text = String::new();
        // Writing to memory doesn't fail.
        let _ = entry.write(&mut text);
        *out += &self.with_ends(&text);
    }

    fn with_ends(&self, text: &str) -> String {
        match self.is_windows {
            true => text.replace('\n', "\r\n"),
            false => text.to_owned(),
        }
    }

    /// The lines of a block, with those exchanged that are about something else now
    fn changed(&self, block: &Block, entry: &Entry) -> String {
        let old = &block.entry;
        if old == entry {
            return block.lines.concat();
        }
        let parts = parts(&block.lines);
        let start = if entry.is_obsolete { "#~ " } else { "" };
        let mut out = String::new();
        let mut text = String::new();
        if old.notes != entry.notes {
            for note in &entry.notes {
                text += format!("# {note}").trim_end();
                text.push('\n');
            }
        }
        out += &self.with_ends(&text);
        let has_other_flags = old.is_fuzzy != entry.is_fuzzy;
        let has_other_previous = old.previous != entry.previous;
        let mut flags = String::new();
        if has_other_flags {
            let fuzzy = entry.is_fuzzy.then_some("fuzzy");
            let all = fuzzy.into_iter().chain(entry.flags.iter().map(|f| &**f));
            let all: Vec<&str> = all.collect();
            if !all.is_empty() {
                flags = self.with_ends(&format!("#, {}\n", all.join(", ")));
            }
        }
        let mut previous = String::new();
        if has_other_previous && let Some(text) = &entry.previous {
            let start = if entry.is_obsolete { "#~| " } else { "#| " };
            previous = self.with_ends(&self.field(start, "msgid", text));
        }
        let has_other_count = old.texts.len() != entry.texts.len();
        let mut texts: Vec<bool> = vec![false; entry.texts.len()];
        for (line, part) in block.lines.iter().zip(parts) {
            match part {
                Part::Note if old.notes != entry.notes => continue,
                Part::Flags if has_other_flags => {
                    out += &std::mem::take(&mut flags);
                    continue;
                }
                Part::Previous if has_other_previous => continue,
                Part::Source => {
                    out += &std::mem::take(&mut flags);
                    out += &std::mem::take(&mut previous);
                }
                Part::Text(n) => {
                    let new = entry.texts.get(n);
                    if has_other_count || new != old.texts.get(n) {
                        if let (Some(new), Some(is_there)) = (new, texts.get_mut(n))
                            && !has_other_count
                            && !std::mem::replace(is_there, true)
                        {
                            let word = entry.word(n);
                            out += &self.with_ends(&self.field(start, &word, new));
                        }
                        continue;
                    }
                }
                _ => {}
            }
            out += line;
        }
        if has_other_count {
            if !out.ends_with('\n') {
                out += self.end();
            }
            for (n, text) in entry.texts.iter().enumerate() {
                out += &self.with_ends(&self.field(start, &entry.word(n), text));
            }
        }
        out
    }

    /// In lines as long as the others in this file
    fn field(&self, start: &str, word: &str, text: &str) -> String {
        let mut out = String::new();
        let first = start.chars().count() + word.len() + 3 + escape(text).chars().count();
        if !self.is_wrapped || text.contains('\n') && !is_any_long(text) || first <= WIDTH {
            let _ = field(&mut out, start, word, text);
            return out;
        }
        out += &format!("{start}{word} \"\"\n");
        let most = WIDTH - 2;
        for line in text.split_inclusive('\n') {
            let mut now = String::new();
            for word in line.split_inclusive(' ') {
                let word = escape(word);
                if !now.is_empty() && now.chars().count() + word.chars().count() > most {
                    out += &format!("{start}\"{now}\"\n");
                    now.clear();
                }
                now += &word;
            }
            out += &format!("{start}\"{now}\"\n");
        }
        out
    }
}

fn is_any_long(text: &str) -> bool {
    text.lines().any(|l| escape(l).chars().count() + 4 > WIDTH)
}

impl Entry {
    /// What is before the text of a form
    fn word(&self, form: usize) -> String {
        match self.plural {
            Some(_) => format!("msgstr[{form}]"),
            None => "msgstr".to_owned(),
        }
    }
}

impl Block {
    /// Whether there is another one right before it, without an empty line
    fn follows(&self, all: &[Self]) -> bool {
        self.lead.is_empty() && all.first().is_none_or(|first| !std::ptr::eq(first, self))
    }

    /// Whether texts without a line break have several lines
    fn is_wrapped(&self) -> bool {
        let count = self.lines.iter().filter(|l| {
            let line = l.trim().trim_start_matches("#~").trim_start();
            line.starts_with('"')
        });
        let all = [Some(&self.entry.id), self.entry.plural.as_ref()];
        let all = all.into_iter().flatten().chain(&self.entry.texts);
        let usual = all.map(|t| t.split_inclusive('\n').count()).sum::<usize>();
        count.count() > usual
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FILE: &str = r##"# Someone’s file
# Copyright
#, fuzzy
msgid ""
msgstr ""
"Language: de\n"
"X-Odd:  two  spaces\n"

#
#  A note
#. A comment
#: a.c:1 b.c:2
#: c.c:3
#, c-format, fuzzy
#| msgctxt "x"
#| msgid "Was"
msgid "One"
msgstr "Eins"
msgid "right after"
msgstr "gleich danach"


msgid ""
"A text that is so long that it was broken into several lines by the program "
"that wrote it"
msgstr ""

msgid "{count} file"
msgid_plural "{count} files"
msgstr[0] "eine Datei"
msgstr[1] "{count} Dateien"

#~ msgid "Old"
#~ msgstr "Alt"

# The end
"##;

    fn with(text: &str, change: impl FnOnce(&mut Document)) -> String {
        let (original, mut document) = Original::read(text);
        assert_eq!(document, Document::read(text));
        change(&mut document);
        let out = original.write(&document);
        // What was written is what was meant.
        let mut again = Document::read(&out);
        again.notes.clone_from(&document.notes);
        assert_eq!(again, document);
        out
    }

    #[test]
    fn a_file_stays_as_it_is() {
        for text in [
            FILE.to_owned(),
            FILE.replace('\n', "\r\n"),
            format!("\u{feff}{FILE}"),
            FILE.trim_end().to_owned(),
            "msgid \"a\"\nmsgstr \"b\"".to_owned(),
            String::new(),
        ] {
            assert_eq!(with(&text, |_| ()), text);
        }
    }

    #[test]
    fn only_what_was_changed_is_written() {
        let out = with(FILE, |d| d.entries[1].texts[0] = "direkt danach".into());
        assert_eq!(out, FILE.replace("gleich danach", "direkt danach"));

        let out = with(FILE, |d| {
            d.entries[0].is_fuzzy = false;
            d.entries[0].previous = None;
        });
        let expected = FILE
            .replace("#, c-format, fuzzy", "#, c-format")
            .replace("#| msgctxt \"x\"\n#| msgid \"Was\"\n", "");
        assert_eq!(out, expected);

        let out = with(FILE, |d| {
            d.entries[1].is_fuzzy = true;
            d.entries[1].notes = vec!["Why?".into()];
        });
        let now = "# Why?\n#, fuzzy\nmsgid \"right after\"";
        assert_eq!(out, FILE.replace("msgid \"right after\"", now));

        let windows = FILE.replace('\n', "\r\n");
        let out = with(&windows, |d| d.entries[3].texts[0] = "1 Datei".into());
        assert_eq!(out, windows.replace("eine Datei", "1 Datei"));
    }

    #[test]
    fn long_lines_are_broken_as_before() {
        let long = "Ein Text, der so lang ist, dass er von dem Programm, das ihn geschrieben hat, umgebrochen wurde";
        let out = with(FILE, |d| d.entries[2].texts[0] = long.into());
        assert!(
            out.contains("msgstr \"\"\n\"Ein Text, der so lang ist, dass"),
            "{out}"
        );
        assert!(out.lines().all(|l| l.chars().count() <= WIDTH), "{out}");
        // Ours aren't.
        let plain = "msgid \"a\"\nmsgstr \"\"\n";
        let out = with(plain, |d| d.entries[0].texts[0] = long.into());
        assert_eq!(out.lines().count(), 2);
    }

    #[test]
    fn a_new_header_and_new_forms() {
        let out = with(FILE, |d| {
            d.set_field("Language", "ar");
            d.entries[3].texts = vec!["x".into(); 3];
        });
        assert!(
            out.contains("# Copyright\nmsgid \"\"\nmsgstr \"\"\n\"Language: ar\\n\"\n"),
            "{out}"
        );
        assert!(
            out.contains("msgid_plural \"{count} files\"\nmsgstr[0] \"x\"\nmsgstr[1] \"x\"\nmsgstr[2] \"x\"\n\n#~"),
            "{out}"
        );
        let entry = Entry {
            id: "New".into(),
            texts: vec!["Neu".into()],
            ..Entry::default()
        };
        let out = with("msgid \"a\"\nmsgstr \"b\"", |d| d.entries.push(entry));
        assert_eq!(
            out,
            "msgid \"a\"\nmsgstr \"b\"\n\nmsgid \"New\"\nmsgstr \"Neu\"\n"
        );
    }
}
