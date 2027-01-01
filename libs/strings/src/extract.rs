//! Finding the texts in the source of a program: what is in `tr!`, `trc!`, `trn!` and `tr_later!`, and what should be.

use proc_macro2::{Delimiter, Group, TokenStream, TokenTree};

use crate::document::Entry;

/// A literal that looks like text for people, but isn't marked
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unmarked {
    pub line: usize,
    pub text: String,
}

#[derive(Debug, Default)]
pub struct Found {
    pub entries: Vec<Entry>,
    pub unmarked: Vec<Unmarked>,
    /// What can't be read, with the line
    pub mistakes: Vec<String>,
}

/// A comment with this right before a text is for whoever translates it.
const MARK: &str = "Translators:";
/// What makes a text, so that a comment before it isn't for the next one, too
const MACROS: [&str; 5] = ["tr!(", "trc!(", "trn!(", "tr_later!(", "trc_later!("];
/// A line with this comment, or after it, has nothing for people.
const NOT_TEXT: &str = "Not translated";

/// Macros whose texts only developers read, or whose text isn't translated
const INTERNAL: [&str; 22] = [
    "debug",
    "info",
    "warn",
    "error",
    "trace",
    "panic",
    "assert",
    "assert_eq",
    "assert_ne",
    "debug_assert",
    "debug_assert_eq",
    "unreachable",
    "todo",
    "unimplemented",
    "eprintln",
    "println",
    "print",
    "eprint",
    "matches",
    "concat",
    "env",
    "include_str",
];
/// The same for functions
const FUNCTIONS: [&str; 4] = ["expect", "expect_err", "context_of_error", "sf"];

pub fn extract(file: &str, source: &str) -> Found {
    let mut found = Found::default();
    let tokens: TokenStream = match source.parse() {
        Ok(tokens) => tokens,
        Err(e) => {
            found.mistakes.push(format!("{file}: {e}"));
            return found;
        }
    };
    let lines: Vec<&str> = source.lines().collect();
    let mut reader = Reader {
        file,
        lines: &lines,
        found: &mut found,
    };
    reader.walk(tokens);
    found
}

struct Reader<'a> {
    file: &'a str,
    lines: &'a [&'a str],
    found: &'a mut Found,
}

/// The value of a token that is a string
fn string(token: &TokenTree) -> Option<String> {
    let TokenTree::Literal(literal) = token else {
        return None;
    };
    let text = literal.to_string();
    if !text.starts_with('"') && !text.starts_with("r\"") && !text.starts_with("r#") {
        return None;
    }
    syn::parse_str::<syn::LitStr>(&text).ok().map(|l| l.value())
}

fn is_punct(token: Option<&TokenTree>, c: char) -> bool {
    matches!(token, Some(TokenTree::Punct(p)) if p.as_char() == c)
}

