//! Property lists, which programs of macOS write if one asks them to.

use std::collections::HashMap;

use roxmltree::{Document, Node, ParsingOptions};

#[derive(Debug, Clone, PartialEq)]
pub enum Plist {
    Dict(HashMap<String, Plist>),
    Array(Vec<Plist>),
    Text(String),
    Number(f64),
    /// Sizes of disks don't fit into the other one exactly.
    Integer(u64),
    Bool(bool),
}

/// More would only be a mistake.
const DEEPEST: usize = 32;

fn read(node: Node, depth: usize) -> Option<Plist> {
    if depth > DEEPEST {
        return None;
    }
    let text = || node.text().unwrap_or_default();
    let children = || node.children().filter(Node::is_element);
    Some(match node.tag_name().name() {
        "dict" => {
            let mut all = HashMap::new();
            let mut children = children();
            while let (Some(key), Some(value)) = (children.next(), children.next()) {
                if let Some(value) = read(value, depth + 1) {
                    all.insert(key.text().unwrap_or_default().to_owned(), value);
                }
            }
            Plist::Dict(all)
        }
        "array" => Plist::Array(children().filter_map(|c| read(c, depth + 1)).collect()),
        "integer" => match text().trim().parse() {
            Ok(number) => Plist::Integer(number),
            Err(_) => Plist::Number(text().trim().parse().ok()?),
        },
        "real" => Plist::Number(text().trim().parse().ok()?),
        "true" => Plist::Bool(true),
        "false" => Plist::Bool(false),
        // Dates and data as they are written
        _ => Plist::Text(text().to_owned()),
    })
}

impl Plist {
    pub fn parse(data: &[u8]) -> Option<Self> {
        let text = std::str::from_utf8(data).ok()?;
        // There can be other lines before it.
        let text = &text[text.find("<?xml")?..];
        let options = ParsingOptions {
            // All of them have one.
            allow_dtd: true,
            nodes_limit: 1_000_000,
            ..ParsingOptions::default()
        };
        let document = Document::parse_with_options(text, options).ok()?;
        let root = document.root_element();
        read(root.children().find(Node::is_element)?, 0)
    }

    pub fn get(&self, name: &str) -> Option<&Self> {
        match self {
            Self::Dict(all) => all.get(name),
            _ => None,
        }
    }

    pub fn text(&self, name: &str) -> String {
        match self.get(name) {
            Some(Self::Text(text)) => text.trim().to_owned(),
            _ => String::new(),
        }
    }

    pub fn bytes(&self, name: &str) -> Option<u64> {
        match self.get(name)? {
            Self::Integer(number) => Some(*number),
            _ => None,
        }
    }

    pub fn is(&self, name: &str) -> bool {
        self.get(name) == Some(&Self::Bool(true))
    }

    pub fn list(&self, name: &str) -> &[Self] {
        match self.get(name) {
            Some(Self::Array(all)) => all,
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_one() {
        let text = br#"Some words first
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Name</key><string>A &amp; B</string>
	<key>Size</key><integer>1000204886016</integer>
	<key>Below</key><integer>-1</integer>
	<key>Yes</key><true/>
	<key>All</key><array><dict><key>x</key><string>1</string></dict><dict/></array>
	<key>Empty</key><string></string>
</dict>
</plist>"#;
        let all = Plist::parse(text).unwrap();
        assert_eq!(all.text("Name"), "A & B");
        assert_eq!(all.bytes("Size"), Some(1_000_204_886_016));
        assert_eq!(all.bytes("Below"), None);
        assert!(all.is("Yes") && !all.is("Name"));
        assert_eq!(all.list("All").len(), 2);
        assert_eq!(all.list("All")[0].text("x"), "1");
        assert_eq!(all.text("Empty"), "");
        assert_eq!(Plist::parse(b"no"), None);
        assert_eq!(Plist::parse(b"<?xml version=\"1.0\"?><plist>"), None);
    }
}
