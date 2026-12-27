//! The menus of an app behind a button at the end of its toolbar, on a phone. There is no menu bar there, and
//! windows have no title bar that a button for them could be in. See “On phones” in `TOOLBARS.md`.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::{Command, Prop};
use byo::tree::ObjectTree;
use byo_kit::bar;
use byo_kit::objects::{Object, is, text};

use crate::bars::{Em, Out};

/// What has to be known about others for this
const OBSERVED: [&str; 3] = ["menu", "menu-item", "window-info"];

#[derive(Default)]
pub struct Menus {
    /// The menus and windows of everyone, as long as this is on a phone
    tree: ObjectTree,
    follows: bool,
    /// They may be others than before.
    pub is_old: bool,
}

/// One that is an item of the menu behind the button
#[derive(Debug, PartialEq)]
pub struct Title {
    pub id: String,
    pub label: String,
}

impl Menus {
    /// Only on a phone does anyone need them.
    pub fn follow(&mut self, out: Out, follows: bool) -> io::Result<()> {
        if self.follows == follows {
            return Ok(());
        }
        self.follows = follows;
        self.is_old = true;
        self.tree = ObjectTree::new();
        Emitter::new(out).frame(|em| match follows {
            true => em.observe_many(&OBSERVED),
            false => em.unobserve_many(&OBSERVED),
        })
    }

    pub fn learn(&mut self, commands: &[Command]) {
        let is_known = |kind: &str| OBSERVED.contains(&kind);
        let is_about = commands.iter().any(|c| match c {
            Command::Upsert { kind, .. }
            | Command::Patch { kind, .. }
            | Command::Destroy { kind, .. } => is_known(kind),
            _ => false,
        });
        if !self.follows || !is_about {
            return;
        }
        let is_object = |c: &&Command| {
            matches!(
                c,
                Command::Upsert { .. }
                    | Command::Patch { .. }
                    | Command::Destroy { .. }
                    | Command::Push { .. }
                    | Command::Pop
            )
        };
        let objects: Vec<Command> = commands.iter().filter(is_object).cloned().collect();
        self.tree.apply(&objects, str::to_owned, |_, _| ());
        self.is_old = true;
    }

    /// The app ID of a client, as its windows say it
    pub fn app_id(&self, client: &str) -> Option<&str> {
        let windows = self.tree.objects_of_type("window-info").into_iter();
        let is_of_client = |w: &&Object| {
            let window = text(w, "window").split_once(':');
            window.is_some_and(|(own, _)| own == client)
        };
        let mut ids = windows.filter(is_of_client).map(|w| text(w, "app-id"));
        ids.find(|id| !id.is_empty())
    }

    /// The menus for a toolbar, which says in which `window` it is, or else is in one of its app
    pub fn of(&self, toolbar: &str, window: &str) -> Vec<Title> {
        let app = |id: &str| id.split_once(':').map(|(app, _)| app.to_owned());
        let windows = self.tree.objects_of_type("window-info");
        let whole = match (app(toolbar), window.contains(':')) {
            (Some(app), false) => format!("{app}:{window}"),
            _ => window.to_owned(),
        };
        let named = windows.iter().find(|w| text(w, "window") == whole);
        let mut own = windows
            .iter()
            .filter(|w| app(text(w, "window")) == app(toolbar));
        let is_active = |w: &&&Object| is(w, "active");
        let Some(info) = named.or_else(|| {
            let any = own.clone().next();
            own.find(is_active).or(any)
        }) else {
            return Vec::new();
        };
        let titles = bar::titles_of(&self.tree, text(info, "window"), text(info, "app-id"));
        let title = |t: bar::Title| Title {
            id: t.id.clone(),
            label: t.label.to_owned(),
        };
        titles.into_iter().map(title).collect()
    }
}

/// An item for each, which has the menu itself in it
pub fn draw(em: &mut Em, titles: &[Title], part: impl Fn(&str) -> String) -> io::Result<()> {
    for (n, title) in titles.iter().enumerate() {
        let props = [
            Prop::val("label", title.label.clone()),
            Prop::val("type", "menu"),
            Prop::val("from", title.id.clone()),
        ];
        em.upsert("menu-item", &part(&format!("app{n}")), &props)?;
    }
    Ok(())
}