impl Reader<'_> {
    fn walk(&mut self, tokens: TokenStream) {
        let all: Vec<TokenTree> = tokens.into_iter().collect();
        let mut i = 0;
        while i < all.len() {
            // Attributes, also comments for documentation
            if is_punct(all.get(i), '#') {
                let is_inner = is_punct(all.get(i + 1), '!');
                let at = i + 1 + usize::from(is_inner);
                if let Some(TokenTree::Group(group)) = all.get(at)
                    && group.delimiter() == Delimiter::Bracket
                {
                    i = at + 1;
                    let text = group.stream().to_string().replace(' ', "");
                    if text == "test" || text == "cfg(test)" || text.starts_with("cfg(all(test") {
                        i = after_item(&all, i);
                    }
                    continue;
                }
            }
            if let TokenTree::Ident(name) = &all[i] {
                let name = name.to_string();
                if is_punct(all.get(i + 1), '!')
                    && let Some(TokenTree::Group(group)) = all.get(i + 2)
                {
                    self.call(&name, group);
                    i += 3;
                    continue;
                }
                if FUNCTIONS.contains(&&*name)
                    && matches!(all.get(i + 1), Some(TokenTree::Group(_)))
                {
                    i += 2;
                    continue;
                }
            }
            match &all[i] {
                TokenTree::Group(group) => self.walk(group.stream()),
                token => self.literal(token),
            }
            i += 1;
        }
    }

    fn call(&mut self, name: &str, group: &Group) {
        let line = group.span_open().start().line;
        let inside: Vec<TokenTree> = group.stream().into_iter().collect();
        // `tr_later!("noun", "Archive")`
        let has_context = name.starts_with("trc")
            || name == "tr_later" && inside.get(2).and_then(string).is_some();
        let texts = match name {
            "tr_later" if has_context => 2,
            "tr" | "tr_later" => 1,
            "trc" | "trc_later" | "trn" => 2,
            _ if INTERNAL.contains(&name) => return,
            _ => return self.walk(group.stream()),
        };
        // `tr!(@ …)` in the macro itself
        if is_punct(inside.first(), '@') || is_punct(inside.first(), '$') {
            return;
        }
        let mut read = Vec::new();
        for n in 0..texts {
            match inside.get(n * 2).and_then(string) {
                Some(text) => read.push(text),
                None => {
                    let mistake = format!("{}:{line}: {name}! needs a literal", self.file);
                    return self.found.mistakes.push(mistake);
                }
            }
        }
        // Names can be given to what is put in with other texts.
        let rest = inside.into_iter().skip(texts * 2 - 1);
        self.walk(rest.collect());
        let mut read = read.into_iter();
        let mut next = || read.next().unwrap_or_default();
        let context = has_context.then(&mut next);
        let id = next();
        let plural = (name == "trn").then(next);
        if !crate::checks::is_valid("en", &id) {
            let mistake = format!("{}:{line}: a mistake in the braces of {id:?}", self.file);
            self.found.mistakes.push(mistake);
        }
        self.found.entries.push(Entry {
            context,
            id,
            plural,
            comments: self.comment(line),
            places: vec![self.file.to_owned()],
            ..Entry::default()
        });
    }

    /// The comment for translators before a line, which can have several lines itself. There can be a line of code between, as in
    /// `val(\n"label",\ntr!(…)`.
    fn comment(&self, line: usize) -> Vec<String> {
        for start in (line.saturating_sub(4)..line.saturating_sub(1)).rev() {
            let Some(text) = self.lines.get(start).map(|l| l.trim()) else {
                continue;
            };
            let Some(text) = text.strip_prefix("//") else {
                if text.ends_with([';', '}']) || MACROS.iter().any(|t| text.contains(t)) {
                    break;
                }
                continue;
            };
            // To the line that it starts with
            let mut all = vec![text.trim().to_owned()];
            let mut at = start;
            while !all[0].starts_with(MARK) && at > 0 {
                at -= 1;
                match self.lines[at].trim().strip_prefix("//") {
                    Some(text) => all.insert(0, text.trim().to_owned()),
                    None => break,
                }
            }
            if let Some(first) = all[0].strip_prefix(MARK) {
                all[0] = first.trim().to_owned();
                return vec![all.join(" ")];
            }
            break;
        }
        Vec::new()
    }

    fn literal(&mut self, token: &TokenTree) {
        let Some(text) = string(token) else {
            return;
        };
        let line = token.span().start().line;
        let has = |n: usize| self.lines.get(n).is_some_and(|l| l.contains(NOT_TEXT));
        if has(line.wrapping_sub(1)) || has(line.wrapping_sub(2)) {
            return;
        }
        if has_label(&text) {
            self.found.mistakes.push(format!(
                "{}:{line}: the label in {text:?} can't be translated",
                self.file
            ));
        } else if is_text(&text) {
            self.found.unmarked.push(Unmarked { line, text });
        }
    }
}

/// Where the next item begins
fn after_item(all: &[TokenTree], mut i: usize) -> usize {
    while let Some(token) = all.get(i) {
        i += 1;
        match token {
            TokenTree::Group(g) if g.delimiter() == Delimiter::Brace => break,
            TokenTree::Punct(p) if p.as_char() == ';' => break,
            _ => {}
        }
    }
    i
}

/// Classes such as `w-full flex-row`, which also begin with a capital letter or have many words
fn is_class(text: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let is_one =
        |w: &&&str| w.contains(['-', ':', '_', '=', '[']) && w.chars().all(|c| !c.is_uppercase());
    words.iter().filter(is_one).count() * 3 > words.len()
}

/// Names of keys, which programs know and people don't see
const KEYS: [&str; 23] = [
    "Escape",
    "Enter",
    "Backspace",
    "Tab",
    "Meta",
    "Control",
    "Alt",
    "Shift",
    "Backslash",
    "Slash",
    "Semicolon",
    "Period",
    "Comma",
    "Minus",
    "Equal",
    "Quote",
    "Backquote",
    "Latn",
    "Hant",
    "Hans",
    "MMM y",
    "MMMM y",
    "Cyrl",
];

