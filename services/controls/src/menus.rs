//! Which app a client is, as people choose for each on a phone whether its sidebar has tabs at the bottom.

use std::io;

use byo::emitter::Emitter;
use byo::protocol::Command;
use byo::tree::ObjectTree;
use byo_kit::objects::{Object, text};

use crate::bars::Out;

/// What has to be known about others for this
const OBSERVED: [&str; 1] = ["window-info"];

#[derive(Default)]
pub struct Menus {
    /// The windows of everyone, as long as some sidebar is on a phone
    tree: ObjectTree,
    follows: bool,
}

impl Menus {
    /// Only sidebars on a phone need them.
    pub fn follow(&mut self, out: Out, follows: bool) -> io::Result<()> {
        if self.follows == follows {
            return Ok(());
        }
        self.follows = follows;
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
}
