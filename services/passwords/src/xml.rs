//! What is inside of the files. All of it is kept as it is, also what we know nothing about, so
//! that other programs find it again.

use base64::prelude::{BASE64_STANDARD, Engine};
use byo_kit::tr;
use quick_xml::Reader;
use quick_xml::events::Event;
use zeroize::Zeroizing;

use crate::kdbx::{Error, Secret, Stream};

/// Deeper files are made to break something.
const DEEPEST: usize = 256;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Node {
    pub name: String,
    /// Without `Protected`
    attributes: Vec<(String, String)>,
    pub text: Zeroizing<String>,
    /// It is hidden in the file.
    pub is_secret: bool,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_owned(),
            ..Self::default()
        }
    }

    pub fn with_text(name: &str, text: &str) -> Self {
        let mut node = Self::new(name);
        text.clone_into(&mut node.text);
        node
    }

    pub fn with(name: &str, children: Vec<Node>) -> Self {
        Self {
            children,
            ..Self::new(name)
        }
    }

    pub fn all<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a Node> {
        self.children.iter().filter(move |c| c.name == name)
    }

    pub fn child(&self, name: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.name == name)
    }

    /// The text of a child
    pub fn get(&self, name: &str) -> &str {
        self.child(name).map_or("", |c| c.text.as_str())
    }

    pub fn attribute(&self, name: &str) -> Option<&str> {
        let found = self.attributes.iter().find(|(n, _)| n == name);
        found.map(|(_, value)| value.as_str())
    }

    pub fn set_attribute(&mut self, name: &str, value: &str) {
        self.attributes.retain(|(n, _)| n != name);
        self.attributes.push((name.to_owned(), value.to_owned()));
    }

    /// A child, which is made if there is none
    pub fn child_mut(&mut self, name: &str) -> &mut Node {
        let at = self.children.iter().position(|c| c.name == name);
        let at = at.unwrap_or_else(|| {
            self.children.push(Node::new(name));
            self.children.len() - 1
        });
        &mut self.children[at]
    }

    pub fn set(&mut self, name: &str, text: &str) {
        let child = self.child_mut(name);
        child.text = Zeroizing::new(text.to_owned());
    }

    pub fn read(xml: &[u8], stream: &mut Stream) -> Result<Self, Error> {
        // Translators: Shown in “The file is damaged (…).”
        let bad = Error::Broken(tr!("invalid contents"));
        let mut reader = Reader::from_reader(xml);
        let mut open: Vec<Node> = Vec::new();
        let start = |tag: &quick_xml::events::BytesStart<'_>| {
            let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
            let mut node = Node::new(&name);
            for attribute in tag.attributes().flatten() {
                let name = String::from_utf8_lossy(attribute.key.as_ref()).into_owned();
                let value = attribute.unescape_value().unwrap_or_default().into_owned();
                match name.as_str() {
                    "Protected" => node.is_secret = value.eq_ignore_ascii_case("true"),
                    _ => node.attributes.push((name, value)),
                }
            }
            node
        };
        loop {
            let done = match reader.read_event() {
                Ok(Event::Start(tag)) => {
                    open.push(start(&tag));
                    if open.len() > DEEPEST {
                        return Err(bad);
                    }
                    continue;
                }
                Ok(Event::Empty(tag)) => start(&tag),
                Ok(Event::End(_)) => {
                    let Some(mut node) = open.pop() else {
                        return Err(bad);
                    };
                    if node.is_secret {
                        node.text = match node.name.as_str() {
                            // An attachment in KDBX 3, which is in Base64 like the others
                            "Binary" => {
                                let bytes = stream.show_bytes(&node.text);
                                Zeroizing::new(BASE64_STANDARD.encode(&*bytes))
                            }
                            _ => stream.show(&node.text),
                        };
                    } else if !node.children.is_empty() && node.text.trim().is_empty() {
                        node.text.clear();
                    }
                    node
                }
                Ok(Event::Text(text)) => {
                    if let (Some(node), Ok(text)) = (open.last_mut(), text.unescape()) {
                        node.text.push_str(&text);
                    }
                    continue;
                }
                Ok(Event::CData(text)) => {
                    if let Some(node) = open.last_mut() {
                        node.text.push_str(&String::from_utf8_lossy(&text));
                    }
                    continue;
                }
                Ok(Event::Eof) | Err(_) => return Err(bad),
                Ok(_) => continue,
            };
            match open.last_mut() {
                Some(parent) => parent.children.push(done),
                None => return Ok(done),
            }
        }
    }

    pub fn write(&self, stream: &mut Stream) -> Secret {
        // As it isn't known how long it gets, there are copies in memory that aren't erased otherwise.
        let mut out = Zeroizing::new(Vec::with_capacity(2 * self.size() + 100));
        out.extend(b"<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n");
        self.write_to(&mut out, stream);
        out
    }

    fn size(&self) -> usize {
        let own = 2 * self.name.len() + self.text.len() * 2 + 32;
        own + self.children.iter().map(Self::size).sum::<usize>()
    }

    fn write_to(&self, out: &mut Secret, stream: &mut Stream) {
        out.push(b'<');
        out.extend(self.name.as_bytes());
        for (name, value) in &self.attributes {
            out.push(b' ');
            out.extend(name.as_bytes());
            out.extend(b"=\"");
            escape(value, out);
            out.push(b'"');
        }
        if self.is_secret {
            out.extend(b" Protected=\"True\"");
        }
        if self.text.is_empty() && self.children.is_empty() {
            out.extend(b"/>");
            return;
        }
        out.push(b'>');
        match self.is_secret {
            true => out.extend(stream.hide(&self.text).as_bytes()),
            false => escape(&self.text, out),
        }
        self.children.iter().for_each(|c| c.write_to(out, stream));
        out.extend(b"</");
        out.extend(self.name.as_bytes());
        out.push(b'>');
    }
}

fn escape(text: &str, out: &mut Secret) {
    for c in text.chars() {
        match c {
            '<' => out.extend(b"&lt;"),
            '>' => out.extend(b"&gt;"),
            '&' => out.extend(b"&amp;"),
            '"' => out.extend(b"&quot;"),
            '\r' => out.extend(b"&#xD;"),
            '\n' | '\t' => out.push(c as u8),
            // XML has no way to say these.
            '\0'..='\x1f' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.extend(c.encode_utf8(&mut [0; 4]).as_bytes()),
        }
    }
}
