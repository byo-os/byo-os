//! “Apps”, and the page of each: where its own settings are, what it may do, and what it opens.

use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::find::rank;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::{Page, cut};
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::defaults::Defaults;
use crate::devices;
use crate::parts::{
    app_icon, button, card, label, link, plain_row, row, row_with_icon, select, switch,
};
use crate::privacy::Privacy;
use crate::settings::Settings;

pub const NAME: &str = "programs";

/// What is in an `application`, besides itself
pub const OBSERVED: &str = "action";

/// What apps call the action that shows their settings
const ACTIONS: [&str; 2] = ["settings", "preferences"];

/// From how many apps on there is a field to search in
const MANY: usize = 12;

#[derive(Default)]
pub struct Programs {
    tree: ObjectTree,
    /// What someone looks for in the list
    query: String,
}

/// An app that has a page
pub struct Entry {
    /// As in its `application` object
    pub name: String,
    pub label: String,
}

fn local(object: &Object) -> &str {
    object.id.rsplit(':').next().unwrap_or(&object.id)
}

/// Where apps show their sidebar on a phone, if there is one
pub fn draw_tabs(settings: &Settings, page: &mut Page) {
    if devices::on_desktop() {
        return;
    }
    card("sidebars", tr!("Navigation"), page, |page| {
        let note = tr!("Where apps show their sections");
        row("sidebars-tabs-r", tr!("Sidebars"), note, page, |page| {
            let options = &options(&[
                ("", tr!("Based on app")),
                ("tabs", tr!("Tabs at the bottom")),
                ("pages", tr!("Separate page")),
            ]);
            let chosen = settings.get("sidebars-navigation-tabs");
            select("opt-sidebars-navigation-tabs", options, chosen, page);
        });
    });
}

/// Something that people can turn off for all apps, or for single ones
struct PerApp {
    /// The flag that an `application` has if it does this
    flag: &'static str,
    /// What the switches are called, such as `badge` for `badge-of-byo-chat`
    name: &'static str,
    /// The setting for all, and the one with the apps that it is off for
    all: &'static str,
    without: &'static str,
    title: &'static str,
    label: &'static str,
    note: &'static str,
}

const BADGES: PerApp = PerApp {
    flag: "counts",
    name: "badge",
    all: "apps-badges",
    without: "apps-without-badge",
    // Translators: The small numbers at the icons of apps
    title: tr_later!("Badges"),
    label: tr_later!("Show badges on app icons"),
    note: tr_later!("Such as the number of unread messages, also when the app is closed"),
};

const BACKGROUND: PerApp = PerApp {
    flag: "background",
    name: "background",
    all: "background-enabled",
    without: "background-without",
    title: tr_later!("Background Refresh"),
    label: tr_later!("Refresh apps in the background"),
    note: tr_later!(
        "Apps check for new content while they’re closed, but not when the battery is low or the network is metered"
    ),
};

impl PerApp {
    fn off(&self, settings: &Settings) -> Vec<String> {
        let apps = settings.get(self.without).lines();
        apps.filter(|l| !l.is_empty()).map(str::to_owned).collect()
    }
}

/// The switch for one app was pressed. Returns whether it was one.
pub fn switched(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    let Some((name, app)) = id.split_once("-of-").filter(|_| kind == "change") else {
        return false;
    };
    let Some(what) = [BADGES, BACKGROUND].into_iter().find(|w| w.name == name) else {
        return false;
    };
    let mut off = what.off(settings);
    off.retain(|a| a != app);
    if get(props, "checked") == Some("false") {
        off.push(app.to_owned());
    }
    settings.set_list(what.without, &off, out);
    true
}

impl Programs {
    /// Which apps may show how much is new in them. Only those that have done so at some time are there.
    pub fn draw_badges(&self, settings: &Settings, page: &mut Page) {
        self.draw_switches(&BADGES, settings, page);
    }

    /// Which apps may do something while they are closed, see `services/background`
    pub fn draw_background(&self, settings: &Settings, page: &mut Page) {
        self.draw_switches(&BACKGROUND, settings, page);
    }

    fn draw_switches(&self, what: &PerApp, settings: &Settings, page: &mut Page) {
        let card_id = format!("{}-card", what.name);
        card(&card_id, tr_now!(what.title), page, |page| {
            let is_on = settings.is(what.all);
            let id = format!("{}-r", what.name);
            row(&id, tr_now!(what.label), tr_now!(what.note), page, |page| {
                switch(&format!("opt-{}", what.all), is_on, page);
            });
            if !is_on {
                return;
            }
            let off = what.off(settings);
            let apps = self.tree.objects_of_type("application").into_iter();
            let apps = apps.filter(|a| is(a, what.flag) && !is(a, "hidden"));
            let mut apps: Vec<(&str, &str)> = apps.map(|a| (local(a), text(a, "name"))).collect();
            apps.sort_by(|a, b| byo_kit::find::compare_names(a.1, b.1).then(a.0.cmp(b.0)));
            for (name, label) in apps {
                let id = format!("{}-of-{name}", what.name);
                let (icon, label) = (app_icon(name), cut(label, 60));
                row_with_icon(&format!("{id}-r"), &icon, &label, "", page, |page| {
                    switch(&id, !off.iter().any(|a| a == name), page);
                });
            }
        });
    }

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

