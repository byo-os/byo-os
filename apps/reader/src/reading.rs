//! A text that someone reads, either as pages or as one long page, and what they do in it: selecting, pressing links, and
//! going from page to page. Articles and books both use this.

use std::collections::VecDeque;
use std::time::Instant;

use byo::Prop;
use byo_kit::desk::{Desk, Zoom};
use byo_kit::mirror::Writing;
use byo_kit::out::val;
use byo_kit::page::{Page, Part, Parts};
use byo_kit::props::{get, number};
use byo_kit::turning::{self, Binding, Spread, Spreads, Turner};

use crate::content::Block;
use crate::paper::{Mark, Paper, Spot, Style};
use crate::pictures::Pictures;

/// The space above the text
const ABOVE: f64 = 28.0;
/// The space for the number of the page, below it
const BELOW: f64 = 44.0;
const SIDE: f64 = 28.0;
/// The margins of a page of a fixed size, as parts of its width and height
const PAPER: (f64, f64) = (0.11, 0.085);
/// How wide a line is at most, as a multiple of the size of the text. That is about 70 letters.
const WIDEST: f64 = 35.0;
/// There are two pages next to each other if a line of each can be so wide, as a multiple of the size of the text.
const LEAST_OF_TWO: f64 = 16.0;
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
    /// Go so many pages on, or back.
    Turn(isize),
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
    /// People want to have two pages next to each other, if there is enough space, and there is.
    wants_two: bool,
    is_double: bool,
    /// How one gets from one to the other
    pub turner: Turner,
    /// Pages go from right to left.
    pub is_reversed: bool,
    /// It is the first text of a book, whose first page has nothing next to it. If that is only a picture, it is the cover.
    pub begins: bool,
    /// Where someone is: the first character that they see
    pub spot: Spot,
    goal: Option<Goal>,
    pages: Vec<(f64, f64)>,
    page: usize,
    /// How large the place for all of it is: how long lines can be, and how much space there is for them next to each other
    size: (f64, f64),
    /// How wide and high a page is, if that doesn't depend on the window
    sheet: Option<(f64, f64)>,
    /// How large one sees those
    pub desk: Desk,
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
            wants_two: false,
            is_double: false,
            turner: Turner::default(),
            is_reversed: false,
            begins: false,
            spot: Spot::default(),
            goal: None,
            pages: Vec::new(),
            page: 0,
            size: (0.0, 0.0),
            sheet: None,
            desk: Desk::default(),
            scrolled: 0.0,
            seen: 0.0,
            all: 0.0,
            head: 0.0,
            asks: VecDeque::new(),
            asked: None,
            pressed: None,
            start: None,
            has_moved: false,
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
        self.turner.leap();
    }

    /// The text that was set comes after the last one, or before it, so its page is turned.
    pub fn turn_in(&mut self, is_forward: bool) {
        self.turner.turn_in(is_forward);
    }

    /// The view that it was in is gone.
    pub fn forget(&mut self) {
        self.frame.clear();
        self.blocks.clear();
        self.turner.forget();
    }

    /// When something has to be drawn again although nothing has happened
    pub fn due(&self) -> Option<Instant> {
        // If the next text isn't laid out yet, we hear of it anyway.
        self.paper.layout()?;
        self.turner.due()
    }

    /// Pages or not, and two of them next to each other if they fit. It is laid out anew then.
    pub fn set_paged(&mut self, is_paged: bool, wants_two: bool) {
        if std::mem::replace(&mut self.wants_two, wants_two) != wants_two {
            self.restyle();
        }
        if std::mem::replace(&mut self.is_paged, is_paged) != is_paged {
            let blocks = std::mem::take(&mut self.paper.blocks);
            self.set(blocks, Some(self.spot));
        }
    }

    /// Pages of this size, whatever the window has, or those that fit into it
    pub fn set_sheet(&mut self, sheet: Option<(f64, f64)>) {
        if std::mem::replace(&mut self.sheet, sheet) != sheet {
            self.restyle();
        }
    }

    /// Pages have a size of their own, so one can make them larger.
    pub fn is_fixed(&self) -> bool {
        self.is_paged && self.sheet.is_some()
    }

    /// The same if nothing was laid out yet
    fn fixed(&self) -> Option<(f64, f64)> {
        self.sheet.filter(|_| self.is_paged)
    }

    /// The space at the sides of the text on a page, and above and below it
    fn margins(&self) -> (f64, f64, f64) {
        match self.fixed() {
            Some((width, height)) => {
                let (side, above) = ((width * PAPER.0).round(), (height * PAPER.1).round());
                (side, above, above)
            }
            None => (SIDE, ABOVE, BELOW),
        }
    }

    /// How much space there is for pages, above their number
    fn space(&self) -> (f64, f64) {
        let (width, height) = self.area();
        (width, (height - BELOW).max(1.0))
    }

    fn arrange(&mut self) {
        if let Some((width, height)) = self.fixed().filter(|_| self.is_known()) {
            let size = (width * self.step() as f64, height);
            self.desk.arrange(size, self.space());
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
        self.turner.lay_down();
        if !self.paper.blocks.is_empty() {
            let blocks = std::mem::take(&mut self.paper.blocks);
            self.set(blocks, Some(self.spot));
        }
    }

    /// Something about how texts look has changed.
    pub fn restyle(&mut self) {
        self.turner.lay_down();
        self.paper.restyle();
        self.goal.get_or_insert(Goal::Spot(self.spot));
    }

    /// How wide and high the place for all of it is on the screen
    fn area(&self) -> (f64, f64) {
        self.paper.writing.exchanged(self.size)
    }

    /// The same as `size`, but of a single page
    fn page_size(&self) -> (f64, f64) {
        if let Some(sheet) = self.fixed() {
            return self.paper.writing.exchanged(sheet);
        }
        let (width, height) = self.area();
        let width = if self.is_double {
            (width / 2.0).floor()
        } else {
            width
        };
        self.paper.writing.exchanged((width, height))
    }

    /// Whether there are two pages next to each other depends on the space and the size of the text.
    fn count_pages(&mut self, style: &Style) {
        let least = 2.0 * (LEAST_OF_TWO * style.size + 2.0 * SIDE);
        let (width, height) = self.area();
        let has_space = match self.fixed() {
            // They get smaller instead, but not on a phone.
            Some(_) => width > height,
            None => width >= least,
        };
        let is_double = self.is_paged && self.wants_two && has_space;
        if std::mem::replace(&mut self.is_double, is_double) != is_double && self.is_known() {
            self.restyle();
        }
        self.arrange();
    }

    /// How many pages one sees at once
    fn step(&self) -> usize {
        if self.is_double { 2 } else { 1 }
    }

    fn spreads(&self) -> Spreads {
        Spreads {
            is_double: self.is_double,
            is_first_alone: self.begins,
        }
    }

    /// The first page after those that one sees
    fn end(&self) -> usize {
        self.spreads().end(self.page)
    }

    fn binding(&self) -> Binding {
        Binding {
            is_double: self.is_double,
            is_reversed: self.is_reversed,
        }
    }

    /// The name of the view with the text that someone sees at a place
    pub fn text_of(&self, spot: Spot) -> String {
        let on = self.paper.layout().filter(|_| self.is_paged).map(|layout| {
            let y = layout.y_of(spot);
            let page = self.pages.partition_point(|p| p.0 <= y + 0.5);
            format!("p{}", page.saturating_sub(1))
        });
        let (paper, on) = (&self.paper, on.unwrap_or_default());
        format!("{}-{on}text-{}-{}", paper.id, paper.number, spot.block)
    }

    /// How much there is for lines on a page
    fn view(&self) -> f64 {
        let (side, above, below) = self.margins();
        let around = match self.paper.writing.is_vertical() {
            true => 2.0 * side,
            false => above + below,
        };
        (self.page_size().1 - around).max(0.0)
    }

    /// The style with the width that there is
    pub fn fit(&self, style: Style) -> Style {
        let (side, above, below) = self.margins();
        let around = match self.paper.writing.is_vertical() {
            true => above + below,
            false => 2.0 * side,
        };
        let widest = match self.fixed() {
            Some(_) => f64::INFINITY,
            None => style.size * WIDEST,
        };
        let width = (self.page_size().0 - around).min(widest).max(120.0).floor();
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

    /// `(3, 3, 12)` for the third of twelve pages, or `(3, 4, 12)` if one sees the next one, too
    pub fn page(&self) -> Option<(usize, usize, usize)> {
        let count = self.pages.len();
        let last = self.end().min(count);
        (self.is_paged && count > 0).then_some((self.page + 1, last, count))
    }

    /// From the first character that one sees to the first of the next page
    pub fn seen(&self) -> (Spot, Spot) {
        let last = Spot::new(self.paper.blocks.len(), 0);
        let Some(layout) = self.paper.layout() else {
            return (self.spot, self.spot);
        };
        let end = match self.is_paged {
            true => self.pages.get(self.end()).map(|p| p.0),
            false => Some(self.scrolled - self.above() + self.seen).filter(|y| *y < layout.height),
        };
        (self.spot, end.map_or(last, |y| layout.spot_at(y)))
    }

    /// How far someone is in this text, from 0 to 1. At the last page, all of it is read.
    pub fn share(&self) -> f64 {
        if self.is_paged {
            return match self.pages.len() {
                0 => 0.0,
                count if self.end() >= count => 1.0,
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
        let old = self.page;
        self.arrive(page);
        // Only the next one is turned. Going anywhere else is a leap.
        let is_next = |by| self.spreads().step(old, by, self.pages.len()) == Some(self.page);
        if self.is_paged && self.page != old && (is_next(1) || is_next(-1)) {
            self.turner.turn_in(self.page > old);
        }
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
            self.page = self.spreads().start(self.page);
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
        let Some(to) = self.next_page(by) else {
            return Wish::Beyond(by);
        };
        self.page = to;
        self.goal = None;
        self.spot = layout.spot_at(self.pages[to].0);
        self.turner.turn_in(by > 0);
        self.desk.begin(by < 0, self.is_reversed);
        Wish::Went
    }

    /// Move pages that are larger than the window with keys: by a bit, or by as much as one sees. Returns whether that is possible.
    pub fn move_by(&mut self, by: (f64, f64)) -> bool {
        self.is_fixed() && self.desk.step(by)
    }

    pub fn move_by_screen(&mut self, by: isize) -> bool {
        self.is_fixed() && self.desk.screen(by)
    }

    /// Two fingers, or a wheel with ⌘, over pages of a fixed size. Returns whether it is for us.
    pub fn pinch(&mut self, props: &[Prop]) -> bool {
        if !self.is_fixed() {
            return false;
        }
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (of("x"), of("y"));
        match get(props, "phase").unwrap_or_default() {
            "start" => {
                self.turner.drop_swipe();
                self.desk.hold(at);
            }
            "move" => {
                let is_wheel = get(props, "source") == Some("wheel");
                let times = number(props, "scale").unwrap_or(1.0);
                self.desk.pinch(times, at, is_wheel);
            }
            "double-tap" => self.desk.toggle(at),
            _ => return self.desk.let_go(),
        }
        true
    }

    pub fn zoom(&mut self, zoom: Zoom) {
        self.desk.resize(zoom, None);
    }

    /// The page that one gets to, unless it is in another text
    fn next_page(&self, by: isize) -> Option<usize> {
        self.spreads().step(self.page, by, self.pages.len())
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
            self.count_pages(style);
            // Pages of a fixed size stay as they are.
            if !is_first && self.fixed().is_none() {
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

    /// A wheel or fingers over pages
    pub fn wheel(&mut self, props: &[Prop], now: Instant) -> Wish {
        let is_known = self.paper.layout().is_some();
        let can = |by| is_known && self.next_page(by).is_some();
        let place = turning::Place {
            binding: self.binding(),
            width: self.wide(),
            can_go: (can(-1), can(1)),
        };
        let desk = self.fixed().is_some().then_some(&mut self.desk);
        match self.turner.scroll(props, &place, desk, now) {
            turning::Wish::Nothing => Wish::Nothing,
            turning::Wish::Draw => Wish::Draw,
            turning::Wish::Turn(by) => Wish::Turn(by),
            turning::Wish::Turned(by) => match self.turn(by, &mut Page::new(())) {
                Wish::Went => {
                    self.turner.was_turned();
                    Wish::Went
                }
                _ => Wish::Draw,
            },
        }
    }

    /// How wide all pages are that one sees at once, on the screen
    fn wide(&self) -> f64 {
        match self.is_fixed() {
            true => self.desk.width(),
            false => self.area().0,
        }
        .max(1.0)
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
        self.count_pages(style);
        let style = self.fit(style.clone());
        // Another space between blocks doesn't make them higher, so nobody would tell us.
        self.settle(&style, page);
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
            // With pages, nobody sees the column. It is only there to know how high everything is.
            let blocks = match self.is_paged {
                true => self.paper.column(&style, pictures),
                false => self.paper.draw(&style, marks, pictures),
            };
            self.blocks.update(&self.paper.lines(), blocks, page);
        }
        if self.is_paged {
            self.draw_sheets(&style, marks, pictures, page);
        }
    }

    /// The pages that one sees now, which are turned if they are others than before
    fn draw_sheets(
        &mut self,
        style: &Style,
        marks: &[Mark],
        pictures: &mut Pictures,
        page: &mut Page,
    ) {
        // Until everything has its place, one still sees what was there before.
        if self.paper.layout().is_none() || self.pages.is_empty() {
            return;
        }
        let current = self.spread(self.page, style, marks, pictures);
        let (binding, id) = (self.binding(), self.paper.id.clone());
        let mut turner = std::mem::take(&mut self.turner);
        let next = |by| Some(self.spread(self.next_page(by)?, style, marks, pictures));
        turner.draw(&id, style.colors.paper, binding, current, next, page);
        self.turner = turner;
    }

    /// The pages that one sees at once from one on. If there is no second one, it is empty.
    fn spread(
        &self,
        first: usize,
        style: &Style,
        marks: &[Mark],
        pictures: &mut Pictures,
    ) -> Spread {
        let places = self.spreads().places(first).into_iter();
        places
            .map(|place| match (place, self.paper.cover()) {
                (None, _) => self.nothing(style),
                (Some(0), Some(key)) if self.begins => self.cover(key, style, pictures),
                (Some(n), _) => self.sheet(n, style, marks, pictures),
            })
            .collect()
    }

    /// What is next to the first page of a book: what it lies on
    fn nothing(&self, style: &Style) -> Part {
        let id = format!("{}-nothing-{}", self.paper.id, self.paper.number);
        let is_fixed = self.is_fixed();
        Part::new("view", id, |id, page| {
            if is_fixed {
                return page.view(id, "hidden", |_| ());
            }
            let class = format!("absolute inset-0 {}", style.colors.paper);
            page.view(id, &class, |page| {
                page.view(
                    &format!("{id}-shade"),
                    "absolute inset-0 bg-black/12",
                    |_| (),
                );
            });
        })
    }

    /// A page that is all picture, without margins
    fn cover(&self, key: &str, style: &Style, pictures: &mut Pictures) -> Part {
        let id = format!("{}-sheet-{}-0", self.paper.id, self.paper.number);
        let (width, height) = self.paper.writing.exchanged(self.page_size());
        let space = match self.fixed() {
            Some(_) => (width, height),
            None => (width, self.space().1),
        };
        let picture = self.paper.draw_cover(key, space, pictures);
        let class = format!("absolute inset-0 overflow-clip {}", style.colors.paper);
        let is_fixed = self.is_fixed();
        Part::new("view", id, |id, page| {
            page.view(id, &class, |page| {
                if !is_fixed {
                    // The window is no page, so the cover lies on the same as what is next to it.
                    page.view(
                        &format!("{id}-shade"),
                        "absolute inset-0 bg-black/12",
                        |_| (),
                    );
                }
                picture.draw(page);
            });
        })
    }

    /// One page, as a sheet of paper that fills its place
    fn sheet(&self, n: usize, style: &Style, marks: &[Mark], pictures: &mut Pictures) -> Part {
        let paper = &self.paper;
        let writing = paper.writing;
        let place = self.pages.get(n).copied();
        let (blocks, by) = match (place, paper.layout()) {
            (Some(place), Some(layout)) => {
                let (range, start) = layout.blocks_in(place);
                let on = format!("p{n}");
                let blocks = paper.draw_some(range, &on, style, marks, pictures);
                (blocks, start - place.0)
            }
            _ => (Vec::new(), 0.0),
        };
        let (top, bottom) = place.unwrap_or_default();
        // The first line is at the side where lines begin, also on a page that isn't full.
        let class = match writing {
            Writing::Horizontal => "flex-col items-center",
            Writing::VerticalRl => "flex-col items-end",
            Writing::VerticalLr => "flex-col items-start",
        };
        let (side, above, _) = self.margins();
        let class = format!(
            "absolute inset-0 flow-horizontal dir-auto {class} pt-[{above}px] px-[{side}px] {}",
            style.colors.paper
        );
        let name = |what: &str| format!("{}-{what}-{}-{n}", paper.id, paper.number);
        let is_first = self.spreads().places(n).first() == Some(&Some(n));
        // It is a bit darker where the pages are bound together.
        let shade = match (self.is_double, is_first == self.is_reversed) {
            (false, _) => None,
            (true, false) => Some("right-0 bg-gradient-to-l"),
            (true, true) => Some("left-0 bg-gradient-to-r"),
        };
        Part::new("view", name("sheet"), |id, page| {
            page.view(id, &class, |page| {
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
                        Writing::Horizontal => ("top-0 start-0", "width", "translate-y", by),
                        Writing::VerticalRl => ("top-0 right-0", "height", "translate-x", -by),
                        Writing::VerticalLr => ("top-0 left-0", "height", "translate-x", by),
                    };
                    let class = format!("absolute {corner} flex-col {}", writing.class());
                    let column = [
                        val("class", class),
                        val(across, &*long),
                        val(moved, format!("{by:.2}")),
                    ];
                    page.put_with("view", &name("column"), &column, |page| {
                        blocks.into_iter().for_each(|b| b.draw(page));
                    });
                });
                if let Some(shade) = shade {
                    let class = format!(
                        "absolute top-0 h-full w-[28px] pointer-events-none from-black/12 to-transparent {shade}"
                    );
                    page.view(&name("spine"), &class, |_| ());
                }
            });
        })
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
        let class = "relative w-full flex-1 min-h-0 flow-horizontal dir-ltr overflow-clip";
        let mut props = match self.is_fixed() {
            true => self.surface(&format!("{class} bg-black/12"), ",scroll,pinch"),
            false => self.surface(class, ",scroll"),
        };
        props.push(val("touch-action", "scroll"));
        page.put_with("view", &name("page"), &props, |page| {
            let class = "absolute top-0 left-0 w-full h-0 overflow-clip pointer-events-none";
            page.view(&name("measure"), &format!("{class} dir-auto"), |page| {
                let across = if writing.is_vertical() {
                    "height"
                } else {
                    "width"
                };
                let lines = [
                    val(
                        "class",
                        format!("absolute top-0 flex-col {}", writing.class()),
                    ),
                    val(across, style.width.to_string()),
                ];
                page.put("view", &self.paper.lines(), &lines);
            });
            let sheets = match self.is_fixed() {
                true => {
                    let has_two = !self.spreads().places(self.page).contains(&None);
                    // There is nothing next to the first one.
                    let class = match has_two {
                        true => "absolute top-0 left-0 shadow-md",
                        false => "absolute top-0 left-0",
                    };
                    let mut props = vec![val("class", class)];
                    props.extend(self.desk.props());
                    props
                }
                false => vec![val("class", "absolute inset-0")],
            };
            page.put("view", &name("sheets"), &sheets);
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
    use byo_kit::turning::Look;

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
        reading.set_paged(is_paged, false);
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
        assert_eq!(reading.page(), Some((2, 2, 3)));
        assert!(draw(&mut reading).contains("translate-y=-120.00"));
        let mut page = Page::new(());
        assert_eq!(reading.turn(1, &mut page), Wish::Went);
        assert_eq!((reading.spot, reading.share()), (Spot::new(0, 80), 1.0));
        assert_eq!(reading.turn(1, &mut page), Wish::Beyond(1));
        // Both are there, and the column with all of it stays as it is.
        let out = draw(&mut reading);
        for part in [
            "translate-y=-240.00",
            "translate-y=-120.00",
            "x-p1text",
            "x-p2text",
            "curl-from=right",
        ] {
            assert!(out.contains(part), "{part}: {out}");
        }
        assert!(!out.contains("x-text"), "{out}");
        assert!(reading.due().is_some());
        assert_eq!(draw(&mut reading), "");
        // It is the only one that is left then.
        reading.turner.finish();
        let out = draw(&mut reading);
        assert!(
            !out.contains("x-p1text") && out.contains("x-p2text"),
            "{out}"
        );
        reading.go(Spot::default(), &mut page);
        assert_eq!(reading.page(), Some((1, 1, 3)));
        assert!(!draw(&mut reading).contains("curl"));
        assert_eq!(reading.turn(-1, &mut page), Wish::Beyond(-1));
    }

    #[test]
    fn pages_of_a_fixed_size() {
        let mut reading = reading(true);
        // Of a page of 400 × 230, 2 × 20 are above and below the text, and 2 × 44 next to it.
        reading.set_sheet(Some((400.0, 230.0)));
        let fitted = reading.fit(style());
        assert_eq!((fitted.width, fitted.height), (312.0, 190.0));
        let out = draw(&mut reading);
        for part in ["pt-[20px] px-[44px]", "width=400 height=230", "scale="] {
            assert!(out.contains(part), "{part}: {out}");
        }
        let pages = reading.pages.clone();
        assert_eq!(pages.len(), 2);
        // Only how large one sees it depends on the window.
        let mut page = Page::new(());
        let old = reading.desk.scale();
        let size = [val("width", "1000"), val("height", "800")];
        reading.resized("x-stage", &size, &style(), &mut page);
        assert!(reading.desk.scale() > old * 2.0);
        let out = draw(&mut reading);
        assert!(!out.contains("x-in") && !out.contains("x-p0text"), "{out}");
        assert_eq!(reading.pages, pages);
        // So does zooming, and the text goes on below the edge.
        let pinch = |phase: &'static str, scale: &'static str| {
            let at = [val("x", "500"), val("y", "300"), val("scale", scale)];
            [&at[..], &[val("phase", phase)]].concat()
        };
        for (phase, scale) in [("start", "1"), ("move", "4"), ("end", "4")] {
            assert!(reading.pinch(&pinch(phase, scale)));
        }
        assert_eq!(reading.pages, pages);
        reading.go(Spot::default(), &mut page);
        draw(&mut reading);
        let now = Instant::now();
        let wheel = |y: &'static str| [val("delta-x", "0"), val("delta-y", y)];
        reading.desk.begin(false, false);
        assert_eq!(reading.wheel(&wheel("-5000"), now), Wish::Draw);
        // It doesn't go on to the next page at once.
        assert_eq!(reading.wheel(&wheel("-20"), now), Wish::Nothing);
        let later = now + std::time::Duration::from_secs(1);
        assert_eq!(reading.wheel(&wheel("-20"), later), Wish::Turn(1));
        // Pages are still turned.
        assert_eq!(reading.turn(1, &mut page), Wish::Went);
        assert!(draw(&mut reading).contains("curl-from=right"));
        reading.set_sheet(None);
        assert!(!reading.pinch(&pinch("start", "1")));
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
        let id = format!("app:x-in-{}-0", reading.paper.number);
        let size = [val("width", "300"), val("height", "400")];
        reading.resized(&id, &size, &style(), &mut Page::new(()));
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
        assert_eq!(reading.page(), Some((3, 3, 5)));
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

    fn fingers(x: &'static str) -> [Prop; 3] {
        [val("phase", "move"), val("delta-x", x), val("delta-y", "0")]
    }

    #[test]
    fn one_page_for_each_swipe() {
        let mut reading = reading(true);
        reading.turner.look = Look::Fade;
        let now = Instant::now();
        let turned: Vec<_> = ["-30", "-30", "-90"]
            .iter()
            .map(|x| reading.wheel(&fingers(x), now))
            .collect();
        assert_eq!(turned, [Wish::Nothing, Wish::Turn(1), Wish::Nothing]);
        reading.wheel(&[val("phase", "end")], now);
        assert_eq!(reading.wheel(&fingers("50"), now), Wish::Turn(-1));
    }

    #[test]
    fn a_page_follows_the_finger() {
        let mut reading = reading(true);
        draw(&mut reading);
        let start = Instant::now();
        let at = |ms| start + std::time::Duration::from_millis(ms);
        assert_eq!(reading.wheel(&fingers("-4"), at(0)), Wish::Nothing);
        assert_eq!(reading.wheel(&fingers("-6"), at(20)), Wish::Draw);
        assert!(draw(&mut reading).contains("curl=0.0000"));
        // All of it is 500 wide.
        reading.wheel(&fingers("-250"), at(600));
        let out = draw(&mut reading);
        assert!(
            out.contains("curl=0.5000") && !out.contains("x-p1text"),
            "{out}"
        );
        reading.wheel(&fingers("-50"), at(900));
        assert_eq!(reading.wheel(&[val("phase", "end")], at(1500)), Wish::Went);
        assert_eq!(reading.page(), Some((3, 3, 3)));
        let out = draw(&mut reading);
        assert!(
            out.contains("curl=1.0000") && out.contains("velocity("),
            "{out}"
        );
        reading.turner.finish();
        draw(&mut reading);
        // Not far enough to go back, and there is nothing after the last one.
        reading.wheel(&fingers("10"), at(3000));
        draw(&mut reading);
        reading.wheel(&fingers("40"), at(3400));
        assert_eq!(reading.wheel(&[val("phase", "end")], at(4000)), Wish::Draw);
        assert_eq!(reading.page(), Some((3, 3, 3)));
        assert!(draw(&mut reading).contains("curl=1.0000"));
        assert_eq!(reading.wheel(&fingers("-60"), at(6000)), Wish::Turn(1));
    }

    #[test]
    fn a_book_begins_with_its_cover() {
        let mut reading = reading(true);
        reading.set_paged(true, true);
        reading.begins = true;
        let mut page = Page::new(());
        let size = [val("width", "1000"), val("height", "200")];
        reading.resized("x-stage", &size, &style(), &mut page);
        let id = format!("app:x-in-{}-0", reading.paper.number);
        reading.resized(&id, &[val("height", "300")], &style(), &mut page);
        reading.go(Spot::default(), &mut page);
        // The first page is at the right, and there is nothing at the left.
        assert_eq!(reading.page(), Some((1, 1, 3)));
        let out = draw(&mut reading);
        assert!(
            out.contains("x-nothing-") && !out.contains("x-p1text"),
            "{out}"
        );
        assert_eq!(reading.turn(1, &mut page), Wish::Went);
        assert_eq!(reading.page(), Some((2, 3, 3)));
        assert_eq!(reading.turn(-1, &mut page), Wish::Went);
        assert_eq!(reading.page(), Some((1, 1, 3)));

        // If it is only a picture, that fills the page.
        let key = Kind::Picture {
            key: "a".into(),
            alt: "Alice".into(),
        };
        reading.set(vec![Block::new(key, Default::default())], None);
        let id = format!("app:x-in-{}-0", reading.paper.number);
        reading.resized(&id, &[val("height", "90")], &style(), &mut page);
        let out = draw(&mut reading);
        assert!(out.contains("+view x-cover-"), "{out}");
        reading.begins = false;
        let out = draw(&mut reading);
        assert!(!out.contains("+view x-cover-"), "{out}");
    }

    #[test]
    fn two_pages() {
        let mut reading = reading(true);
        reading.set_paged(true, true);
        draw(&mut reading);
        assert!(!reading.is_double, "500 is too narrow");
        let mut page = Page::new(());
        let size = [val("width", "1000"), val("height", "200")];
        reading.resized("x-stage", &size, &style(), &mut page);
        assert!(reading.is_double);
        assert_eq!(reading.fit(style()).width, 444.0);
        let id = format!("app:x-in-{}-0", reading.paper.number);
        reading.resized(&id, &[val("height", "300")], &style(), &mut page);
        assert_eq!(reading.page(), Some((1, 2, 3)));
        let out = draw(&mut reading);
        assert!(
            out.contains("x-p0text") && out.contains("x-p1text"),
            "{out}"
        );
        assert_eq!(reading.turn(1, &mut page), Wish::Went);
        assert_eq!((reading.page(), reading.share()), (Some((3, 3, 3)), 1.0));
        // The page with the second one is lifted, and has the third one on its back.
        let out = draw(&mut reading);
        let (_, leaf) = out.split_once("-leaf ").unwrap();
        let places = ["x-p1text", "x-p2text"].map(|t| leaf.find(t).unwrap());
        assert!(places[0] < places[1], "{out}");
        assert_eq!(reading.turn(1, &mut page), Wish::Beyond(1));
    }
}
