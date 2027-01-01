//! `color-picker`, `color-dialog` and `color-well`.

use std::any::Any;

use byo::Prop;
use byo_kit::dialog::{self, Actions};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::chooser::{Chooser, WIDTH};
use crate::color::Color;
use crate::cx::{Answer, Cx, Frame, Item, Owner, Step, Told};
use crate::link::Link;
use crate::panel::{AROUND, column};
use crate::platform;
use crate::tone::Tone;

/// In front of windows and panels, but behind menus
const ORDER: &str = "880000";

/// How close to the edges of the screen it may be, and to the well
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

/// `color-picker`: all of it as a view in an app, or some of it
pub struct Picker {
    link: Link,
    chooser: Chooser,
    class: String,
    frame: Frame,
}

impl Picker {
    pub fn new(number: u64, object: &str, cx: &Cx) -> Self {
        let mut chooser = Chooser::new(number);
        chooser.begin(cx);
        Self {
            link: Link::new(number, object),
            chooser,
            class: String::new(),
            frame: Frame::new("view", format!("p{number}-root")),
        }
    }

    fn draw(&mut self, cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        let faint = if self.chooser.is_disabled {
            "opacity-50"
        } else {
            ""
        };
        let class = format!(
            "w-[{WIDTH}px] flex-col items-center gap-2 {faint} {}",
            self.class
        );
        let tabs = self.chooser.tabs();
        let parts = tabs.into_iter().chain(self.chooser.body(cx)).collect();
        (vec![val("class", class)], parts)
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (root, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(root, parts, page));
        self.chooser.sent(cx);
    }
}

impl Item for Picker {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.chooser.has_alpha = has(props, "alpha");
        self.chooser.is_disabled = has(props, "disabled");
        self.chooser.choose_pages(get(props, "pages"), cx);
        self.chooser.choose_parts(get(props, "parts"));
        if let Some(tone) = self.link.props(props, &self.chooser.tone, cx) {
            self.chooser.start_with(tone);
        }
        self.class = get(props, "class").unwrap_or_default().to_owned();
        let (root, parts) = self.draw(cx);
        self.frame.whole(root, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.chooser.sent(cx);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let (answer, told) = self.chooser.event(kind, part, props, cx);
        if answer != Answer::No {
            self.redraw(cx);
        }
        self.link.tell(told, self.chooser.tone, cx);
        answer
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        let told = self.chooser.answered(tag, props, cx);
        self.redraw(cx);
        self.link.tell(told, self.chooser.tone, cx);
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        self.chooser.done(done, cx);
        self.redraw(cx);
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if let Some(tone) = self.link.follow(step, cx) {
            self.chooser.set(tone);
            self.redraw(cx);
        }
    }

    fn group(&self) -> Option<&str> {
        Some(&self.link.group)
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        self.chooser.end(cx);
    }
}

/// `color-dialog`: it has the panel of its app, until something else gets that.
pub struct Dialog {
    link: Link,
    tone: Tone,
    was_there: bool,
}

impl Dialog {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            link: Link::new(number, object),
            tone: Color::BLACK.into(),
            was_there: false,
        }
    }
}

impl Item for Dialog {
    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        if let Some(tone) = self.link.props(props, &self.tone, cx) {
            self.tone = tone;
        }
        let number = self.link.number;
        // If something else has got the panel since then, it keeps that.
        if !self.was_there || cx.owns(number) {
            self.was_there = true;
            cx.groups
                .entry(self.link.group.clone())
                .or_insert(self.tone);
            let object = &self.link.object;
            let window = get(props, "parent").map(|p| crate::whole(p, object));
            let window = window.or_else(|| cx.windows.of(object).map(str::to_owned));
            cx.own(Owner {
                number,
                object: object.clone(),
                group: self.link.group.clone(),
                title: get(props, "title").unwrap_or(tr!("Colors")).to_owned(),
                has_alpha: has(props, "alpha"),
                window,
                is_dialog: true,
            });
        }
        // The window isn't in the app, so there is nothing here.
        Vec::new()
    }

    fn event(&mut self, _: &str, _: &str, _: &[Prop], _: &mut Cx) -> Answer {
        Answer::No
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if let Some(tone) = self.link.follow(step, cx) {
            self.tone = tone;
        }
    }

    fn group(&self) -> Option<&str> {
        Some(&self.link.group)
    }

    fn end(&mut self, cx: &mut Cx) {
        cx.disown(self.link.number);
    }
}

