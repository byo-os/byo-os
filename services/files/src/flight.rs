//! Files that fly out of stacks and back into them, in views with a `grid-view`. On the desktop, `desk` does
//! that.
//!
//! While there are stacks, the item of a file is always the same one, whichever row the file is in. The list
//! moves it to its place there. Otherwise, items are called like their rows.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use byo::Prop;
use byo_kit::out::{flag, val};

use crate::desk::SETTLE;
use crate::folder::Entry;
use crate::groups::{self, Grouping};
use crate::page::{Files as _, Page};
use crate::view::{Mode, Pane, Row, View};

#[derive(Default)]
pub(crate) struct Flights {
    /// What the items of files are called. Empty if there are no stacks
    numbers: HashMap<PathBuf, usize>,
    /// How many milliseconds an item waits until it moves, and the row that it comes out of
    moves: HashMap<usize, (usize, Option<usize>)>,
    /// What is on its way into a stack, and the path of that
    leaving: HashMap<usize, (Rc<Entry>, PathBuf)>,
    since: Option<Instant>,
    /// Someone has to say when they are there.
    is_restless: bool,
}

impl Flights {
    fn name(&mut self, rows: &[Row]) {
        for row in rows {
            let next = self.numbers.len();
            self.numbers.entry(row.entry.path.clone()).or_insert(next);
        }
    }

    pub(crate) fn has_names(&self) -> bool {
        !self.numbers.is_empty()
    }

    pub(crate) fn is_leaving(&self, item: usize) -> bool {
        self.leaving.contains_key(&item)
    }

    /// Everything is drawn anew, and is there at once.
    pub(crate) fn stop(&mut self) {
        self.moves.clear();
        self.leaving.clear();
        self.since = None;
    }

    /// What the list has to know about an item that is on its way
    pub(crate) fn props(&self, item: usize) -> Vec<Prop> {
        let Some((delay, from)) = self.moves.get(&item) else {
            return Vec::new();
        };
        let places = ["start", "top", "translate-start", "translate-y"];
        let mut props = vec![val("moves", groups::moving(&places, *delay))];
        props.extend(from.map(|row| val("from", row.to_string())));
        props
    }
}

impl Pane {
    /// What the item of a row is called
    pub(crate) fn item(&self, row: usize) -> usize {
        let path = self.rows.get(row).map(|r| &r.entry.path);
        let number = path.and_then(|p| self.flights.numbers.get(p));
        number.copied().unwrap_or(row)
    }

    pub(crate) fn row_with(&self, item: usize) -> Option<usize> {
        if !self.flights.has_names() {
            return Some(item);
        }
        let path = |r: &Row| self.flights.numbers.get(&r.entry.path) == Some(&item);
        self.rows.iter().position(path)
    }
}

impl View {
    fn has_flights(&self) -> bool {
        self.grouping != Grouping::None && self.mode == Mode::Grid && !self.settings.is_desktop
    }

    /// The rows are about to be others. Items keep the names that they have.
    pub(crate) fn name_items(&self, pane: &mut Pane, rows: &[Row]) {
        if self.has_flights() && !pane.flights.has_names() {
            pane.flights.name(rows);
        }
    }

    /// They are others now.
    pub(crate) fn name_new_items(&self, pane: &mut Pane) {
        let Pane { flights, rows, .. } = pane;
        match self.has_flights() {
            true => flights.name(rows),
            false => *flights = Flights::default(),
        }
    }

