//! What is installed for something of ours, but isn't in the [`list`](super::list), such as a dictionary that someone has copied into its
//! folder. Whoever uses it has an object about it. `byo-components` shows it with the others, and has it removed with
//! `?remove`. See `services/COMPONENTS.md`.

use byo::Prop;

use crate::out::val;
use crate::props::get;

/// The type of the object. `kind` is one of [`KINDS`](super::list::KINDS).
pub const TYPE: &str = "installed-items";

#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    /// Letters, digits, `-` and `_`
    pub id: String,
    pub name: String,
    pub bytes: u64,
}

fn is_id(id: &str) -> bool {
    let is_fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    !id.is_empty() && id.chars().all(is_fine)
}

/// `used_by` is the app that they are for, by its name.
pub fn write(kind: &str, used_by: &str, items: &[Item]) -> Vec<Prop> {
    let lines = |of: fn(&Item) -> String| {
        let all: Vec<String> = items.iter().map(of).collect();
        all.join("\n")
    };
    vec![
        val("kind", kind),
        val("used-by", used_by),
        val("ids", lines(|i| i.id.clone())),
        val("names", lines(|i| i.name.replace(['\n', '\r'], " "))),
        val("sizes", lines(|i| i.bytes.to_string())),
    ]
}

/// Without those whose ID is no good one
pub fn read(props: &[Prop]) -> Vec<Item> {
    let lines = |name| get(props, name).unwrap_or_default().split('\n');
    let (mut names, mut sizes) = (lines("names"), lines("sizes"));
    let all = lines("ids").map(|id| Item {
        id: id.to_owned(),
        name: names.next().unwrap_or_default().to_owned(),
        bytes: sizes.next().and_then(|s| s.parse().ok()).unwrap_or(0),
    });
    all.filter(|i| is_id(&i.id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        let item = |id: &str, name: &str, bytes| Item {
            id: id.into(),
            name: name.into(),
            bytes,
        };
        let all = [item("a_b-1", "A", 5), item("c", "", 0)];
        let props = write("voice", "Speech", &all);
        assert_eq!(get(&props, "kind"), Some("voice"));
        assert_eq!(read(&props), all);
        assert!(read(&write("voice", "Speech", &[])).is_empty());
        assert!(read(&write("voice", "Speech", &[item("a b", "A", 1)])).is_empty());
    }
}
