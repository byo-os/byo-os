//! The title bar, and what a theme changes while windows are open.

use std::io::{self, Write};

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::Prop;

use crate::controls::Buttons;
use crate::signs::Signs;
use crate::window::{Mode, Window, length};

/// What there is at least between the title and the edge
const AROUND: f64 = 8.0;
/// Windows that are narrower don't have the title in their middle, but between the buttons.
const NARROW: f64 = 300.0;

/// How a title bar is divided
struct Paddings {
    class: String,
    /// How much further the lines next to the title go to the left and to the right, up to the buttons
    reach: (f64, f64),
}

impl Window {
    fn paddings(&self) -> Paddings {
        let look = self.look;
        let is_narrow = self.size.w < NARROW;
        if look.signs == Signs::Dots && look.buttons != Buttons::Split && !look.title_left {
            // The title is in the middle, unless there is hardly any space next to the buttons.
            let class = match (is_narrow, look.buttons) {
                (false, _) => "px-24",
                (_, Buttons::Right) => "pl-3 pr-24",
                _ => "pl-24 pr-3",
            };
            return Paddings {
                class: class.into(),
                reach: (0.0, 0.0),
            };
        }
        let (left, right) = self.corners_with_buttons();
        let around = match self.look.signs {
            Signs::Boxes => AROUND / 2.0,
            _ => AROUND,
        };
        let (left, right) = (left.max(around), right.max(around));
        if is_narrow || look.title_left {
            return Paddings {
                class: format!("pl-[{left}px] pr-[{right}px]"),
                reach: (0.0, 0.0),
            };
        }
        let most = left.max(right);
        Paddings {
            class: format!("px-[{most}px]"),
            reach: (most - left, most - right),
        }
    }

    fn bar_class(&self) -> String {
        let look = match self.active {
            true => "skin-titlebar skin-titlebar-active",
            false => "skin-titlebar",
        };
        let corners = match self.mode {
            Mode::Floating if !self.look.has_frame() => "rounded-t-window",
            _ => "",
        };
        let place = match self.look.title_left {
            true => "justify-start",
            false => "justify-center",
        };
        let paddings = self.paddings().class;
        let below = match 2.0 * self.moved().1 {
            0.0 => String::new(),
            below => format!(" pb-[{below}px]"),
        };
        format!("relative flex-row items-center {place} w-full {paddings}{below} {corners} {look}")
    }

