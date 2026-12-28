//! All windows of a space next to each other, and all spaces above them. One picks a window, or
//! drags it to another space.

use std::collections::HashMap;
use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::{EventKind, Prop};
use byo_kit::apps;
use byo_kit::objects::{Object, text};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};

use crate::manager::seat_prop;
use crate::views::{FRAME, MOVES, Shift};
use crate::window::{Area, Mode, Point, Size, Window};
use crate::{CLICK, Daemon, flag as has, point, prop};

/// In front of all windows, but not of the panels
const FRONT: &str = "490000";
/// Behind all windows
const BACK: &str = "990";

/// How wide a space is, the space between them, and what is above and below them
const CARD: f64 = 136.0;
const GAP: f64 = 16.0;
const TOP: f64 = 14.0;
const NAME: f64 = 24.0;

/// Between windows, with their titles
const BETWEEN: Size = Size { w: 36.0, h: 48.0 };
const AROUND: f64 = 40.0;

/// The windows that are minimized are below the others, at most this large.
const AWAY: Size = Size { w: 160.0, h: 90.0 };

/// What is behind the windows is blurred that much, and gets that dark, which `skin-overview` says as well.
/// These are only for the way there, and what the skin says counts once all windows are shown.
const BLUR: f64 = 14.0;
const DARK: f64 = 0.4;
const BACK_MOVES: &str = "backdrop-blur 300ms ease-out, background-color 300ms ease-out";

/// How far one has to scroll to the side to get to another space
const SCROLLS: f64 = 40.0;
/// Without scrolling for this long, one can go on to the next one.
const PAUSE: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub struct Overview {
    pub seat: String,
    /// Only the windows of the app that this one is from
    pub app: Option<String>,
    /// A finger is about to open it, and has come this far, from 0 to 1.
    pull: Option<f64>,
    places: HashMap<String, Area>,
    /// The window that Enter picks
    chosen: Option<String>,
    held: Option<Held>,
    /// When all windows are where they belong. Until then, nothing is drawn around them.
    settles_at: Option<Instant>,
    /// How far someone has scrolled to the side, and when they last did
    scrolled: f64,
    scrolled_at: Option<Instant>,
}

impl Overview {
    /// A window is gone, also if someone holds it.
    pub fn let_go(&mut self, id: &str) {
        self.held.take_if(|held| held.window == id);
    }
}

/// A window that is pressed, or dragged
#[derive(Debug)]
struct Held {
    window: String,
    from: Point,
    at: Point,
    moves: bool,
}

/// Find a place for each window, about where it is, all with the same scale.
fn arrange(items: &[(String, Area)], within: Area) -> HashMap<String, Area> {
    let mut best: (f64, Vec<Vec<usize>>) = (0.0, Vec::new());
    for count in 1..=items.len() {
        let mut all: Vec<usize> = (0..items.len()).collect();
        let center = |i: &usize| items[*i].1.center();
        all.sort_by(|a, b| center(a).y.total_cmp(&center(b).y));
        let per_row = items.len().div_ceil(count);
        let mut rows: Vec<Vec<usize>> = all.chunks(per_row).map(<[usize]>::to_vec).collect();
        for row in &mut rows {
            row.sort_by(|a, b| center(a).x.total_cmp(&center(b).x));
        }
        let n = rows.len() as f64;
        let wide = rows.iter().map(|row| {
            let widths: f64 = row.iter().map(|&i| items[i].1.size.w.max(1.0)).sum();
            (within.size.w - BETWEEN.w * (row.len() - 1) as f64) / widths
        });
        let heights: f64 = rows.iter().map(|row| height(items, row)).sum();
        let high = (within.size.h - BETWEEN.h * n) / heights.max(1.0);
        let scale = wide.fold(high, f64::min).clamp(0.02, 0.9);
        if scale > best.0 {
            best = (scale, rows);
        }
    }
    let (scale, rows) = best;
    let all: f64 = rows
        .iter()
        .map(|r| height(items, r) * scale + BETWEEN.h)
        .sum();
    let mut y = within.at.y + ((within.size.h - all) / 2.0).max(0.0);
    let mut places = HashMap::new();
    for row in rows {
        let widths: f64 = row.iter().map(|&i| items[i].1.size.w * scale).sum();
        let widths = widths + BETWEEN.w * (row.len() - 1) as f64;
        let mut x = within.at.x + (within.size.w - widths) / 2.0;
        let high = height(items, &row) * scale;
        for i in row {
            let size = items[i].1.size;
            let size = Size {
                w: size.w * scale,
                h: size.h * scale,
            };
            let at = Point {
                x,
                y: y + (high - size.h) / 2.0,
            };
            places.insert(items[i].0.clone(), Area { at, size });
            x += size.w + BETWEEN.w;
        }
        y += high + BETWEEN.h;
    }
    places
}

