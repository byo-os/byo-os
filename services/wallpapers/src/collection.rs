//! Our own selection: photos on Wikimedia Commons that go well with the themes, or look like wallpapers that everyone knows. Only
//! their numbers are here. Who made them and under which license comes from there, each time.

use byo_kit::{tr, tr_later};
use jiff::civil::Date;

use crate::commons;
use crate::source::{Part, Picture, Source, Trouble};

pub struct Collection;

/// How many there are in a part of a list
const COUNT: usize = 50;

/// What each topic is called, and which pages it has: `topic`, `Label`, and numbers in lines below it
const LIST: &str = include_str!("collection.txt");

/// The numbers of the pages in a topic, in the order that we like
fn pages(topic: &str) -> Vec<u64> {
    let mut all = LIST.lines().skip_while(|l| {
        let name = l.strip_prefix('[').and_then(|l| l.strip_suffix(']'));
        name != Some(topic)
    });
    all.next();
    let all = all.take_while(|l| !l.starts_with('['));
    let numbers = all.filter_map(|l| l.split_whitespace().next()?.parse().ok());
    numbers.collect()
}

impl Source for Collection {
    fn name(&self) -> &'static str {
        "collection"
    }

    fn label(&self) -> &'static str {
        tr!("BYO/OS Collection")
    }

    fn host(&self) -> &'static str {
        "commons.wikimedia.org"
    }

    fn family(&self) -> &'static str {
        "wikimedia.org"
    }

    fn topics(&self) -> &'static [(&'static str, &'static str)] {
        TOPICS
    }

    fn first(&self, _topic: &str, _today: Date) -> String {
        "0".into()
    }

    fn list(&self, topic: &str, from: &str, size: (u32, u32)) -> String {
        let from: usize = from.parse().unwrap_or(0);
        let all = pages(topic).into_iter().skip(from).take(COUNT);
        let all: Vec<_> = all.map(|n| n.to_string()).collect();
        commons::query(vec![("pageids", all.join("|"))], size)
    }

    fn small(&self, picture: &Picture) -> String {
        commons::small(picture)
    }

    fn read_list(&self, topic: &str, from: &str, data: &[u8]) -> Result<Part, Trouble> {
        let (_, mut entries) = commons::read_entries(data)?;
        let all = pages(topic);
        let of = |id: &str| id.rsplit('-').next()?.parse::<u64>().ok();
        entries.sort_by_key(|e| all.iter().position(|n| Some(*n) == of(&e.id)));
        for entry in &mut entries {
            entry.id = entry.id.replace("commons", self.name());
            if let Some(picture) = &mut entry.picture {
                picture.id.clone_from(&entry.id);
            }
        }
        let next = from.parse().unwrap_or(0) + COUNT;
        Ok(Part {
            entries,
            next: (next < all.len()).then(|| next.to_string()),
        })
    }
}

/// Names and labels, in the order that they are shown in
const TOPICS: &[(&str, &str)] = &[
    ("familiar", tr_later!("Familiar Places")),
    ("california", tr_later!("California")),
    ("samples", tr_later!("Sample Pictures")),
    ("deserts", tr_later!("Deserts")),
    ("space", tr_later!("sky", "Space")),
    ("weather", tr_later!("Sky and Weather")),
    ("quiet", tr_later!("Quiet Landscapes")),
    ("animals", tr_later!("Animals with Character")),
];
