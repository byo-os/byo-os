//! `color-picker`, `color-dialog` and `color-well`.

use std::any::Any;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, has, number};

use crate::chooser::{Chooser, HEIGHT, Told, WIDTH};
use crate::color::Color;
use crate::cx::{Answer, Cx, Frame, Item};

/// Space around the chooser in a window, or below a well
const AROUND: f64 = 12.0;

/// In front of windows and panels, but behind menus
const ORDER: &str = "880000";

/// How close to the edges of the screen it may be, and to the well
const EDGE: f64 = 8.0;
const GAP: f64 = 6.0;

fn color_in(props: &[Prop]) -> Option<Color> {
    get(props, "value").and_then(Color::parse)
}

fn tell(told: Told, object: &str, color: Color, cx: &mut Cx) {
    let kind = match told {
        Told::Nothing => return,
        Told::Input => "input",
        Told::Change => "change",
    };
    cx.emit(kind, object, &[val("value", color.hex())]);
}

/// `value` of the app only counts if it is another one than before.
#[derive(Default)]
struct Given(Option<String>);

impl Given {
    fn new_color(&mut self, props: &[Prop]) -> Option<Color> {
        let value = get(props, "value").map(str::to_owned);
        if value == self.0 {
            return None;
        }
        self.0 = value;
        color_in(props)
    }
}

/// `color-picker`: all of it as a view in an app
pub struct Picker {
    object: String,
    chooser: Chooser,
    given: Given,
    class: String,
    frame: Frame,
}

impl Picker {
    pub fn new(number: u64, object: &str, cx: &Cx) -> Self {
        Self {
            object: object.to_owned(),
            chooser: Chooser::new(number, Color::BLACK, cx),
            given: Given::default(),
            class: String::new(),
            frame: Frame::new("view", format!("p{number}-root")),
        }
    }

    fn root(&self) -> Vec<Prop> {
        let class = format!("w-[{WIDTH}px] flex-col gap-2.5 {}", self.class);
        vec![val("class", class)]
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (root, parts) = (self.root(), self.chooser.parts(cx));
        cx.page(|page| self.frame.update(root, parts, page));
        self.chooser.sent(cx);
    }
}

impl Item for Picker {
    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.chooser.has_alpha = has(props, "alpha");
        if let Some(color) = self.given.new_color(props) {
            self.chooser.start_with(color);
        }
        self.class = get(props, "class").unwrap_or_default().to_owned();
        let (root, parts) = (self.root(), self.chooser.parts(cx));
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
        tell(told, &self.object, self.chooser.color, cx);
        answer
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        let told = self.chooser.answered(tag, props, cx);
        self.redraw(cx);
        tell(told, &self.object, self.chooser.color, cx);
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        self.chooser.done(done, cx);
        self.redraw(cx);
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        self.chooser.end(cx);
    }
}

/// `color-dialog`: a window that can stay open, or a sheet of another one, which is about one color
pub struct Dialog {
    number: u64,
    object: String,
    chooser: Chooser,
    given: Given,
    title: String,
    frame: Frame,
}

impl Dialog {
    pub fn new(number: u64, object: &str, cx: &Cx) -> Self {
        Self {
            number,
            object: object.to_owned(),
            chooser: Chooser::new(number, Color::BLACK, cx),
            given: Given::default(),
            title: String::new(),
            frame: Frame::new("app-window", format!("p{number}-window")),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    fn is_sheet(&self) -> bool {
        self.chooser.parent.is_some()
    }

    fn draw(&mut self, cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        let parts = self.chooser.parts(cx);
        let alpha = if self.chooser.has_alpha { 26.0 } else { 0.0 };
        let buttons = if self.is_sheet() { 36.0 } else { 0.0 };
        let mut props = vec![
            val("title", &*self.title),
            val("width", (WIDTH + 2.0 * AROUND).to_string()),
            val(
                "height",
                (HEIGHT + 2.0 * AROUND + alpha + buttons).to_string(),
            ),
            flag("fixed"),
        ];
        if let Some(parent) = &self.chooser.parent {
            props.extend([val("parent", &**parent), flag("modal"), flag("sheet")]);
        }
        let is_sheet = self.is_sheet();
        let (cancel, choose) = (self.id("cancel"), self.id("choose"));
        let content = Part::new("view", self.id("body"), |id, page| {
            let class = format!(
                "w-full h-full flex-col gap-2.5 p-[{AROUND}px] bg-surface overflow-clip {}",
                match is_sheet {
                    true => "rounded-concentric",
                    false => "rounded-b-concentric",
                }
            );
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                parts.into_iter().for_each(|part| part.draw(page));
                if is_sheet {
                    let class = "w-full flex-row justify-end gap-2 shrink-0 mt-auto";
                    page.view(&format!("{id}-foot"), class, |page| {
                        page.put("button", &cancel, &[val("label", "Cancel")]);
                        let props = [val("label", "Choose"), val("variant", "primary")];
                        page.put("button", &choose, &props);
                    });
                }
            });
        });
        (props, vec![content])
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.chooser.sent(cx);
    }

    fn select(&self, cx: &mut Cx) {
        let value = [val("value", self.chooser.color.hex())];
        cx.emit("select", &self.object, &value);
    }
}

