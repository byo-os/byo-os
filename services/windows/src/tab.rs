//! A title bar that is a tab: only as wide as what is in it. It stands on the frame of the window, and
//! people can move it along that by dragging it with Shift. One sees and uses what is behind it at its sides, so the window
//! itself is drawn by a part of its own below it.

use std::collections::HashMap;
use std::io::{self, Write};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};

use crate::Daemon;
use crate::controls::BarShape;
use crate::window::{Mode, Window, length, window_skin};
use crate::{flag, prop};

/// The tabs that people are moving, by their seat
#[derive(Default)]
pub struct Tabs(HashMap<String, Moving>);

struct Moving {
    window: String,
    /// Where the pointer was at first, and how far to the right the tab was
    from: f64,
    start: f64,
}

/// For what is above the window itself, which lets everything through then
const USABLE: &str = " pointer-events-auto";

impl Window {
    pub fn has_tab(&self) -> bool {
        self.look.shape == BarShape::Tab && self.title_bar() > 0.0
    }

    /// How much of the frame is around the window: nothing if that fills a part of the screen
    fn frame_around(&self) -> (f64, f64) {
        match self.mode {
            Mode::Floating => self.look.frame(),
            _ => (0.0, 0.0),
        }
    }

    /// The part of the frame above the window is below the tab.
    pub fn tab_height(&self) -> f64 {
        (self.title_bar() - self.frame_around().1).max(1.0)
    }

    /// How far to the right the tab can go. That is only known once it was drawn.
    fn tab_space(&self) -> f64 {
        let (frame, _) = self.frame_around();
        (self.drawn().w + 2.0 * frame - self.tab_width).max(0.0)
    }

    /// The class for where the tab is. It begins where the frame does.
    pub fn tab_place(&self) -> String {
        let (frame, _) = self.frame_around();
        let left = self.tab.clamp(0.0, self.tab_space()) - frame;
        let most = self.drawn().w + 2.0 * frame;
        format!("absolute top-0 start-[{left:.0}px] max-w-[{most:.0}px]{USABLE}")
    }

    pub fn above_tab(&self) -> &'static str {
        match self.look.shape {
            BarShape::Tab => USABLE,
            _ => "",
        }
    }

    fn back(&self) -> Option<[Prop; 3]> {
        if self.look.shape != BarShape::Tab || self.is_sheet() || self.is_undecorated() {
            return None;
        }
        // The window has its own look again if it fills the screen.
        let class = match self.has_tab() {
            true => format!(
                "absolute left-0 right-0 bottom-0{USABLE} {}",
                window_skin(self.active)
            ),
            false => "hidden".to_owned(),
        };
        Some([
            Prop::val("class", class),
            length("top", self.title_bar()),
            Prop::val("order", "-2"),
        ])
    }

    /// The name of the part that is the window itself, if there is one
    pub fn back_name(&self) -> Option<&'static str> {
        self.back().map(|_| "back")
    }

    pub fn draw_back<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        match self.back() {
            Some(props) => em.upsert("view", &format!("{}-back", self.prefix), &props),
            None => Ok(()),
        }
    }

    pub fn write_back<W: Write>(&self, em: &mut Emitter<W>) -> io::Result<()> {
        match self.back() {
            Some(props) => em.patch("view", &format!("{}-back", self.prefix), &props),
            None => Ok(()),
        }
    }
}

impl Daemon {
    /// Someone moves a tab, or it has another width. `None` if it is about something else.
    pub fn tab_event(
        &mut self,
        kind: &EventKind,
        id: &str,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        if part != "bar" || !self.windows.get(id).is_some_and(Window::has_tab) {
            return Ok(None);
        }
        let seat = prop(props, "seat").unwrap_or_default();
        // How far it is from where lines begin, also in Arabic and Hebrew
        let x = byo_kit::mirror::across(props).unwrap_or(0.0);
        let window = self.windows.get_mut(id).expect("it was there");
        match kind {
            EventKind::Resize => {
                window.tab_width = crate::number(props, "width").unwrap_or(0.0);
                if window.tab == 0.0 {
                    return Ok(Some(true));
                }
            }
            EventKind::PointerDown
                if flag(props, "mod-shift") && prop(props, "button") == Some("0") =>
            {
                let start = window.tab.clamp(0.0, window.tab_space());
                let bar = format!("{}-bar", window.prefix);
                let moving = Moving {
                    window: id.to_owned(),
                    from: x,
                    start,
                };
                self.tabs.0.insert(seat.to_owned(), moving);
                self.emit_activate(id, seat)?;
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("capture", &bar, &[] as &[Prop]))?;
                return Ok(Some(true));
            }
            EventKind::PointerMove if prop(props, "buttons").is_none() => {
                // Nobody has said that it was released.
                self.tabs.0.remove(seat);
                return Ok(None);
            }
            EventKind::PointerMove => match self.tabs.0.get(seat) {
                Some(moving) if moving.window == id => {
                    window.tab = (moving.start + x - moving.from).clamp(0.0, window.tab_space());
                }
                _ => return Ok(None),
            },
            EventKind::PointerUp => {
                return Ok(self.tabs.0.remove(seat).map(|_| true));
            }
            _ => return Ok(None),
        }
        let window = &self.windows[id];
        Emitter::new(&mut self.out).frame(|em| window.draw_bar(em))?;
        Ok(Some(true))
    }
}
