//! Files and links that the platform gives to the app, such as from its file manager. Apps hear of them as on our desktop, with `!open` for
//! their `app` object, see services/apps/APPS.md.

use bevy::prelude::*;
use byo::Prop;

use crate::io::StdoutEmitter;
use crate::native::Told;
use crate::tree::ByoNode;

/// What the app hasn't been told yet, as it has no such object so far
#[derive(Resource, Default)]
pub struct Handed(Vec<Vec<Prop>>);

impl Handed {
    pub fn add(&mut self, paths: &[String], urls: &[String]) {
        // There is a line for each path, so one with a line break in it would be two others.
        let (good, bad): (Vec<&str>, Vec<&str>) = paths
            .iter()
            .map(String::as_str)
            .partition(|p| !p.contains(['\n', '\r']));
        for path in bad {
            warn!("can't open {path:?}, as there is a line break in its name");
        }
        if !good.is_empty() {
            self.0.push(vec![Prop::val("paths", good.join("\n"))]);
        }
        let urls = urls.iter().map(|url| vec![Prop::val("url", url.as_str())]);
        self.0.extend(urls);
    }
}

pub fn observe(emitter: Res<StdoutEmitter>) {
    emitter.frame(|em| em.observe("app"));
}

pub fn tell(
    mut handed: ResMut<Handed>,
    nodes: Query<&ByoNode>,
    mut told: ResMut<Told>,
    emitter: Res<StdoutEmitter>,
) {
    if handed.0.is_empty() {
        return;
    }
    let app = nodes.iter().find(|n| n.kind == "app");
    let Some(id) = app.and_then(|n| n.id.as_deref()) else {
        return;
    };
    for props in handed.0.drain(..) {
        let seq = told.next("open");
        emitter.frame(|em| em.event("open", seq, id, &props));
    }
}
