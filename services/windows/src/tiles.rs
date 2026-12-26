//! Parts of the screen that windows can fill, and choosing one by dragging a window there.

use std::io;

use byo::protocol::Prop;
use byo_kit::out::val;
use byo_kit::page::Page;

use crate::Daemon;
use crate::window::{Area, Mode, Point, Size};

/// Names, and the left, top, right and bottom edge in twelfths of the screen
const TILES: [(&str, [u8; 4]); 14] = [
    ("left", [0, 0, 6, 12]),
    ("right", [6, 0, 12, 12]),
    ("top", [0, 0, 12, 6]),
    ("bottom", [0, 6, 12, 12]),
    ("top-left", [0, 0, 6, 6]),
    ("top-right", [6, 0, 12, 6]),
    ("bottom-left", [0, 6, 6, 12]),
    ("bottom-right", [6, 6, 12, 12]),
    ("left-third", [0, 0, 4, 12]),
    ("center-third", [4, 0, 8, 12]),
    ("right-third", [8, 0, 12, 12]),
    ("left-two-thirds", [0, 0, 8, 12]),
    ("right-two-thirds", [4, 0, 12, 12]),
    ("center", [2, 1, 10, 11]),
];

/// What the picker offers: tiles that fill the screen together
const LAYOUTS: [&[&str]; 5] = [
    &["left", "right"],
    &["left-two-thirds", "right-third"],
    &["left-third", "right-two-thirds"],
    &["left-third", "center-third", "right-third"],
    &["top-left", "top-right", "bottom-left", "bottom-right"],
];

/// How close to the edge of the screen a window has to be dragged to fill a part of it
const EDGE: f64 = 6.0;
/// How much of the screen at each side is for one half, when swiping up
const SIDE: f64 = 0.3;
/// How far from the top the picker appears
const NEAR: f64 = 24.0;
/// How far from the top one sees that there is one, and how much of it
const PEEKS: f64 = 160.0;
const TIP: f64 = 12.0;
/// Between the edges of a tile and what shows that the window would fill it
const INSET: f64 = 8.0;
/// Each layout in the picker, the space between them, and around them
const CARD: Size = Size { w: 84.0, h: 54.0 };
const GAP: f64 = 12.0;
const PADDING: f64 = 12.0;
/// Between the tiles of a layout
const SEAM: f64 = 4.0;

/// One of [`TILES`]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile(u8);

impl Tile {
    pub const LEFT: Self = Self(0);
    pub const RIGHT: Self = Self(1);

    pub fn parse(name: &str) -> Option<Self> {
        let i = TILES.iter().position(|(n, _)| *n == name)?;
        Some(Self(i as u8))
    }

    fn named(name: &str) -> Self {
        Self::parse(name).expect("it is one of ours")
    }

    pub fn name(self) -> &'static str {
        TILES[usize::from(self.0)].0
    }

    /// The part of an area that it fills. Tiles next to each other share an edge.
    pub fn within(self, area: Area) -> Area {
        let [left, top, right, bottom] = TILES[usize::from(self.0)].1.map(f64::from);
        let x = |part: f64| area.at.x + (area.size.w * part / 12.0).floor();
        let y = |part: f64| area.at.y + (area.size.h * part / 12.0).floor();
        Area {
            at: Point {
                x: x(left),
                y: y(top),
            },
            size: Size {
                w: x(right) - x(left),
                h: y(bottom) - y(top),
            },
        }
    }
}

/// Where a window goes with an arrow key, depending on where it is
pub fn towards(mode: Mode, key: &str) -> Mode {
    let at = match mode {
        Mode::Tile(tile) => tile.name(),
        _ => "",
    };
    let to = match (at, key) {
        ("left", "ArrowUp") | ("top-right", "ArrowLeft") => "top-left",
        ("right", "ArrowUp") | ("top-left", "ArrowRight") => "top-right",
        ("left", "ArrowDown") | ("bottom-right", "ArrowLeft") => "bottom-left",
        ("right", "ArrowDown") | ("bottom-left", "ArrowRight") => "bottom-right",
        ("bottom-left", "ArrowUp") | ("top-left", "ArrowDown") => "left",
        ("bottom-right", "ArrowUp") | ("top-right", "ArrowDown") => "right",
        (_, "ArrowLeft") => "left",
        (_, "ArrowRight") => "right",
        (_, "ArrowUp") => return Mode::Maximized,
        _ => return Mode::Floating,
    };
    Mode::Tile(Tile::named(to))
}

/// Keys that are pressed with Ctrl and Alt for a tile, as in Rectangle for macOS
pub fn by_key(code: &str) -> Option<Mode> {
    let name = match code {
        "KeyU" => "top-left",
        "KeyI" => "top-right",
        "KeyJ" => "bottom-left",
        "KeyK" => "bottom-right",
        "KeyD" => "left-third",
        "KeyF" => "center-third",
        "KeyG" => "right-third",
        "KeyE" => "left-two-thirds",
        "KeyT" => "right-two-thirds",
        "KeyC" => "center",
        "Enter" => return Some(Mode::Maximized),
        "Backspace" => return Some(Mode::Floating),
        _ => return None,
    };
    Some(Mode::Tile(Tile::named(name)))
}

