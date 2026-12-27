//! Which icons there are in the menu bar, and their order, and that of the apps in the dock. The panel and the dock say
//! what there is, with `tray-entry` and `dock-entry` objects. Both can also be dragged there. This is for the keyboard.

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{Object, text};
use byo_kit::order;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, cut, flag_if};
use byo_kit::props::get;

use crate::parts::{button, card, row, row_with_icon, select};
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
        card("kept-apps", "Apps in the dock", page, |page| {
            let note = "The one at the top is the first. They can also be dragged in the dock";
            row("kept-r", "Order", note, page, |_| ());
            for (i, app) in all.iter().enumerate() {
                let name = text(app, "name");
                let icon = format!("app:{name} {UNKNOWN}");
                self.entry("kept", app, &icon, "", page, |id, label, page| {
                    movers(id, label, i, all.len(), page);
                });
            }
        });
    }

    fn draw_icons(&self, page: &mut Page) {
        let all = self.all(ICON);
        if all.is_empty() {
            return;
        }
        let movable = self.movable(ICON);
        card("tray-icons", "Icons in the menu bar", page, |page| {
            let note = "The one at the top is the first. If there isn’t enough space, those at the bottom can be seen \
                        the longest. They can also be dragged in the menu bar";
            row("tray-r", "Order", note, page, |page| {
                button("tray-usual", "As usual", "default", page);
            });
            for entry in &all {
                let of = all.iter().find(|e| text(e, "name") == text(entry, "of"));
                let note = of.map_or(String::new(), |o| format!("In “{}”", text(o, "label")));
                let icon = match text(entry, "icon") {
                    // Pictures have no name.
                    icon if icon.is_empty() || icon.starts_with('$') => UNKNOWN,
                    icon => icon,
                };
                let at = movable.iter().position(|n| n == text(entry, "name"));
                self.entry("tray", entry, icon, &note, page, |id, label, page| {
                    if let Some(at) = at.filter(|_| of.is_none()) {
                        movers(id, label, at, movable.len(), page);
                    }
                    let modes = text(entry, "modes").split(' ').filter_map(|mode| {
                        let label = match mode {
                            "show" => "Show",
                            "needed" => "When needed",
                            "hide" => "Hide",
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

    /// A row for one of them. `controls` gets the start of their IDs and what it is called.
    fn entry(
        &self,
        start: &str,
        entry: &Object,
        icon: &str,
        note: &str,
        page: &mut Page,
        controls: impl FnOnce(&str, &str, &mut Page),
    ) {
        let name = text(entry, "name");
        let Some(number) = self.names.iter().position(|n| n == name) else {
            return;
        };
        let id = format!("{start}-{number}");
        let label = match text(entry, "label") {
            "" => name,
            label => label,
        };
        let label = cut(label, 60);
        row_with_icon(&id, icon, &label, note, page, |page| {
            controls(&id, &label, page);
        });
    }

    /// Returns whether it was about them.
    pub fn event(
        &self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &mut Settings,
        out: &SharedOut,
    ) -> bool {
        if (kind, id) == ("press", "tray-usual") {
            settings.set_list(ICONS, &[], out);
            settings.set_list(MODES, &[], out);
            return true;
        }
        let mut parts = id.splitn(3, '-');
        let (start, number, what) = (parts.next(), parts.next(), parts.next());
        let number = number.and_then(|n| n.parse::<usize>().ok());
        let Some(name) = number.and_then(|n| self.names.get(n)) else {
            return false;
        };
        match (kind, start, what) {
            ("press", Some(start @ ("tray" | "kept")), Some(way @ ("first" | "last"))) => {
                let (kind, setting) = match start {
                    "tray" => (ICON, ICONS),
                    _ => (APP, APPS),
                };
                let shown = self.movable(kind);
                let at = shown.iter().position(|n| n == name);
                let is_after = way == "last";
                let next = at.and_then(|at| match is_after {
                    true => shown.get(at + 1),
                    false => shown.get(at.checked_sub(1)?),
                });
                if let Some(next) = next {
                    let mut all = order::merged(&lines(settings.get(setting)), &shown);
                    order::put(&mut all, name, next, is_after);
                    settings.set_list(setting, &all, out);
                }
            }
            ("change", Some("tray"), Some("mode")) => {
                let mode = get(props, "value").unwrap_or_default();
                let mut all = lines(settings.get(MODES));
                all.retain(|l| l.rsplit_once('=').is_none_or(|(n, _)| n != name));
                let entries = self.all(ICON);
                let entry = entries.iter().find(|e| text(e, "name") == name);
                if entry.is_none_or(|e| text(e, "usual") != mode) {
                    all.push(format!("{name}={mode}"));
                }
                settings.set_list(MODES, &all, out);
            }
            _ => return false,
        }
        true
    }
}

/// Buttons that put something one place further to the start or end
fn movers(id: &str, label: &str, at: usize, count: usize, page: &mut Page) {
    let group = [val("size", "sm"), val("class", "shrink-0")];
    page.put_with("button-group", &format!("{id}-move"), &group, |page| {
        let buttons = [
            ("first", "sf:chevron.up fd:go-up", "up", at == 0),
            (
                "last",
                "sf:chevron.down fd:go-down",
                "down",
                at + 1 == count,
            ),
        ];
        for (name, icon, way, is_there) in buttons {
            let mut props = vec![
                val("icon", icon),
                val("label", format!("Move {label} {way}")),
            ];
            flag_if(&mut props, "disabled", is_there);
            page.put("button", &format!("{id}-{name}"), &props);
        }
    });
}
