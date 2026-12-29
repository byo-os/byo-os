//! What makes a window darker while it waits for a dialog in the middle of the screen, if the theme wants that
//! (`window-scrim`). Sheets don't need it, as they hang from their window.

use std::collections::HashSet;
use std::io;

use byo::Prop;
use byo::emitter::Emitter;

use crate::Daemon;

/// The IDs of windows that have one
#[derive(Default)]
pub struct Scrims(HashSet<String>);

impl Scrims {
    /// A window is drawn from the beginning, so what was in its frame is gone.
    pub fn forget(&mut self, window: &str) {
        self.0.remove(window);
    }
}

impl Daemon {
    pub fn draw_scrims(&mut self) -> io::Result<()> {
        let boxes = self.windows.values();
        let boxes = boxes.filter(|w| w.is_box() && w.modal && !w.minimized && w.phone.is_none());
        let parents = boxes.filter_map(|w| w.parent.clone());
        let waiting: HashSet<String> = parents
            .filter(|p| self.windows.get(p).is_some_and(|w| w.phone.is_none()))
            .collect();
        if self.scrims.0 == waiting {
            return Ok(());
        }
        let root = |id: &String| {
            let window = self.windows.get(id)?;
            Some((window.prefix.clone(), window.has_frame()))
        };
        let gone: Vec<_> = self
            .scrims
            .0
            .difference(&waiting)
            .filter_map(root)
            .collect();
        let new: Vec<_> = waiting
            .difference(&self.scrims.0)
            .filter_map(root)
            .collect();
        Emitter::new(&mut self.out).frame(|em| {
            for (prefix, _) in &gone {
                em.destroy("view", &format!("{prefix}-scrim"))?;
            }
            for (prefix, has_frame) in &new {
                let corners = if *has_frame { "" } else { "rounded-window" };
                let class =
                    format!("absolute inset-0 pointer-events-none {corners} skin-window-scrim");
                let props = [
                    Prop::val("class", class),
                    Prop::val("order", "9000"),
                    Prop::val("enter", "opacity-0"),
                    Prop::val("exit", "opacity-0"),
                    Prop::val("transition", "opacity 200ms ease-out"),
                ];
                em.patch_with("view", &format!("{prefix}-root"), &[], |em| {
                    em.upsert("view", &format!("{prefix}-scrim"), &props)
                })?;
            }
            Ok(())
        })?;
        self.scrims.0 = waiting;
        Ok(())
    }
}