/// Put what is minimized next to each other, in the middle of the space for it.
fn arrange_away(items: &[(String, Area)], within: Area) -> HashMap<String, Area> {
    let between = BETWEEN.w / 2.0;
    let mut sizes = Vec::new();
    for (_, frame) in items {
        let Size { w, h } = frame.size;
        let scale = (AWAY.w / w.max(1.0)).min(AWAY.h / h.max(1.0)).min(1.0);
        sizes.push(Size {
            w: w * scale,
            h: h * scale,
        });
    }
    let gaps = between * items.len().saturating_sub(1) as f64;
    let all: f64 = sizes.iter().map(|s| s.w).sum();
    // There may be more than fit.
    let part = ((within.size.w - gaps) / all.max(1.0)).clamp(0.02, 1.0);
    let mut x = within.at.x + (within.size.w - all * part - gaps) / 2.0;
    let mut places = HashMap::new();
    for ((id, _), size) in items.iter().zip(sizes) {
        let size = Size {
            w: size.w * part,
            h: size.h * part,
        };
        let at = Point {
            x,
            y: within.at.y + (AWAY.h - size.h) / 2.0,
        };
        places.insert(id.clone(), Area { at, size });
        x += size.w + between;
    }
    places
}

fn height(items: &[(String, Area)], row: &[usize]) -> f64 {
    let heights = row.iter().map(|&i| items[i].1.size.h);
    heights.fold(1.0, f64::max)
}

/// What is behind the windows, if `part` of it is there
fn back_look(part: f64) -> [Prop; 2] {
    [
        val("backdrop-blur", format!("{:.2}", BLUR * part)),
        val(
            "background-color",
            format!("rgba(0,0,0,{:.3})", DARK * part),
        ),
    ]
}

impl Daemon {
    /// The `application` that a window is from
    pub fn app_of(&self, id: &str) -> Option<&Object> {
        let window = self.windows.get(id)?;
        let apps = self.others.objects_of_type("application").into_iter();
        let ranked = apps.filter_map(|app| {
            let rank = apps::rank(&window.app, text(app, "app-id"), &app.id);
            let is_listed = || text(app, "windows").split(' ').any(|w| w == id);
            let rank = rank.or_else(|| is_listed().then_some(u8::MAX))?;
            Some(((rank, app.props.contains_key("hidden"), &app.id), app))
        });
        ranked.min_by_key(|(key, _)| *key).map(|(_, app)| app)
    }

    pub fn icon_of(&self, id: &str) -> Option<String> {
        let app = self.app_of(id).map(|app| text(app, "icon").to_owned());
        let app = app.filter(|icon| !icon.is_empty());
        app.or_else(|| self.windows.get(id)?.icon.clone())
    }

    /// The part of the screen that the windows get
    fn overview_area(&self) -> Area {
        let free = self.free(self.spaces.current);
        let top = TOP + self.card().h + NAME + 16.0;
        Area {
            at: Point {
                x: free.at.x + AROUND,
                y: free.at.y + top,
            },
            size: Size {
                w: (free.size.w - 2.0 * AROUND).max(1.0),
                h: (free.size.h - top).max(1.0),
            },
        }
    }

    fn card(&self) -> Size {
        let Size { w, h } = self.screen(self.spaces.current).size;
        Size {
            w: CARD,
            h: (CARD * h / w.max(1.0)).round(),
        }
    }

    /// Where the spaces are, and then the place for a new one
    fn cards(&self) -> Vec<Area> {
        let (free, size) = (self.free(self.spaces.current), self.card());
        let count = self.spaces.here().len() + 1;
        // There may be more than fit.
        let step = (CARD + GAP).min((free.size.w - 2.0 * GAP) / count as f64);
        let all = step * (count - 1) as f64 + size.w;
        let left = free.at.x + ((free.size.w - all) / 2.0).round();
        let area = |i: usize| Area {
            at: Point {
                x: left + step * i as f64,
                y: free.at.y + TOP,
            },
            size,
        };
        (0..count).map(area).collect()
    }

