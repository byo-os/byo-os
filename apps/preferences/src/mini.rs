//! Small pictures of a desktop as some settings would make it, such as with a taskbar and the buttons of windows at
//! the right. They are drawn with the colors of the theme that is on, so they are never out of date.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::get;

use crate::matching::{
    APP_ACCENTS, BUTTONS, DESKTOP_LOOK, DOCK_LOOK, DOCK_SIDE, MENU_BAR, PANEL_LOOK,
};

/// How large one is
pub const SIZE: (f64, f64) = (200.0, 125.0);
/// Without the line around it
const INSIDE: (f64, f64) = (SIZE.0 - 2.0, SIZE.1 - 2.0);
/// How high menu bars and taskbars are
const BAR: f64 = 9.0;
/// The accent color of the app behind the other one, if they have their own
const OTHER: &str = "#16a34a";

struct Mini<'a> {
    id: &'a str,
    theme: Option<&'a [Prop]>,
    page: &'a mut Page,
    count: usize,
}

/// `value` says what a setting is. `theme` is the one that is on, if any.
pub fn desktop(id: &str, theme: Option<&[Prop]>, value: impl Fn(&str) -> String, page: &mut Page) {
    let get = |name| theme.and_then(|t| get(t, name));
    // Pictures are too much to load for this.
    let color = get("backdrop").filter(|_| value(DESKTOP_LOOK) != "picture");
    let picture = if color.is_none() { PICTURE } else { "" };
    let mut back = vec![
        val("class", format!("{BACK} {picture}")),
        val("width", SIZE.0.to_string()),
        val("height", SIZE.1.to_string()),
    ];
    back.extend(color.map(|color| val("background-color", color)));
    page.put_with("view", id, &back, |page| {
        let mut mini = Mini {
            id,
            theme,
            page,
            count: 0,
        };
        mini.draw(value);
    });
}

const BACK: &str = "relative shrink-0 rounded-lg rounded-always border border-line-strong overflow-clip \
                    pointer-events-none";
/// About the colors of our own picture
const PICTURE: &str = "bg-linear-to-br from-[#b9b9f5] via-[#aee4f0] to-[#f3c4dd] dark:from-[#2e1f6e] \
                       dark:via-[#0f3f5e] dark:to-[#4c1650]";

