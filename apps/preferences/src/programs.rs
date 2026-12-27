//! “Apps”: where the settings of each app are, and what people have allowed it.

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::val;
use byo_kit::page::{Page, cut};
use byo_kit::props::get;

use crate::parts::{app_icon, card, row, row_with_icon, select};
use crate::privacy::Privacy;
use crate::settings::Settings;

pub const NAME: &str = "programs";

/// What is in an `application`, besides itself
pub const OBSERVED: &str = "action";

/// What apps call the action that shows their settings
const ACTIONS: [&str; 2] = ["settings", "preferences"];

#[derive(Default)]
pub struct Programs {
    tree: ObjectTree,
}

fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

/// Where apps show their sidebar on a phone. `look` has the props of the `appearance`, which says if this is one.
pub fn draw_tabs(look: &[Prop], settings: &Settings, page: &mut Page) {
    if get(look, "device") != Some("phone") {
        return;
    }
    card("sidebars", "Navigation", page, |page| {
        let note = "Where apps show their sections";
        row("sidebars-tabs-r", "Sidebars", note, page, |page| {
            let options = "=Based on app\ntabs=Tabs at the bottom\npages=Separate page";
            let chosen = settings.get("sidebars-navigation-tabs");
            select("opt-sidebars-navigation-tabs", options, chosen, page);
        });
    });
}

impl Programs {
    /// Something came in. Returns whether it was about an app.
    pub fn update(&mut self, commands: &[Command]) -> bool {
        let is_about = |c: &Command| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => kind == "application" || kind == OBSERVED,
            _ => false,
        };
        if !commands.iter().any(is_about) {
            return false;
        }
        // Where an action is depends on what is around it.
        self.tree.apply(commands, str::to_owned, |_, _| ());
        true
    }

    /// The action of an app that shows its settings
    fn action(&self, app: &Object) -> Option<&str> {
        let children = app.children.iter().filter_map(|c| self.tree.get(c));
        let mut names = children.map(|c| text(c, "name"));
        names.find(|name| ACTIONS.contains(name))
    }

    /// Those that there is something to change about, by name
    fn all(&self, privacy: &Privacy) -> Vec<&Object> {
        let mut all = self.tree.objects_of_type("application");
        all.retain(|a| !is(a, "hidden") || self.action(a).is_some());
        all.retain(|a| self.action(a).is_some() || privacy.knows(local(a)));
        all.sort_by_cached_key(|a| (text(a, "name").to_lowercase(), a.id.clone()));
        all
    }

    pub fn is_there(&self, privacy: &Privacy) -> bool {
        !self.all(privacy).is_empty()
    }

    pub fn draw(&self, privacy: &Privacy, page: &mut Page) {
        let all = self.all(privacy);
        if all.is_empty() {
            return;
        }
        card("programs", "App settings", page, |page| {
            for app in all {
                let name = local(app);
                let icon = app_icon(name);
                let label = cut(text(app, "name"), 60);
                row_with_icon(
                    &format!("program-{name}"),
                    &icon,
                    &label,
                    "",
                    page,
                    |page| {
                        // As wide as each other, so that they are below each other in all rows
                        let mut button = |id: String, label| {
                            let props = [
                                val("label", label),
                                val("size", "sm"),
                                val("class", "w-28 shrink-0"),
                            ];
                            page.put("button", &id, &props);
                        };
                        if privacy.knows(name) {
                            button(format!("allowed-{name}"), "Permissions");
                        }
                        if self.action(app).is_some() {
                            button(format!("program-set-{name}"), "Settings…");
                        }
                    },
                );
            }
        });
    }

    /// What to launch for the button with this ID, and the action of it
    pub fn pressed(&self, id: &str) -> Option<(String, Prop)> {
        let name = id.strip_prefix("program-set-")?;
        let mut all = self.tree.objects_of_type("application").into_iter();
        let app = all.find(|a| local(a) == name)?;
        let action = self.action(app)?;
        Some((app.id.clone(), val("action", action)))
    }
}