    pub fn overview_settles(&self) -> Option<Instant> {
        self.overview.as_ref()?.settles_at
    }

    pub fn wake_overview(&mut self, now: Instant) {
        if let Some(overview) = &mut self.overview {
            overview.settles_at = overview.settles_at.filter(|at| *at > now);
        }
    }

    pub fn overview_shift(&self, id: &str) -> Option<Shift> {
        let overview = self.overview.as_ref()?;
        let window = &self.windows[id];
        if self.spaces.screen(window.space) != self.spaces.screen(self.spaces.current) {
            // It goes on on the other screens.
            return None;
        }
        let Some(place) = overview.places.get(id) else {
            // Others aren't shown for one app.
            return Some(Shift {
                opacity: 0.0,
                ..Shift::default()
            });
        };
        let mut shift = Shift::between(window.frame(), *place);
        shift.is_lifted = window.mode != Mode::Floating;
        if let Some(held) = overview.held.as_ref().filter(|h| h.moves && h.window == id) {
            shift.x += held.at.x - held.from.x;
            shift.y += held.at.y - held.from.y;
            shift.is_direct = true;
        }
        Some(shift)
    }

    /// It is minimized, but shown with the others.
    pub fn is_picked_from(&self, id: &str) -> bool {
        let overview = self.overview.as_ref();
        overview.is_some_and(|o| o.places.contains_key(id))
    }

    /// All windows are shown, or will be, whatever a finger does.
    pub fn is_overview_open(&self) -> bool {
        self.overview.as_ref().is_some_and(|o| o.pull.is_none())
    }

    /// Show all windows, or those of the app that one is from.
    pub fn open_overview(&mut self, app: Option<String>, seat: &str) -> io::Result<()> {
        self.end_swipe();
        // What someone drags stays where it is, as its window doesn't hear when the button is released.
        for seat in self.drags.keys().cloned().collect::<Vec<_>>() {
            self.end_snap(&seat)?;
            self.drop(&seat)?;
        }
        let was_there = self.overview.is_some();
        let was_open = self.is_overview_open();
        self.overview = Some(Overview {
            seat: seat.to_owned(),
            app,
            ..Overview::default()
        });
        match (was_there, was_open) {
            (_, true) => Ok(()),
            (true, false) => self.settle_overview(seat),
            (false, false) => {
                self.draw_overview("1")?;
                self.restack()?;
                // It is there first, so that it can get out of focus.
                self.back_fades = Some(Instant::now() + FRAME);
                let seat = seat_prop(seat);
                Emitter::new(&mut self.out).frame(|em| em.message("focus", "overview", &seat))
            }
        }
    }

    /// What is behind and in front of the windows, before one sees anything of it
    fn draw_overview(&mut self, opacity: &str) -> io::Result<()> {
        self.peek = None;
        self.back_fades = None;
        let class = match self.has_several() {
            true => "absolute skin-overview",
            false => "absolute left-0 top-0 w-full h-full skin-overview",
        };
        let mut back = vec![
            val("class", class),
            val("order", BACK),
            val("events", "pointerdown,keydown,scroll"),
            val("transition", BACK_MOVES),
            flag("focusable"),
        ];
        if self.has_several() {
            back.extend(self.screen(self.spaces.current).props());
        }
        back.extend(self.desk_device());
        back.extend(back_look(0.0));
        let class = "absolute left-0 top-0 w-full h-full pointer-events-none";
        let mut front = vec![
            val("class", class),
            val("order", FRONT),
            val("opacity", opacity),
        ];
        front.extend(self.desk_device());
        self.front.clear();
        Emitter::new(&mut self.out).frame(|em| {
            em.upsert("view", "overview", &back)?;
            em.upsert("view", "overview-front", &front)
        })
    }

    /// A finger starts to open it. All follows it from now on, with [`Self::move_overview`].
    pub fn pull_overview(&mut self, seat: &str) -> io::Result<()> {
        self.overview = Some(Overview {
            seat: seat.to_owned(),
            pull: Some(0.0),
            ..Overview::default()
        });
        self.draw_overview("0")
    }

