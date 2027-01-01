//! Dragging apps and folders to another place in the dock. The others make space for them. An app that only runs is kept
//! in the dock if it is dropped among those that are.

use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::localized::is_mirrored;
use byo_kit::order;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, number};

use crate::place::Slot;
use crate::{Item, Launcher, draw, taskbar, text, write};

/// What follows the pointer
const DRAG: &str = "carried";
/// Nobody else takes it.
pub const TYPE: &str = "application/x-byo-dock-item";

/// Someone may move something across a taskbar at the side, too.
const WIDE: f64 = taskbar::COLUMN;

/// How far away from the dock something can be. Further away, it goes back to where it was.
const OUT: f64 = 64.0;

/// How long things take to go back, with some more
const SETTLES: Duration = Duration::from_millis(250);

#[derive(Debug, Clone, PartialEq)]
pub enum Thing {
    App(String),
    Folder(PathBuf),
    /// A button of the taskbar, by its view
    Task(String),
}

/// What someone has pressed, and maybe drags. There is only one at a time, whoever it is.
#[derive(Debug)]
pub struct Carried {
    pub thing: Thing,
    view: String,
    seat: Option<String>,
    /// Where the pointer was on the screen, and in the view
    from: (f64, f64),
    inside: (f64, f64),
    is_moving: bool,
    /// Where in its row it would go, unless it is too far away
    to: Option<usize>,
}

/// All that it can be next to
pub struct Row {
    /// How much space each takes. For apps, the line before those that only run is one of them.
    pub lengths: Vec<f64>,
    pub at: usize,
    /// Where it can go
    pub places: Range<usize>,
}

/// How far everything is from its place, if someone drags something
#[derive(Debug, Default)]
pub struct Moves {
    /// With the line, as in [`Row`]
    pub apps: Option<Vec<f64>>,
    pub folders: Option<Vec<f64>>,
    /// The buttons of a taskbar
    pub tasks: Option<Vec<f64>>,
    /// The view of what is dragged
    pub held: Option<String>,
}

fn kept_count(items: &[Item]) -> usize {
    items.iter().filter(|i| i.is_kept).count()
}

impl Launcher {
    pub fn is_carrying(&self) -> bool {
        self.carried.as_ref().is_some_and(|c| c.is_moving)
    }

    fn row(&self, thing: &Thing, items: &[Item]) -> Option<Row> {
        if self.place.taskbar.is_some() {
            return self.task_row(thing, items);
        }
        let tiles = self.place.tiles;
        let length = |slot: Slot| slot.length(self.place.side, &tiles) + tiles.gap;
        let name = match thing {
            Thing::App(name) => name,
            Thing::Task(_) => return None,
            Thing::Folder(path) => {
                let count = self.stacks.len();
                return Some(Row {
                    lengths: vec![length(Slot::Other); count],
                    at: self.stacks.iter().position(|p| p == path)?,
                    places: 0..count,
                });
            }
        };
        let mut lengths = vec![length(Slot::App(0)); items.len()];
        let mut at = items.iter().position(|i| i.app == *name)?;
        let kept = kept_count(items);
        if kept == items.len() {
            return Some(Row {
                lengths,
                at,
                places: 0..kept,
            });
        }
        lengths.insert(kept, length(Slot::Line));
        let places = match &items[at] {
            // The menu takes it out of the dock.
            item if item.is_kept => 0..kept,
            item if item.is_known => 0..lengths.len(),
            // What isn't installed can't be kept, as nobody could start it.
            _ => kept + 1..lengths.len(),
        };
        at += usize::from(at >= kept);
        Some(Row {
            lengths,
            at,
            places,
        })
    }

    pub fn moves(&self, items: &[Item], stacks: usize) -> Moves {
        let none = || Some(vec![0.0; items.len() + 1]);
        let tasks = self.taskbar.buttons().len();
        let Some(carried) = self.carried.as_ref().filter(|c| c.is_moving) else {
            let is_settling = self.settles_until.is_some();
            return Moves {
                apps: is_settling.then(none).flatten(),
                folders: is_settling.then(|| vec![0.0; stacks]),
                tasks: is_settling.then(|| vec![0.0; tasks]),
                held: None,
            };
        };
        let mut moves = Moves {
            apps: none(),
            folders: Some(vec![0.0; stacks]),
            tasks: Some(vec![0.0; tasks]),
            held: Some(carried.view.clone()),
        };
        // What is in several columns can't just make space in one direction.
        let is_grid = self.is_in_columns(&carried.thing);
        let row = self.row(&carried.thing, items).filter(|_| !is_grid);
        let to = carried.to;
        if let Some((row, to)) = row.zip(to).filter(|(row, to)| *to < row.lengths.len()) {
            let mut shifts = order::shifts(&row.lengths, row.at, to);
            match carried.thing {
                Thing::App(_) => {
                    shifts.resize(items.len() + 1, 0.0);
                    moves.apps = Some(shifts);
                }
                Thing::Folder(_) => moves.folders = Some(shifts),
                Thing::Task(_) => moves.tasks = Some(shifts),
            }
        }
        moves
    }

