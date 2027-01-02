//! A text that someone reads, either as pages or as one long page, and what they do in it: selecting, pressing links, and
//! going from page to page. Articles and books both use this.

use std::collections::VecDeque;
use std::time::Instant;

use byo::Prop;
use byo_kit::mirror::Writing;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, number};
use byo_kit::scrolls::{Scroll, Wheel};

use crate::content::Block;
use crate::paper::{Mark, Paper, Spot, Style};
use crate::pictures::Pictures;

/// The space above the text
const ABOVE: f64 = 28.0;
/// The space for the number of the page, below it
const BELOW: f64 = 44.0;
const SIDE: f64 = 28.0;
/// How wide a line is at most, as a multiple of the size of the text. That is about 70 letters.
const WIDEST: f64 = 35.0;
/// How far a finger goes to the side for the next page
const SWIPE: f64 = 40.0;
/// Someone who only presses can move a bit.
const STILL: f64 = 4.0;

const POINTER: &str = "pointerdown,pointermove,pointerup,pointercancel,dblclick";

/// Why we want to know which character is somewhere
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Press,
    Move,
    Release,
    Word,
    Menu,
}

struct Ask {
    why: Why,
    x: String,
    y: String,
    props: Vec<Prop>,
}

/// What someone wants, which the text can't do by itself
#[derive(Debug, Clone, PartialEq)]
pub enum Wish {
    Nothing,
    Draw,
    Link(String, Vec<Prop>),
    /// Something was pressed that is no link.
    Press(Spot, Vec<Prop>),
    /// A menu for what is selected now
    Menu(Vec<Prop>),
    /// The page after the last one, or before the first one
    Beyond(isize),
    /// They are somewhere else now.
    Went,
}

/// Where to go once we know where everything is
#[derive(Debug, Clone, PartialEq)]
enum Goal {
    Spot(Spot),
    End,
}

pub struct Reading {
    pub paper: Paper,
    pub is_paged: bool,
    /// Pages go from right to left.
    pub is_reversed: bool,
    /// Where someone is: the first character that they see
    pub spot: Spot,
    goal: Option<Goal>,
    pages: Vec<(f64, f64)>,
    page: usize,
    /// How large the place for all of it is: how long lines can be, and how much space there is for them next to each other
    size: (f64, f64),
    /// How far it is scrolled, how much one sees, and how much there is
    scrolled: f64,
    seen: f64,
    all: f64,
    /// How high what is above the text is, such as the title of an article
    head: f64,
    asks: VecDeque<Ask>,
    asked: Option<(u64, Why, Vec<Prop>)>,
    pressed: Option<(f64, f64)>,
    start: Option<Spot>,
    has_moved: bool,
    wheel: Wheel,
    swiped: Option<f64>,
    frame: Parts,
    blocks: Parts,
    /// The number of the text that `blocks` is about
    drawn: u64,
}

impl Reading {
    pub fn new(id: &str) -> Self {
        Self {
            paper: Paper::new(id),
            is_paged: false,
            is_reversed: false,
            spot: Spot::default(),
            goal: None,
            pages: Vec::new(),
            page: 0,
            size: (0.0, 0.0),
            scrolled: 0.0,
            seen: 0.0,
            all: 0.0,
            head: 0.0,
            asks: VecDeque::new(),
            asked: None,
            pressed: None,
            start: None,
            has_moved: false,
            wheel: Wheel::default(),
            swiped: None,
            frame: Parts::default(),
            blocks: Parts::default(),
            drawn: 0,
        }
    }

    /// Show something else, from a place on. `None` is its end.
    pub fn set(&mut self, blocks: Vec<Block>, spot: Option<Spot>) {
        self.paper.set(blocks);
        self.pages.clear();
        self.page = 0;
        self.scrolled = 0.0;
        self.asks.clear();
        self.asked = None;
        self.pressed = None;
        self.spot = spot.unwrap_or_default();
        self.goal = Some(spot.map_or(Goal::End, Goal::Spot));
    }