/// Whether there is a label in it that people see, as in `archive=Archive`: the options of a menu, columns of a list and so on
fn has_label(text: &str) -> bool {
    let is_one = |line: &str| {
        let Some((key, label)) = line.split_once('=') else {
            return false;
        };
        let word: String = label.chars().take_while(|c| c.is_alphabetic()).collect();
        let is_key = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
        let mut letters = word.chars();
        key.starts_with(|c: char| c.is_ascii_lowercase())
            && key.chars().all(is_key)
            && letters.next().is_some_and(char::is_uppercase)
            && word.chars().count() > 1
            && letters.all(char::is_lowercase)
    };
    text.lines().any(is_one)
}

/// Whether it looks like something for people: words that begin with a capital letter, and aren't names of types and so on
fn is_text(text: &str) -> bool {
    let text = text.trim_start_matches(['“', '(', '…', ' ']);
    if is_class(text) || KEYS.contains(&text) {
        return false;
    }
    let mut letters = text.chars();
    let starts = letters.next().is_some_and(char::is_uppercase);
    let has_small = text.chars().any(char::is_lowercase);
    let first = text.split(' ').next().unwrap_or_default();
    // `GetCapabilities`, `Content-Type`, `org.example.App`
    let is_name = !text.contains(' ')
        && (first.chars().skip(1).any(char::is_uppercase)
            || first.contains(['-', '_', '.', ':', '/', '=', '<', '\\', '+']));
    // A sentence with something put in, or that goes on in small letters
    let goes_on = text.split(' ').count() > 3
        && text
            .chars()
            .filter(|c| c.is_alphabetic() || *c == ' ')
            .count()
            * 10
            > text.chars().count() * 8
        && !text.contains(['=', '/', '%', '#', '$']);
    (starts && has_small && !is_name && text.chars().count() > 1)
        || (goes_on && text.contains(char::is_alphabetic))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = r#"
//! Something About This
#[doc = "Not This"]
fn draw() {
    // Translators: what someone sees
    // when there is nothing
    let a = tr!("Nothing Here");
    let b = tr!("Delete {name}?", name = tr!("This"));
    // Just for us
    // Translators: only for the first of them
    let c = [
        trn!("{count} a", "{count} b", 5),
        tr!("Next"),
    ];
    vec![trc!("verb", "Open"), byo_kit::tr!("two \
        lines")];
    page.text("id", "Forgotten Text", "");
    page.text("id", "Forgotten Text", ""); // Not translated
    tracing::info!("It Has Started");
    x.expect("There is one");
    val("org.Example", "Content-Type");
}
const ALL: [&str; 2] = [tr_later!("Later"), tr_later!("noun", "Archive")];
#[cfg(test)]
mod tests {
    const A: &str = "In A Test";
}
fn more() { tr!(name); }
"#;

    #[test]
    fn what_is_marked() {
        let found = extract("src/a.rs", SOURCE);
        let ids: Vec<_> = found.entries.iter().map(|e| &*e.id).collect();
        assert_eq!(
            ids,
            [
                "Nothing Here",
                "This",
                "Delete {name}?",
                "{count} a",
                "Next",
                "Open",
                "two lines",
                "Later",
                "Archive"
            ]
        );
        let first = &found.entries[0];
        assert_eq!(first.comments, ["what someone sees when there is nothing"]);
        assert_eq!(first.places, ["src/a.rs"]);
        assert_eq!(found.entries[3].comments, ["only for the first of them"]);
        assert!(found.entries[4].comments.is_empty());
        assert_eq!(found.entries[3].plural.as_deref(), Some("{count} b"));
        assert_eq!(found.entries[5].context.as_deref(), Some("verb"));
        assert_eq!(found.entries[7].context, None);
        assert_eq!(found.entries[8].context.as_deref(), Some("noun"));
        assert_eq!(found.mistakes.len(), 1, "{:?}", found.mistakes);
    }

    #[test]
    fn what_is_not() {
        let found = extract("src/a.rs", SOURCE);
        let texts: Vec<_> = found.unmarked.iter().map(|u| (u.line, &*u.text)).collect();
        assert_eq!(texts, [(17, "Forgotten Text")]);
    }

    #[test]
    fn labels_in_options() {
        assert!(has_label("archive=Archive,sf:archivebox"));
        assert!(has_label("name=Name 4000\nsize=Size 76 right"));
        for text in [
            "bios=BIOS",
            "a=b",
            "name={name} 320",
            "--x=Yes",
            "class=w-4",
            "a = B",
        ] {
            assert!(!has_label(text), "{text}");
        }
    }
}
