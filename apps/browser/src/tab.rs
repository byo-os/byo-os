//! A tab: a page of the engine, or one of ours that has none.

use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::time::Instant;

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::out::Image;
use byo_kit::page::Page;
use byo_kit::tr;
use byo_web_app::fetch::Found;

use crate::address;
use crate::asks::Ask;
use crate::fingers::Fingers;
use crate::frames::Frames;
use crate::over::{self, Over};
use crate::platform::Pixels;
use crate::swipe::{Feel, Past, Swipe};
use crate::wire::Value;

/// The address of the page with all of the history, which we draw
pub const HISTORY: &str = "byo:history";

/// Someone has chosen a password, and first gets the name of it typed.
pub struct Filling {
    pub entry: String,
    /// The page that it is for
    pub page: String,
    pub since: Instant,
}

/// Someone wants to have the website as an app.
pub struct Installing {
    /// Which question to the website this is
    pub number: u64,
    /// What it will be called
    pub name: String,
    /// What the website says about itself, once that is known
    pub found: Option<Result<Found, String>>,
    pub icon: Option<Image>,
    /// There is such an app already.
    pub is_there: bool,
    /// The page that wants this, and hears what someone chose
    pub port: Option<u64>,
    /// When there was something to choose
    pub since: Option<Instant>,
}

#[derive(Default)]
pub struct Tab {
    pub window: u64,
    /// It is a small one before all others, and isn't closed by accident.
    pub is_pinned: bool,
    /// How large its page is, and how many pixels of the screen are one of ours, if that is known
    /// better than for the whole window
    pub space: Option<((f64, f64), f64)>,
    /// What the engine calls it. There is none until there is an address.
    pub view: Option<u64>,
    pub url: String,
    pub title: String,
    pub is_loading: bool,
    pub can_back: bool,
    pub can_forward: bool,
    pub zoom: f64,
    /// Who wants to know what is on the page, and where one thing in it is
    pub readers: Vec<(u64, Option<i64>)>,
    pub is_muted: bool,
    pub is_loud: bool,
    /// Where text would go: `InputMethodState`
    pub ime: Option<Value>,
    pub icon: Option<Image>,
    /// The same, for when the page is left
    pub icon_picture: Option<Rc<Picture>>,
    pub frames: Frames,
    pub past: Past,
    /// What the fingers are for that scroll in it
    pub feel: Feel,
    /// Someone goes back or forward with fingers.
    pub swipe: Option<Swipe>,
    /// There is something to see.
    pub has_picture: bool,
    /// The size of the last frame, and how many of its pixels are one of ours
    pub shown: Option<((i32, i32), f64)>,
    pub asks: VecDeque<Ask>,
    /// What was typed into the fields of the first one
    pub typed: HashMap<usize, String>,
    /// Where a link goes that the pointer is over
    pub hint: String,
    /// What the context menu is about
    pub about: Option<Value>,
    /// The menu of a `select` that is open, by the number of the request
    pub picking: Option<u64>,
    pub cursor: Option<Rc<Pixels>>,
    pub background: Option<u32>,
    pub filling: Option<Filling>,
    pub installing: Option<Installing>,
    /// How many matches there are, and which one it is at
    pub matches: Option<(u64, u64)>,
    pub is_audible: bool,
    /// When the last press was, where, and how many there were in a row
    pub press: Option<(Instant, (f64, f64), i32)>,
    /// Where someone last pressed, or let go
    pub pointer: Option<(f64, f64)>,
    pub fingers: Fingers,
    /// What is drawn on top of the page
    pub over: Over,
    /// When someone last did something in the page that it may react to
    pub touched: Option<Instant>,
}

impl Tab {
    pub fn new(window: u64) -> Self {
        Self {
            window,
            zoom: 1.0,
            readers: Vec::new(),
            ..Self::default()
        }
    }

    pub fn is_history(&self) -> bool {
        self.url == HISTORY
    }

    /// It is one of ours, or nothing yet.
    pub fn is_ours(&self) -> bool {
        self.view.is_none()
    }

    pub fn name(&self) -> String {
        match (self.is_history(), self.title.trim()) {
            (true, _) => tr!("History").into(),
            (_, "") if address::is_blank(&self.url) => tr!("New Tab").into(),
            (_, "") => address::show(&self.url),
            (_, title) => title.to_owned(),
        }
    }

    /// The icon if the page has none
    pub fn symbol(&self) -> &'static str {
        match self.is_history() {
            true => "sf:clock fd:document-open-recent",
            false => "sf:globe fd:applications-internet",
        }
    }

    /// What `Hub::ViewState` says
    pub fn learn(&mut self, state: &Value) {
        self.url = state.get("displayed_url").text();
        self.title = state.get("title").text();
        self.is_loading = state.get("is_loading").flag();
        self.can_back = state.get("can_navigate_back").flag();
        self.can_forward = state.get("can_navigate_forward").flag();
        self.zoom = state.get("zoom_level").number();
        self.is_muted = state.get("page_mute_state").is("Muted");
        self.is_audible = state.get("plays_audio_indicator_visible").flag();
        self.is_loud = self.is_audible && !self.is_muted;
        self.ime = Some(state.get("input_method_state").clone());
    }

    /// What the field that has the focus is for, if it isn't ordinary text
    pub fn purpose(&self) -> &'static str {
        self.ime.as_ref().map_or("", crate::cards::purpose)
    }

    pub fn takes_text(&self) -> bool {
        self.ime
            .as_ref()
            .is_some_and(|ime| ime.get("is_enabled").flag())
    }

    /// A password is typed there.
    pub fn is_secret(&self) -> bool {
        self.takes_text()
            && self
                .ime
                .as_ref()
                .is_some_and(|ime| ime.get("is_sensitive").flag())
    }

    /// How much larger the page is than usual
    pub fn times(&self) -> f64 {
        if self.zoom > 0.1 { self.zoom } else { 1.0 }
    }

    /// Have what is on top of the page be as it should be now.
    pub fn draw_over(&mut self, t: u64, page: &mut Page) {
        let picture = self.has_picture.then(|| over::Picture {
            image: format!("$buf(pixels-{t})"),
            size: self.frames.size,
            ratio: self.frames.ratio,
        });
        self.over.draw(t, picture.as_ref(), page);
    }

    /// How many presses there were in the same place
    pub fn count(&mut self, props: &[Prop], now: Instant) -> i32 {
        let side = |name| byo_kit::props::number(props, name).unwrap_or(0.0);
        let at = (side("x"), side("y"));
        let is_again = |(then, old, _): &(Instant, (f64, f64), i32)| {
            now.duration_since(*then).as_millis() < 400
                && (old.0 - at.0).abs() < 5.0
                && (old.1 - at.1).abs() < 5.0
        };
        let count = self
            .press
            .filter(is_again)
            .map_or(1, |(.., count)| count + 1);
        self.press = Some((now, at, count));
        count
    }
}
