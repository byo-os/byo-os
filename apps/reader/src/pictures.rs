//! Pictures in texts, and covers. They are read in the background (`work.rs`), and stay for as long as something shows them.

use std::collections::{HashMap, HashSet};

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut};

/// What there is of a picture
#[derive(Debug, Clone, PartialEq)]
pub enum State {
    Loading,
    Ready {
        prop: Prop,
        size: (u32, u32),
    },
    /// It isn't there, or is broken.
    Missing,
    /// It is on a server that nobody has agreed to.
    Blocked,
}

enum Kept {
    Loading,
    Ready(Image, (u32, u32)),
    Missing,
    Blocked,
}

#[derive(Default)]
pub struct Pictures {
    all: HashMap<String, Kept>,
    used: HashSet<String>,
    /// Those that something wants to show, and that nobody has read yet
    wanted: Vec<String>,
}

impl Pictures {
    pub fn get(&mut self, key: &str) -> State {
        self.used.insert(key.to_owned());
        match self.all.get(key) {
            Some(Kept::Ready(image, size)) => State::Ready {
                prop: image.prop("background-image"),
                size: *size,
            },
            Some(Kept::Loading) => State::Loading,
            Some(Kept::Blocked) => State::Blocked,
            Some(Kept::Missing) => State::Missing,
            None => {
                self.wanted.push(key.to_owned());
                self.all.insert(key.to_owned(), Kept::Loading);
                State::Loading
            }
        }
    }

    /// What has to be read now
    pub fn take_wanted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    /// Try those again that aren't there, or weren't allowed.
    pub fn retry(&mut self) {
        self.all
            .retain(|_, k| !matches!(k, Kept::Missing | Kept::Blocked));
    }

    pub fn block(&mut self, key: &str) {
        self.all.insert(key.to_owned(), Kept::Blocked);
    }

    /// It was read. Returns whether somebody still wants it.
    pub fn arrived(
        &mut self,
        key: &str,
        picture: Option<(Picture, (u32, u32))>,
        out: &SharedOut,
    ) -> bool {
        // Nobody has asked for it any more, or it is there already.
        if !matches!(self.all.get(key), Some(Kept::Loading)) {
            return false;
        }
        let kept = match picture {
            Some((picture, size)) => Kept::Ready(out.lock().upload(&picture), size),
            None => Kept::Missing,
        };
        self.all.insert(key.to_owned(), kept);
        true
    }

    /// All commands are sent, so those that weren't used for them can go.
    pub fn sweep(&mut self, out: &SharedOut) {
        let used = std::mem::take(&mut self.used);
        let gone = self.all.extract_if(|key, _| !used.contains(key));
        for (_, kept) in gone {
            if let Kept::Ready(image, _) = kept {
                out.lock().forget(image);
            }
        }
    }
}
