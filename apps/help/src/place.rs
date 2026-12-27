//! Where someone can be, how that is written as an address, and where they have been.

use std::path::PathBuf;

use crate::manual::Name;

#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    /// One of our pages, by its name
    Topic(String),
    /// All pages in a part of the manual, such as `1`
    Part(char),
    Page(Name),
    File(PathBuf),
    /// There is nothing about what someone wants help with.
    Nothing,
    /// There is no `man` here.
    NoManual,
}

/// What an address is about, before anyone has looked whether that is there
#[derive(Debug, Clone, PartialEq)]
pub enum Address {
    /// The name of one of our pages or an app, and a heading
    Help(String, String),
    /// Such as `ls(1)`
    Manual(String),
    File(PathBuf),
    /// Something that others show
    Other(String),
}

pub fn address(text: &str) -> Option<Address> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    if text.starts_with('/') {
        return Some(Address::File(text.into()));
    }
    // Others put slashes there, as if it was a website.
    let inside = |rest: &str| byo_kit::uri::decode(rest.trim_start_matches('/'));
    let (scheme, rest) = text.split_once(':')?;
    let found = match scheme {
        "help" => {
            let (name, heading) = rest.split_once('#').unwrap_or((rest, ""));
            let name = inside(name);
            let name = name.split(['/', '?']).next().unwrap_or_default().to_owned();
            Address::Help(name, heading.to_owned())
        }
        "man" => Address::Manual(inside(rest)),
        "file" => Address::File(byo_kit::uri::to_paths(text).pop()?),
        // Nothing else that a page says is opened.
        "https" | "http" | "mailto" | "byo-settings" => Address::Other(text.to_owned()),
        _ => return None,
    };
    Some(found)
}

/// How far back one can go
const MOST: usize = 100;

/// A place, and how far it was scrolled when someone left it
#[derive(Debug, Clone, PartialEq)]
pub struct Visit {
    pub place: Place,
    pub at: f64,
}

#[derive(Debug, Default)]
pub struct History {
    visits: Vec<Visit>,
    now: usize,
}

impl History {
    pub fn here(&self) -> Option<&Visit> {
        self.visits.get(self.now)
    }

    /// How far it is scrolled now
    pub fn note(&mut self, at: f64) {
        if let Some(visit) = self.visits.get_mut(self.now) {
            visit.at = at;
        }
    }

    pub fn go(&mut self, place: Place) {
        self.visits.truncate(self.now + 1);
        self.visits.push(Visit { place, at: 0.0 });
        if self.visits.len() > MOST {
            self.visits.remove(0);
        }
        self.now = self.visits.len() - 1;
    }

    pub fn can_go(&self, step: isize) -> bool {
        let to = self.now.checked_add_signed(step);
        to.is_some_and(|to| to < self.visits.len())
    }

    pub fn step(&mut self, step: isize) {
        if self.can_go(step) {
            self.now = self.now.saturating_add_signed(step);
        }
    }
}
