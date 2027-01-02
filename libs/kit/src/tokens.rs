//! What is in a `token-field`, such as the people that a mail goes to. See `services/text/FIELDS.md`.
//!
//! The field says what its tokens are, and next to that what is still being typed. Someone who presses “Send” right after typing an
//! address means that one, too, so [`Tokens::all`] has both.

use byo::Prop;

use crate::props::get;

/// A value, and what people read
pub type Token = (String, String);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tokens {
    tokens: Vec<Token>,
    typing: String,
}

/// A line of `values` and `options`. A value with `=` in it can't have another text next to it.
pub fn line(value: &str, label: &str) -> String {
    let clean = |text: &str| text.replace(['\n', '\r'], " ");
    let (value, label) = (clean(value), clean(label));
    match value.contains('=') {
        true => format!("={value}"),
        false if label.is_empty() || label == value => value,
        false => format!("{value}={label}"),
    }
}

fn read(line: &str) -> Token {
    let (value, label) = match line.split_once('=') {
        Some(("", text)) => (text, text),
        Some(parts) => parts,
        None => (line, line),
    };
    (value.to_owned(), label.to_owned())
}

impl Tokens {
    pub fn new(tokens: impl IntoIterator<Item = Token>) -> Self {
        Self {
            tokens: tokens.into_iter().collect(),
            typing: String::new(),
        }
    }

    /// Those that are only a text
    pub fn plain<T: Into<String>>(values: impl IntoIterator<Item = T>) -> Self {
        let twice = |value: T| {
            let value = value.into();
            (value.clone(), value)
        };
        Self::new(values.into_iter().map(twice))
    }

    /// An `!input` or `!change` of the field. Returns whether it is another one now.
    pub fn take(&mut self, props: &[Prop]) -> bool {
        let old = self.clone();
        match (get(props, "values"), get(props, "value")) {
            (Some(values), _) => {
                let lines = values.lines().filter(|l| !l.is_empty());
                self.tokens = lines.map(read).collect();
            }
            (None, Some(value)) => value.clone_into(&mut self.typing),
            (None, None) => {}
        }
        *self != old
    }

    /// For the prop `values`, without what is being typed
    pub fn values(&self) -> String {
        let lines = self.tokens.iter().map(|(value, label)| line(value, label));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// What is being typed
    pub fn typing(&self) -> &str {
        &self.typing
    }

    /// All of them, and what is being typed as the last one
    pub fn all(&self) -> impl Iterator<Item = (&str, &str)> {
        let typing = Some(self.typing.trim()).filter(|t| !t.is_empty());
        let tokens = self.tokens.iter().map(|(a, b)| (a.as_str(), b.as_str()));
        tokens.chain(typing.map(|t| (t, t)))
    }

    /// The values of all of them, as a list with `between` between them
    pub fn join(&self, between: &str) -> String {
        self.all().map(|(v, _)| v).collect::<Vec<_>>().join(between)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::out::val;

    #[test]
    fn what_was_typed_counts() {
        let mut tokens = Tokens::plain(["a"]);
        assert!(tokens.take(&[val("value", "b ")]));
        assert_eq!((tokens.values().as_str(), &*tokens.join(",")), ("a", "a,b"));
        // First, there is no text any more, and then a token.
        tokens.take(&[val("value", "")]);
        assert!(tokens.take(&[val("values", "a\nb@c=Bo")]));
        assert!(!tokens.take(&[val("values", "a\nb@c=Bo")]));
        let all: Vec<_> = tokens.all().collect();
        assert_eq!(all, [("a", "a"), ("b@c", "Bo")]);
    }

    #[test]
    fn lines() {
        assert_eq!(line("a@b", "Ana"), "a@b=Ana");
        assert_eq!(line("a=b@c", "Ana"), "=a=b@c");
        assert_eq!(read("=a=b@c"), ("a=b@c".to_owned(), "a=b@c".to_owned()));
        assert_eq!(line("a", ""), "a");
    }
}