/// `color-dialog` with `modal`: a sheet of a window, which waits until someone has chosen
pub struct Modal {
    link: Link,
    chooser: Chooser,
    title: String,
    height: Option<f64>,
    /// The platform shows its own.
    is_native: bool,
    frame: Frame,
}

impl Modal {
    pub fn new(number: u64, object: &str, cx: &Cx) -> Self {
        let mut chooser = Chooser::new(number);
        chooser.begin(cx);
        Self {
            link: Link::new(number, object),
            chooser,
            title: String::new(),
            height: None,
            is_native: false,
            frame: Frame::new("app-window", format!("p{number}-window")),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.link.number)
    }

    fn draw(&mut self, cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        if self.is_native {
            let (color, has_alpha) = (self.chooser.tone.color, self.chooser.has_alpha);
            let parent = self.chooser.parent.as_deref();
            let props = platform::props(&self.title, color, has_alpha, parent);
            return (props, Vec::new());
        }
        // The tabs and the buttons, with their gaps
        let usual = self.chooser.height() + 40.0 + 32.0 + 2.0 * AROUND;
        let mut props = vec![
            val("title", &*self.title),
            val("width", (WIDTH + 2.0 * AROUND).to_string()),
            val("height", self.height.unwrap_or(usual).to_string()),
            flag("fixed"),
        ];
        let is_sheet = self.chooser.parent.is_some();
        if let Some(parent) = &self.chooser.parent {
            props.extend([val("parent", &**parent), flag("modal"), flag("sheet")]);
        }
        let tabs = self.chooser.tabs();
        let parts: Vec<Part> = tabs.into_iter().chain(self.chooser.body(cx)).collect();
        let actions = Actions::new()
            .cancel(&self.id("cancel"), tr!("Cancel"))
            .confirm(&self.id("choose"), tr!("Choose"));
        // Another window says its title itself, also on a phone.
        let title = if is_sheet { &*self.title } else { "" };
        let dialog = dialog::Dialog::new(&self.id("dialog"), title, actions)
            .fills()
            .title_in_bar()
            .part(parts);
        let body = Part::new("view", self.id("body"), |id, page| {
            let corners = match is_sheet {
                true => "rounded-concentric",
                false => "rounded-b-concentric",
            };
            let class = format!(
                "w-full h-full flex-col skin-window-content dir-auto overflow-clip {corners}"
            );
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                column(page, &self.id("column"), "items-center pt-3", vec![dialog]);
            });
        });
        (props, vec![body])
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.chooser.sent(cx);
    }

    fn select(&self, cx: &mut Cx) {
        let value = [val("value", self.chooser.tone.color.hex())];
        cx.emit("select", &self.link.object, &value);
    }
}

impl Item for Modal {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.chooser.has_alpha = has(props, "alpha");
        if let Some(tone) = self.link.props(props, &self.chooser.tone, cx) {
            self.chooser.start_with(tone);
        }
        self.chooser.parent = get(props, "parent").map(|p| crate::whole(p, &self.link.object));
        get(props, "title")
            .unwrap_or(tr!("Colors"))
            .clone_into(&mut self.title);
        let can_wait = !cx.native.has("no-modal");
        let is_native = can_wait && platform::has(&cx.native, self.chooser.has_alpha);
        if is_native != self.is_native {
            self.is_native = is_native;
            let id = self.id("window");
            self.frame = match is_native {
                true => platform::frame(id),
                false => Frame::new("app-window", id),
            };
        }
        let (props, parts) = self.draw(cx);
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.chooser.sent(cx);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        match (part, kind) {
            ("window", "close") | ("cancel", "press") => cx.emit("close", &self.link.object, &[]),
            ("body", "keydown") if key == "Escape" => cx.emit("close", &self.link.object, &[]),
            ("body", "keydown") if key == "Enter" => self.select(cx),
            ("choose", "press") => self.select(cx),
            // That of the platform. Until then, nothing is chosen.
            ("window", "select") => {
                if let Some(color) = get(props, "value").and_then(Color::parse) {
                    self.chooser.set(self.chooser.tone.with(color));
                    self.select(cx);
                }
            }
            ("window", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("body"), seat));
            }
            ("column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if height.is_some() && height != self.height {
                    self.height = height;
                    self.redraw(cx);
                }
            }
            ("window" | "body", _) => return Answer::No,
            _ => {
                let (answer, told) = self.chooser.event(kind, part, props, cx);
                if answer != Answer::No {
                    self.redraw(cx);
                }
                self.link.tell(told, self.chooser.tone, cx);
                return answer;
            }
        }
        Answer::Yes
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        let told = self.chooser.answered(tag, props, cx);
        self.redraw(cx);
        self.link.tell(told, self.chooser.tone, cx);
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        self.chooser.done(done, cx);
        self.redraw(cx);
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if let Some(tone) = self.link.follow(step, cx) {
            self.chooser.set(tone);
            self.redraw(cx);
        }
    }

    fn group(&self) -> Option<&str> {
        Some(&self.link.group)
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        self.chooser.end(cx);
    }
}

