//! The title bar, and what a theme changes while windows are open.

use std::io::{self, Write};
use std::time::Instant;

use byo::byo_write;
use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::localized::second::{self, Kind};

use crate::Daemon;
use crate::controls::{BarShape, Buttons, Use};
use crate::menubar::{MENUS, MENUS_BUTTON};
use crate::signs::Signs;
use crate::window::{Mode, Window, length};

/// What there is at least between the title and the edge
const AROUND: f64 = 8.0;
/// Windows that are narrower don't have the title in their middle, but between the buttons.
const NARROW: f64 = 300.0;

impl Daemon {
    /// Show title bars in the full screen as long as the menu bar is there, or take them away. Windows with a
    /// toolbar at the top of their content only get further down.
    pub fn update_full_bars(&mut self, now: Instant) -> io::Result<()> {
        let is_busy = self.overview.is_some() || self.swipe.is_some();
        self.draw_full_edges(is_busy)?;
        let mut is_any = false;
        let over_on = |space: u64| {
            let panels = self.reserved.iter();
            let its = panels.filter(|r| self.is_beside(r, space));
            let over = its.map(|r| r.over).fold(0.0, f64::max);
            // Without a panel there, it is at the top.
            (over > 0.0 || self.brings_full_bar(space)).then_some(over)
        };
        let shown: Vec<(u64, f64)> = (self.spaces.list.iter())
            .filter(|s| self.spaces.is_shown(s.id))
            .filter_map(|s| Some((s.id, over_on(s.id)?)))
            .collect();
        let mut pushed = Vec::new();
        for (id, window) in &mut self.windows {
            let over = shown.iter().find(|(space, _)| *space == window.space);
            let has_one = !is_busy && window.is_full_on_desk() && !window.minimized;
            let over = over.filter(|_| has_one);
            let below = over.map(|(_, over)| *over);
            is_any |= below.is_some();
            let old = std::mem::replace(&mut window.below, below);
            let (was_pushed, is_pushed) = (window.room.is_pushed, window.is_pushed());
            if old == below && was_pushed == is_pushed {
                continue;
            }
            if was_pushed || is_pushed {
                pushed.push(id.clone());
            }
            let part = |name: &str| format!("{}-{name}", window.prefix);
            if below.is_some() && !is_pushed {
                let none: [Prop; 0] = [];
                Emitter::new(&mut self.out).frame(|em| {
                    em.patch_with("view", &part("root"), &none, |em| window.draw_full_bar(em))
                })?;
                continue;
            }
            window.usage = Use::default();
            if old.is_none() || was_pushed {
                continue;
            }
            Emitter::new(&mut self.out).frame(|em| {
                em.destroy("view", &part("fullbar"))?;
                // Those of the content were in it.
                window.draw_controls(em)
            })?;
        }
        for id in pushed {
            self.push(&id, now)?;
        }
        if !is_any {
            // Nobody says that the pointer has left what is gone.
            self.use_full_bar(None);
        }
        Ok(())
    }
}

/// How a title bar is divided
struct Paddings {
    class: String,
    /// How much further the lines next to the title go to the left and to the right, up to the buttons
    reach: (f64, f64),
}

impl Window {
    fn paddings(&self) -> Paddings {
        let look = self.look;
        // There is nothing but the title between the buttons of a tab.
        let is_narrow = self.size.w < NARROW || look.shape == BarShape::Tab;
        if look.signs == Signs::Dots
            && !self.has_menus_button()
            && look.buttons != Buttons::Split
            && !look.title_left
            && self.remote.is_none()
        {
            // The title is in the middle, unless there is hardly any space next to the buttons.
            let class = match (is_narrow, look.buttons) {
                (false, _) => "px-24",
                (_, Buttons::Right) => "ps-3 pe-24",
                _ => "ps-24 pe-3",
            };
            return Paddings {
                class: class.into(),
                reach: (0.0, 0.0),
            };
        }
        let (left, right) = self.corners_with_buttons();
        let around = match self.look.signs {
            Signs::Boxes => AROUND / 2.0,
            Signs::Flat => AROUND * 1.5,
            _ => AROUND,
        };
        // What comes first doesn't touch the buttons before it.
        let left = match look.title_left && left > 0.0 {
            true => left + AROUND / 2.0,
            false => left,
        };
        let (left, right) = (left.max(around), right.max(around));
        if is_narrow || look.title_left {
            return Paddings {
                class: format!("ps-[{left}px] pe-[{right}px]"),
                reach: (0.0, 0.0),
            };
        }
        let most = left.max(right);
        Paddings {
            class: format!("px-[{most}px]"),
            reach: (most - left, most - right),
        }
    }

