//! Going back and forward with two fingers on a touchpad, or one on the screen: the page follows them, or an arrow comes
//! from the edge. What pages looked like when they were left is here, too. See “Swiping” in `BROWSER.md`.

use std::rc::Rc;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::motion::{FIRM, Point, STARTS, Track, is_far, lands, rubber};
use byo_kit::out::{Image, val};
use byo_kit::page::Page;
use byo_kit::props::{get, number};
use byo_kit::slide::{Look, SETTLES, STEEP, Slide, WAITS, moves};

use crate::frames::Shot;

/// The class of the picture of a page, if it is where it belongs
pub const PICTURE: &str = "absolute left-0 top-0 rounded-b-concentric pointer-events-none";
const OVER: &str = "absolute left-0 top-0 w-full h-full overflow-clip pointer-events-none";
const PLACE: &str = "flex-col items-center justify-center";
const ARROW: &str = "absolute w-11 h-11 rounded-full border shadow-md flex-row items-center \
                     justify-center pointer-events-none";

/// Only the first step of a gesture gets an answer from the engine, so it should say where the fingers go.
const FIRST: f64 = 3.0;
/// How far a page moves at most that has nothing next to it
const HELD: f64 = 48.0;
/// How far the arrow is from the edge once it is all there, and how large it is
const INSET: f64 = 16.0;
const ARROW_SIZE: f64 = 44.0;

/// How wide the pictures of pages are at most, in pixels
pub const WIDEST: i32 = 1200;
/// How many pictures there are for a tab, and for all of them
const MOST: usize = 4;
const MOST_OF_ALL: usize = 10;
/// Without a picture, there is only an icon.
const MOST_ICONS: usize = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Style {
    /// The page follows the fingers.
    #[default]
    Page,
    Arrow,
}

impl Style {
    pub fn of(setting: &str) -> Self {
        match setting {
            "arrow" => Self::Arrow,
            _ => Self::Page,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// Fingers go to the right.
    Back,
    Forward,
}

impl Side {
    fn of(x: f64) -> Self {
        if x > 0.0 { Self::Back } else { Self::Forward }
    }

    /// Where fingers go, as a sign
    pub fn sign(self) -> f64 {
        match self {
            Self::Back => 1.0,
            Self::Forward => -1.0,
        }
    }

    pub fn delta(self) -> i32 {
        match self {
            Self::Back => -1,
            Self::Forward => 1,
        }
    }

    /// What does the same
    pub fn action(self) -> &'static str {
        match self {
            Self::Back => "back",
            Self::Forward => "forward",
        }
    }

    /// Whether fingers that have moved like this go there
    pub fn is_way(self, moved: Point) -> bool {
        let far = moved.x * self.sign();
        far >= STARTS && far > moved.y.abs() * STEEP
    }
}

/// Fingers that have begun to scroll a page
#[derive(Debug)]
pub struct Begun {
    pub moved: Point,
    pub track: Track,
    /// The first step, to say something about them later
    props: Vec<Prop>,
    /// What the engine answers
    pub input: u64,
    /// When they were gone, if that was before the answer
    pub over: Option<Instant>,
}

impl Begun {
    pub fn new(props: &[Prop]) -> Self {
        Self {
            moved: Point::default(),
            track: Track::default(),
            props: props.to_vec(),
            input: 0,
            over: None,
        }
    }

    pub fn add(&mut self, by: Point, now: Instant) {
        self.moved.x += by.x;
        self.moved.y += by.y;
        self.track.add(now, self.moved);
    }

    /// Whether they go to the side, if that is clear
    pub fn is_sideways(&self) -> Option<bool> {
        let (x, y) = (self.moved.x.abs(), self.moved.y.abs());
        (x.max(y) >= FIRST).then_some(x > y * STEEP)
    }

    pub fn side(&self) -> Side {
        Side::of(self.moved.x)
    }

    pub fn y(&self) -> f64 {
        number(&self.props, "y").unwrap_or(0.0)
    }

    pub fn seat(&self) -> String {
        get(&self.props, "seat").unwrap_or_default().to_owned()
    }

