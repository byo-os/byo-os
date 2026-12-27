//! What the pointer looks like on the other screen. It is drawn here, so it moves without waiting for the connection.

use std::collections::VecDeque;
use std::fs::File;
use std::io::Write as _;

use byo::Prop;
use byo::memory::{Stash, path_of};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_remote_frames::messages::Pointer;

/// So many are kept for a compositor that is about to read them.
const KEPT: usize = 4;

pub struct Pointers {
    /// Of the window
    n: u32,
    count: u32,
    /// The `buffer` that is there
    shown: Option<String>,
    /// One that isn't there yet
    new: Option<(String, Vec<Prop>)>,
    /// What `cursor` has to be
    value: String,
    files: VecDeque<File>,
}

impl Pointers {
    pub fn new(n: u32) -> Self {
        Self {
            n,
            count: 0,
            shown: None,
            new: None,
            value: "default".to_owned(),
            files: VecDeque::new(),
        }
    }

    /// The ID for another `buffer`
    pub fn next(&mut self) -> String {
        self.count += 1;
        format!("pointer{}-{}", self.n, self.count)
    }

    pub fn set(&mut self, buffer: Option<(String, Vec<Prop>)>, value: String) {
        self.new = buffer;
        self.value = value;
    }

    pub fn change(&mut self, pointer: &Pointer) {
        match pointer {
            Pointer::Name(name) => {
                // It is something from outside, and only names of CSS make sense here.
                let is_name = name.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
                let name = if is_name && !name.is_empty() {
                    name
                } else {
                    "default"
                };
                self.set(None, name.to_owned());
            }
            Pointer::Picture {
                width,
                height,
                at,
                pixels,
            } => match keep(pixels) {
                Ok(file) => {
                    let id = self.next();
                    let props = vec![
                        val("path", path_of(&file)),
                        val("width", width.to_string()),
                        val("height", height.to_string()),
                        val("format", "argb8888"),
                        val("frame", "1"),
                    ];
                    let value = format!("$buf({id}) {} {}", at.0, at.1);
                    self.files.push_back(file);
                    if self.files.len() > KEPT {
                        self.files.pop_front();
                    }
                    self.set(Some((id, props)), value);
                }
                Err(e) => {
                    tracing::warn!("no memory for the pointer: {e}");
                    self.set(None, "default".to_owned());
                }
            },
        }
    }

    /// Make the `buffer` if there is another one now. Returns what `cursor` has to be.
    pub fn put(&mut self, is_theirs: bool, page: &mut Page) -> String {
        let is_picture = self.value.starts_with("$buf(");
        if let Some((id, props)) = self.new.take() {
            page.put("buffer", &id, &props);
            if let Some(old) = self.shown.replace(id) {
                page.remove("buffer", &old);
            }
        } else if !is_picture && let Some(old) = self.shown.take() {
            page.remove("buffer", &old);
        }
        match is_theirs {
            true => self.value.clone(),
            false => "default".to_owned(),
        }
    }

    pub fn remove(&self, page: &mut Page) {
        if let Some(old) = &self.shown {
            page.remove("buffer", old);
        }
    }
}

fn keep(pixels: &[u8]) -> std::io::Result<File> {
    let mut stash = Stash::new()?;
    stash.write_all(pixels)?;
    stash.into_file()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(pointers: &mut Pointers) -> (String, String) {
        let mut page = Page::new(());
        let value = pointers.put(true, &mut page);
        (value, String::from_utf8(page.commands).unwrap())
    }

    #[test]
    fn names_and_pictures() {
        let mut pointers = Pointers::new(3);
        pointers.change(&Pointer::Name("text".into()));
        assert_eq!(put(&mut pointers), ("text".into(), String::new()));
        pointers.change(&Pointer::Name("$buf(a:b)".into()));
        assert_eq!(put(&mut pointers).0, "default");
        pointers.change(&Pointer::Picture {
            width: 2,
            height: 1,
            at: (1, 0),
            pixels: vec![255; 8],
        });
        let (value, out) = put(&mut pointers);
        assert_eq!(value, "$buf(pointer3-1) 1 0");
        assert!(out.contains("+buffer pointer3-1"), "{out}");
        pointers.change(&Pointer::Name("none".into()));
        assert!(put(&mut pointers).1.contains("-buffer pointer3-1"));
    }
}