    /// Whether there is something behind the title bar that also covers the frame next to it and above it
    fn has_wide_back(&self) -> bool {
        let is_wide = self.look.shape == BarShape::Wide && !self.is_box();
        is_wide && self.has_frame() && self.bar() > 0.0 && self.mode == Mode::Floating
    }

    /// That, and the lines of the frame, which go on along the title bar, so both are one piece. They are in the
    /// view of the frame, so they are there and below the title when that is.
    fn wide_back(&self) -> Vec<(&'static str, Vec<Prop>)> {
        if self.look.shape != BarShape::Wide {
            return Vec::new();
        }
        let (width, top) = self.look.frame();
        let place = format!("absolute left-[-{width}px] right-[-{width}px] top-[-{top}px]");
        let class = |more: &str, name: &str| {
            let look = match (self.has_wide_back(), self.looks_active()) {
                (false, _) => "hidden".to_owned(),
                (_, true) => format!("{name} {name}-active"),
                (_, false) => name.to_owned(),
            };
            Prop::val("class", format!("{place} {more}{look}"))
        };
        let height = self.drawn_bar() + top;
        let below = format!("bottom-[-{width}px] ");
        vec![
            (
                "wide",
                vec![class("", "skin-titlebar-wide"), length("height", height)],
            ),
            ("sides", vec![class(&below, "skin-titlebar-wide-sides")]),
        ]
    }

