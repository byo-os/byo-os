//! What there is to choose at the side.

use crate::catalog::{Catalog, Counts, Filter, License, Place};
use crate::spdx::{Kind, kind_of};
use byo_kit::tr;

/// How many names there are until someone wants more
const FEW: usize = 15;

#[derive(Debug, Clone, PartialEq)]
pub enum What {
    Place(Place),
    License(License),
    /// By its key
    Holder(String),
    AllHolders,
    /// Only a title for those below it
    Heading,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub what: What,
    pub label: String,
    /// How many there would be with this one
    pub count: Option<usize>,
    pub depth: u8,
    pub is_chosen: bool,
}

pub fn rows(all: &Catalog, counts: &Counts, filter: &Filter, has_all_holders: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    let place = |place: Place, label: &str, count: usize, depth: u8| Row {
        what: What::Place(place),
        label: label.to_owned(),
        count: Some(count),
        depth,
        is_chosen: filter.place == place,
    };
    let heading = |label: &str| Row {
        what: What::Heading,
        label: label.to_owned(),
        count: None,
        depth: 0,
        is_chosen: false,
    };
    rows.push(place(
        Place::Everything,
        tr!("Everything"),
        counts.everything,
        0,
    ));
    for (is_shipped, parent, label, count) in [
        (true, Place::Shipped, "BYO/OS", counts.shipped),
        (
            false,
            Place::Computer,
            tr!("This Computer"),
            counts.computer,
        ),
    ] {
        let sources = counts.sources.iter();
        let sources = sources.filter(|(s, _)| s.is_shipped() == is_shipped);
        let sources = sources.map(|(s, n)| place(Place::Source(*s), s.label(), *n, 1));
        let sources: Vec<_> = sources.collect();
        if !sources.is_empty() || filter.place == parent {
            rows.push(place(parent, label, count, 0));
            rows.extend(sources);
        }
    }
    let license = |license: License, label: &str, count: usize, depth: u8| Row {
        is_chosen: filter.license.as_ref() == Some(&license),
        what: What::License(license),
        label: label.to_owned(),
        count: Some(count),
        depth,
    };
    if !counts.kinds.is_empty() {
        rows.push(heading(tr!("Licenses")));
    }
    let open = match &filter.license {
        Some(License::Kind(kind)) => Some(*kind),
        Some(License::Id(id)) => Some(kind_of(id)),
        None => None,
    };
    for kind in Kind::ALL {
        let of_kind = counts.kinds.iter().find(|(k, _)| *k == kind);
        let of_kind = of_kind.map_or(0, |(_, n)| *n);
        let mut ids = counts
            .ids
            .iter()
            .filter(|(id, _)| kind_of(id) == kind)
            .peekable();
        // A license can be there without anything of its kind, such as in "MIT OR GPL-2.0-only".
        if of_kind == 0 && ids.peek().is_none() && open != Some(kind) {
            continue;
        }
        rows.push(license(License::Kind(kind), kind.label(), of_kind, 1));
        if open == Some(kind) {
            rows.extend(ids.map(|(id, n)| license(License::Id(id.clone()), id, *n, 2)));
        }
    }
    if !counts.holders.is_empty() || filter.holder.is_some() {
        rows.push(heading(tr!("Copyright holders")));
    }
    let holder = |key: &str, count: usize| Row {
        what: What::Holder(key.to_owned()),
        label: all.holder(key).to_owned(),
        count: Some(count),
        depth: 1,
        is_chosen: filter.holder.as_deref() == Some(key),
    };
    let most = if has_all_holders { usize::MAX } else { FEW };
    let shown: Vec<_> = counts.holders.iter().take(most).collect();
    // The chosen one is there, even if it isn't one of the first.
    if let Some(chosen) = &filter.holder
        && !shown.iter().any(|(key, _)| key == chosen)
    {
        let count = counts.holders.iter().find(|(key, _)| key == chosen);
        rows.push(holder(chosen, count.map_or(0, |(_, n)| *n)));
    }
    rows.extend(shown.iter().map(|(key, n)| holder(key, *n)));
    if counts.holders.len() > shown.len() {
        rows.push(Row {
            what: What::AllHolders,
            label: tr!("More…").to_owned(),
            count: Some(counts.holders.len() - shown.len()),
            depth: 1,
            is_chosen: false,
        });
    }
    let mut programs: Vec<_> = counts
        .programs
        .iter()
        .enumerate()
        .filter(|(i, n)| **n > 0 || filter.place == Place::Program(*i))
        .filter_map(|(i, n)| Some((all.programs.get(i)?.label.as_str(), i, *n)))
        .collect();
    programs.sort_by(|a, b| byo_kit::find::compare_names(a.0, b.0));
    if !programs.is_empty() {
        rows.push(heading(tr!("Used in")));
    }
    rows.extend(
        programs
            .iter()
            .map(|(label, i, n)| place(Place::Program(*i), label, *n, 1)),
    );
    rows
}