    fn title_class(&self) -> &'static str {
        match self.active {
            true => "whitespace-nowrap skin-titlebar-text skin-titlebar-text-active",
            false => "whitespace-nowrap skin-titlebar-text",
        }
    }

    /// The lines at both sides of the title, which only some themes have
    fn stripes(&self) -> Vec<(&'static str, Prop)> {
        if self.look.signs != Signs::Boxes {
            return Vec::new();
        }
        let look = match self.active {
            true => "skin-titlebar-lines skin-titlebar-lines-active",
            false => "skin-titlebar-lines",
        };
        let (left, right) = self.paddings().reach;
        let height = self.stripes_height();
        let class = |margins: String| {
            let class = format!("flex-1 h-[{height}px] pointer-events-none {margins} {look}");
            Prop::val("class", class)
        };
        let mut stripes = Vec::new();
        if !self.look.title_left {
            stripes.push(("lineleft", class(format!("ml-[-{left}px] mr-1"))));
        }
        stripes.push(("lineright", class(format!("ml-1 mr-[-{right}px]"))));
        stripes
    }

    /// The icon of the app. The one of a file is there instead of it, if there is a file.
    fn app_icon(&self) -> Option<Vec<Prop>> {
        if !self.look.has_icons() || !self.path.is_empty() {
            return None;
        }
        let shown = if self.app_icon.is_some() {
            ""
        } else {
            "hidden"
        };
        let class = format!("w-4 h-4 shrink-0 mr-1.5 pointer-events-none {shown}");
        let mut props = vec![Prop::val("class", class)];
        let icon = self.app_icon.iter();
        props.extend(icon.map(|icon| Prop::val("background-image", icon.clone())));
        Some(props)
    }

    /// How high the lines next to the title are. That is even, so that they end with the same color.
    fn stripes_height(&self) -> f64 {
        2.0 * (self.look.bar() * 0.32).floor()
    }

    pub fn expand_bar<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let bar = [
            Prop::val("class", self.bar_class()),
            length("height", self.bar()),
            Prop::val("surface", "chrome"),
            Prop::val("events", "pointerdown,dblclick"),
        ];
        em.upsert_with("view", &part("bar"), &bar, |em| {
            let (title, class) = (self.title.as_str(), self.title_class());
            let title_id = part("title");
            // It isn't below the buttons if there is little space.
            let clip = part("clip");
            let (before, after): (Vec<_>, Vec<_>) = self
                .stripes()
                .into_iter()
                .partition(|(name, _)| *name == "lineleft");
            for (name, class) in before {
                em.upsert("view", &part(name), &[class])?;
            }
            if let Some(icon) = self.app_icon() {
                em.upsert("view", &part("appicon"), &icon)?;
            }
            if !self.path.is_empty() {
                let props = [
                    Prop::val("class", "shrink-0 mr-1.5"),
                    Prop::val("events", "pointerdown,pointermove,pointerup"),
                    Prop::flag("draggable"),
                ];
                em.upsert_with("view", &part("proxy"), &props, |em| {
                    let icon = [
                        Prop::val("path", self.path.clone()),
                        Prop::val("size", (self.bar() - 2.0).min(18.0).to_string()),
                        Prop::val("class", "pointer-events-none"),
                    ];
                    em.upsert("file-icon", &part("file"), &icon)
                })?;
            }
            byo_write!(em, +view {clip} class="min-w-0 overflow-hidden pointer-events-none" {
                +text {title_id} content={title} class={class}
            })?;
            for (name, class) in after {
                em.upsert("view", &part(name), &[class])?;
            }
            self.draw_buttons(em)
        })
    }

    /// Draw a title bar that is there as it is now, without its buttons.
    pub fn draw_bar<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let class = [Prop::val("class", self.bar_class())];
        em.patch("view", &part("bar"), &class)?;
        let class = [Prop::val("class", self.title_class())];
        em.patch("text", &part("title"), &class)?;
        for (name, class) in self.stripes() {
            em.patch("view", &part(name), &[class])?;
        }
        match self.app_icon() {
            Some(icon) => em.patch("view", &part("appicon"), &icon),
            None => Ok(()),
        }
    }

    /// The parts of the frame that are made again if the theme wants others: the title bar with all
    /// that is in it, or only the buttons
    pub fn built(&self) -> Vec<&'static str> {
        match self.controls_in() {
            Some("bar") => vec!["bar"],
            Some(_) => self.groups().iter().map(|group| group.name).collect(),
            None => Vec::new(),
        }
    }

    /// Draw the frame as the theme wants it now, around content that stays. `old` is what
    /// [`Window::built`] has said before.
    pub fn build_again<W: Write>(
        &self,
        em: &mut Emitter<W>,
        old: &[&'static str],
    ) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        for name in old {
            em.destroy("view", &part(name))?;
        }
        if !self.is_sheet() {
            let bar = self.bar();
            let height = [length("height", self.size.h + bar)];
            em.patch_with("view", &part("root"), &height, |em| {
                if bar > 0.0 {
                    self.expand_bar(em)?;
                }
                // Mentioned here, so that the title bar goes before it
                let below = if self.has_mask() { "mask" } else { "content" };
                em.patch("view", &part(below), &[length("top", bar)])
            })?;
            for (name, props) in self.grips() {
                em.patch("view", &part(name), &props)?;
            }
        }
        self.write_position(em)
    }
}
