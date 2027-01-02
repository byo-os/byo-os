//! What is drawn on top of everything: frames, numbers, large text and dots. Nobody can press it, and nothing else of the
//! system finds it there.

use byo::Prop;
use byo::screens::Screens;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Part, Parts};

use crate::hub::Place;

/// Above menus and questions, as one has to see where one is in those, too
const ORDER: i64 = 2_100_000_000;

/// A rectangle with maybe a text in it. Without a size, it is as large as that.
#[derive(Debug, Clone, PartialEq)]
pub struct Mark {
    pub place: Place,
    pub class: String,
    pub text: String,
    pub text_class: &'static str,
}

impl Mark {
    pub fn frame(place: Place, class: &str) -> Self {
        let by = 4.0;
        let [x, y, w, h] = place;
        Self {
            place: [x - by, y - by, w + 2.0 * by, h + 2.0 * by],
            class: format!("{class} rounded-lg"),
            text: String::new(),
            text_class: "",
        }
    }

    /// A small label with its corner there
    pub fn label(x: f64, y: f64, text: &str) -> Self {
        Self {
            place: [x, y, 0.0, 0.0],
            class: "px-1.5 rounded-md bg-accent border border-white shadow-md".to_owned(),
            text: text.to_owned(),
            text_class: "text-sm font-bold text-on-accent whitespace-nowrap",
        }
    }
}

/// What has the thing that one is at
pub const RING: &str = "border-[3px] border-accent shadow-md";

#[derive(Default)]
pub struct Overlay {
    parts: Parts,
    marks: Vec<(&'static str, Vec<Mark>)>,
    /// What takes the pointer everywhere, below the marks
    pub cover: Option<&'static str>,
}

impl Overlay {
    /// Each part of this has its own marks.
    pub fn set(&mut self, name: &'static str, marks: Vec<Mark>) {
        let at = self.marks.iter().position(|(n, _)| *n == name);
        match at {
            Some(at) if marks.is_empty() => drop(self.marks.remove(at)),
            Some(at) => self.marks[at].1 = marks,
            None if marks.is_empty() => {}
            None => self.marks.push((name, marks)),
        }
    }

    pub fn draw(&mut self, screens: &Screens, out: &SharedOut) {
        let mut new = Vec::new();
        for (at, screen) in screens.iter().filter(|s| s.of.is_none()).enumerate() {
            let whole = screen.whole();
            let is_here = |m: &&Mark| {
                let x = m.place[0] + m.place[2] / 2.0 - whole.x;
                let y = m.place[1] + m.place[3] / 2.0 - whole.y;
                // What is beyond the edge of all of them is on the main one.
                let is_in = |x: f64, y: f64, s: &byo::screens::Place| {
                    (s.x..s.x + s.width).contains(&x) && (s.y..s.y + s.height).contains(&y)
                };
                let (px, py) = (x + whole.x, y + whole.y);
                is_in(px, py, &whole)
                    || screen.is_main && !screens.iter().any(|s| is_in(px, py, &s.whole()))
            };
            if let Some(cover) = self.cover {
                let props = [
                    val(
                        "class",
                        "absolute left-0 top-0 w-full h-full pointer-events-auto",
                    ),
                    val("order", (ORDER - 1).to_string()),
                    val("screen", screen.id.as_str()),
                    val("events", "pointermove, pointerdown, pointerup"),
                    val("cursor", "crosshair"),
                    val("aria-hidden", "true"),
                    flag("whole-screen"),
                ];
                new.push(Part::new("view", format!("{cover}-{at}"), |id, page| {
                    page.put("view", id, &props);
                }));
            }
            for (name, marks) in &self.marks {
                let marks: Vec<&Mark> = marks.iter().filter(is_here).collect();
                if marks.is_empty() {
                    continue;
                }
                let props = [
                    val(
                        "class",
                        "absolute left-0 top-0 w-full h-full pointer-events-none overflow-clip",
                    ),
                    val("order", ORDER.to_string()),
                    val("screen", screen.id.as_str()),
                    val("aria-hidden", "true"),
                    flag("whole-screen"),
                ];
                new.push(Part::new("view", format!("{name}-{at}"), |id, page| {
                    page.put_with("view", id, &props, |page| {
                        for (i, mark) in marks.iter().enumerate() {
                            draw_mark(mark, &format!("{id}-{i}"), (whole.x, whole.y), page);
                        }
                    });
                }));
            }
        }
        let parts = &mut self.parts;
        let mut page = Page::new(());
        parts.update_top(new, &mut page);
        page.send(out);
    }
}

fn draw_mark(mark: &Mark, id: &str, (x, y): (f64, f64), page: &mut Page) {
    let [left, top, w, h] = mark.place;
    let size = match w > 0.0 {
        true => format!("w-[{w:.0}px] h-[{h:.0}px]"),
        false => String::new(),
    };
    let class = format!(
        "absolute left-[{:.1}px] top-[{:.1}px] {size} {}",
        left - x,
        top - y,
        mark.class
    );
    page.view(id, &class, |page| {
        if !mark.text.is_empty() {
            page.text(&format!("{id}-t"), &mark.text, mark.text_class);
        }
    });
}

/// An object that is there while there are props for it
#[derive(Default)]
pub struct Made(Vec<(&'static str, &'static str, Vec<Prop>)>);

impl Made {
    pub fn have(
        &mut self,
        kind: &'static str,
        id: &'static str,
        props: Option<Vec<Prop>>,
        out: &SharedOut,
    ) {
        let at = self.0.iter().position(|m| (m.0, m.1) == (kind, id));
        match (at, props) {
            (Some(at), Some(props)) => {
                if self.0[at].2 != props {
                    out.batch(|em| em.upsert(kind, id, &props));
                    self.0[at].2 = props;
                }
            }
            (None, Some(props)) => {
                out.batch(|em| em.upsert(kind, id, &props));
                self.0.push((kind, id, props));
            }
            (Some(at), None) => {
                out.batch(|em| em.destroy(kind, id));
                self.0.remove(at);
            }
            (None, None) => {}
        }
    }
}
