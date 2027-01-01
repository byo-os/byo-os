//! Files and links that the platform gives to the app, such as from its file manager or from the sheet where one shares something. Apps hear
//! of them as on our desktop, with `!open` and `!share` for their `app` object, see services/apps/APPS.md.

use bevy::prelude::*;
use byo::Prop;

use crate::io::StdoutEmitter;
use crate::native::Told;
use crate::tree::ByoNode;

/// What the app hasn't been told yet, as it has no such object so far
#[derive(Resource, Default)]
pub struct Handed(Vec<(&'static str, Vec<Prop>)>);

/// A line for each path
fn lines(paths: &[String]) -> Option<Prop> {
    // One with a line break in it would be two others.
    let (good, bad): (Vec<&str>, Vec<&str>) = paths
        .iter()
        .map(String::as_str)
        .partition(|p| !p.contains(['\n', '\r']));
    for path in bad {
        warn!("can't open {path:?}, as there is a line break in its name");
    }
    (!good.is_empty()).then(|| Prop::val("paths", good.join("\n")))
}

impl Handed {
    pub fn open(&mut self, paths: &[String], urls: &[String]) {
        let paths = lines(paths).map(|paths| vec![paths]);
        let urls = urls.iter().map(|url| vec![Prop::val("url", url.as_str())]);
        self.0
            .extend(paths.into_iter().chain(urls).map(|p| ("open", p)));
    }

    pub fn share(&mut self, words: [(&str, Option<String>); 3], paths: &[String]) {
        let words = words.into_iter();
        let mut props: Vec<Prop> = words
            .filter_map(|(name, value)| Some(Prop::val(name, value.filter(|v| !v.is_empty())?)))
            .collect();
        props.extend(lines(paths));
        if !props.is_empty() {
            self.0.push(("share", props));
        }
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
    for (event, props) in handed.0.drain(..) {
        let seq = told.next(event);
        emitter.frame(|em| em.event(event, seq, id, &props));
    }
}