    /// The finger has come this far, from 0 to 1.
    pub fn move_overview(&mut self, part: f64) -> io::Result<()> {
        let Some(overview) = self.overview.as_mut().filter(|o| o.pull.is_some()) else {
            return Ok(());
        };
        overview.pull = Some(part);
        let mut back = back_look(part).to_vec();
        back.push(val("transition", "none"));
        let front = [
            val("opacity", format!("{part:.3}")),
            val("transition", "none"),
        ];
        Emitter::new(&mut self.out).frame(|em| {
            em.patch("view", "overview", &back)?;
            em.patch("view", "overview-front", &front)
        })
    }

    /// Where something is while a finger opens it, on the way from one place to the one in it
    pub fn pulled(&self, from: Shift, to: Shift) -> Shift {
        match self.overview.as_ref().and_then(|o| o.pull) {
            Some(part) => from.towards(to, part),
            None => to,
        }
    }

    /// The finger has come far enough, so all goes on by itself.
    pub fn settle_overview(&mut self, seat: &str) -> io::Result<()> {
        if let Some(overview) = &mut self.overview {
            overview.pull = None;
            overview.settles_at = Some(Instant::now() + MOVES);
        }
        self.back_fades = None;
        self.restack()?;
        self.fade_back()?;
        let front = [
            val("opacity", "1"),
            val("transition", "opacity 200ms ease-out"),
        ];
        Emitter::new(&mut self.out).frame(|em| {
            em.patch("view", "overview-front", &front)?;
            em.message("focus", "overview", &seat_prop(seat))
        })
    }

    /// Everything goes back to where it was. Whoever calls this activates something.
    pub fn close_overview(&mut self) -> io::Result<()> {
        if self.overview.take().is_none() {
            return Ok(());
        }
        self.front.clear();
        self.back_fades = Some(Instant::now() + MOVES);
        self.restack()?;
        Emitter::new(&mut self.out).frame(|em| {
            em.destroy("view", "overview-front")?;
            let mut back = back_look(0.0).to_vec();
            back.extend([val("transition", BACK_MOVES), val("events", "")]);
            em.patch("view", "overview", &back)
        })
    }

    /// What is behind the windows has to appear or be gone now.
    pub fn fade_back(&mut self) -> io::Result<()> {
        let is_open = self.overview.is_some();
        Emitter::new(&mut self.out).frame(|em| match is_open {
            // Now it is as its skin says.
            true => {
                let mut back = vec![val("transition", BACK_MOVES)];
                back.extend(["backdrop-blur", "background-color"].map(Prop::remove));
                em.patch("view", "overview", &back)
            }
            false => em.destroy("view", "overview"),
        })
    }

    /// Find places for the windows, as they may be others now, and draw what is around them.
    pub fn update_overview(&mut self) -> io::Result<()> {
        let Some(overview) = &self.overview else {
            return Ok(());
        };
        let of_app = overview.app.as_ref().map(|w| self.same_app(w));
        let shown = self.shown_in(self.spaces.current);
        let shown = shown.filter(|w| of_app.as_ref().is_none_or(|a| a.contains(w)));
        // Sheets are parts of their windows.
        let shown = shown.filter(|w| !self.windows[*w].is_wrapped());
        let with_frame = |w: &String| (w.clone(), self.windows[w].frame());
        let items: Vec<_> = shown.map(with_frame).collect();
        let away = self.stack.iter().filter(|w| {
            let window = &self.windows[*w];
            window.minimized
                && window.parent.is_none()
                && !window.is_unlisted
                && self.spaces.screen(window.space) == self.spaces.screen(self.spaces.current)
        });
        let away = away.filter(|w| of_app.as_ref().is_none_or(|a| a.contains(w)));
        let away: Vec<_> = away.map(with_frame).collect();
        let mut area = self.overview_area();
        let mut below = area;
        if !away.is_empty() {
            // With their titles
            let height = (AWAY.h + BETWEEN.h).min(area.size.h - 1.0).max(0.0);
            area.size.h -= height;
            below.at.y = area.at.y + area.size.h;
        }
        let mut places = arrange(&items, area);
        places.extend(arrange_away(&away, below));
        let overview = self.overview.as_mut().expect("checked before");
        if !(overview.chosen.as_ref()).is_some_and(|c| places.contains_key(c)) {
            // The one that was used last
            let last = items.last().or(away.last());
            overview.chosen = last.map(|(w, _)| w.clone());
        }
        if overview.places != places {
            overview.settles_at = Some(Instant::now() + MOVES);
        }
        overview.places = places;
        self.draw_front()
    }