    fn app(&self, name: &str) -> Option<&Object> {
        let mut all = self.tree.objects_of_type("application").into_iter();
        all.find(|a| local(a) == name)
    }

    /// Those that there is something to change about, by what they are called. Some that have asked for something
    /// aren't installed, but were started in another way.
    pub fn all(&self, privacy: &Privacy, defaults: &Defaults) -> Vec<Entry> {
        let mut names: Vec<&str> = privacy.apps();
        for app in self.tree.objects_of_type("application") {
            let name = local(app);
            let can_open = !is(app, "hidden") && defaults.knows(name);
            if (can_open || self.action(app).is_some()) && !names.contains(&name) {
                names.push(name);
            }
        }
        let all = names.into_iter().map(|name| Entry {
            name: name.to_owned(),
            label: self.label(name, privacy),
        });
        let mut all: Vec<_> = all.collect();
        all.sort_by(|a, b| {
            byo_kit::find::compare_names(&a.label, &b.label).then_with(|| a.name.cmp(&b.name))
        });
        all
    }

    /// Whether an app has a page
    pub fn has(&self, name: &str, privacy: &Privacy, defaults: &Defaults) -> bool {
        let all = self.all(privacy, defaults);
        all.iter().any(|a| a.name == name)
    }

    /// What an app is called for people
    pub fn label(&self, name: &str, privacy: &Privacy) -> String {
        let label = self.app(name).map_or("", |a| text(a, "name"));
        match label {
            "" => privacy.name(name),
            label => cut(label, 60),
        }
    }

    /// Nobody looks for anything any more, as the field is gone.
    pub fn forget(&mut self) {
        self.query.clear();
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let is_ours = (kind, id) == ("input", "programs-find");
        if is_ours {
            get(props, "value")
                .unwrap_or_default()
                .clone_into(&mut self.query);
        }
        is_ours
    }

    /// The list of all, each of which leads to its own page
    pub fn draw(&self, privacy: &Privacy, defaults: &Defaults, page: &mut Page) {
        let mut all = self.all(privacy, defaults);
        if all.is_empty() {
            return;
        }
        if all.len() >= MANY {
            let props = [
                val("placeholder", tr!("Search apps")),
                val("purpose", "search"),
                val("aria-label", tr!("Search apps")),
                val("spelling", "off"),
                val("events", "input"),
                val("class", "w-full mb-3"),
            ];
            page.put("text-field", "programs-find", &props);
            let query = self.query.trim();
            all.retain(|a| query.is_empty() || rank(&[&a.label], query).is_some());
        }
        card("programs", "", page, |page| {
            if all.is_empty() {
                plain_row("programs-none-row", page, |page| {
                    page.text("programs-none", tr!("No results"), "text-sm text-fg-muted");
                });
            }
            for app in all {
                let id = format!("app-{}", app.name);
                link(&id, &app_icon(&app.name), &app.label, "", page);
            }
        });
    }

    /// The page of a single one
    pub fn draw_app(&self, name: &str, privacy: &Privacy, defaults: &Defaults, page: &mut Page) {
        let app = self.app(name);
        card("app", "", page, |page| {
            plain_row("app-about-row", page, |page| {
                let class = "w-full flex flex-row items-center gap-3";
                page.view("app-about-in", class, |page| {
                    let icon = [
                        val("name", app_icon(name)),
                        val("size", "48"),
                        val("class", "flex-none"),
                    ];
                    page.put("icon", "app-about-icon", &icon);
                    // Which file it is only matters if nobody knows it.
                    let note = match app {
                        Some(app) => text(app, "comment"),
                        None => privacy.program(name),
                    };
                    let title = self.label(name, privacy);
                    label("app-about", &title, &cut(note, 200), page);
                    if app.is_some_and(|a| self.action(a).is_some()) {
                        let id = format!("program-set-{name}");
                        button(&id, tr!("Settings…"), "default", page);
                    }
                });
            });
        });
        privacy.draw_app(name, page);
        defaults.draw_app(name, page);
    }

    /// What to launch for the button with this ID, and the action of it
    pub fn pressed(&self, id: &str) -> Option<(String, Prop)> {
        let name = id.strip_prefix("program-set-")?;
        let app = self.app(name)?;
        let action = self.action(app)?;
        Some((app.id.clone(), val("action", action)))
    }
}