    /// The view that it was in is gone.
    pub fn forget(&mut self) {
        self.frame.clear();
        self.blocks.clear();
    }

    /// Pages or not. It is laid out anew then.
    pub fn set_paged(&mut self, is_paged: bool) {
        if std::mem::replace(&mut self.is_paged, is_paged) != is_paged {
            let blocks = std::mem::take(&mut self.paper.blocks);
            self.set(blocks, Some(self.spot));
        }
    }

    /// Where lines go, which lays it out anew, too
    pub fn set_writing(&mut self, writing: Writing) {
        let old = std::mem::replace(&mut self.paper.writing, writing);
        if old == writing {
            return;
        }
        if old.is_vertical() != writing.is_vertical() {
            self.size = (self.size.1, self.size.0);
        }
        self.scrolled = 0.0;
        if !self.paper.blocks.is_empty() {
            let blocks = std::mem::take(&mut self.paper.blocks);
            self.set(blocks, Some(self.spot));
        }
    }

    /// Something about how texts look has changed.
    pub fn restyle(&mut self) {
        self.paper.restyle();
        self.goal.get_or_insert(Goal::Spot(self.spot));
    }

    /// How much there is for lines on a page
    fn view(&self) -> f64 {
        let around = match self.paper.writing.is_vertical() {
            true => 2.0 * SIDE,
            false => ABOVE + BELOW,
        };
        (self.size.1 - around).max(0.0)
    }

    /// The style with the width that there is
    pub fn fit(&self, style: Style) -> Style {
        let around = match self.paper.writing.is_vertical() {
            true => ABOVE + BELOW,
            false => 2.0 * SIDE,
        };
        let width = (self.size.0 - around)
            .min(style.size * WIDEST)
            .max(120.0)
            .floor();
        let height = match self.is_paged {
            true => self.view().max(40.0),
            false => (self.size.1 * 0.85).max(200.0),
        };
        Style {
            width,
            height,
            ..style
        }
    }

    pub fn is_known(&self) -> bool {
        self.size.0 > 0.0
    }

    /// `(3, 12)` for the third of twelve pages
    pub fn page(&self) -> Option<(usize, usize)> {
        (self.is_paged && !self.pages.is_empty()).then(|| (self.page + 1, self.pages.len()))
    }

    /// From the first character that one sees to the first of the next page
    pub fn seen(&self) -> (Spot, Spot) {
        let last = Spot::new(self.paper.blocks.len(), 0);
        let Some(layout) = self.paper.layout() else {
            return (self.spot, self.spot);
        };
        let end = match self.is_paged {
            true => self.pages.get(self.page + 1).map(|p| p.0),
            false => Some(self.scrolled - self.above() + self.seen).filter(|y| *y < layout.height),
        };
        (self.spot, end.map_or(last, |y| layout.spot_at(y)))
    }

    /// How far someone is in this text, from 0 to 1. At the last page, all of it is read.
    pub fn share(&self) -> f64 {
        if self.is_paged {
            return match self.pages.len() {
                0 => 0.0,
                count if self.page + 1 >= count => 1.0,
                count => self.page as f64 / count as f64,
            };
        }
        let far = self.all - self.seen;
        if far <= 1.0 {
            1.0
        } else {
            (self.scrolled / far).clamp(0.0, 1.0)
        }
    }

    fn above(&self) -> f64 {
        ABOVE + self.head
    }

    // -- Going somewhere --------------------------------------------------------------

    pub fn go(&mut self, spot: Spot, page: &mut Page) {
        self.spot = spot;
        self.goal = Some(Goal::Spot(spot));
        self.arrive(page);
    }