    /// The frame with these in it
    pub fn expand_line<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let line = format!("{}-line", self.prefix);
        em.upsert_with("view", &line, &self.line_props(), |em| self.expand_wide(em))
    }

    fn expand_wide<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        for (name, props) in self.wide_back() {
            em.upsert("view", &format!("{}-{name}", self.prefix), &props)?;
        }
        Ok(())
    }

    fn bar_class(&self) -> String {
        let look = match self.looks_active() {
            // The rest is behind it, and larger.
            true if self.has_wide_back() => "skin-titlebar-wide-bar skin-titlebar-wide-bar-active",
            false if self.has_wide_back() => "skin-titlebar-wide-bar",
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
        if self.has_tab() {
            let place = self.tab_place();
            return format!(
                "{place} dir-auto flex-row items-center justify-start {paddings} {look}"
            );
        }
        let below = match 2.0 * self.moved().1 {
            0.0 => String::new(),
            below => format!(" pb-[{below}px]"),
        };
        format!(
            "relative dir-auto flex-row items-center {place} w-full {paddings}{below} {corners} {look}"
        )
    }

    fn title_class(&self) -> &'static str {
        // The one in the second language is cut off first.
        match (self.looks_active(), self.second().is_some()) {
            (true, false) => "truncate skin-titlebar-text skin-titlebar-text-active",
            (false, false) => "truncate skin-titlebar-text",
            (true, true) => {
                "truncate shrink-0 max-w-full skin-titlebar-text skin-titlebar-text-active"
            }
            (false, true) => "truncate shrink-0 max-w-full skin-titlebar-text",
        }
    }

    /// What is around the title, which some themes have something bright behind
    fn title_box_class(&self) -> String {
        let look = match self.looks_active() {
            true => "skin-titlebar-title skin-titlebar-title-active",
            false => "skin-titlebar-title",
        };
        // The title of a file has a menu. Everything else is for the title bar.
        let events = if self.shown_path().is_empty() {
            " pointer-events-none"
        } else {
            ""
        };
        // Without a title, the lines at its sides would have a gap.
        let look = if self.is_over { "hidden" } else { look };
        let row = match self.second().is_some() {
            true => " flex-row items-center gap-2",
            false => "",
        };
        format!("min-w-0 overflow-hidden{row}{events} {look}")
    }

    /// The title in a second language, if the theme has one. That of a file or website isn't translated.
    fn second(&self) -> Option<[Prop; 3]> {
        let second = second::of(Kind::Title, "", &self.bar_title())?;
        let class = format!(
            "min-w-0 truncate skin-second-label skin-second-title {}",
            second.size
        );
        Some([
            Prop::val("content", second.text),
            Prop::val("lang", second.language),
            Prop::val("class", class),
        ])
    }

    /// The lines at both sides of the title, which only some themes have
    fn stripes(&self) -> Vec<(&'static str, Prop)> {
        if self.look.signs != Signs::Boxes || self.look.shape == BarShape::Tab {
            return Vec::new();
        }
        let look = match self.looks_active() {
            true => "skin-titlebar-lines skin-titlebar-lines-active",
            false => "skin-titlebar-lines",
        };
        let (left, right) = self.paddings().reach;
        let height = self.stripes_height();
        let class = |margins: String| {
            let class = format!("flex-1 h-[{height}px] pointer-events-none {margins} {look}");
            Prop::val("class", class)
        };
        let (me, ms) = if self.is_over {
            ("", "")
        } else {
            ("me-1", "ms-1")
        };
        let mut stripes = Vec::new();
        if !self.look.title_left {
            stripes.push(("lineleft", class(format!("ms-[-{left}px] {me}"))));
        }
        stripes.push(("lineright", class(format!("{ms} me-[-{right}px]"))));
        stripes
    }

    /// The type and the props of the icon of the app. The one of a file is there instead of it, if there is a file.
    fn app_icon(&self) -> Option<(&'static str, Vec<Prop>)> {
        if !self.look.has_icons() || !self.shown_path().is_empty() || self.is_dialog {
            return None;
        }
        let (size, sides) = match self.look.signs {
            Signs::Flat => ("20", "w-5 h-5 me-2"),
            _ => ("16", "w-4 h-4 me-1.5"),
        };
        let class = |shown| {
            let class = format!("{sides} shrink-0 pointer-events-none {shown}");
            Prop::val("class", class.trim_end().to_owned())
        };
        Some(match self.app_icon.clone() {
            None => ("view", vec![class("hidden")]),
            // That of a window whose app isn't known
            Some(icon) if icon.starts_with('$') => {
                ("view", vec![class(""), Prop::val("background-image", icon)])
            }
            Some(name) => {
                let props = [Prop::val("name", name), Prop::val("size", size)];
                ("icon", [class("")].into_iter().chain(props).collect())
            }
        })
    }

    /// The sign after the title, if there is one
    fn title_sign(&self) -> Option<Prop> {
        let is_there = self.look.has_title_sign()
            && !self.is_dialog
            && !self.is_sheet()
            && !self.is_over
            && self.buttons.as_ref().is_none_or(|names| !names.is_empty());
        let look = match self.looks_active() {
            true => "skin-titlebar-menu-sign skin-titlebar-menu-sign-active",
            false => "skin-titlebar-menu-sign",
        };
        let class = format!("shrink-0 pointer-events-none {look}");
        is_there.then(|| Prop::val("class", class))
    }

    /// How far the title goes beyond the title bar
    pub fn title_raise(&self) -> f64 {
        if self.look.shape != BarShape::Bubble {
            return 0.0;
        }
        // There is nothing above a window that fills the screen.
        // Those of other windows are only as high as the frame.
        match (self.mode, self.looks_active()) {
            (Mode::Floating, true) => self.look.raise(),
            (Mode::Floating, false) => self.look.raise().min(self.look.frame().1),
            _ => 0.0,
        }
    }

    /// What the title is in, together with its icon, if that is higher than the title bar. It ends where that does.
    fn bubble(&self) -> Option<Prop> {
        if self.look.shape != BarShape::Bubble {
            return None;
        }
        let raise = self.title_raise();
        let look = match self.looks_active() {
            true => "skin-titlebar-bubble skin-titlebar-bubble-active",
            false => "skin-titlebar-bubble",
        };
        let class = format!(
            "relative flex-row items-center self-end min-w-0 h-[{}px] mt-[-{raise}px] {look}",
            self.title_bar() + raise
        );
        Some(Prop::val("class", class))
    }

    fn bar_events(&self) -> &'static str {
        match self.look.shape {
            // One can move it, and has to know how wide it is for that.
            BarShape::Tab => "pointerdown,dblclick,pointermove,pointerup,resize",
            _ => "pointerdown,dblclick",
        }
    }

    /// The height of what the title is in
    fn drawn_bar(&self) -> f64 {
        match self.has_tab() {
            true => self.tab_height(),
            false => self.title_bar(),
        }
    }

    /// How high the lines next to the title are. That is even, so that they end with the same color.
    fn stripes_height(&self) -> f64 {
        2.0 * (self.look.bar() * 0.32).floor()
    }

    pub fn expand_bar<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let bar = [
            Prop::val("class", self.bar_class()),
            length("height", self.drawn_bar()),
            Prop::val("surface", "chrome"),
            Prop::val("events", self.bar_events()),
        ];
        em.upsert_with("view", &part("bar"), &bar, |em| {
            let (before, after): (Vec<_>, Vec<_>) = self
                .stripes()
                .into_iter()
                .partition(|(name, _)| *name == "lineleft");
            for (name, class) in before {
                em.upsert("view", &part(name), &[class])?;
            }
            match self.bubble() {
                Some(class) => em.upsert_with("view", &part("bubble"), &[class], |em| {
                    self.expand_title(em)
                })?,
                None => self.expand_title(em)?,
            }
            for (name, class) in after {
                em.upsert("view", &part(name), &[class])?;
            }
            self.draw_buttons(em)
        })
    }

    /// The title, and what is before it
    fn expand_title<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let (title, class) = (self.bar_title(), self.title_class());
        let title_id = part("title");
        // It isn't below the buttons if there is little space.
        let clip = part("clip");
        if let Some((kind, icon)) = self.app_icon() {
            em.upsert(kind, &part("appicon"), &icon)?;
        }
        if !self.shown_path().is_empty() {
            let props = [
                Prop::val("class", "shrink-0 me-1.5"),
                Prop::val("events", "pointerdown,pointermove,pointerup"),
                Prop::flag("draggable"),
            ];
            em.upsert_with("view", &part("proxy"), &props, |em| {
                let icon = [
                    Prop::val("path", self.shown_path()),
                    Prop::val("size", (self.title_bar() - 2.0).min(18.0).to_string()),
                    Prop::val("class", "pointer-events-none"),
                ];
                em.upsert("file-icon", &part("file"), &icon)
            })?;
        }
        let mut around = vec![Prop::val("class", self.title_box_class())];
        if !self.shown_path().is_empty() {
            around.push(Prop::val("events", "pointerdown"));
        }
        em.upsert_with("view", &clip, &around, |em| {
            byo_write!(em, +text {title_id} content={title.as_str()} class={class})?;
            match self.second() {
                Some(props) => em.upsert("text", &part("second"), &props),
                None => Ok(()),
            }
        })?;
        let Some(sign) = self.title_sign() else {
            return Ok(());
        };
        let around = [
            Prop::val(
                "class",
                "w-6 h-6 ms-1 shrink-0 items-center justify-center skin-titlebar-menu",
            ),
            Prop::val("events", "pointerdown"),
        ];
        em.upsert_with("view", &part("menu"), &around, |em| {
            em.upsert("view", &part("menusign"), &[sign])
        })
    }

    /// Draw a title bar that is there as it is now, without its buttons.
    pub fn draw_bar<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        if self.native.is_some() {
            // That of the platform is there instead.
            return Ok(());
        }
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let class = [Prop::val("class", self.bar_class())];
        em.patch("view", &part("bar"), &class)?;
        if self.has_tab() {
            // There is no frame below it if the window fills the screen.
            let height = [length("height", self.drawn_bar())];
            em.patch("view", &part("bar"), &height)?;
        }
        for (name, props) in self.wide_back() {
            em.patch("view", &part(name), &props)?;
        }
        if let Some(class) = self.bubble() {
            em.patch("view", &part("bubble"), &[class])?;
        }
        let class = [Prop::val("class", self.title_class())];
        em.patch("text", &part("title"), &class)?;
        let class = [Prop::val("class", self.title_box_class())];
        em.patch("view", &part("clip"), &class)?;
        for (name, class) in self.stripes() {
            em.patch("view", &part(name), &[class])?;
        }
        if let Some(sign) = self.title_sign() {
            em.patch("view", &part("menusign"), &[sign])?;
        }
        match self.app_icon() {
            // It stays where it is, also if it is of another type now.
            Some((kind, icon)) => em.upsert(kind, &part("appicon"), &icon),
            None => Ok(()),
        }
    }

    /// The title bar of a window in the full screen, which slides in from the menu bar above it. Its content
    /// stays where it is.
    pub fn draw_full_bar<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        let part = |name: &str| format!("{}-{name}", self.prefix);
        let (height, below) = (self.look.bar(), self.below.unwrap_or(0.0));
        let class = format!(
            "absolute dir-auto start-0 w-full flex-row items-center justify-center translate-y-0 \
             transition-transform duration-200 ease-out {} skin-titlebar skin-titlebar-active",
            self.paddings().class
        );
        // It has further to go than the menu bar, which it is behind, so one never sees it above that.
        let hidden = format!("translate-y-[-{}px]", below + height + 4.0);
        let bar = [
            Prop::val("class", class),
            length("top", below),
            length("height", height),
            Prop::val("order", "1"),
            Prop::val("surface", "chrome"),
            Prop::val("events", "pointerdown,dblclick,pointerenter,pointerleave"),
            Prop::val("enter", hidden.clone()),
            Prop::val("exit", hidden),
        ];
        em.upsert_with("view", &part("fullbar"), &bar, |em| {
            let class = "min-w-0 overflow-hidden pointer-events-none";
            em.upsert_with(
                "view",
                &part("fullclip"),
                &[Prop::val("class", class)],
                |em| {
                    let class = "truncate skin-titlebar-text skin-titlebar-text-active";
                    let title = [
                        Prop::val("content", self.title.clone()),
                        Prop::val("class", class),
                    ];
                    em.upsert("text", &part("fulltitle"), &title)
                },
            )?;
            self.draw_buttons(em)
        })
    }

    /// The parts of the frame that are made again if the theme wants others: the title bar with all
    /// that is in it, or only the buttons
    pub fn built(&self) -> Vec<&'static str> {
        let mut parts: Vec<_> = match self.controls_in() {
            Some("bar") => vec!["bar"],
            Some("fullbar") => vec!["fullbar"],
            Some(_) => (self.groups().iter().map(|group| group.name))
                .chain(self.has_menus_button().then_some(MENUS_BUTTON))
                .collect(),
            None => Vec::new(),
        };
        parts.extend(self.back_name());
        parts.extend(self.has_shown_row().then_some(MENUS));
        if self.is_wrapped() {
            // Sheets have none.
            parts.extend(self.grips().iter().map(|(name, _)| *name));
        }
        parts.extend(self.marks().iter().map(|(name, _)| *name));
        parts.extend(self.has_labels().then_some("labels"));
        parts.extend(self.wide_back().iter().map(|(name, _)| *name));
        parts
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
        if self.is_wrapped() {
            self.wrap_again(em)?;
        }
        if self.look.shape == BarShape::Wide {
            em.patch_with("view", &part("line"), &[], |em| self.expand_wide(em))?;
        }
        if self.is_sheet() {
            self.draw_controls(em)?;
        } else {
            let bar = self.bar();
            let height = [length("height", self.drawn().h + bar)];
            em.patch_with("view", &part("root"), &height, |em| {
                self.draw_back(em)?;
                if bar > 0.0 {
                    self.expand_bar(em)?;
                }
                self.draw_menus_row(em)?;
                // Mentioned here, so that the title bar goes before it
                let below = if self.has_mask() { "mask" } else { "content" };
                em.patch("view", &part(below), &[length("top", bar)])?;
                self.draw_marks(em)?;
                for (name, props) in self.grips().iter().filter(|_| self.is_wrapped()) {
                    em.upsert("view", &part(name), props)?;
                }
                Ok(())
            })?;
            for (name, props) in self.grips().iter().filter(|_| !self.is_wrapped()) {
                em.patch("view", &part(name), props)?;
            }
        }
        self.write_position(em)
    }
}
