//! Talking to the other processes.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::Prop;
use byo::emitter::Emitter;

/// Everything that goes to stdout.
pub struct Out {
    to: Box<dyn Write>,
    /// The next sequence number of each kind of event or request.
    sequences: HashMap<&'static str, u64>,
}

impl Out {
    pub fn new(to: impl Write + 'static) -> Self {
        Self {
            to: Box::new(to),
            sequences: HashMap::new(),
        }
    }

    /// Send commands that take effect together.
    pub fn batch(&mut self, f: impl FnOnce(&mut Emitter<&mut dyn Write>) -> io::Result<()>) {
        let mut bytes = Vec::new();
        let result = f(&mut Emitter::new(&mut bytes as &mut dyn Write));
        if bytes.is_empty() {
            return;
        }
        let result = result.and_then(|()| Emitter::new(&mut self.to).frame(|em| em.raw(&bytes)));
        if let Err(e) = result {
            // Nobody is there any more.
            tracing::error!("can't write to stdout: {e}");
            std::process::exit(1);
        }
    }

    pub fn next(&mut self, kind: &'static str) -> u64 {
        let next = self.sequences.entry(kind).or_default();
        *next += 1;
        *next - 1
    }

    pub fn message(&mut self, kind: &str, target: &str, props: &[Prop]) {
        self.batch(|em| em.message(kind, target, props));
    }
}

pub fn prop<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

/// Text as it can be sent to Wayland clients: without null characters, and not much more than
/// `most` bytes, as a message can only have 4096.
pub fn clean(text: &str, most: usize) -> String {
    let text = &text[..text.floor_char_boundary(most)];
    text.replace('\0', "")
}

pub fn flag(props: &[Prop], name: &str) -> bool {
    props.iter().any(|p| match p {
        Prop::Boolean { key } => key == name,
        Prop::Value { key, value } => key == name && value != "false",
        Prop::Remove { .. } => false,
    })
}

pub fn number(props: &[Prop], name: &str) -> Option<f64> {
    prop(props, name)?.parse().ok()
}

/// A length, as `left` or `width` take them.
pub fn length(name: &'static str, value: f64) -> Prop {
    Prop::val(name, format!("{value}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_for_clients() {
        assert_eq!(clean("a\0b\0", 10), "ab");
        assert_eq!(clean("日本", 4), "日", "not half a character");
        assert_eq!(clean("日本", 100), "日本");
    }
}
