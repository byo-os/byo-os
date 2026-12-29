//! How far the index of `byo-search` is, see `services/search/SEARCH.md`

use byo::Prop;
use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo_kit::formats;
use byo_kit::objects::text;
use byo_kit::out::SharedOut;

pub const OBSERVED: &str = "search-index";

pub struct Index {
    tree: ObjectTree,
}

impl Index {
    pub fn new() -> Self {
        Self {
            tree: ObjectTree::new(),
        }
    }

    pub fn update(&mut self, command: Command) {
        self.tree.apply(&[command], str::to_owned, |_, _| ());
    }

    pub fn is_there(&self) -> bool {
        !self.tree.objects_of_type(OBSERVED).is_empty()
    }

    pub fn state(&self) -> String {
        let all = self.tree.objects_of_type(OBSERVED);
        let Some(index) = all.first() else {
            return String::new();
        };
        let number = |name| text(index, name).parse().unwrap_or(0);
        match (text(index, "state"), text(index, "reason")) {
            (_, "disk-full") => "Paused because the disk is almost full".into(),
            (_, "no-sandbox") => {
                "Only names are searched, as files can’t be opened safely on this system".into()
            }
            (_, "budget") => {
                "The index is full, so only the names of new files are searched".into()
            }
            ("ready", _) => formats::count(number("files"), "file"),
            (_, "busy") => "Continues when your computer is less busy".into(),
            (_, "low-battery" | "power-saver" | "battery") => {
                "Continues when your computer is charging".into()
            }
            ("paused", _) => "Paused".into(),
            ("starting" | "scanning", _) => "Looking for files…".into(),
            ("indexing", _) => format!("{} remaining", formats::count(number("waiting"), "file")),
            _ => formats::count(number("files"), "file"),
        }
    }

    pub fn rebuild(&self, out: &SharedOut) {
        if let Some(index) = self.tree.objects_of_type(OBSERVED).first() {
            out.batch(|em| em.message("rebuild", &index.id, &[] as &[Prop]));
        }
    }
}