    /// Go where someone wanted to, if we know where that is. Returns whether something has to be drawn.
    fn arrive(&mut self, page: &mut Page) -> bool {
        let Some(layout) = self.paper.layout() else {
            return false;
        };
        let Some(goal) = self.goal.take() else {
            return false;
        };
        if self.is_paged {
            self.page = match goal {
                Goal::End => self.pages.len().saturating_sub(1),
                Goal::Spot(spot) => {
                    let y = layout.y_of(spot);
                    self.pages
                        .partition_point(|p| p.0 <= y + 0.5)
                        .saturating_sub(1)
                }
            };
            if goal == Goal::End {
                self.spot = self
                    .pages
                    .get(self.page)
                    .map_or(self.spot, |p| layout.spot_at(p.0));
            }
            return true;
        }
        let y = match goal {
            Goal::End => self.all.max(layout.height),
            Goal::Spot(spot) if spot == Spot::default() => 0.0,
            Goal::Spot(spot) => self.above() + layout.y_of(spot) - 8.0,
        };
        self.scroll_to(y, page);
        false
    }

    fn scroll_to(&self, y: f64, page: &mut Page) {
        let to = format!("{:.0}", y.max(0.0));
        let (x, y) = self.paper.writing.exchanged(("0", &*to));
        let to = [val("x", x), val("y", y)];
        page.message("scroll-to", &self.paper.name("scroll"), &to);
    }

    /// The next page, or the one before. If it scrolls, it is as much as one sees, without a line or two.
    pub fn turn(&mut self, by: isize, page: &mut Page) -> Wish {
        self.paper.selection = None;
        if self.paper.blocks.is_empty() {
            return Wish::Beyond(by);
        }
        if !self.is_paged {
            let far = self.all - self.seen;
            let is_there = match by > 0 {
                true => self.scrolled >= far - 1.0,
                false => self.scrolled <= 1.0,
            };
            if is_there {
                return Wish::Beyond(by);
            }
            let step = (self.seen - 60.0).max(40.0);
            self.scroll_to((self.scrolled + step * by as f64).min(far), page);
            return Wish::Draw;
        }
        // Until everything has its place, nobody knows which page is next.
        let Some(layout) = self.paper.layout() else {
            return Wish::Draw;
        };
        let to = self
            .page
            .checked_add_signed(by)
            .filter(|p| *p < self.pages.len());
        let Some(to) = to else {
            return Wish::Beyond(by);
        };
        self.page = to;
        self.goal = None;
        self.spot = layout.spot_at(self.pages[to].0);
        Wish::Went
    }

    // -- What the compositor says --------------------------------------------------------

    /// Something about the size of a view. Returns what follows from it, if it was one of ours.
    pub fn resized(
        &mut self,
        id: &str,
        props: &[Prop],
        style: &Style,
        page: &mut Page,
    ) -> Option<Wish> {
        let of = |name| number(props, name).unwrap_or(0.0);
        let writing = self.paper.writing;
        let (width, height) = writing.exchanged((of("width"), of("height")));
        if id == self.paper.name("stage") {
            if self.size == (width, height) {
                return Some(Wish::Draw);
            }
            let is_first = !self.is_known();
            self.size = (width, height);
            if !is_first {
                self.restyle();
            }
            self.settle(&self.fit(style.clone()), page);
            return Some(Wish::Draw);
        }
        if id == self.paper.name("head") {
            self.head = height;
            return Some(Wish::Draw);
        }
        if id == self.paper.name("scroll") {
            self.seen = height;
            self.all = match writing.is_vertical() {
                true => of("content-width"),
                false => of("content-height"),
            };
            return Some(Wish::Draw);
        }
        if self.paper.measured(id, height) {
            return Some(match self.settle(&self.fit(style.clone()), page) {
                true => Wish::Draw,
                // The next ones come right after it.
                false => Wish::Nothing,
            });
        }
        None
    }

    fn settle(&mut self, style: &Style, page: &mut Page) -> bool {
        if !self.paper.settle(style) {
            return false;
        }
        if self.is_paged
            && let Some(layout) = self.paper.layout()
        {
            self.pages = layout.pages(style.height);
            // Something above has another height now, such as a picture.
            self.goal.get_or_insert(Goal::Spot(self.spot));
        }
        self.arrive(page);
        true
    }