    /// Have what was in the rows `before` get to where it is now. This is before items are drawn.
    pub(crate) fn fly(&self, pane: &mut Pane, before: &[Row], page: &mut Page) {
        let id = self.pane_id(pane);
        let last = (pane.range.1 + 1).min(pane.rows.len());
        let wanted = pane.range.0.min(last)..last;
        let Pane {
            rows,
            flights,
            made,
            ..
        } = pane;
        // What is in each stack, open or not
        let mut homes: HashMap<&Path, usize> = HashMap::new();
        for (i, row) in rows.iter().enumerate() {
            let files = row.stack.iter().flat_map(|s| &s.files);
            homes.extend(files.map(|f| (&*f.path, i)));
        }
        let there: HashSet<&Path> = rows.iter().map(|r| &*r.entry.path).collect();
        let number = |row: &Row| flights.numbers.get(&row.entry.path).copied();

        let comes = rows[wanted].iter().filter(|r| r.stack.is_none());
        let comes = comes.filter_map(|r| {
            let item = number(r).filter(|n| !made.contains(n))?;
            Some((item, Some(*homes.get(&*r.entry.path)?)))
        });
        let comes: Vec<_> = comes.collect();
        let goes = before.iter().filter(|r| r.stack.is_none());
        let goes = goes.filter_map(|r| {
            let path = &*r.entry.path;
            let item = number(r).filter(|n| made.contains(n) && !there.contains(path))?;
            Some((item, r.entry.clone(), *homes.get(path)?))
        });
        // The last one is the first to go back.
        let mut goes: Vec<_> = goes.collect();
        goes.reverse();

        // What is in a stack that looks different now isn't what was in it.
        let was = |row: &Row| before.iter().find(|r| r.entry.path == row.entry.path);
        let changed = rows.iter().filter(|r| r.stack.is_some());
        let changed = changed.filter(|r| was(r).is_none_or(|old| old.stack != r.stack));
        let changed: Vec<usize> = changed.filter_map(number).collect();

        let mut leaving = std::mem::take(&mut flights.leaving);
        leaving
            .retain(|_, (file, _)| !there.contains(&*file.path) && homes.contains_key(&*file.path));
        // Everything else makes space for them.
        let mut moves: HashMap<_, _> = made.iter().map(|n| (*n, (0, None))).collect();
        let count = comes.len();
        let comes = comes.into_iter().enumerate();
        moves.extend(comes.map(|(i, (item, from))| (item, (groups::delay(i, count), from))));
        let count = goes.len();
        for (i, (item, file, home)) in goes.into_iter().enumerate() {
            moves.insert(item, (groups::delay(i, count), None));
            leaving.insert(item, (file, rows[home].entry.path.clone()));
        }
        for item in changed {
            if made.remove(&item) {
                page.remove("list-item", &format!("{id}-r{item}"));
            }
        }
        (flights.moves, flights.leaving) = (moves, leaving);
        flights.since = Some(Instant::now());
        flights.is_restless = true;
    }

    /// What is on its way into stacks. It is behind everything else.
    pub(crate) fn draw_leaving(&self, pane: &Pane, page: &mut Page) {
        let mut leaving: Vec<_> = pane.flights.leaving.iter().collect();
        leaving.sort_unstable_by_key(|(item, _)| **item);
        for (item, (file, stack)) in leaving {
            let home = pane.rows.iter().position(|r| r.entry.path == *stack);
            let Some(home) = home else {
                continue;
            };
            let id = format!("{}-r{item}", self.pane_id(pane));
            let space = crate::view::tile_space(self.size);
            let class = format!("{space} scale-[0.6] pointer-events-none");
            let mut props = vec![
                val("index", home.to_string()),
                val("class", class),
                // It doesn't look selected if the stack is.
                flag("editing"),
            ];
            props.extend(pane.flights.props(*item));
            page.put_with("list-item", &id, &props, |page| {
                page.icon(&format!("{id}-i"), file, self.size);
                page.text(&format!("{id}-n"), "", "text-xs");
            });
        }
    }

    /// Files are where they were on their way to. From now on, they get anywhere else at once, such as if
    /// the window gets another size.
    pub(crate) fn land(&mut self, page: &mut Page) {
        for i in 0..self.panes.len() {
            let is_there = |since: Instant| since.elapsed() >= SETTLE;
            if !self.panes[i].flights.since.is_some_and(is_there) {
                continue;
            }
            let mut pane = self.panes.remove(i);
            let id = self.pane_id(&pane);
            let mut gone: Vec<usize> = pane.flights.leaving.keys().copied().collect();
            gone.sort_unstable();
            pane.flights.stop();
            for item in gone {
                page.remove("list-item", &format!("{id}-r{item}"));
                pane.made.remove(&item);
            }
            self.fill(&mut pane, page, true);
            self.panes.insert(i, pane);
        }
    }

    /// Whether someone has to say when files are there.
    pub(crate) fn is_restless(&mut self) -> bool {
        let mut flights = self.panes.iter_mut().map(|p| &mut p.flights);
        flights.any(|f| std::mem::take(&mut f.is_restless))
    }
}