    /// Something was pressed, and may be dragged from now on.
    pub fn grip(&mut self, view: &str, thing: Thing, props: &[Prop]) {
        if self.is_carrying() {
            return;
        }
        let side = |name| number(props, name).unwrap_or(0.0);
        self.carried = Some(Carried {
            thing,
            view: view.to_owned(),
            seat: get(props, "seat").map(str::to_owned),
            from: (side("client-x"), side("client-y")),
            inside: (side("x"), side("y")),
            is_moving: false,
            to: None,
        });
        self.was_carried = false;
        // All that the pointer does is about it then, wherever it is.
        self.captures = true;
    }

    /// Returns whether it was about something that is dragged, or was a moment ago.
    pub fn carry_event(&mut self, kind: &str, view: &str, props: &[Prop]) -> bool {
        if kind == "dragend" && view == DRAG {
            // With the escape key. Otherwise the pointer has said before that it was released.
            self.put_back();
            return true;
        }
        let is_item = ["app-", "stack-", "task-", "group-"];
        let is_item = is_item.iter().any(|start| view.starts_with(start));
        if kind == "click" && is_item && self.was_carried {
            // The pointer may be where it was pressed.
            self.was_carried = false;
            return true;
        }
        let is_it = |c: &Carried| c.view == view && c.seat.as_deref() == get(props, "seat");
        match kind {
            "pointermove" if self.carried.as_ref().is_some_and(is_it) => self.carry(props),
            "pointerup" if self.carried.as_ref().is_some_and(is_it) => {
                self.carry(props);
                self.drop_carried();
            }
            // These don't say whose they are. After a release, there is nothing left to put back.
            "lostpointercapture" | "pointercancel" => {
                if self.carried.as_ref().is_some_and(|c| c.view == view) {
                    self.put_back();
                }
            }
            "pointermove" | "pointerup" | "gotpointercapture" => {}
            _ => return false,
        }
        true
    }

    fn carry(&mut self, props: &[Prop]) {
        let items = self.items();
        let is_bottom = self.place.side.is_level();
        let Some(mut carried) = self.carried.take() else {
            return;
        };
        let side = |name, old: f64| number(props, name).unwrap_or(old);
        let (x, y) = (
            side("client-x", carried.from.0) - carried.from.0,
            side("client-y", carried.from.1) - carried.from.1,
        );
        if !carried.is_moving && x.hypot(y) >= order::FAR {
            carried.is_moving = true;
            self.settles_until = None;
            self.close_stack();
            self.show_carried(&carried, props);
        }
        if carried.is_moving {
            let (along, across) = match is_bottom {
                true if is_mirrored() => (0.0 - x, y),
                true => (x, y),
                false => (y, x),
            };
            let (along, far) = match self.is_in_columns(&carried.thing) {
                true => (self.along_columns(x, y), OUT + WIDE),
                false => (along, OUT),
            };
            let row = self.row(&carried.thing, &items);
            let row = row.filter(|_| across.abs() <= far);
            carried.to = row.map(|r| order::nearest(&r.lengths, r.at, along, r.places));
        }
        self.carried = Some(carried);
    }

    fn show_carried(&self, carried: &Carried, props: &[Prop]) {
        // Under the pointer as it was before, without the space around it
        let tiles = &self.place.tiles;
        let (around, above) = match self.place.taskbar {
            Some(_) => (0.0, 0.0),
            None => (tiles.around(), tiles.above()),
        };
        let mut drag = vec![
            val("types", TYPE),
            val("actions", "move"),
            val("hold", "none"),
            val("x", format!("{:.1}", around - carried.inside.0)),
            val("y", format!("{:.1}", above - carried.inside.1)),
        ];
        for name in ["seat", "pointer-id"] {
            drag.extend(get(props, name).map(|v| val(name, v)));
        }
        let mut page = Page::new(());
        page.put_with("drag", DRAG, &drag, |page| {
            draw::carried(self, &carried.thing, page);
        });
        page.send(&self.out);
    }

