//! The small panel that shows that the microphone is on.

use byo_kit::floating::{self, Floating};
use byo_kit::out::val;
use byo_kit::page::{Page, Part};
use byo_kit::tr;

/// How many of the last levels can be seen
pub const BARS: usize = 14;

const HIGHEST: f32 = 22.0;

pub struct Shown<'a> {
    pub text: &'a str,
    /// From 0 to 1, the last one at the end. `None` if the microphone is off.
    pub levels: Option<&'a [f32]>,
    /// Who hears what is said, if it leaves this computer
    pub who: Option<&'a str>,
    /// There is a button to end it.
    pub can_end: bool,
}

/// The small panel for it
pub const PANEL: &str = "panel";

/// Wide enough for the longest text
const WIDTH: f64 = 340.0;

/// Put the panel on the screen, without anything in it.
pub fn frame(page: &mut Page) {
    let place = Floating {
        title: tr!("Dictation"),
        width: WIDTH,
        place: "bottom",
        ..Floating::default()
    };
    page.put(floating::KIND, PANEL, &place.props());
}

fn bar_class(level: f32) -> String {
    let height = (level * HIGHEST).round().max(3.0);
    format!("w-[3px] h-[{height}px] rounded-full bg-accent")
}

fn bar_id(i: usize) -> String {
    format!("level-{i}")
}

pub fn panel(shown: &Shown) -> Part {
    Part::new("view", "listening", |id, page| {
        let class = "w-full flex-row items-center gap-3 h-11 px-3 pb-1";
        page.view(id, class, |page| {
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
            page.view("words", "flex-1 min-w-0 flex-col", |page| {
                page.text("status", shown.text, "w-full text-sm text-fg truncate");
                // It has to be clear at any time that someone else hears it.
                if let Some(who) = shown.who {
                    let text = tr!("Sent to {who}", who);
                    page.text("who", &text, "w-full text-xs text-fg-muted truncate");
                }
            });
            if shown.can_end {
                let props = [val("label", tr!("Done")), val("size", "sm")];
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
