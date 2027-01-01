//! The bar as a part of the taskbar: the icons and the clock are at the end of that, and there is nothing at the top of the
//! screen. Whoever has the taskbar says where with a `status-area`. See “The end of a taskbar” in `services/DESKTOP.md`.

use std::io::Write;
use std::time::Instant;

use byo::Prop;
use byo::protocol::Command;
use byo_kit::bar;

use crate::draw::{BAR, Places};
use crate::menus::Menus;
use crate::tray::PAD;
use crate::{Object, Panel, is, text};

/// Between the taskbar and what opens from it
const AWAY: f64 = 8.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Bottom,
    Left,
    Right,
    Top,
}

impl Side {
    fn parse(name: &str) -> Self {
        match name {
            "left" => Self::Left,
            "right" => Self::Right,
            "top" => Self::Top,
            _ => Self::Bottom,
        }
    }

    /// Whether what is there is in a row, not in a column
    pub fn is_level(self) -> bool {
        matches!(self, Self::Bottom | Self::Top)
    }
}

/// A taskbar that has a place for us
#[derive(Debug, Clone, PartialEq)]
pub struct Area {
    id: String,
    /// What the bar goes into
    view: String,
    pub side: Side,
    /// Where the whole taskbar is on its screen
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// If there are several
    pub screen: String,
    pub is_hidden: bool,
    /// It is another one each time that something else in the taskbar is pressed.
    pressed: String,
}

impl Area {
    fn new(object: &Object) -> Self {
        let side = |name| text(object, name).parse().unwrap_or(0.0);
        Self {
            id: object.id.clone(),
            view: bar::whole(text(object, "view"), object),
            side: Side::parse(text(object, "side")),
            x: side("x"),
            y: side("y"),
            width: side("width"),
            height: side("height"),
            screen: text(object, "screen").to_owned(),
            is_hidden: is(object, "hidden"),
            pressed: text(object, "pressed").to_owned(),
        }
    }

    /// The corner of the screen that is free, where menus open that have no other place
    pub fn start(&self) -> (f64, f64) {
        match self.side {
            Side::Left => (self.x + self.width, self.y),
            Side::Top => (0.0, self.y + self.height),
            Side::Bottom | Side::Right => (0.0, 0.0),
        }
    }

    /// The classes of the places in the bar, and of what opens next to it
    pub fn places(&self) -> String {
        let (bar, clock) = match self.side.is_level() {
            true => (
                format!("h-full dir-auto flex flex-row items-center px-[{PAD}px]"),
                "hidden",
            ),
            false => (
                format!("w-full dir-ltr flex flex-col items-stretch gap-1 p-[{PAD}px]"),
                "flex flex-row items-center justify-center flex-none",
            ),
        };
        let up = self.height + AWAY;
        let along = self.width + AWAY;
        // The newest is the closest to the taskbar.
        let notes = match self.side {
            Side::Bottom => format!("bottom-[{up}px] end-[8px] flex-col-reverse"),
            Side::Top => format!("top-[{}px] end-[8px] flex-col", self.y + up),
            Side::Left => format!("left-[{}px] bottom-[8px] flex-col-reverse", self.x + along),
            Side::Right => format!("right-[{along}px] bottom-[8px] flex-col-reverse"),
        };
        format!(
            "@view bar class=\"{bar} skin-panel-taskbar\"
             @view back-place class=hidden
             @view left class=hidden
             @view right class=\"flex flex-row items-center justify-end flex-none gap-1\"
             @view clock-place class=\"{clock}\"
             @view notes class=\"absolute {notes} w-[360px] dir-auto flex gap-2 pointer-events-none\"\n"
        )
    }
}

/// What is still there if the bar is a new one: what is in places outside of it
fn without_bar(drawn: Places) -> Places {
    let in_bar = ["back-place", "menus", "right", "clock-place"];
    let is_in_bar = |place: &str| in_bar.contains(&place);
    let parts = drawn.iter().filter(|(place, _)| is_in_bar(place));
    // Icons are in places of their own, which are in the bar.
    let parts = parts.flat_map(|(_, parts)| parts);
    let slots: Vec<String> = parts.map(|p| p.id.clone()).collect();
    let stays = |(place, _): &(String, _)| !is_in_bar(place) && !slots.contains(place);
    drawn.into_iter().filter(stays).collect()
}

impl<W: Write> Panel<W> {
    /// The taskbar that the bar should be in. The menus of all windows need a bar of their own.
    fn wanted_area(&self) -> Option<Area> {
        if self.says("panel-look") != "taskbar" || self.menus() == Menus::Global {
            return None;
        }
        let area = self.tree.objects_of_type("status-area").pop()?;
        (!text(area, "view").is_empty()).then(|| Area::new(area))
    }

    /// If the taskbar goes, so does what we have put into it, even if there is another one right after that.
    pub fn notice_lost(&mut self, commands: &[Command]) {
        let Some(area) = &self.tray.area else {
            return;
        };
        self.tray.is_lost |= commands
            .iter()
            .any(|c| matches!(c, Command::Destroy { id, .. } if id == area.id.as_str()));
    }

    /// Get into the taskbar or out of it, if that has changed. This comes before anything is drawn.
    pub fn follow_taskbar(&mut self) {
        let new = self.wanted_area();
        let is_lost = std::mem::take(&mut self.tray.is_lost);
        let old = std::mem::replace(&mut self.tray.area, new);
        let new = &self.tray.area;
        let view = |area: &Option<Area>| area.as_ref().map(|a| a.view.clone());
        let pressed = |area: &Option<Area>| area.as_ref().map(|a| a.pressed.clone());
        if is_lost || view(&old) != view(new) {
            return self.renew_bar();
        }
        if pressed(&old) != pressed(new) {
            self.close_cards();
        }
    }

    /// Make the bar once more where it is now.
    fn renew_bar(&mut self) {
        if self.open.is_some() {
            self.open_title(None, None);
        }
        self.close_cards();
        self.put_icon_back(Instant::now());
        let bar = match &self.tray.area {
            Some(area) => format!("-view bar\n@view {} {{ {BAR} }}", area.view),
            None => format!("-view bar\n{BAR}"),
        };
        self.batch(|em| em.raw(bar.as_bytes()));
        self.drawn = without_bar(std::mem::take(&mut self.drawn));
        self.tray.forget_bar();
        self.floating.forget_places();
        self.screens.forget_places();
        self.forget_bar();
        self.write_reserve();
    }

    /// Have the taskbar stay for as long as something of us is open.
    pub fn hold_taskbar(&mut self) {
        let is_used = self.uses_taskbar();
        let Some(area) = &self.tray.area else {
            return;
        };
        if self.tray.is_holding == is_used {
            return;
        }
        let id = area.id.clone();
        self.tray.is_holding = is_used;
        let props = [Prop::val("on", is_used.to_string())];
        self.batch(|em| em.message("hold", &id, &props));
    }
}