/// `color-well`: a small one that shows a color. The panel of the app is about it once someone has clicked on it, or it
/// opens the same below it, with `popover`.
pub struct Well {
    link: Link,
    tone: Tone,
    /// It has the panel.
    is_active: bool,
    props: Vec<Prop>,
    frame: Frame,
    open: Option<Open>,
}

struct Open {
    chooser: Chooser,
    frame: Frame,
    /// How high it really is
    height: Option<f64>,
    /// Where the well is, once that is known
    well: [f64; 4],
    seat: String,
    /// The left and top of the panel, once it is known where the well is
    at: Option<(f64, f64)>,
}

/// Below what it belongs to, or above that if there is more space. Always all of it is on the screen.
pub fn place([x, y, w, h]: [f64; 4], size: (f64, f64), screen: (f64, f64)) -> (f64, f64) {
    let inside = |at: f64, size: f64, all: f64| at.min(all - EDGE - size).max(EDGE);
    let below = y + h + GAP;
    let is_above = screen.1 - EDGE - below < size.1 && y - EDGE > screen.1 - below;
    let top = if is_above { y - GAP - size.1 } else { below };
    (
        inside(x + w / 2.0 - size.0 / 2.0, size.0, screen.0),
        inside(top, size.1, screen.1),
    )
}

/// How a well looks next to fields and ordinary buttons
fn field(size: &str, is_disabled: bool, is_active: bool) -> String {
    let state = match (is_disabled, is_active) {
        (true, _) => "skin-well-disabled",
        (_, true) => "skin-well-active",
        _ => "",
    };
    let shape = match size {
        "sm" => "w-9 h-control-sm",
        "lg" => "w-13 h-control-lg",
        "xl" => "w-16 h-control-xl",
        _ => "w-11 h-control",
    };
    format!("{shape} p-[3px] skin-well {state}")
}

/// How it looks next to buttons that are bubbles, which are as large. The bubble is a ring around the color.
fn bubble(size: &str, is_disabled: bool, is_active: bool, is_solid: bool) -> String {
    let state = match (is_disabled, is_active) {
        (false, false) if is_solid => "skin-bubble-solid",
        (true, _) => "skin-bubble-disabled skin-control-disabled",
        (_, true) => "skin-well-bubble-active",
        _ => "",
    };
    let shape = match size {
        "sm" => "w-7 h-7 p-[5px]",
        "lg" => "w-10 h-10 p-[7px]",
        "xl" => "w-12 h-12 p-2",
        _ => "w-tool h-tool p-1.5",
    };
    format!("{shape} skin-bubble {state}")
}