/// What a window that is dropped at an edge of the screen fills
fn at_edge(pointer: Point, free: Area) -> Option<Mode> {
    let (x, y) = (pointer.x - free.at.x, pointer.y - free.at.y);
    let Size { w, h } = free.size;
    let side = if x <= EDGE {
        "left"
    } else if x >= w - EDGE {
        "right"
    } else if y <= EDGE {
        return Some(Mode::Maximized);
    } else {
        return None;
    };
    let name = match (side, y / h.max(1.0)) {
        (_, part) if (0.2..=0.8).contains(&part) => side,
        ("left", part) if part < 0.5 => "top-left",
        ("left", _) => "bottom-left",
        (_, part) if part < 0.5 => "top-right",
        _ => "bottom-right",
    };
    Some(Mode::Tile(Tile::named(name)))
}

/// Where the picker is
fn picker(free: Area) -> Area {
    let count = LAYOUTS.len() as f64;
    let size = Size {
        w: count * CARD.w + (count - 1.0) * GAP + 2.0 * PADDING,
        h: CARD.h + 2.0 * PADDING,
    };
    let at = Point {
        x: (free.at.x + (free.size.w - size.w) / 2.0).round(),
        y: free.at.y + 10.0,
    };
    Area { at, size }
}

/// All tiles in the picker, and where they are in it
fn choices() -> impl Iterator<Item = (usize, Tile, Area)> {
    LAYOUTS.iter().enumerate().flat_map(|(i, names)| {
        let card = Area {
            at: Point {
                x: PADDING + i as f64 * (CARD.w + GAP),
                y: PADDING,
            },
            size: CARD,
        };
        names.iter().map(move |name| {
            let tile = Tile::named(name);
            let mut area = tile.within(card);
            // Half of the space between them is at each side.
            area.at.x += SEAM / 2.0;
            area.at.y += SEAM / 2.0;
            area.size.w -= SEAM;
            area.size.h -= SEAM;
            (i, tile, area)
        })
    })
}

fn contains(area: Area, at: Point) -> bool {
    (area.at.x..area.at.x + area.size.w).contains(&at.x)
        && (area.at.y..area.at.y + area.size.h).contains(&at.y)
}

/// The layouts that one can drop a window on
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Picker {
    #[default]
    Gone,
    /// Its lower edge looks out from the top, as one gets closer to it.
    Peeks,
    Open,
}

/// What is shown while someone drags a window
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snap {
    /// What the window would fill if it was dropped now
    mode: Option<Mode>,
    picker: Picker,
    /// The tile in the picker that the pointer is at
    chosen: Option<(usize, Tile)>,
    /// Who drags it
    seat: String,
}

impl Snap {
    pub fn is_for(&self, seat: &str) -> bool {
        self.mode.is_some() && self.seat == seat
    }
}

fn place(area: Area) -> [Prop; 4] {
    [
        ("left", area.at.x),
        ("top", area.at.y),
        ("width", area.size.w),
        ("height", area.size.h),
    ]
    .map(|(name, v)| val(name, format!("{v}")))
}

/// Something with a glass look, where the window would be. It grows out of the window, and moves to
/// another place like something with a weight.
const HINT: &str = "absolute left-0 top-0 w-full h-full rounded-window bg-accent/20 border border-accent/60 \
                    backdrop-blur-[14px] shadow-xl";
const HINT_MOVES: &str = "left physics-spring(320,30), top physics-spring(320,30), \
                          width physics-spring(320,30), height physics-spring(320,30), \
                          opacity 160ms ease-out, scale 160ms ease-out";
const PICKER: &str = "absolute rounded-card bg-raised/90 dark:bg-raised/97 contrast-more:bg-raised bubble shadow-xl \
                      pointer-events-none";
const PICKER_MOVES: &str = "translate-y physics-spring(420,32), scale physics-spring(420,32), \
                            opacity 160ms ease-out";

