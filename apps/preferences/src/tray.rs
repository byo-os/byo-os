//! Which icons there are in the menu bar, and their order, and that of the apps in the dock. The panel and the dock say
//! what there is, with `tray-entry` and `dock-entry` objects. Both can also be dragged there.

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::form::{Moves, card_in_order, movable_row, reordered};
use byo_kit::objects::{Object, text};
use byo_kit::order;
use byo_kit::out::SharedOut;
use byo_kit::page::{Page, cut};
use byo_kit::props::get;
use byo_kit::{tr, trc};

use crate::parts::{button, row, select};
use crate::settings::Settings;

const ICON: &str = "tray-entry";
const APP: &str = "dock-entry";
pub const OBSERVED: [&str; 2] = [ICON, APP];

/// The settings with the order of icons and apps, and with what is chosen for icons
const ICONS: &str = "panel-tray-order";
const APPS: &str = "dock-apps";
const MODES: &str = "panel-tray-icons";

/// If something has no icon with a name
const UNKNOWN: &str = "sf:app.fill fd:application-x-executable";

#[derive(Default)]
pub struct Lists {
    tree: ObjectTree,
    /// What was in one of them. The places here are in the IDs of rows, so that these stay the same for something that
    /// goes elsewhere, and keep the focus.
    names: Vec<String>,
}

fn lines(value: &str) -> Vec<String> {
    let lines = value.lines().filter(|l| !l.is_empty());
    lines.map(str::to_owned).collect()
}

impl Lists {
    pub fn update(&mut self, command: Command) {
        self.tree.apply(&[command], str::to_owned, |_, _| ());
        for kind in OBSERVED {
            for entry in self.tree.objects_of_type(kind) {
                let name = text(entry, "name");
                if !self.names.iter().any(|n| n == name) {
                    self.names.push(name.to_owned());
                }
            }
        }
    }