impl Well {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            link: Link::new(number, object),
            tone: Color::BLACK.into(),
            is_active: false,
            props: Vec::new(),
            frame: Frame::new("view", format!("p{number}-well")),
            open: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.link.number)
    }

    fn draw(&self) -> (Vec<Prop>, Vec<Part>) {
        let is_disabled = has(&self.props, "disabled");
        let is_active = self.open.is_some() || self.is_active;
        let size = get(&self.props, "size").unwrap_or_default();
        let (shape, inside) = match get(&self.props, "variant") {
            Some("bubble") => {
                let is_solid = has(&self.props, "solid");
                (
                    bubble(size, is_disabled, is_active, is_solid),
                    "rounded-full",
                )
            }
            _ => (field(size, is_disabled, is_active), "rounded-concentric-sm"),
        };
        let class = format!(
            "relative shrink-0 {shape} {}",
            get(&self.props, "class").unwrap_or_default()
        );
        let mut props = vec![
            val("class", class),
            val(
                "label",
                get(&self.props, "label").unwrap_or(tr!("Choose Color")),
            ),
        ];
        if !is_disabled {
            props.extend([
                val("events", "click,keydown"),
                val("cursor", "pointer"),
                val("focusable", "controls"),
            ]);
        }
        let color = self.tone.color.hex();
        let inside = Part::new("view", self.id("well-color"), |id, page| {
            let props = [
                val(
                    "class",
                    format!("w-full h-full {inside} border border-line-faint"),
                ),
                val("background-color", &*color),
            ];
            page.put("view", id, &props);
        });
        (props, vec![inside])
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw();
        cx.page(|page| self.frame.update(props, parts, page));
        self.redraw_open(cx);
    }

    fn redraw_open(&mut self, cx: &mut Cx) {
        let (panel, show) = (self.id("panel"), self.id("show"));
        let Some(open) = &mut self.open else {
            return;
        };
        if open.at.is_none() {
            return;
        }
        // The tabs and the button, with their gaps, and the line around it
        let usual = open.chooser.height() + 40.0 + 28.0 + 2.0 * AROUND;
        let size = (
            WIDTH + 2.0 * AROUND + 2.0,
            open.height.unwrap_or(usual) + 2.0,
        );
        let (x, y) = place(open.well, size, cx.screen);
        open.at = Some((x, y));
        let tabs = open.chooser.tabs();
        let mut parts: Vec<Part> = tabs.into_iter().chain(open.chooser.body(cx)).collect();
        parts.push(Part::new("button", show, |id, page| {
            let props = [
                val("label", tr!("Show Colors…")),
                val("size", "sm"),
                val("variant", "ghost"),
            ];
            page.put("button", id, &props);
        }));
        let content = Part::new("view", panel, |id, page| {
            let class = format!(
                "absolute desktop:left-[{x:.0}px] desktop:top-[{y:.0}px] phone:left-0 phone:bottom-0 phone:w-full \
                 phone:items-center phone:pb-safe flex-col pointer-events-auto skin-popover phone:rounded-b-none"
            );
            // What is below it shouldn't get that.
            let props = [val("class", class), val("events", "pointerdown")];
            page.put_with("view", id, &props, |page| {
                let class = format!("w-[{}px] items-center pt-3", WIDTH + 2.0 * AROUND);
                column(page, &format!("{id}-column"), &class, parts);
            });
        });
        let mut root = vec![
            val("order", ORDER),
            val(
                "class",
                "absolute left-0 top-0 w-full h-full pointer-events-auto",
            ),
            val("events", "keydown,pointerdown"),
            flag("focusable"),
            flag("focus-over"),
        ];
        // Someone has to see the screen, or a dialog.
        flag_if(&mut root, "hidden", open.chooser.is_away);
        cx.page(|page| open.frame.update(root, vec![content], page));
        open.chooser.sent(cx);
    }

    /// Someone has clicked on it. The panel is for this one then, or goes away if it already was.
    fn press(&mut self, seat: &str, cx: &mut Cx) {
        if self.open.is_some() {
            self.close(cx);
        } else if cx.owns(self.link.number) {
            cx.disown(self.link.number);
        } else if has(&self.props, "popover")
            && !platform::has(&cx.native, has(&self.props, "alpha"))
        {
            self.open(seat, cx);
        } else {
            self.own(cx);
        }
    }

    fn own(&self, cx: &mut Cx) {
        let object = &self.link.object;
        cx.own(Owner {
            number: self.link.number,
            object: object.clone(),
            group: self.link.group.clone(),
            title: get(&self.props, "label")
                .unwrap_or(tr!("Colors"))
                .to_owned(),
            has_alpha: has(&self.props, "alpha"),
            window: cx.windows.of(object).map(str::to_owned),
            is_dialog: false,
        });
    }

    fn open(&mut self, seat: &str, cx: &mut Cx) {
        let number = self.link.number;
        let mut chooser = Chooser::new(number);
        chooser.begin(cx);
        chooser.has_alpha = has(&self.props, "alpha");
        chooser.start_with(self.tone);
        self.open = Some(Open {
            chooser,
            frame: Frame::new("view", self.id("over")),
            height: None,
            well: [0.0; 4],
            seat: seat.to_owned(),
            at: None,
        });
        let target = self.id("well");
        cx.ask("measure", &target, &[], (number, "well"));
        self.redraw(cx);
    }

    fn close(&mut self, cx: &mut Cx) {
        if let Some(mut open) = self.open.take() {
            open.chooser.end(cx);
            if open.at.is_some() {
                cx.page(|page| page.remove("view", &self.id("over")));
            }
            self.redraw(cx);
        }
    }

    fn told(&mut self, told: Told, cx: &mut Cx) {
        if told != Told::Nothing
            && let Some(open) = &self.open
        {
            self.tone = open.chooser.tone;
        }
        self.redraw(cx);
        self.link.tell(told, self.tone, cx);
    }
}