    /// All that they have done as one step
    pub fn step(&self) -> Vec<Prop> {
        self.with("move", self.moved)
    }

    /// They are gone, as far as the page knows.
    pub fn end(&self) -> Vec<Prop> {
        self.with("end", Point::default())
    }

    fn with(&self, phase: &str, by: Point) -> Vec<Prop> {
        let names = ["phase", "delta-x", "delta-y"];
        let others = self.props.iter().filter(|p| !names.contains(&p.key()));
        let mut props: Vec<Prop> = others.cloned().collect();
        props.push(val("phase", phase));
        props.push(val("delta-x", by.x.to_string()));
        props.push(val("delta-y", by.y.to_string()));
        props
    }
}

/// What the fingers are for that scroll in a page
#[derive(Debug, Default)]
pub enum Feel {
    #[default]
    Nothing,
    /// They have hardly moved, and the page doesn't know of it yet.
    Unsure(Begun),
    /// The page was asked whether it can do something with it.
    Asked(Begun),
    Page,
    Swipe,
    /// They have swiped, and are gone. The system may still go on.
    Over,
}

/// A page that was left
struct Left {
    step: i32,
    shot: Option<Rc<Shot>>,
    icon: Option<Rc<Picture>>,
    /// Larger ones are newer.
    order: u64,
}

/// What the other pages in the history of a tab looked like. It is only in memory.
#[derive(Default)]
pub struct Past {
    /// Where in the history the page is that one sees, as the engine counts
    step: Option<i32>,
    is_asked: bool,
    /// The last one that was known
    last: i32,
    left: Vec<Left>,
}

impl Past {
    /// Whether nobody has asked where the page is
    pub fn is_new(&self) -> bool {
        self.step.is_none() && !self.is_asked
    }

    pub fn is_at(&mut self, step: Option<i32>) {
        (self.step, self.is_asked) = (step, true);
        self.last = step.unwrap_or(self.last);
    }

    /// Another page comes.
    pub fn leave(&mut self, shot: Option<Shot>, icon: Option<Rc<Picture>>, order: u64) {
        self.is_asked = false;
        let Some(step) = self.step.take() else {
            // Those after the last one that was known may be of others by now.
            let last = self.last;
            return self.left.retain(|l| l.step <= last);
        };
        self.left.retain(|l| l.step != step);
        self.left.push(Left {
            step,
            shot: shot.map(Rc::new),
            icon,
            order,
        });
        if self.shots() > MOST {
            self.drop_oldest();
        }
        let more = self.left.len().saturating_sub(MOST_ICONS);
        self.left.drain(..more);
    }

    pub fn find(&self, step: i32) -> (Option<Rc<Shot>>, Option<Rc<Picture>>) {
        let found = self.left.iter().find(|l| l.step == step);
        found.map_or((None, None), |l| (l.shot.clone(), l.icon.clone()))
    }

    fn shots(&self) -> usize {
        self.left.iter().filter(|l| l.shot.is_some()).count()
    }

    fn oldest(&self) -> Option<u64> {
        let shots = self.left.iter().filter(|l| l.shot.is_some());
        shots.map(|l| l.order).min()
    }