    /// In the order that they have there
    fn all(&self, kind: &str) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type(kind);
        all.sort_by_key(|e| text(e, "order").parse::<usize>().unwrap_or(0));
        all
    }

    /// Those that can go elsewhere. The others are a part of one.
    fn movable(&self, kind: &str) -> Vec<String> {
        let all = self.all(kind).into_iter();
        let own = all.filter(|e| text(e, "of").is_empty());
        own.map(|e| text(e, "name").to_owned()).collect()
    }

    pub fn draw(&self, page: &mut Page) {
        self.draw_apps(page);
        self.draw_icons(page);
    }

    fn draw_apps(&self, page: &mut Page) {
        let all = self.all(APP);
        if all.is_empty() {
            return;
        }
        let order = self.ids("kept", &all);
        card_in_order("kept-apps", tr!("Apps in the dock"), &order, page, |page| {
            for app in &all {
                let icon = format!("app:{} {UNKNOWN}", text(app, "name"));
                self.entry("kept", app, None, &icon, page, |_, _| ());
            }
        });
    }

    fn draw_icons(&self, page: &mut Page) {
        let all = self.all(ICON);
        if all.is_empty() {
            return;
        }
        let order = self.ids("tray", &all);
        card_in_order("tray-icons", tr!("Menu bar icons"), &order, page, |page| {
            let note = tr!("If there isn’t enough space, icons at the top are hidden first");
            // Translators: Which icon comes after which
            row("tray-r", tr!("Order"), note, page, |page| {
                button("tray-usual", tr!("Restore Defaults"), "default", page);
            });
            for entry in &all {
                let of = all.iter().find(|e| text(e, "name") == text(entry, "of"));
                let icon = match text(entry, "icon") {
                    // Pictures have no name.
                    icon if icon.is_empty() || icon.starts_with('$') => UNKNOWN,
                    icon => icon,
                };
                self.entry("tray", entry, of.copied(), icon, page, |id, page| {
                    let modes = text(entry, "modes").split(' ').filter_map(|mode| {
                        let label = match mode {
                            // Translators: A choice for an icon in the menu bar: “Show”, “Only when needed” or “Hide”
                            "show" => trc!("state", "Show"),
                            "needed" => tr!("Only when needed"),
                            // Translators: A choice for an icon in the menu bar: it is never shown
                            "hide" => trc!("state", "Hide"),
                            _ => return None,
                        };
                        Some(format!("{mode}={label}"))
                    });
                    let modes: Vec<String> = modes.collect();
                    let mode = text(entry, "mode");
                    select(&format!("{id}-mode"), &modes.join("\n"), mode, page);
                });
            }
        });
    }

    /// The start of the IDs of what is about one of them
    fn id(&self, start: &str, entry: &Object) -> Option<String> {
        let name = text(entry, "name");
        let number = self.names.iter().position(|n| n == name)?;
        Some(format!("{start}-{number}"))
    }

    fn ids(&self, start: &str, all: &[&Object]) -> Vec<String> {
        let own = all.iter().filter(|e| text(e, "of").is_empty());
        own.filter_map(|e| self.id(start, e)).collect()
    }

    /// A row for one of them, which moves with the one that it is a part `of`. `controls` gets the start of their IDs.
    fn entry(
        &self,
        start: &str,
        entry: &Object,
        of: Option<&Object>,
        icon: &str,
        page: &mut Page,
        controls: impl FnOnce(&str, &mut Page),
    ) {
        let Some(id) = self.id(start, entry) else {
            return;
        };
        let label = match text(entry, "label") {
            "" => text(entry, "name"),
            label => label,
        };
        let label = cut(label, 60);
        let note = of.map_or(String::new(), |o| {
            tr!("In “{name}”", name = text(o, "label"))
        });
        let of = of.and_then(|of| self.id(start, of));
        let moves = of.as_deref().map_or(Moves::Yes, Moves::With);
        movable_row(&id, moves, (icon, &label, &note), page, |page| {
            controls(&id, page);
        });
    }

    /// What a row is about
    fn name(&self, id: &str) -> Option<&String> {
        let (_, number) = id.split_once('-')?;
        self.names.get(number.parse::<usize>().ok()?)
    }

    /// Returns whether it was about them.
    pub fn event(
        &self,
        event: &str,
        id: &str,
        props: &[Prop],
        settings: &mut Settings,
        out: &SharedOut,
    ) -> bool {
        if (event, id) == ("press", "tray-usual") {
            settings.set_list(ICONS, &[], out);
            settings.set_list(MODES, &[], out);
            return true;
        }
        let list = match id {
            "tray-icons" => Some((ICON, ICONS)),
            "kept-apps" => Some((APP, APPS)),
            _ => None,
        };
        if let Some((kind, setting)) = list.filter(|_| event == "reorder") {
            let (order, item) = reordered(props);
            let order: Vec<String> = order.iter().filter_map(|r| self.name(r)).cloned().collect();
            if let Some(item) = self.name(&item) {
                let mut all = order::merged(&lines(settings.get(setting)), &self.movable(kind));
                order::follow(&mut all, item, &order);
                settings.set_list(setting, &all, out);
            }
            return true;
        }
        let id = id
            .strip_prefix("tray-")
            .and_then(|id| id.strip_suffix("-mode"));
        let number = id.and_then(|n| n.parse::<usize>().ok());
        let Some(name) = number.and_then(|n| self.names.get(n)) else {
            return false;
        };
        if event != "change" {
            return false;
        }
        let mode = get(props, "value").unwrap_or_default();
        let mut all = lines(settings.get(MODES));
        all.retain(|l| l.rsplit_once('=').is_none_or(|(n, _)| n != name));
        let entries = self.all(ICON);
        let entry = entries.iter().find(|e| text(e, "name") == name);
        if entry.is_none_or(|e| text(e, "usual") != mode) {
            all.push(format!("{name}={mode}"));
        }
        settings.set_list(MODES, &all, out);
        true
    }
}