impl Item for Well {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw_open(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.props = props.to_vec();
        if let Some(tone) = self.link.props(props, &self.tone, cx) {
            self.tone = tone;
            if let Some(open) = &mut self.open {
                open.chooser.set(tone);
            }
        }
        cx.groups
            .entry(self.link.group.clone())
            .or_insert(self.tone);
        if cx.owns(self.link.number) && !has(props, "disabled") {
            // It may have another label now.
            self.own(cx);
        }
        if has(props, "disabled") {
            cx.disown(self.link.number);
            self.close(cx);
        }
        let (props, parts) = self.draw();
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.redraw_open(cx);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        let seat = get(props, "seat").unwrap_or_default();
        match (part, kind) {
            ("well", "click") => self.press(seat, cx),
            ("well", "keydown") if matches!(key, "Enter" | " ") => self.press(seat, cx),
            ("over", "keydown") if key == "Escape" => self.close(cx),
            ("over", "pointerdown") => self.close(cx),
            ("panel", "pointerdown") => {}
            ("panel-column", "resize") => {
                let height = number(props, "height").map(f64::ceil);
                if let Some(open) = self.open.as_mut().filter(|o| o.height != height) {
                    open.height = height;
                    self.redraw_open(cx);
                }
            }
            ("show", "press") => {
                self.close(cx);
                self.own(cx);
            }
            ("well" | "over", _) => return Answer::No,
            _ => {
                let Some(open) = &mut self.open else {
                    return Answer::No;
                };
                let (answer, told) = open.chooser.event(kind, part, props, cx);
                if answer != Answer::No {
                    self.told(told, cx);
                }
                return answer;
            }
        }
        Answer::Yes
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        let over = self.id("over");
        let Some(open) = &mut self.open else {
            return;
        };
        if tag != "well" {
            let told = open.chooser.answered(tag, props, cx);
            return self.told(told, cx);
        }
        let of = |name| number(props, name);
        let anchor = of("x").zip(of("y")).map(|(x, y)| {
            [
                x,
                y,
                of("width").unwrap_or(0.0),
                of("height").unwrap_or(0.0),
            ]
        });
        // Nobody knows where it is, so it is in the middle.
        let middle = [cx.screen.0 / 2.0, cx.screen.1 / 4.0, 0.0, 0.0];
        open.well = anchor.unwrap_or(middle);
        open.at = Some((0.0, 0.0));
        let seat = open.seat.clone();
        self.redraw_open(cx);
        cx.page(|page: &mut Page| page.focus(&over, &seat));
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        if let Some(open) = &mut self.open {
            open.chooser.done(done, cx);
            self.redraw_open(cx);
        }
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw_open(cx);
    }

    fn follow(&mut self, step: &Step, cx: &mut Cx) {
        if let Some(tone) = self.link.follow(step, cx) {
            self.tone = tone;
            if let Some(open) = &mut self.open {
                open.chooser.set(tone);
            }
            self.redraw(cx);
        }
    }

    fn group(&self) -> Option<&str> {
        Some(&self.link.group)
    }

    fn owner_changed(&mut self, cx: &mut Cx) {
        let is_active = cx.owns(self.link.number);
        if is_active != self.is_active {
            self.is_active = is_active;
            self.redraw(cx);
        }
    }

    fn message(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) {
        match kind {
            "focus" => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("well"), seat));
            }
            "open" if self.open.is_none() && !cx.owns(self.link.number) => {
                self.press(get(props, "seat").unwrap_or_default(), cx);
            }
            _ => {}
        }
    }

    fn end(&mut self, cx: &mut Cx) {
        cx.disown(self.link.number);
        if let Some(mut open) = self.open.take() {
            open.chooser.end(cx);
            if open.at.is_some() {
                cx.page(|page| page.remove("view", &self.id("over")));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_to_the_well() {
        let screen = (1000.0, 800.0);
        let size = (300.0, 500.0);
        assert_eq!(
            place([400.0, 100.0, 40.0, 24.0], size, screen),
            (270.0, 130.0)
        );
        // More space above it
        assert_eq!(
            place([400.0, 700.0, 40.0, 24.0], size, screen),
            (270.0, 194.0)
        );
        // At the edge, and where it fits nowhere
        assert_eq!(place([0.0, 400.0, 40.0, 24.0], size, screen).0, 8.0);
        assert_eq!(place([0.0, 380.0, 40.0, 24.0], size, screen).1, 292.0);
    }
}
