//! One thing at a time: everything but the window in front, or its app, gets dark (Focus Mode), or can't be reached at all until
//! someone ends it with a key (Single App).

use byo_kit::out::{flag, val};
use byo_kit::tr;

use crate::draw::Made;
use crate::hub::Hub;

const CURTAIN: &str = "curtain";

#[derive(Default)]
pub struct Focus {
    /// The app that one can't leave
    pinned: Option<String>,
}

impl Focus {
    pub fn update(&mut self, hub: &mut Hub, made: &mut Made) {
        let windows = hub.windows();
        let active = windows.iter().find(|w| w.is_active && !w.is_minimized);
        let is_single = hub.is("single-app");
        if is_single && self.pinned.is_none() {
            self.pinned = active.map(|w| w.app.clone());
            if let Some(window) = active {
                hub.message("fullscreen", &window.id, &[]);
            }
        } else if !is_single
            && let Some(app) = self.pinned.take()
            && let Some(window) = windows.iter().find(|w| w.app == app)
        {
            hub.message("unfullscreen", &window.id, &[]);
        }
        if let (Some(app), Some(active)) = (&self.pinned, active)
            && active.app != *app
            && let Some(window) = windows.iter().find(|w| w.app == *app)
        {
            hub.message("activate", &window.id, &[]);
        }
        let mode = hub.get("focus-mode");
        let order = active.map(|active| match mode {
            // All windows of the app that are in front of others
            "app" => {
                let same = windows
                    .iter()
                    .take_while(|w| w.app == active.app || w.is_minimized);
                let same = same.filter(|w| !w.is_minimized);
                same.last().map_or(active.order, |w| w.order)
            }
            _ => active.order,
        });
        let curtain = order.filter(|_| !mode.is_empty() || is_single);
        let props = curtain.map(|order| {
            let dim = match is_single {
                true => 1.0,
                false => hub.number("focus-dim").clamp(0.1, 1.0),
            };
            let through = if is_single { "" } else { "pointer-events-none" };
            vec![
                val(
                    "class",
                    format!("absolute left-0 top-0 w-full h-full bg-black {through}"),
                ),
                val("opacity", dim.to_string()),
                val("order", format!("{:.0}", order - 1.0)),
                val("aria-hidden", "true"),
                flag("whole-screen"),
            ]
        });
        made.have("view", CURTAIN, props, &hub.out);
        let keys = is_single.then(|| {
            let keys = "Ctrl+Alt+Escape";
            vec![
                val("keys", keys),
                flag("always"),
                val("label", tr!("End Single App")),
            ]
        });
        made.have("shortcut", "end-single-app", keys, &hub.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;
    use byo_kit::out::test_out;

    #[test]
    fn only_one_window() {
        let (out, take) = test_out();
        let mut hub = Hub::new(out);
        hub.observe(true, false, &[]);
        let windows = "+window-info w:1 window=a:w app-id=a order=1010 active
            +window-info w:2 window=b:w app-id=b order=1000";
        hub.apply(&parse(windows).unwrap());
        let (mut focus, mut made) = (Focus::default(), Made::default());
        hub.settings.insert("focus-mode".into(), "window".into());
        focus.update(&mut hub, &mut made);
        let out = take();
        assert!(
            out.contains("+view curtain") && out.contains("order=1009"),
            "{out}"
        );
        hub.settings.insert("focus-mode".into(), String::new());
        hub.settings.insert("single-app".into(), "true".into());
        focus.update(&mut hub, &mut made);
        assert!(take().contains(".fullscreen a:w"));
        hub.apply(&parse("@window-info w:1 ~active @window-info w:2 active").unwrap());
        focus.update(&mut hub, &mut made);
        assert!(take().contains(".activate a:w"));
        hub.settings.insert("single-app".into(), "false".into());
        focus.update(&mut hub, &mut made);
        let out = take();
        assert!(
            out.contains("-view curtain") && out.contains(".unfullscreen a:w"),
            "{out}"
        );
    }
}