impl Daemon {
    /// Show what would happen if someone dropped the window that they drag here.
    pub fn show_snap(&mut self, id: &str, seat: &str, pointer: Point) -> io::Result<()> {
        let free = self.free();
        let around = picker(free);
        let fits = around.size.w + 20.0 <= free.size.w;
        let below = pointer.y - free.at.y;
        let is_mine = self.snap.seat == seat;
        // It stays while the pointer is about where it is.
        let reach = match is_mine && self.snap.picker == Picker::Open {
            true => 10.0 + around.size.h + NEAR,
            false => NEAR,
        };
        let near_middle = (pointer.x - (free.at.x + free.size.w / 2.0)).abs();
        let is_below = fits && near_middle <= around.size.w / 2.0 + NEAR;
        let picker = match is_below {
            true if below <= reach => Picker::Open,
            true if below <= PEEKS => Picker::Peeks,
            _ => Picker::Gone,
        };
        let at = Point {
            x: pointer.x - around.at.x,
            y: pointer.y - around.at.y,
        };
        let chosen = (picker == Picker::Open)
            .then(|| choices().find(|(_, _, area)| contains(*area, at)))
            .flatten()
            .map(|(i, tile, _)| (i, tile));
        let mode = match chosen {
            Some((_, tile)) => Some(Mode::Tile(tile)),
            None => at_edge(pointer, free),
        };
        let snap = Snap {
            mode,
            picker,
            chosen,
            seat: seat.to_owned(),
        };
        self.draw_snap(id, snap)
    }

    /// Show that a window would fill one half, if a finger is at that side. Returns whether it is.
    pub fn show_split(&mut self, id: &str, seat: &str, pointer: Point) -> io::Result<bool> {
        let free = self.free();
        let tile = match (pointer.x - free.at.x) / free.size.w.max(1.0) {
            part if part < SIDE => Tile::LEFT,
            part if part > 1.0 - SIDE => Tile::RIGHT,
            _ => return Ok(false),
        };
        let snap = Snap {
            mode: Some(Mode::Tile(tile)),
            seat: seat.to_owned(),
            ..Snap::default()
        };
        self.draw_snap(id, snap)?;
        Ok(true)
    }

    /// Nobody drags it any more. Returns what it should fill.
    pub fn end_snap(&mut self, seat: &str) -> io::Result<Option<Mode>> {
        if self.snap.seat != seat {
            return Ok(None);
        }
        let mode = self.snap.mode;
        self.draw_snap("", Snap::default())?;
        Ok(mode)
    }

    fn draw_snap(&mut self, id: &str, snap: Snap) -> io::Result<()> {
        if self.snap == snap {
            return Ok(());
        }
        let old = std::mem::replace(&mut self.snap, snap);
        let (whole, free) = (self.whole(), self.free());
        let snap = &self.snap;
        let mut first = Page::new(());
        let mut page = Page::new(());
        match snap.mode.zip(self.windows.get(id)) {
            Some((mode, window)) => {
                let target = place(mode.area(whole, free).unwrap_or(free));
                if old.mode.is_none() {
                    // It grows out of the window.
                    let mut props = place(window.shift.of(window.frame())).to_vec();
                    props.extend([
                        val("class", "absolute pointer-events-none"),
                        val("order", (window.order - 1).to_string()),
                        val("transition", HINT_MOVES),
                        val("enter", "opacity-0"),
                        val("exit", "opacity-0 scale-95"),
                    ]);
                    first.put_with("view", "snap-hint", &props, |page| {
                        let class = format!("absolute left-[{INSET}px] top-[{INSET}px] right-[{INSET}px] bottom-[{INSET}px]");
                        page.view("snap-inset", &class, |page| {
                            page.view("snap-glass", HINT, |_| ());
                        });
                    });
                }
                page.patch("view", "snap-hint", &target);
            }
            None if old.mode.is_some() => page.remove("view", "snap-hint"),
            None => {}
        }
        if snap.picker != Picker::Gone {
            let around = picker(free);
            let mut props = place(around).to_vec();
            let is_open = snap.picker == Picker::Open;
            let order = self.windows.get(id).map_or(0, |w| w.order) + 5;
            // What is above the space for windows covers the rest of it.
            let up = match is_open {
                true => 0.0,
                false => free.at.y + TIP - around.at.y - around.size.h,
            };
            props.extend([
                val("class", PICKER),
                val("order", order.to_string()),
                val("translate-y", format!("{up}")),
                val("scale", if is_open { "1" } else { "0.94" }),
                val("transition", PICKER_MOVES),
                val("enter", "opacity-0 translate-y-[-80px]"),
                val("exit", "opacity-0 translate-y-[-80px]"),
            ]);
            page.put_with("view", "snap-picker", &props, |page| {
                for (n, (i, tile, area)) in choices().enumerate() {
                    let look = match snap.chosen {
                        Some(chosen) if chosen == (i, tile) => "bg-accent scale-105",
                        // The others that it would leave space for
                        Some((layout, _)) if layout == i => "bg-accent/25",
                        _ => "bg-control",
                    };
                    let mut props = place(area).to_vec();
                    let class = format!(
                        "absolute rounded-check transition-all duration-150 ease-out {look}"
                    );
                    props.push(val("class", class));
                    page.put("view", &format!("snap-{n}"), &props);
                }
            });
        } else if old.picker != Picker::Gone {
            page.remove("view", "snap-picker");
        }
        for page in [first, page] {
            if !page.commands.is_empty() {
                byo::emitter::Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands))?;
            }
        }
        Ok(())
    }
}