    /// It was scrolled, by whatever.
    pub fn scrolled(&mut self, props: &[Prop]) {
        // From the right, if the first line is there
        let name = match self.paper.writing.is_vertical() {
            true => "scroll-x",
            false => "scroll-y",
        };
        self.scrolled = number(props, name).unwrap_or(self.scrolled);
        if let Some(layout) = self.paper.layout().filter(|_| self.goal.is_none()) {
            self.spot = layout.spot_at((self.scrolled - self.above()).max(0.0));
        }
    }

    // -- Pointers ----------------------------------------------------------------------

    /// Something of a pointer, or a wheel. Returns whether the pointer has to be captured, or nothing if it isn't for us.
    pub fn pointer(&mut self, kind: &str, props: &[Prop], is_finger: bool) -> Option<bool> {
        let at = || Some((number(props, "client-x")?, number(props, "client-y")?));
        match (kind, get(props, "button").unwrap_or("0")) {
            ("pointerdown", "0") => {
                self.pressed = at();
                self.has_moved = false;
                self.start = None;
                self.ask(Why::Press, props);
                // A finger scrolls, or turns the page, and holding it opens the menu.
                Some(!is_finger || self.is_paged)
            }
            ("pointerdown", "2") => {
                self.pressed = None;
                self.ask(Why::Menu, props);
                Some(false)
            }
            ("dblclick", _) => {
                self.ask(Why::Word, props);
                Some(false)
            }
            ("pointermove", _) => {
                let (from, now) = (self.pressed?, at()?);
                self.has_moved |= (from.0 - now.0).hypot(from.1 - now.1) > STILL;
                if self.has_moved && (!is_finger || self.is_paged) {
                    self.ask(Why::Move, props);
                }
                Some(false)
            }
            ("pointerup", "0") => {
                self.pressed.take()?;
                self.ask(Why::Release, props);
                Some(false)
            }
            ("pointercancel", _) => {
                self.pressed = None;
                self.start = None;
                self.asks.clear();
                Some(false)
            }
            _ => None,
        }
    }

    fn ask(&mut self, why: Why, props: &[Prop]) {
        let of = |name| get(props, name).unwrap_or("0").to_owned();
        // Only where the pointer is now matters.
        if self.asks.back().is_some_and(|a| a.why == Why::Move) {
            self.asks.pop_back();
        }
        self.asks.push_back(Ask {
            why,
            x: of("client-x"),
            y: of("client-y"),
            props: props.to_vec(),
        });
    }