impl Item for Dialog {
    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.chooser.has_alpha = has(props, "alpha");
        if let Some(color) = self.given.new_color(props) {
            self.chooser.start_with(color);
        }
        self.chooser.parent = get(props, "parent").map(|p| crate::whole(p, &self.object));
        get(props, "title")
            .unwrap_or("Colors")
            .clone_into(&mut self.title);
        let (props, parts) = self.draw(cx);
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.chooser.sent(cx);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        match (part, kind) {
            ("window", "close") | ("cancel", "press") => cx.emit("close", &self.object, &[]),
            ("body", "keydown") if key == "Escape" => cx.emit("close", &self.object, &[]),
            ("body", "keydown") if key == "Enter" && self.is_sheet() => self.select(cx),
            ("choose", "press") => self.select(cx),
            ("window", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("body"), seat));
            }
            ("window" | "body", _) => return Answer::No,
            _ => {
                let (answer, told) = self.chooser.event(kind, part, props, cx);
                if answer != Answer::No {
                    self.redraw(cx);
                }
                tell(told, &self.object, self.chooser.color, cx);
                return answer;
            }
        }
        Answer::Yes
    }

    fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) {
        let told = self.chooser.answered(tag, props, cx);
        self.redraw(cx);
        tell(told, &self.object, self.chooser.color, cx);
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        self.chooser.done(done, cx);
        self.redraw(cx);
    }

    fn colors_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        self.chooser.end(cx);
    }
}

/// `color-well`: a small one that shows a color, and opens the rest below it
pub struct Well {
    number: u64,
    object: String,
    color: Color,
    given: Given,
    props: Vec<Prop>,
    frame: Frame,
    open: Option<Open>,
}

struct Open {
    chooser: Chooser,
    frame: Frame,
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

impl Well {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            number,
            object: object.to_owned(),
            color: Color::BLACK,
            given: Given::default(),
            props: Vec::new(),
            frame: Frame::new("view", format!("p{number}-well")),
            open: None,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    fn draw(&self) -> (Vec<Prop>, Vec<Part>) {
        let is_disabled = has(&self.props, "disabled");
        let look = match (is_disabled, self.open.is_some()) {
            (true, _) => "border-control-line bg-control opacity-50",
            (_, true) => "border-accent bg-control-pressed",
            _ => "border-control-line bg-control",
        };
        let class = format!(
            "relative w-11 h-control p-[3px] shrink-0 rounded-control border {look} {}",
            get(&self.props, "class").unwrap_or_default()
        );
        let mut props = vec![
            val("class", class),
            val(
                "label",
                get(&self.props, "label").unwrap_or("Choose a color"),
            ),
        ];
        if !is_disabled {
            props.extend([
                val("events", "click,keydown"),
                val("cursor", "pointer"),
                flag("focusable"),
            ]);
        }
        let color = self.color.hex();
        let inside = Part::new("view", self.id("well-color"), |id, page| {
            let props = [
                val(
                    "class",
                    "w-full h-full rounded-concentric-sm border border-line-faint",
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

    fn panel_size(&self) -> (f64, f64) {
        let alpha = if has(&self.props, "alpha") { 26.0 } else { 0.0 };
        (WIDTH + 2.0 * AROUND + 2.0, HEIGHT + 2.0 * AROUND + alpha)
    }

    fn redraw_open(&mut self, cx: &mut Cx) {
        let panel = self.id("panel");
        let Some(open) = &mut self.open else {
            return;
        };
        let Some((x, y)) = open.at else {
            return;
        };
        let parts = open.chooser.parts(cx);
        let content = Part::new("view", panel, |id, page| {
            let class = format!(
                "absolute left-[{x:.0}px] top-[{y:.0}px] flex-col gap-2.5 p-[{AROUND}px] \
                 rounded-menu border border-line-faint bg-raised shadow-xl pointer-events-auto"
            );
            // What is below it shouldn't get that.
            let props = [val("class", class), val("events", "pointerdown")];
            page.put_with("view", id, &props, |page| {
                parts.into_iter().for_each(|part| part.draw(page));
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

    fn open(&mut self, seat: &str, cx: &mut Cx) {
        if self.open.is_some() {
            return self.close(cx);
        }
        let mut chooser = Chooser::new(self.number, self.color, cx);
        chooser.has_alpha = has(&self.props, "alpha");
        chooser.start_with(self.color);
        self.open = Some(Open {
            chooser,
            frame: Frame::new("view", self.id("over")),
            seat: seat.to_owned(),
            at: None,
        });
        let target = self.id("well");
        cx.ask("measure", &target, &[], (self.number, "well"));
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
            self.color = open.chooser.color;
        }
        self.redraw(cx);
        tell(told, &self.object, self.color, cx);
    }
}

impl Item for Well {
    fn eyedropper(&mut self, cx: &mut Cx) {
        self.redraw_open(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        self.props = props.to_vec();
        if let Some(color) = self.given.new_color(props)
            && color.hex() != self.color.hex()
        {
            self.color = color;
            if let Some(open) = &mut self.open {
                open.chooser.set(color);
            }
        }
        if has(props, "disabled") {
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
            ("well", "click") => self.open(seat, cx),
            ("well", "keydown") if matches!(key, "Enter" | " ") => self.open(seat, cx),
            ("over", "keydown") if key == "Escape" => self.close(cx),
            ("over", "pointerdown") => self.close(cx),
            ("panel", "pointerdown") => {}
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
        let size = self.panel_size();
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
        let middle = [cx.screen.0 / 2.0, (cx.screen.1 - size.1) / 2.0, 0.0, 0.0];
        open.at = Some(place(anchor.unwrap_or(middle), size, cx.screen));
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

    fn message(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) {
        match kind {
            "focus" => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("well"), seat));
            }
            "open" if self.open.is_none() => {
                self.open(get(props, "seat").unwrap_or_default(), cx);
            }
            _ => {}
        }
    }

    fn end(&mut self, cx: &mut Cx) {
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