    fn put_back(&mut self) {
        if self.end_carrying().is_some() {
            self.settles_until = Some(Instant::now() + SETTLES);
        }
    }

    /// What was dragged, if it was, and not only pressed
    fn end_carrying(&mut self) -> Option<Carried> {
        let carried = self.carried.take().filter(|c| c.is_moving)?;
        self.was_carried = true;
        self.taskbar.is_still = true;
        self.out.batch(|em| em.destroy("drag", DRAG));
        Some(carried)
    }

    /// It stays where it is now.
    fn drop_carried(&mut self) {
        let Some(carried) = self.end_carrying() else {
            return;
        };
        let items = self.items();
        let row = self.row(&carried.thing, &items);
        let Some((row, to)) = row.zip(carried.to).filter(|(row, to)| row.at != *to) else {
            self.settles_until = Some(Instant::now() + SETTLES);
            return;
        };
        match carried.thing {
            Thing::Folder(path) => {
                self.stacks.remove(row.at);
                self.stacks.insert(to.min(self.stacks.len()), path);
                self.save_stacks();
            }
            Thing::Task(_) => self.taskbar.put(row.at, to),
            Thing::App(app) => {
                let kept = kept_count(&items);
                let (is_kept, others) = items.iter().partition::<Vec<_>, _>(|i| i.is_kept);
                // Dropped before the line, or there is none
                let is_among_kept = row.at < kept || to <= kept;
                let (all, to) = match is_among_kept {
                    true => (is_kept, to),
                    false => (others, to - kept - 1),
                };
                let names = all.iter().map(|i| i.app.clone()).filter(|n| *n != app);
                let names: Vec<String> = names.collect();
                let list = match is_among_kept {
                    true => self.kept.get_or_insert_default(),
                    false => &mut self.order,
                };
                match (to.checked_sub(1).and_then(|i| names.get(i)), names.first()) {
                    (Some(before), _) => order::put(list, &app, before, true),
                    (None, Some(first)) => order::put(list, &app, first, false),
                    (None, None) => {
                        list.retain(|a| *a != app);
                        list.push(app);
                    }
                }
                if is_among_kept {
                    self.save_kept();
                }
            }
        }
    }

    /// Everything is back where it was, and nothing has to move slowly any more.
    pub fn settle(&mut self, now: Instant) {
        self.settles_until = self.settles_until.filter(|at| *at > now);
    }

    /// The setting has it, and the file is for the start, before anyone says something about that.
    pub fn save_kept(&self) {
        let kept = self.kept.as_deref().unwrap_or_default();
        let props = [val("value", kept.join("\n")), val("type", "list")];
        self.out.batch(|em| em.message("set", "dock-apps", &props));
        if let Some(files) = &self.files {
            let lines: String = kept.iter().map(|k| format!("{k}\n")).collect();
            write(&files.dock, &lines);
        }
    }

    /// Someone has changed the setting. Without it, there is what the file says, or what we have chosen.
    pub fn set_kept(&mut self, props: &[Prop]) {
        if !byo_kit::props::has(props, "unset") {
            let names = get(props, "value").unwrap_or_default().lines();
            let names = names.filter(|n| !n.is_empty()).map(str::to_owned);
            self.kept = Some(names.collect());
        }
    }

    /// Say which apps are kept in the dock, so that the settings can show them, too.
    pub fn tell_kept(&mut self, items: &[Item], page: &mut Page) {
        let kept = items.iter().filter(|i| i.is_kept).enumerate();
        let new: Vec<Vec<Prop>> = kept
            .map(|(i, item)| {
                let label = self.app(&item.app).map_or("", |a| text(a, "name"));
                vec![
                    val("name", item.app.as_str()),
                    val("label", label),
                    val("order", i.to_string()),
                ]
            })
            .collect();
        for (i, props) in new.iter().enumerate() {
            if self.told.get(i) != Some(props) {
                page.put("dock-entry", &format!("entry-{i}"), props);
            }
        }
        for i in new.len()..self.told.len() {
            page.remove("dock-entry", &format!("entry-{i}"));
        }
        self.told = new;
    }
}