    /// What to ask the compositor next about our view, one after the other: the props of a `?text-hit`
    pub fn next_ask(&mut self, seq: u64) -> Option<[Prop; 2]> {
        if self.asked.is_some() {
            return None;
        }
        let ask = self.asks.pop_front()?;
        self.asked = Some((seq, ask.why, ask.props));
        Some([val("client-x", ask.x), val("client-y", ask.y)])
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop]) -> Option<Wish> {
        let (_, why, event) = self.asked.take_if(|(asked, ..)| *asked == seq)?;
        let index = number(props, "index").unwrap_or(0.0) as usize;
        let spot = get(props, "target").and_then(|t| self.paper.hit(t, index));
        let Some(spot) = spot else {
            // Next to all texts, or it is another one by now
            return Some(Wish::Draw);
        };
        Some(match why {
            Why::Press => {
                self.start = Some(spot);
                // The first press of two is one, too.
                self.paper.selection = None;
                Wish::Draw
            }
            Why::Move => {
                self.paper.selection = self.start.map(|start| (start, spot));
                Wish::Draw
            }
            Why::Release if self.has_moved => Wish::Draw,
            Why::Release => match self.paper.link_at(spot) {
                Some(link) => Wish::Link(link.to_owned(), event),
                None => Wish::Press(spot, event),
            },
            Why::Word => {
                self.paper.select_word(spot);
                Wish::Draw
            }
            Why::Menu => {
                let is_in = self
                    .paper
                    .selected()
                    .is_some_and(|(from, to)| from <= spot && spot <= to);
                if !is_in {
                    self.paper.select_word(spot);
                }
                Wish::Menu(event)
            }
        })
    }

    /// A wheel or fingers over pages. Returns how many to turn.
    pub fn wheel(&mut self, props: &[Prop], now: Instant) -> isize {
        match Scroll::of(props) {
            Scroll::Turn(by) => return self.wheel.turn(by, now),
            Scroll::Move(by) => {
                let far = self.swiped.get_or_insert(0.0);
                // One page for each swipe
                if far.is_infinite() {
                    return 0;
                }
                *far += if by.x.abs() >= by.y.abs() { by.x } else { by.y };
                if far.abs() >= SWIPE {
                    let is_sideways = by.x.abs() >= by.y.abs();
                    let to = if (*far < 0.0) != (is_sideways && self.is_reversed) {
                        1
                    } else {
                        -1
                    };
                    *far = f64::INFINITY;
                    return to;
                }
            }
            Scroll::End => self.swiped = None,
            Scroll::Momentum => {}
        }
        0
    }

    // -- Drawing -------------------------------------------------------------------------

    /// All of it, in the view `place`. `head` is above the text, and `tail` below, or below the page if there are pages.
    pub fn draw(
        &mut self,
        place: &str,
        style: &Style,
        marks: &[Mark],
        pictures: &mut Pictures,
        (head, tail): (Option<Part>, Option<Part>),
        page: &mut Page,
    ) {
        let style = self.fit(style.clone());
        let name = |what: &str| self.paper.name(what);
        let frame = Part::new("view", name("stage"), |id, page| {
            let class = format!(
                "relative w-full h-full flex-col overflow-clip {}",
                style.colors.back
            );
            let props = [val("class", class), val("events", "resize")];
            page.put_with("view", id, &props, |page| match self.is_paged {
                true => self.pages_frame(&style, tail, page),
                false => self.scroll_frame(&style, head, tail, page),
            });
        });
        self.frame.update(place, vec![frame], page);
        // What was in the old view is gone with it.
        if std::mem::replace(&mut self.drawn, self.paper.number) != self.paper.number {
            self.blocks.clear();
        }
        // Before the size is known, everything would have to be laid out twice.
        if self.is_known() {
            let blocks = self.paper.draw(&style, marks, pictures);
            self.blocks.update(&self.paper.lines(), blocks, page);
        }
    }

    fn surface(&self, class: &str, more: &str) -> Vec<Prop> {
        vec![
            val("class", class),
            val("events", format!("{POINTER}{more}")),
            val("cursor", "text"),
        ]
    }

    fn scroll_frame(&self, style: &Style, head: Option<Part>, tail: Option<Part>, page: &mut Page) {
        let name = |what: &str| self.paper.name(what);
        let writing = self.paper.writing;
        let class = format!("w-full flex-1 min-h-0 flex-col {}", writing.class());
        let mut props = vec![val("class", class), val("events", "scroll,resize")];
        props.extend(
            writing
                .is_vertical()
                .then(|| val("direction", "horizontal")),
        );
        let across = if writing.is_vertical() {
            "height"
        } else {
            "width"
        };
        page.put_with("scroll-view", &name("scroll"), &props, |page| {
            let class = match writing.is_vertical() {
                true => {
                    "h-full min-w-full shrink-0 flex-col items-center pbs-[28px] pbe-10 pb-safe"
                }
                false => {
                    "w-full min-h-full shrink-0 flex-col items-center pt-[28px] pb-safe-offset-10"
                }
            };
            page.put_with("view", &name("page"), &self.surface(class, ""), |page| {
                let props = [
                    val("class", "flex-col shrink-0"),
                    val(across, style.width.to_string()),
                    val("events", "resize"),
                ];
                page.put_with("view", &name("head"), &props, |page| {
                    if let Some(head) = head {
                        head.draw(page);
                    }
                });
                let lines = [
                    val("class", "flex-col shrink-0"),
                    val(across, style.width.to_string()),
                ];
                page.put("view", &self.paper.lines(), &lines);
                if let Some(tail) = tail {
                    tail.draw(page);
                }
            });
        });
    }

    fn pages_frame(&self, style: &Style, tail: Option<Part>, page: &mut Page) {
        let name = |what: &str| self.paper.name(what);
        let writing = self.paper.writing;
        // The first line is at the side where lines begin, also on a page that isn't full.
        let place = match writing {
            Writing::Horizontal => "flex-col items-center",
            Writing::VerticalRl => "flex-col items-end justify-center pr-[28px]",
            Writing::VerticalLr => "flex-col items-start justify-center pl-[28px]",
        };
        let class = format!("w-full flex-1 min-h-0 flow-horizontal {place} pt-[28px]");
        let mut props = self.surface(&class, ",scroll");
        props.push(val("touch-action", "scroll"));
        let (top, bottom) = self
            .pages
            .get(self.page)
            .copied()
            .unwrap_or((0.0, style.height));
        page.put_with("view", &name("page"), &props, |page| {
            let long = style.width.to_string();
            let wide = format!("{:.2}", (bottom - top).min(style.height));
            let (width, height) = writing.exchanged((&*long, &*wide));
            let window = [
                val("class", "relative shrink-0 overflow-clip"),
                val("width", width),
                val("height", height),
            ];
            page.put_with("view", &name("window"), &window, |page| {
                let (corner, across, moved, by) = match writing {
                    Writing::Horizontal => ("top-0 start-0", "width", "translate-y", -top),
                    Writing::VerticalRl => ("top-0 right-0", "height", "translate-x", top),
                    Writing::VerticalLr => ("top-0 left-0", "height", "translate-x", -top),
                };
                let lines = [
                    val(
                        "class",
                        format!("absolute {corner} flex-col {}", writing.class()),
                    ),
                    val(across, &*long),
                    val(moved, format!("{by:.2}")),
                ];
                page.put("view", &self.paper.lines(), &lines);
            });
        });
        let class = "w-full h-[44px] shrink-0 flex-row items-center justify-center px-7";
        page.view(&name("foot"), class, |page| {
            if let Some(tail) = tail {
                tail.draw(page);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Kind;
    use crate::paper::Colors;

    fn style() -> Style {
        Style {
            size: 20.0,
            leading: 1.5,
            family: String::new(),
            is_justified: false,
            colors: Colors::find("sepia"),
            width: 0.0,
            height: 0.0,
        }
    }

    /// Ten lines of 30 pixels, with 10 letters each, where four fit onto a page
    fn reading(is_paged: bool) -> Reading {
        let mut reading = Reading::new("x");
        reading.set_paged(is_paged);
        reading.set(
            vec![Block::plain(Kind::Text, &"abcdefghi ".repeat(10))],
            Some(Spot::new(0, 45)),
        );
        let mut page = Page::new(());
        let size = [val("width", "500"), val("height", "200")];
        reading.resized("x-stage", &size, &style(), &mut page);
        let id = format!("app:x-in-{}-0", reading.paper.number);
        let wish = reading.resized(&id, &[val("height", "300")], &style(), &mut page);
        assert_eq!(wish, Some(Wish::Draw));
        reading
    }

    fn draw(reading: &mut Reading) -> String {
        let mut page = Page::new(());
        reading.draw(
            "place",
            &style(),
            &[],
            &mut Pictures::default(),
            (None, None),
            &mut page,
        );
        String::from_utf8(page.commands).unwrap()
    }

    #[test]
    fn turning_pages() {
        let mut reading = reading(true);
        assert_eq!(reading.page(), Some((2, 3)));
        assert!(draw(&mut reading).contains("translate-y=-120.00"));
        let mut page = Page::new(());
        assert_eq!(reading.turn(1, &mut page), Wish::Went);
        assert_eq!((reading.spot, reading.share()), (Spot::new(0, 80), 1.0));
        assert_eq!(reading.turn(1, &mut page), Wish::Beyond(1));
        // Only what is different is sent.
        let out = draw(&mut reading);
        assert!(
            out.contains("translate-y=-240.00") && !out.contains("x-text"),
            "{out}"
        );
        reading.go(Spot::default(), &mut page);
        assert_eq!(reading.page(), Some((1, 3)));
        assert_eq!(reading.turn(-1, &mut page), Wish::Beyond(-1));
    }

    /// Lines go down, and the first one is at the right.
    #[test]
    fn vertical_pages() {
        let mut reading = reading(true);
        reading.set_writing(Writing::VerticalRl);
        assert!(!reading.paper.blocks.is_empty());
        let old = reading.size;
        // Of a page that is 700 wide and 400 high, 72 are above and below the lines.
        reading.size = (400.0, 700.0);
        let fitted = reading.fit(style());
        assert_eq!((fitted.width, fitted.height), (328.0, 644.0));
        reading.size = old;
        let text = draw(&mut reading);
        assert!(text.contains("writing-vertical-rl"), "{text}");
        assert!(text.contains("items-end"), "{text}");
    }

    #[test]
    fn staying_at_the_same_place() {
        let mut reading = reading(true);
        let mut page = Page::new(());
        let size = [val("width", "500"), val("height", "140")];
        reading.resized("x-stage", &size, &style(), &mut page);
        // Two lines on each page now
        assert_eq!(reading.page(), Some((3, 5)));
        assert_eq!(reading.spot, Spot::new(0, 45));
    }

    #[test]
    fn scrolling() {
        let mut reading = reading(false);
        reading.scrolled(&[val("scroll-y", "88")]);
        assert_eq!(reading.spot, Spot::new(0, 20));
        let size = [val("height", "200"), val("content-height", "388")];
        let mut page = Page::new(());
        reading.resized("x-scroll", &size, &style(), &mut page);
        assert_eq!(reading.turn(1, &mut page), Wish::Draw);
        assert!(
            String::from_utf8(page.commands)
                .unwrap()
                .contains(".scroll-to x-scroll x=0 y=188")
        );
        reading.scrolled(&[val("scroll-y", "188")]);
        assert_eq!(reading.turn(1, &mut Page::new(())), Wish::Beyond(1));
    }

    #[test]
    fn selecting_with_the_pointer() {
        let mut reading = reading(false);
        let at = |x: &'static str| [val("client-x", x), val("client-y", "5"), val("button", "0")];
        assert_eq!(reading.pointer("pointerdown", &at("5"), false), Some(true));
        assert!(reading.next_ask(1).is_some());
        reading.pointer("pointermove", &at("20"), false);
        reading.pointer("pointermove", &at("30"), false);
        // One after the other, and only the last move
        assert!(reading.next_ask(2).is_none());
        let id = format!("x-text-{}-0", reading.paper.number);
        let hit = |index: &'static str| [val("target", id.clone()), val("index", index)];
        assert_eq!(reading.answer(1, &hit("2")), Some(Wish::Draw));
        assert_eq!(reading.next_ask(2).unwrap()[0], val("client-x", "30"));
        assert_eq!(reading.answer(2, &hit("5")), Some(Wish::Draw));
        assert_eq!(reading.paper.selected_text(), "cde");
        reading.pointer("pointerup", &at("30"), false);
        assert!(reading.next_ask(3).is_some());
        assert_eq!(reading.answer(3, &hit("5")), Some(Wish::Draw));
        assert_eq!(reading.paper.selected_text(), "cde");
        assert_eq!(reading.answer(3, &hit("5")), None);
    }

    #[test]
    fn one_page_for_each_swipe() {
        let mut reading = reading(true);
        let by = |x: &'static str| [val("phase", "move"), val("delta-x", x), val("delta-y", "0")];
        let now = Instant::now();
        let turned: Vec<_> = ["-30", "-30", "-90"]
            .iter()
            .map(|x| reading.wheel(&by(x), now))
            .collect();
        assert_eq!(turned, [0, 1, 0]);
        reading.wheel(&[val("phase", "end")], now);
        assert_eq!(reading.wheel(&by("50"), now), -1);
    }
}