    fn drop_oldest(&mut self) {
        let oldest = self.oldest();
        for left in &mut self.left {
            if Some(left.order) == oldest {
                left.shot = None;
            }
        }
    }
}

/// Keep only some of the pictures of all tabs.
pub fn trim<'a>(all: impl Iterator<Item = &'a mut Past>) {
    let mut all: Vec<&mut Past> = all.collect();
    let count: usize = all.iter().map(|past| past.shots()).sum();
    for _ in MOST_OF_ALL..count {
        let oldest = all.iter_mut().filter(|past| past.oldest().is_some());
        if let Some(past) = oldest.min_by_key(|past| past.oldest()) {
            past.drop_oldest();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Goes {
    /// Fingers hold it.
    Held,
    /// It comes back, and nothing has happened.
    Nowhere,
    There,
}

/// What is to be done with a swipe now
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Next {
    Wait,
    /// It is over.
    End,
    /// The other page doesn't come.
    ComeBack,
}

pub struct Swipe {
    pub side: Side,
    style: Style,
    /// There is a page to go to.
    can: bool,
    /// How wide the page is
    width: f64,
    y: f64,
    moved: Point,
    track: Track,
    goes: Goes,
    /// Where the pages are, while the fingers are gone
    slide: Option<Slide>,
    /// Until it stands still
    settles: Instant,
    /// Until when to wait for something else
    until: Instant,
    /// The engine has another page now.
    is_there: bool,
    /// That page has drawn, but the old one could still be seen.
    pub has_frame: bool,
    /// The icon of the other page, if there is no picture
    pub icon: Option<Image>,
    has_shot: bool,
}

fn put(props: impl IntoIterator<Item = Prop>) -> Vec<Prop> {
    let props = props.into_iter();
    props
        .filter(|p| !matches!(p, Prop::Remove { .. }))
        .collect()
}

impl Swipe {
    /// `size` is how wide the page is, and where the fingers are.
    pub fn new(side: Side, style: Style, can: bool, size: (f64, f64)) -> Self {
        let now = Instant::now();
        Self {
            side,
            style,
            can,
            width: size.0.max(1.0),
            y: size.1,
            moved: Point::default(),
            track: Track::default(),
            goes: Goes::Held,
            slide: None,
            settles: now,
            until: now,
            is_there: false,
            has_frame: false,
            icon: None,
            has_shot: false,
        }
    }

    /// It goes on with what fingers did before that was clear.
    pub fn with(mut self, moved: Point, track: Track) -> Self {
        (self.moved, self.track) = (moved, track);
        self
    }

    pub fn is_held(&self) -> bool {
        self.goes == Goes::Held
    }

    /// Someone has let go, and the page will be another one.
    pub fn is_going(&self) -> bool {
        self.goes == Goes::There
    }

    pub fn add(&mut self, by: Point, now: Instant) {
        self.moved.x += by.x;
        self.moved.y += by.y;
        self.track.add(now, self.moved);
    }

    /// How far they have come, without what it took to see where they go
    fn far(&self) -> f64 {
        (self.moved.x * self.side.sign() - STARTS).max(0.0)
    }

    /// How far they have to go for the arrow
    fn reach(&self) -> f64 {
        (self.width * 0.2).clamp(72.0, 140.0)
    }

    fn speed(&self, now: Instant) -> f64 {
        self.track.speed(now).x * self.side.sign()
    }

    fn is_enough(&self, now: Instant) -> bool {
        let far = lands(self.far(), self.speed(now));
        self.can
            && match self.style {
                Style::Page => far > 0.0 && is_far(far, self.width),
                // What one sees is what happens.
                Style::Arrow => self.far() >= self.reach(),
            }
    }

    /// How much there is to see of the page that is above the other one, if the fingers have moved it by a part of its width.
    fn part(&self, moved: f64) -> f64 {
        match self.side {
            Side::Back => 1.0 - moved,
            Side::Forward => moved,
        }
    }

    /// The fingers are gone. Returns whether it goes to the other page.
    pub fn let_go(&mut self, now: Instant, is_meant: bool) -> bool {
        let goes = is_meant && self.is_enough(now);
        let sign = -self.side.sign();
        let speed = self.speed(now) * sign / self.width;
        self.slide_to(goes, self.far() / self.width, speed, now);
        goes
    }

    pub fn come_back(&mut self, now: Instant) {
        self.slide_to(false, 1.0, 0.0, now);
    }

    fn slide_to(&mut self, goes: bool, from: f64, speed: f64, now: Instant) {
        self.goes = if goes { Goes::There } else { Goes::Nowhere };
        let to = self.part(if goes { 1.0 } else { 0.0 });
        self.slide = Some(Slide::new(self.part(from.min(1.0)), to, speed, now));
        self.settles = now + Duration::from_millis(SETTLES);
        self.until = now + Duration::from_millis(WAITS);
    }

    /// The engine shows another page from now on. One in the same document may have drawn already.
    pub fn arrives(&mut self, is_document: bool, now: Instant) {
        if self.is_going() && !self.is_there {
            self.is_there = true;
            let most = if is_document { WAITS } else { SETTLES };
            self.until = now + Duration::from_millis(most);
        }
    }

    /// Whether a new frame isn't to be shown yet, as the page that it isn't of still moves away
    pub fn keeps(&self, now: Instant) -> bool {
        self.style == Style::Page && self.is_there && now < self.settles
    }

    /// The new page has drawn, and nothing moves any more.
    pub fn is_done(&self, now: Instant) -> bool {
        self.is_there && now >= self.settles
    }

    pub fn next(&mut self, now: Instant, is_loading: bool) -> Next {
        if self.is_held() || now < self.settles {
            return Next::Wait;
        }
        if self.goes == Goes::Nowhere || self.style == Style::Arrow || self.has_frame {
            return Next::End;
        }
        if now < self.until {
            return Next::Wait;
        }
        match (self.is_there, is_loading) {
            // It may look the same.
            (true, _) => Next::End,
            (_, true) => {
                self.until = now + Duration::from_millis(WAITS);
                Next::Wait
            }
            _ => Next::ComeBack,
        }
    }

    /// When to ask again
    pub fn wait(&self, now: Instant) -> Option<Duration> {
        let until = match self.settles > now {
            true => self.settles,
            false => self.until,
        };
        (!self.is_held()).then(|| until.saturating_duration_since(now))
    }

    // What it looks like

    /// The `class` and `transition` of the other page, the shade and the page itself
    fn look(&self, is_still: bool) -> [[Prop; 2]; 3] {
        let at = |over: &str, look: &str, transition: &Option<String>| {
            [val("class", format!("{over} {look}")), moves(transition)]
        };
        if !self.can {
            let (x, transition) = match self.is_held() {
                true => (rubber(self.far(), HELD) * self.side.sign(), None),
                false => (0.0, Some(format!("translate-x {}", FIRM.name()))),
            };
            let place = format!("translate-x-[{x:.1}]");
            return [
                at("hidden", "", &None),
                at("hidden", "", &None),
                at(PICTURE, &place, &transition),
            ];
        }
        let mut look = match &self.slide {
            Some(slide) => slide.look(is_still),
            None => Look::of(self.part((self.far() / self.width).min(1.0)), false),
        };
        // The pages follow the fingers in every language, as websites aren't turned around.
        let on_screen = |text: &mut String| *text = text.replace("translate-start", "translate-x");
        on_screen(&mut look.below);
        on_screen(&mut look.above);
        look.moves.iter_mut().flatten().for_each(on_screen);
        let [below, shade, above] = [&look.moves[0], &look.moves[2], &look.moves[1]];
        let paper = if self.has_shot {
            "bg-white"
        } else {
            "bg-surface"
        };
        let other = format!("{OVER} {PLACE} {paper}");
        let shade = at(&format!("{OVER} bg-black/15"), &look.shade, shade);
        match self.side {
            Side::Back => [
                at(&other, &look.below, below),
                shade,
                at(PICTURE, &look.above, above),
            ],
            Side::Forward => [
                at(&other, &look.above, above),
                shade,
                at(PICTURE, &look.below, below),
            ],
        }
    }

    /// The arrow, and the color of what is in it
    fn arrow(&self) -> ([Prop; 4], &'static str) {
        let all = INSET + ARROW_SIZE + 8.0;
        let part = (self.far() / self.reach()).min(1.0);
        let more = rubber((self.far() - self.reach()).max(0.0), HELD / 2.0);
        let (x, is_full, look, transition) = match self.goes {
            Goes::Held => {
                let color = "background-color 150ms ease-out, border-color 150ms ease-out";
                (part * all + more, part >= 1.0, "opacity-100", color)
            }
            Goes::Nowhere => (
                0.0,
                false,
                "opacity-100",
                "left 200ms ease-out, right 200ms ease-out",
            ),
            Goes::There => (all + more, true, "opacity-0", "opacity 250ms ease-out"),
        };
        let (color, inside) = match is_full {
            true => ("bg-accent border-accent", "text-on-accent"),
            false => ("bg-raised border-line", "text-fg"),
        };
        let side = match self.side {
            Side::Back => "left",
            Side::Forward => "right",
        };
        let props = [
            val("class", format!("{ARROW} {color} {look}")),
            val(side, format!("{:.1}", x - ARROW_SIZE - 8.0)),
            val(
                "top",
                format!("{:.1}", (self.y - ARROW_SIZE / 2.0).max(8.0)),
            ),
            val("transition", transition),
        ];
        (props, inside)
    }

    fn arrow_icon(&self, color: &str) -> [Prop; 3] {
        let name = match self.side {
            Side::Back => "sf:chevron.left fd:go-previous",
            Side::Forward => "sf:chevron.right fd:go-next",
        };
        [val("name", name), val("size", "20"), val("class", color)]
    }

    /// Put what one sees of it into the view of the page `t`, with the other page if there is a picture of it.
    pub fn begin(&mut self, t: u64, shot: Option<&Shot>, page: &mut Page) {
        if !self.can {
            return self.draw(t, false, page);
        }
        let place = format!("page-{t}");
        if self.style == Style::Arrow {
            let (props, color) = self.arrow();
            return page.patch_with("view", &place, |page| {
                page.put_with("view", &format!("swipe-arrow-{t}"), &props, |page| {
                    let icon = self.arrow_icon(color);
                    page.put("icon", &format!("swipe-arrow-icon-{t}"), &icon);
                });
            });
        }
        let pixels = format!("swipe-pixels-{t}");
        let shown = shot.and_then(|shot| Some((shot.space, shot.props()?)));
        if let Some((_, props)) = &shown {
            page.put("buffer", &pixels, props);
        }
        self.has_shot = shown.is_some();
        let [other, shade, picture] = self.look(false);
        let of_page = format!("picture-{t}");
        page.patch_with("view", &place, |page| {
            if self.side == Side::Forward {
                page.patch("view", &of_page, &picture);
            }
            let others = |page: &mut Page| match &shown {
                Some(((width, height), _)) => {
                    let props = [
                        val("class", "absolute left-0 top-0"),
                        val("width", format!("{width:.2}")),
                        val("height", format!("{height:.2}")),
                        val("background-image", format!("$buf({pixels})")),
                    ];
                    page.put("view", &format!("swipe-picture-{t}"), &props);
                }
                None => match &self.icon {
                    Some(icon) => {
                        let props = [val("class", "w-12 h-12"), icon.prop("background-image")];
                        page.put("view", &format!("swipe-icon-{t}"), &props);
                    }
                    None => {
                        let props = [
                            val("name", "sf:globe fd:applications-internet"),
                            val("size", "64"),
                            val("class", "opacity-50"),
                        ];
                        page.put("icon", &format!("swipe-globe-{t}"), &props);
                    }
                },
            };
            match self.side {
                Side::Back => {
                    page.put_with("view", &format!("swipe-other-{t}"), &put(other), others);
                    page.put("view", &format!("swipe-shade-{t}"), &put(shade));
                    page.patch("view", &of_page, &picture);
                }
                Side::Forward => {
                    page.put("view", &format!("swipe-shade-{t}"), &put(shade));
                    page.put_with("view", &format!("swipe-other-{t}"), &put(other), others);
                }
            }
        });
    }

    /// Everything where it is now
    pub fn draw(&self, t: u64, is_still: bool, page: &mut Page) {
        if self.style == Style::Arrow {
            if self.can {
                let (props, color) = self.arrow();
                page.patch("view", &format!("swipe-arrow-{t}"), &props);
                let icon = self.arrow_icon(color);
                page.patch("icon", &format!("swipe-arrow-icon-{t}"), &icon);
            }
            return;
        }
        let [other, shade, picture] = self.look(is_still);
        if self.can {
            page.patch("view", &format!("swipe-other-{t}"), &other);
            page.patch("view", &format!("swipe-shade-{t}"), &shade);
        }
        page.patch("view", &format!("picture-{t}"), &picture);
    }

    /// Only the page is there again.
    pub fn end(&self, t: u64, page: &mut Page) {
        if self.style == Style::Page {
            let props = [val("class", PICTURE), Prop::remove("transition")];
            page.patch("view", &format!("picture-{t}"), &props);
        }
        if !self.can {
            return;
        }
        if self.style == Style::Arrow {
            return page.remove("view", &format!("swipe-arrow-{t}"));
        }
        page.remove("view", &format!("swipe-other-{t}"));
        page.remove("view", &format!("swipe-shade-{t}"));
        self.forget_buffer(t, page);
    }

    /// The rest goes with the page.
    pub fn forget_buffer(&self, t: u64, page: &mut Page) {
        if self.has_shot {
            page.remove("buffer", &format!("swipe-pixels-{t}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    /// Fingers that have moved by `x` in steps of 10 ms on a page that is 1000 wide, and rest then for 100 ms
    fn swipe(side: Side, style: Style, steps: &[f64]) -> (Swipe, Instant) {
        let start = Instant::now();
        let mut swipe = Swipe::new(side, style, true, (1000.0, 300.0));
        for (i, step) in steps.iter().enumerate() {
            let now = start + Duration::from_millis(i as u64 * 10);
            swipe.add(point(*step, 0.0), now);
        }
        let end = start + Duration::from_millis(steps.len() as u64 * 10 + 100);
        (swipe, end)
    }

    fn class(props: &[Prop]) -> &str {
        get(props, "class").unwrap()
    }

    #[test]
    fn where_fingers_go() {
        let mut begun = Begun::new(&[val("delta-x", "1"), val("y", "40"), val("phase", "move")]);
        let now = Instant::now();
        begun.add(point(-1.0, 1.0), now);
        assert_eq!(begun.is_sideways(), None);
        begun.add(point(-3.0, 0.0), now);
        assert_eq!(begun.is_sideways(), Some(true));
        assert_eq!((begun.side(), begun.y()), (Side::Forward, 40.0));
        // All of it is one step.
        let step = begun.step();
        assert_eq!(number(&step, "delta-x"), Some(-4.0));
        assert_eq!(get(&step, "phase"), Some("move"));
        assert_eq!(step.len(), 4);
        begun.add(point(0.0, 30.0), now);
        assert_eq!(begun.is_sideways(), Some(false));

        assert!(Side::Back.is_way(point(20.0, 5.0)));
        assert!(!Side::Back.is_way(point(-20.0, 5.0)) && !Side::Back.is_way(point(20.0, 30.0)));
        assert!(Side::Forward.is_way(point(-20.0, 5.0)));
    }

    #[test]
    fn far_enough() {
        for (side, sign) in [(Side::Back, 1.0), (Side::Forward, -1.0)] {
            for style in [Style::Page, Style::Arrow] {
                let (mut far, now) = swipe(side, style, &[130.0 * sign, 130.0 * sign]);
                assert!(far.let_go(now, true) && far.is_going());
                let (mut near, now) = swipe(side, style, &[40.0 * sign, 40.0 * sign]);
                assert!(!near.let_go(now, true));
                // To the other side
                let (mut other, now) = swipe(side, style, &[-130.0 * sign, -130.0 * sign]);
                assert!(!other.let_go(now, true));
                let (mut cancelled, now) = swipe(side, style, &[260.0 * sign]);
                assert!(!cancelled.let_go(now, false));
            }
        }
        // There is nothing.
        let (mut none, now) = swipe(Side::Back, Style::Page, &[600.0]);
        none.can = false;
        let [.., picture] = none.look(false);
        assert!(class(&picture).contains("translate-x-[4"), "{picture:?}");
        assert!(!none.let_go(now, true));
        let [.., picture] = none.look(false);
        assert!(class(&picture).contains("translate-x-[0.0]"), "{picture:?}");
    }

    #[test]
    fn which_page_is_above() {
        let (mut back, now) = swipe(Side::Back, Style::Page, &[258.0, 250.0]);
        let [other, shade, picture] = back.look(false);
        assert!(class(&picture).contains("translate-x-[50.00%]"));
        assert!(class(&other).contains("translate-x-[-16.50%]"));
        assert!(class(&shade).contains("opacity-50"));
        back.let_go(now, true);
        let [_, _, picture] = back.look(false);
        assert!(class(&picture).contains("translate-x-[100.00%]"));
        assert!(
            get(&picture, "transition")
                .unwrap()
                .contains("physics-spring")
        );

        let (mut forward, now) = swipe(Side::Forward, Style::Page, &[-258.0, -250.0]);
        let [other, _, picture] = forward.look(false);
        assert!(class(&other).contains("translate-x-[50.00%]"));
        assert!(class(&picture).contains("translate-x-[-16.50%]"));
        forward.let_go(now, true);
        let [other, ..] = forward.look(false);
        assert!(class(&other).contains("translate-x-[0.00%]"));
        // Without motion, it only fades.
        let [other, _, picture] = forward.look(true);
        assert!(class(&other).contains("translate-x-[0.00%] opacity-100"));
        assert!(class(&picture).contains("translate-x-[0.00%]"));
    }

    #[test]
    fn the_arrow_fills() {
        let (near, _) = swipe(Side::Back, Style::Arrow, &[60.0]);
        let (props, color) = near.arrow();
        assert!(class(&props).contains("bg-raised") && color == "text-fg");
        let (far, _) = swipe(Side::Back, Style::Arrow, &[150.0]);
        let (props, color) = far.arrow();
        assert!(class(&props).contains("bg-accent") && color == "text-on-accent");
        assert!(number(&props, "left").unwrap() >= INSET);
        let (far, _) = swipe(Side::Forward, Style::Arrow, &[-150.0]);
        assert!(get(&far.arrow().0, "right").is_some());
    }

    #[test]
    fn the_picture_stays_until_the_page_has_drawn() {
        let after = |now: Instant, ms| now + Duration::from_millis(ms);
        let (mut swipe, now) = swipe(Side::Back, Style::Page, &[400.0]);
        assert_eq!(swipe.next(now, false), Next::Wait);
        assert_eq!(swipe.wait(now), None);
        assert!(swipe.let_go(now, true));
        // The page comes while the old one still moves.
        assert!(!swipe.keeps(after(now, 50)));
        swipe.arrives(true, after(now, 100));
        assert!(swipe.keeps(after(now, 110)));
        swipe.has_frame = true;
        assert_eq!(swipe.next(after(now, 110), true), Next::Wait);
        assert!(!swipe.keeps(after(now, SETTLES)));
        assert_eq!(swipe.next(after(now, SETTLES), true), Next::End);

        // It takes longer, or doesn't come.
        swipe.has_frame = false;
        swipe.is_there = false;
        swipe.let_go(now, true);
        assert_eq!(swipe.next(after(now, SETTLES), true), Next::Wait);
        assert_eq!(swipe.next(after(now, WAITS), true), Next::Wait);
        assert_eq!(swipe.next(after(now, WAITS * 2), false), Next::ComeBack);
        swipe.come_back(after(now, WAITS * 2));
        assert!(!swipe.is_going());
        assert_eq!(
            swipe.next(after(now, WAITS * 2 + SETTLES), false),
            Next::End
        );
    }

    #[test]
    fn only_some_pages_are_kept() {
        let icon = || {
            Some(Rc::new(Picture {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            }))
        };
        let mut past = Past::default();
        assert!(past.is_new());
        for step in 0..6 {
            past.is_at(Some(step));
            past.leave(Shot::empty(), icon(), step as u64);
            assert!(past.is_new());
        }
        assert_eq!(past.shots(), MOST);
        assert!(past.find(1).0.is_none() && past.find(1).1.is_some());
        assert!(past.find(5).0.is_some());
        // It isn't known what this one was, so what comes after it may be another one.
        past.is_at(Some(2));
        past.leave(Shot::empty(), None, 7);
        past.leave(Shot::empty(), None, 8);
        assert!(past.find(5).0.is_none() && past.find(2).0.is_some());

        let mut others: Vec<Past> = (0..4).map(|_| Past::default()).collect();
        for (i, past) in others.iter_mut().enumerate() {
            for step in 0..3 {
                past.is_at(Some(step));
                past.leave(Shot::empty(), None, (i * 3 + step as usize) as u64);
            }
        }
        trim(others.iter_mut());
        assert_eq!(others[0].shots(), 1);
        assert_eq!(others[3].shots(), 3);
    }
}
