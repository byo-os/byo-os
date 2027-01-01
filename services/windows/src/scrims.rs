//! What makes a window darker while it waits for a dialog in the middle of the screen, if the theme wants that
//! (`window-scrim`). Sheets don't need it, as they hang from their window. Under both, there is something that nobody sees above the
//! content, so that nothing in it can be pressed.

use std::collections::HashSet;
use std::io;

use byo::Prop;
use byo::emitter::Emitter;

use crate::Daemon;

/// The IDs of windows that have one, and of those whose content is covered
#[derive(Default)]
pub struct Scrims(HashSet<String>, HashSet<String>);

/// What the cover is called
pub const COVER: &str = "cover";

impl Scrims {
    /// A window is drawn from the beginning, so what was in its frame is gone.
    pub fn forget(&mut self, window: &str) {
        self.0.remove(window);
        self.1.remove(window);
    }

    /// Whether it is darker, as a dialog in it has to be answered first
    pub fn has(&self, window: &str) -> bool {
        self.0.contains(window)
    }
}

impl Daemon {
    /// Phones have something of their own below sheets.
    fn cover_waiting(&mut self) -> io::Result<()> {
        let dialogs = self.windows.values();
        let dialogs = dialogs.filter(|w| w.modal && !w.minimized && w.phone.is_none());
        let waiting: HashSet<String> = dialogs
            .filter_map(|w| w.parent.clone())
            .filter(|p| self.windows.get(p).is_some_and(|w| w.phone.is_none()))
            .collect();
        if self.scrims.1 == waiting {
            return Ok(());
        }
        let prefix = |id: &String| self.windows.get(id).map(|w| w.prefix.clone());
        let gone: Vec<_> = self
            .scrims
            .1
            .difference(&waiting)
            .filter_map(prefix)
            .collect();
        let new: Vec<_> = waiting
            .difference(&self.scrims.1)
            .filter_map(prefix)
            .collect();
        Emitter::new(&mut self.out).frame(|em| {
            for prefix in &gone {
                em.destroy("view", &format!("{prefix}-{COVER}"))?;
            }
            for prefix in &new {
                let props = [
                    Prop::val("class", "absolute inset-0 pointer-events-auto"),
                    Prop::val("order", "9000"),
                ];
                em.patch_with("view", &format!("{prefix}-content"), &[], |em| {
                    em.upsert("view", &format!("{prefix}-{COVER}"), &props)
                })?;
            }
            Ok(())
        })?;
        self.scrims.1 = waiting;
        Ok(())
    }

    pub fn draw_scrims(&mut self) -> io::Result<()> {
        self.cover_waiting()?;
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
            // The platform cuts off the corners of its windows.
            let has_corners = window.native.is_none() && !window.has_frame();
            Some((window.prefix.clone(), has_corners))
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
            for (prefix, has_corners) in &new {
                let corners = if *has_corners { "rounded-window" } else { "" };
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
