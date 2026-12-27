//! The small panel that shows that the microphone is on.

use byo_kit::out::val;
use byo_kit::page::{Page, Part};

/// How many of the last levels can be seen
pub const BARS: usize = 14;

const HIGHEST: f32 = 22.0;

pub struct Shown<'a> {
    pub text: &'a str,
    /// From 0 to 1, the last one at the end. `None` if the microphone is off.
    pub levels: Option<&'a [f32]>,
    /// There is a button to end it.
    pub can_end: bool,
}

/// The view that the panel is in
pub fn frame(page: &mut Page) {
    // Above windows, but below menus
    let class = "absolute left-0 bottom-24 w-full flex-row justify-center pointer-events-none";
    let props = [val("order", "890000"), val("class", class)];
    page.put_with("view", "all", &props, |_| ());
}

fn bar_class(level: f32) -> String {
    let height = (level * HIGHEST).round().max(3.0);
    format!("w-[3px] h-[{height}px] rounded-full bg-accent")
}

fn bar_id(i: usize) -> String {
    format!("level-{i}")
}

pub fn panel(shown: &Shown) -> Part {
    Part::new("view", "panel", |id, page| {
        let class = "pointer-events-auto flex-row items-center gap-3 h-12 px-4 rounded-menu bg-raised border \
                     border-line shadow-lg";
        // Nothing below it should get those.
        let props = [val("class", class), val("events", "pointerdown")];
        page.put_with("view", id, &props, |page| {
            let icon = [
                val("name", "sf:mic.fill fd:audio-input-microphone"),
                val("size", "18"),
                val("class", "text-accent"),
            ];
            page.put("icon", "microphone", &icon);
            if shown.levels.is_some() {
                let class = "flex-row items-center gap-0.5 h-6";
                page.view("levels", class, |page| {
                    for i in 0..BARS {
                        page.view(&bar_id(i), &bar_class(0.0), |_| ());
                    }
                });
            }
            let class = "text-sm text-fg whitespace-nowrap";
            page.text("status", shown.text, class);
            if shown.can_end {
                let props = [val("label", "Done"), val("size", "sm")];
                page.put("button", "done", &props);
            }
        });
    })
}

/// They change so often that the rest shouldn't be sent again.
pub fn levels(levels: &[f32], page: &mut Page) {
    let missing = BARS.saturating_sub(levels.len());
    let all = std::iter::repeat_n(&0.0, missing).chain(levels);
    for (i, level) in all.take(BARS).enumerate() {
        page.patch("view", &bar_id(i), &[val("class", bar_class(*level))]);
    }
}