    fn draw_front(&mut self) -> io::Result<()> {
        let Some(overview) = &self.overview else {
            return Ok(());
        };
        let held = overview.held.as_ref().filter(|h| h.moves);
        let cards = self.cards();
        let over = held.and_then(|h| cards.iter().position(|c| c.contains(h.at)));
        let here = self.spaces.here();
        let desktops = here.iter().filter(|s| s.full.is_none()).count();
        let mut parts = Vec::new();
        for (space, card) in here.iter().zip(&cards) {
            let is_current = space.id == self.spaces.current;
            let is_over = over.is_some_and(|i| cards[i] == *card) && space.full.is_none();
            let id = format!("space-card-{}", space.id);
            parts.push(Part::new("view", id, |id, page| {
                let look = match (is_over, is_current) {
                    (true, _) => "skin-overview-space-over",
                    (_, true) => "skin-overview-space-current",
                    _ => "",
                };
                let class = format!(
                    "absolute overflow-clip pointer-events-auto skin-overview-space {look}"
                );
                let mut props = card.props().to_vec();
                props.extend([val("class", class), val("events", "pointerdown")]);
                page.put_with("view", id, &props, |page| self.draw_card(space.id, page));
            }));
            let name = self.space_name(space);
            let id = format!("space-name-{}", space.id);
            parts.push(Part::new("view", id, |id, page| {
                let at = Point {
                    x: card.at.x,
                    y: card.at.y + card.size.h + 4.0,
                };
                label(id, &name, at, card.size.w, is_current, page);
            }));
            if desktops > 1 && space.full.is_none() && held.is_none() {
                let id = format!("space-remove-{}", space.id);
                parts.push(Part::new("view", id, |id, page| {
                    let at = Point {
                        x: card.at.x - 8.0,
                        y: card.at.y - 8.0,
                    };
                    cross(id, at, 20.0, page);
                }));
            }
        }
        if let Some(card) = cards.last() {
            let is_over = over == Some(cards.len() - 1);
            parts.push(Part::new("view", "space-new", |id, page| {
                let look = match is_over {
                    true => "skin-overview-space skin-overview-space-over",
                    false => "skin-overview-new-space",
                };
                let class = format!(
                    "absolute flex-row items-center justify-center pointer-events-auto {look}"
                );
                let mut props = card.props().to_vec();
                props.extend([val("class", class), val("events", "click")]);
                page.put_with("view", id, &props, |page| {
                    page.text("space-new-plus", "+", "text-2xl text-white/80");
                });
            }));
        }
        if held.is_none() && overview.settles_at.is_none() && overview.pull.is_none() {
            if let Some(place) = overview
                .chosen
                .as_ref()
                .and_then(|c| overview.places.get(c))
            {
                parts.push(Part::new("view", "overview-ring", |id, page| {
                    let around = Area {
                        at: Point {
                            x: place.at.x - 5.0,
                            y: place.at.y - 5.0,
                        },
                        size: Size {
                            w: place.size.w + 10.0,
                            h: place.size.h + 10.0,
                        },
                    };
                    let class = "absolute skin-overview-ring pointer-events-none";
                    let mut props = around.props().to_vec();
                    props.push(val("class", class));
                    page.put("view", id, &props);
                }));
                parts.push(Part::new("view", "overview-close", |id, page| {
                    let at = Point {
                        x: place.at.x - 11.0,
                        y: place.at.y - 11.0,
                    };
                    cross(id, at, 22.0, page);
                }));
            }
            // In the order of the windows, so that nothing changes without a reason
            for w in self
                .stack
                .iter()
                .filter(|w| overview.places.contains_key(*w))
            {
                let (place, window) = (overview.places[w], &self.windows[w]);
                let id = format!("{}-label", window.prefix);
                let icon = self.icon_of(w);
                parts.push(Part::new("view", id, |id, page| {
                    title(id, window, icon, place, page);
                }));
            }
        }
        let mut page = Page::new(());
        self.front.update("overview-front", parts, &mut page);
        match page.commands.is_empty() {
            true => Ok(()),
            false => Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands)),
        }
    }

    /// The windows in a space, much smaller
    fn draw_card(&self, space: u64, page: &mut Page) {
        let screen = self.screen(space);
        let scale = CARD / screen.size.w.max(1.0);
        for w in self.shown_in(space) {
            let window = &self.windows[w];
            let frame = window.frame();
            let area = Area {
                at: Point {
                    x: (frame.at.x - screen.at.x) * scale,
                    y: (frame.at.y - screen.at.y) * scale,
                },
                size: Size {
                    w: frame.size.w * scale,
                    h: frame.size.h * scale,
                },
            };
            let id = format!("{}-mini", window.prefix);
            let class = "absolute flex-row items-center justify-center skin-overview-mini \
                         pointer-events-none";
            let mut props = area.props().to_vec();
            props.push(val("class", class));
            page.put_with("view", &id, &props, |page| {
                if let Some(icon) = self.icon_of(w) {
                    let side = area.size.w.min(area.size.h).min(26.0) * 0.8;
                    let class = format!("w-[{side:.0}px] h-[{side:.0}px]");
                    let props = [val("class", class), val("background-image", icon)];
                    page.put("view", &format!("{id}-icon"), &props);
                }
            });
        }
    }

    /// Use a window, and close the overview.
    fn pick(&mut self, id: &str, seat: &str) -> io::Result<()> {
        self.activate(id, seat)
    }

    pub fn cancel_overview(&mut self, seat: &str) -> io::Result<()> {
        self.close_overview()?;
        self.activate_next(seat)
    }

    /// Something happens in the overview. `None` if it is for something else.
    pub fn overview_event(
        &mut self,
        kind: &EventKind,
        part: &str,
        props: &[Prop],
    ) -> io::Result<Option<bool>> {
        let Some(overview) = &mut self.overview else {
            return Ok(None);
        };
        let seat = prop(props, "seat").unwrap_or(&overview.seat).to_owned();
        let at = point(props);
        let is_primary = prop(props, "button") == Some("0");
        let number = |part: &str| part.rsplit('-').next().and_then(|n| n.parse::<u64>().ok());
        match (kind, part) {
            (EventKind::PointerDown, "overview") => self.cancel_overview(&seat)?,
            (EventKind::KeyDown, "overview") => {
                let key = prop(props, "key").unwrap_or_default().to_owned();
                return self.overview_key(&key, &seat).map(Some);
            }
            (EventKind::PointerDown, card) if card.starts_with("space-card-") => {
                if let Some(space) = number(card) {
                    if self.spaces.current == space {
                        self.cancel_overview(&seat)?;
                    } else {
                        // One sees what is in it first.
                        self.spaces.show(space);
                        overview_focus(self, &seat)?;
                    }
                }
            }
            (EventKind::Scroll, "overview") => {
                let sideways = |name| crate::number(props, name).unwrap_or(0.0);
                let (x, y) = (sideways("delta-x"), sideways("delta-y"));
                let now = Instant::now();
                let last = overview.scrolled_at.replace(now);
                if last.is_none_or(|last| now.duration_since(last) > PAUSE) {
                    overview.scrolled = 0.0;
                }
                // Once for each time that someone scrolls, however far it goes
                let was_far = overview.scrolled.abs() >= SCROLLS;
                overview.scrolled += if x.abs() > y.abs() { x } else { y };
                let is_far = overview.scrolled.abs() >= SCROLLS;
                let by = if overview.scrolled > 0.0 { 1 } else { -1 };
                if is_far && !was_far {
                    self.step_space(by, &seat)?;
                }
            }
            (EventKind::PointerDown, "overview-close") => {}
            (EventKind::Click, "overview-close") => {
                if let Some(chosen) = overview.chosen.clone() {
                    self.emit("close", &chosen, &[])?;
                }
            }
            (EventKind::PointerDown, close) if close.starts_with("space-remove-") => {}
            (EventKind::Click, close) if close.starts_with("space-remove-") => {
                if let Some(space) = number(close) {
                    let app = overview.app.take();
                    self.remove_desktop(space, "")?;
                    self.open_overview(app, &seat)?;
                }
            }
            (EventKind::Click, "space-new") => {
                self.add_desktop(self.spaces.current);
            }
            _ => {
                let Some((prefix, "root")) = self.split(part) else {
                    // Nothing in a window does anything now.
                    return Ok(self.split(part).map(|_| true));
                };
                let Some(id) = self.prefixes.get(prefix).cloned() else {
                    return Ok(None);
                };
                let id = self.owner(&id);
                return self
                    .overview_window(kind, id, at, is_primary, &seat, props)
                    .map(Some);
            }
        }
        Ok(Some(true))
    }

    fn overview_window(
        &mut self,
        kind: &EventKind,
        id: String,
        at: Point,
        is_primary: bool,
        seat: &str,
        props: &[Prop],
    ) -> io::Result<bool> {
        let cards = self.cards();
        let Some(overview) = &mut self.overview else {
            return Ok(false);
        };
        match kind {
            EventKind::PointerDown if is_primary => {
                let root = format!("{}-root", self.windows[&id].prefix);
                overview.held = Some(Held {
                    window: id,
                    from: at,
                    at,
                    moves: false,
                });
                Emitter::new(&mut self.out)
                    .frame(|em| em.message("capture", &root, &[] as &[Prop]))?;
            }
            EventKind::PointerEnter if overview.held.is_none() => overview.chosen = Some(id),
            EventKind::PointerMove => {
                if let Some(held) = &mut overview.held {
                    held.at = at;
                    let (x, y) = (at.x - held.from.x, at.y - held.from.y);
                    held.moves |= x.abs().max(y.abs()) >= CLICK;
                }
            }
            EventKind::PointerUp | EventKind::LostPointerCapture => {
                let Some(held) = overview.held.take() else {
                    return Ok(true);
                };
                if *kind == EventKind::LostPointerCapture {
                    return Ok(true);
                }
                if !held.moves {
                    self.pick(&held.window, seat)?;
                } else if let Some(i) = cards.iter().position(|c| c.contains(at)) {
                    let space = match self.spaces.here().get(i) {
                        Some(space) => space.id,
                        None => self.add_desktop(self.spaces.current),
                    };
                    self.move_to_space(&held.window, space)?;
                }
            }
            EventKind::KeyDown => {
                let key = prop(props, "key").unwrap_or_default().to_owned();
                // Shortcuts still work.
                return match has(props, "mod-meta") || has(props, "mod-ctrl") {
                    true => Ok(true),
                    false => self.overview_key(&key, seat),
                };
            }
            _ => {}
        }
        Ok(true)
    }

    fn overview_key(&mut self, key: &str, seat: &str) -> io::Result<bool> {
        let Some(overview) = &mut self.overview else {
            return Ok(false);
        };
        let chosen = overview.chosen.clone();
        match key {
            "Escape" => self.cancel_overview(seat)?,
            "Enter" | " " => match chosen {
                Some(window) => self.pick(&window, seat)?,
                None => self.cancel_overview(seat)?,
            },
            "Tab" => {
                // In the order in which they were used
                let all = self.stack.iter().rev();
                let all: Vec<_> = all.filter(|w| overview.places.contains_key(*w)).collect();
                let at = all.iter().position(|w| Some(*w) == chosen.as_ref());
                let next = at.map_or(0, |at| (at + 1) % all.len());
                overview.chosen = all.get(next).map(|w| (*w).clone());
            }
            _ if key.starts_with("Arrow") => {
                let from = chosen.as_ref().and_then(|c| overview.places.get(c));
                let Some(from) = from.map(|a| a.center()) else {
                    return Ok(true);
                };
                // The closest one in that direction, rather straight ahead than at the side
                let ahead = |to: Point| {
                    let (x, y) = (to.x - from.x, to.y - from.y);
                    let (far, side) = match key {
                        "ArrowLeft" => (-x, y),
                        "ArrowRight" => (x, y),
                        "ArrowUp" => (-y, x),
                        _ => (y, x),
                    };
                    (far > 1.0).then_some(far + 2.0 * side.abs())
                };
                let others = overview.places.iter();
                let others = others.filter_map(|(w, a)| Some((ahead(a.center())?, w)));
                if let Some((_, next)) = others.min_by(|a, b| a.0.total_cmp(&b.0)) {
                    overview.chosen = Some(next.clone());
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

/// The keys still go to the overview, in another space.
pub fn overview_focus(daemon: &mut Daemon, seat: &str) -> io::Result<()> {
    let seat = seat_prop(seat);
    Emitter::new(&mut daemon.out).frame(|em| em.message("focus", "overview", &seat))
}

/// A round button to close or remove something, at its corner
fn cross(id: &str, at: Point, side: f64, page: &mut Page) {
    let size = Size { w: side, h: side };
    let class = "absolute flex-row items-center justify-center skin-overview-close \
                 pointer-events-auto";
    let mut props = Area { at, size }.props().to_vec();
    props.extend([val("class", class), val("events", "pointerdown,click")]);
    page.put_with("view", id, &props, |page| {
        page.text(&format!("{id}-x"), "×", "text-sm text-fg");
    });
}

fn label(id: &str, name: &str, at: Point, width: f64, is_strong: bool, page: &mut Page) {
    let look = match is_strong {
        true => "skin-overview-name skin-overview-name-current",
        false => "skin-overview-name",
    };
    let class = "absolute flex-row justify-center overflow-hidden pointer-events-none";
    let props = [
        val("class", class),
        val("left", format!("{:.1}", at.x)),
        val("top", format!("{:.1}", at.y)),
        val("width", format!("{width:.1}")),
    ];
    page.put_with("view", id, &props, |page| {
        let class = format!("whitespace-nowrap {look}");
        page.text(&format!("{id}-t"), name, &class);
    });
}

/// The title of a window, below it
fn title(id: &str, window: &Window, icon: Option<String>, place: Area, page: &mut Page) {
    let class = "absolute flex-row justify-center pointer-events-none";
    let props = [
        val("class", class),
        val("left", format!("{:.1}", place.at.x)),
        val("top", format!("{:.1}", place.at.y + place.size.h + 10.0)),
        val("width", format!("{:.1}", place.size.w)),
    ];
    page.put_with("view", id, &props, |page| {
        let class = "flex-row items-center gap-1.5 h-6 px-2.5 max-w-full overflow-hidden \
                     skin-overview-title";
        page.view(&format!("{id}-pill"), class, |page| {
            if let Some(icon) = icon {
                let props = [
                    val("class", "w-4 h-4 shrink-0"),
                    val("background-image", icon),
                ];
                page.put("view", &format!("{id}-icon"), &props);
            }
            page.text(
                &format!("{id}-t"),
                &window.title,
                "whitespace-nowrap skin-overview-title-text",
            );
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minimized_windows_fit_below_the_others() {
        let within = Area {
            at: Point { x: 40.0, y: 600.0 },
            size: Size { w: 900.0, h: 138.0 },
        };
        for count in 1..20 {
            let size = Size { w: 800.0, h: 600.0 };
            let at = Point::default();
            let items: Vec<_> = (0..count)
                .map(|i| (format!("w{i}"), Area { at, size }))
                .collect();
            let places = arrange_away(&items, within);
            assert_eq!(places.len(), count);
            for place in places.values() {
                assert!(place.at.x >= 39.0 && place.at.x + place.size.w <= 941.0);
                assert!(place.at.y >= 600.0 && place.size.h <= AWAY.h + 0.1);
            }
        }
    }

    #[test]
    fn windows_do_not_overlap() {
        let area = |x: f64, y: f64, w: f64, h: f64| Area {
            at: Point { x, y },
            size: Size { w, h },
        };
        let within = area(40.0, 160.0, 1200.0, 480.0);
        for count in 1..12 {
            let items: Vec<_> = (0..count)
                .map(|i| {
                    let i = f64::from(i);
                    let size = (300.0 + 70.0 * i, 200.0 + 40.0 * (i % 4.0));
                    (format!("w{i}"), area(30.0 * i, 20.0 * i, size.0, size.1))
                })
                .collect();
            let places: Vec<Area> = arrange(&items, within).into_values().collect();
            assert_eq!(places.len(), items.len());
            for (i, a) in places.iter().enumerate() {
                assert!(a.at.x >= 39.0 && a.at.x + a.size.w <= 1241.0, "{a:?}");
                assert!(a.at.y >= 159.0 && a.at.y + a.size.h <= 641.0, "{a:?}");
                for b in &places[..i] {
                    let is_apart = a.at.x + a.size.w <= b.at.x
                        || b.at.x + b.size.w <= a.at.x
                        || a.at.y + a.size.h <= b.at.y
                        || b.at.y + b.size.h <= a.at.y;
                    assert!(is_apart, "{a:?} {b:?}");
                }
            }
        }
    }
}