impl Mini<'_> {
    /// Something with a place and a size. What is in it is on top of it.
    fn part(
        &mut self,
        class: &str,
        [x, y, width, height]: [f64; 4],
        more: &[Prop],
        children: impl FnOnce(&mut Mini),
    ) {
        let id = format!("{}-{}", self.id, self.count);
        self.count += 1;
        let place = format!("absolute left-[{x}px] top-[{y}px] {class}");
        let mut props = vec![
            val("class", place),
            val("width", width.to_string()),
            val("height", height.to_string()),
        ];
        props.extend_from_slice(more);
        let (name, theme, mut count) = (self.id, self.theme, self.count);
        self.page.put_with("view", &id, &props, |page| {
            let mut mini = Mini {
                id: name,
                theme,
                page,
                count,
            };
            children(&mut mini);
            count = mini.count;
        });
        self.count = count;
    }

    fn fill(&mut self, class: &str, place: [f64; 4]) {
        self.part(class, place, &[], |_| ());
    }

    fn radius(&self, name: &str, usual: f64) -> Prop {
        let radius = self
            .theme
            .map_or(Some(usual), |t| get(t, name)?.parse().ok());
        val("border-radius", (radius.unwrap_or(0.0) * 0.35).to_string())
    }

    fn draw(&mut self, value: impl Fn(&str) -> String) {
        let (width, height) = INSIDE;
        let (dock, side, panel) = (value(DOCK_LOOK), value(DOCK_SIDE), value(PANEL_LOOK));
        let (menus, buttons) = (value(MENU_BAR), value(BUTTONS));
        let has_taskbar = dock == "taskbar";

        // What windows have for themselves
        let top = if panel == "bar" { BAR } else { 0.0 };
        let has_own = value(APP_ACCENTS) == "multicolor";
        let accent = has_own.then(|| val("accent", OTHER));
        let place = [62.0, top + 8.0, 104.0, 66.0];
        self.window(place, &buttons, &menus, accent.as_slice());
        self.window([34.0, top + 20.0, 104.0, 66.0], &buttons, &menus, &[]);

        if panel == "bar" {
            self.part(
                "bg-surface border-b border-line-strong",
                [0.0, 0.0, width, BAR],
                &[],
                |mini| {
                    if menus == "global" {
                        mini.words(5.0, 3.5, 4);
                    }
                    mini.status(width - 4.0);
                },
            );
        } else if panel == "corner" || !has_taskbar {
            let place = [width - 40.0, 0.0, 40.0, BAR];
            self.part(
                "bg-surface border-b border-l border-line-strong",
                place,
                &[],
                |mini| {
                    mini.status(36.0);
                },
            );
        }
        if menus == "vertical" {
            let place = [4.0, top + 4.0, 24.0, 34.0];
            self.part("bg-surface border border-line-strong", place, &[], |mini| {
                for row in 0..4 {
                    let y = 5.0 + 7.0 * f64::from(row);
                    mini.fill("bg-fg-muted", [4.0, y, 13.0, 2.0]);
                }
            });
        }
        match dock.as_str() {
            "taskbar" => {
                let place = [0.0, height - BAR, width, BAR];
                let class = "bg-surface border-t border-line-strong";
                self.part(class, place, &[], |mini| {
                    mini.fill("bg-accent", [2.0, 1.0, 14.0, 6.0]);
                    mini.fill(
                        "bg-control border border-line-strong",
                        [20.0, 1.0, 34.0, 6.0],
                    );
                    mini.fill(
                        "bg-control border border-line-strong",
                        [57.0, 1.0, 34.0, 6.0],
                    );
                    if panel == "taskbar" {
                        mini.status(width - 4.0);
                    }
                });
            }
            // Windows that are minimized
            "icons" => {
                for i in 0..3 {
                    let x = 8.0 + 18.0 * f64::from(i);
                    let place = [x, height - 18.0, 11.0, 11.0];
                    self.fill("bg-surface border border-line-strong", place);
                }
            }
            _ => self.dock(&side),
        }
    }

    fn dock(&mut self, side: &str) {
        let (width, height) = INSIDE;
        let (long, thick) = (70.0, 15.0);
        let place = match side {
            "left" => [3.0, (height - long) / 2.0, thick, long],
            "right" => [width - thick - 3.0, (height - long) / 2.0, thick, long],
            _ => [(width - long) / 2.0, height - thick - 3.0, long, thick],
        };
        let radius = [self.radius("window-radius", 12.0)];
        let is_upright = matches!(side, "left" | "right");
        self.part("bg-surface border border-line", place, &radius, |mini| {
            for i in 0..5 {
                let along = 4.0 + 13.0 * f64::from(i);
                let (x, y) = if is_upright {
                    (2.5, along)
                } else {
                    (along, 2.5)
                };
                let class = if i == 0 { "bg-accent" } else { "bg-fg-faint" };
                mini.fill(&format!("{class} rounded-[2px]"), [x, y, 9.0, 9.0]);
            }
        });
    }

    /// Something like the titles of menus
    fn words(&mut self, x: f64, y: f64, count: u8) {
        for i in 0..count {
            let x = x + 13.0 * f64::from(i);
            self.fill("bg-fg-muted", [x, y, 9.0, 2.0]);
        }
    }

    /// The clock and what is next to it, up to here
    fn status(&mut self, end: f64) {
        self.fill("bg-fg-muted", [end - 14.0, 3.5, 14.0, 2.0]);
        for i in 0..2 {
            let x = end - 21.0 - 6.0 * f64::from(i);
            self.fill("bg-fg-muted rounded-[1px]", [x, 3.0, 3.0, 3.0]);
        }
    }

    fn window(&mut self, place: [f64; 4], buttons: &str, menus: &str, accent: &[Prop]) {
        let [_, _, width, height] = place;
        let mut more = vec![self.radius("window-radius", 12.0)];
        more.extend_from_slice(accent);
        let class = "bg-surface border border-line-strong overflow-clip";
        self.part(class, place, &more, |mini| {
            mini.part("bg-titlebar", [0.0, 0.0, width, 10.0], &[], |mini| {
                // How many of them are at the left and at the right
                let (left, right) = match buttons {
                    "left" => (3, 0),
                    "split" => (1, 2),
                    "split-minimize" | "split-zoom" => (1, 1),
                    "menu" => (1, 2),
                    "menu-only" => (1, 0),
                    _ => (0, 3),
                };
                let class = "bg-control border border-line-strong rounded-[1px]";
                for i in 0..left {
                    mini.fill(class, [3.0 + 7.0 * f64::from(i), 2.0, 5.5, 5.5]);
                }
                for i in 0..right {
                    mini.fill(class, [width - 10.5 - 7.0 * f64::from(i), 2.0, 5.5, 5.5]);
                }
            });
            let top = match menus {
                "window" => {
                    mini.words(4.0, 13.0, 3);
                    18.0
                }
                _ => 13.0,
            };
            // A sidebar with something that is selected, and a page
            mini.fill("bg-accent", [3.0, top, 26.0, 6.0]);
            for row in 0..3 {
                let y = top + 10.0 + 7.0 * f64::from(row);
                mini.fill("bg-fg-faint", [5.0, y, 18.0, 2.0]);
            }
            mini.fill("bg-line", [32.0, top - 2.0, 1.0, height - top]);
            for row in 0..5 {
                let y = top + 2.0 + 7.0 * f64::from(row);
                let long = if row % 2 == 0 { 58.0 } else { 44.0 };
                mini.fill("bg-fg-faint", [37.0, y, long, 2.0]);
            }
        });
    }
}
