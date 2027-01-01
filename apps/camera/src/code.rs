//! Codes in the picture. A label below one says what is in it, and nothing happens before someone presses that.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use byo::Prop;
use byo_cameras::frame::Area;
use byo_codes::{Code, Meaning};
use byo_kit::copied::Copied;
use byo_kit::out::val;
use byo_kit::page::{Page, Part};
use byo_kit::props::get;
use byo_kit::tr;
use byo_kit::{opening, plain, uri};

use super::{App, Input, Mode, draw};

/// How often to look for one
const EVERY: Duration = Duration::from_millis(250);
/// One that can't be read for a moment is still there.
const STAYS: Duration = Duration::from_millis(1200);
/// How much of a text the label shows
const LONGEST: usize = 40;
/// If it moves by less than this part of the picture, the label stays where it is.
const STILL: f64 = 0.03;

#[derive(Default)]
pub struct Codes {
    shown: Option<Shown>,
    is_busy: bool,
    looked: Option<Instant>,
    /// What the menu copies, as the camera may see something else by then
    offer: String,
    /// The menu is open, so the label stays.
    pub is_offered: bool,
    /// The requests to open something from a code
    pub opened: HashSet<u64>,
    pub copied: Copied,
}

struct Shown {
    text: String,
    meaning: Meaning,
    /// The middle of its lower edge, in pixels of the picture
    at: (f64, f64),
    seen: Instant,
}

impl Codes {
    pub fn clear(&mut self) {
        self.shown = None;
    }
}

fn label(meaning: &Meaning) -> String {
    match meaning {
        Meaning::Link { host, .. } => plain::line(host, LONGEST),
        Meaning::Pass(_) => tr!("Open Guest Pass").to_owned(),
        Meaning::Device => tr!("Add this device in Settings").to_owned(),
        Meaning::Text(text) => {
            let mut lines = text.lines().map(|line| plain::line(line, LONGEST));
            let first = lines.find(|line| !line.is_empty());
            first.unwrap_or_else(|| tr!("Text").to_owned())
        }
    }
}

impl App {
    fn wants_codes(&self) -> bool {
        self.mode == Mode::Photo && self.is_free()
    }

    /// Look at the part of the picture that one sees, in another thread.
    pub fn look_for_codes(&mut self) {
        let is_due = |last: Instant| self.now.saturating_duration_since(last) >= EVERY;
        if self.codes.is_busy || !self.wants_codes() || !self.codes.looked.is_none_or(is_due) {
            return;
        }
        let Some(frame) = self.shot.as_ref().map(|s| s.frame.clone()) else {
            return;
        };
        self.codes.is_busy = true;
        self.codes.looked = Some(self.now);
        let (run, zoom) = (self.run, self.zoom);
        self.away(move || {
            let area = Area::middle((frame.width, frame.height), zoom);
            let part = &frame.planes()[0][area.y * frame.width + area.x..];
            let mut codes = byo_codes::find(part, area.width, area.height, frame.width);
            for corner in codes.iter_mut().flat_map(|c| &mut c.corners) {
                *corner = (corner.0 + area.x as f32, corner.1 + area.y as f32);
            }
            Input::Codes(run, codes)
        });
    }

    pub fn found_codes(&mut self, run: u64, codes: Vec<Code>) {
        self.codes.is_busy = false;
        let Some((width, height)) = self.picture_size() else {
            return;
        };
        if run != self.run || self.grab.is_none() || !self.wants_codes() {
            return;
        }
        let (width, height) = (width as f64, height as f64);
        let old = self.codes.shown.take();
        // The one that is shown already, or else the one that is closest to the middle
        let far = |code: &Code| {
            let (x, y) = code.middle();
            (f64::from(x) - width / 2.0).hypot(f64::from(y) - height / 2.0)
        };
        let known = |code: &&Code| old.as_ref().is_some_and(|old| old.text == code.text);
        let closest = || codes.iter().min_by(|a, b| far(a).total_cmp(&far(b)));
        let code = codes.iter().find(known).or_else(closest);
        let is_offered = self.codes.is_offered;
        let new = match (code, old) {
            (_, Some(old)) if is_offered => Some(old),
            (Some(code), old) => {
                let [left, _, right, bottom] = code.bounds().map(f64::from);
                let mut at = ((left + right) / 2.0, bottom);
                let old = old.filter(|old| old.text == code.text);
                let still = old
                    .map(|old| old.at)
                    .filter(|old| (old.0 - at.0).hypot(old.1 - at.1) < STILL * width.max(height));
                at = still.unwrap_or(at);
                Some(Shown {
                    text: code.text.clone(),
                    meaning: byo_codes::meaning(&code.text),
                    at,
                    seen: self.now,
                })
            }
            (None, old) => old.filter(|old| self.now.saturating_duration_since(old.seen) < STAYS),
        };
        self.codes.shown = new;
        self.draw();
    }

    /// What is in it, below it
    pub fn code_label(&self) -> Option<Part> {
        let shown = self.codes.shown.as_ref().filter(|_| self.is_free())?;
        let area = Area::middle(self.picture_size()?, self.zoom);
        let (width, height) = self.stage_size;
        let [left, top, picture_width, picture_height] = draw::fit(self.stage_size, &area);
        let part =
            |at: f64, start: usize, all: usize| ((at - start as f64) / all as f64).clamp(0.0, 1.0);
        let mut across = part(shown.at.0, area.x, area.width);
        if self.is_mirrored() {
            across = 1.0 - across;
        }
        let down = part(shown.at.1, area.y, area.height);
        // It has to be on the stage, and above the steps for zooming.
        let own = (width - 16.0).clamp(0.0, 280.0);
        let x = left + across * picture_width - own / 2.0;
        let x = x.min(width - own - 8.0).max(8.0);
        let y = top + down * picture_height + 10.0;
        let y = y.min(height - 100.0).max(8.0);
        let props = [
            val(
                "class",
                "absolute flex-row justify-center pointer-events-none",
            ),
            val("left", format!("{x:.0}")),
            val("top", format!("{y:.0}")),
            val("width", format!("{own:.0}")),
        ];
        let text = label(&shown.meaning);
        Some(Part::new("view", "code", |id, page| {
            page.put_with("view", id, &props, |page| {
                let class = "h-9 max-w-full px-3 gap-1.5 rounded-full rounded-always bg-black/60 \
                             flex-row items-center pointer-events-auto";
                draw::click(page, "do-code", class, |page| {
                    let icon = [
                        val("name", "sf:qrcode fd:view-barcode-qr"),
                        val("size", "16"),
                        val("class", "shrink-0 text-white pointer-events-none"),
                    ];
                    page.put("icon", "code-icon", &icon);
                    let class = "min-w-0 text-sm font-medium text-white truncate \
                                 pointer-events-none";
                    page.text("code-text", &text, class);
                });
            });
        }))
    }

    /// Someone has pressed the label.
    pub fn press_code(&mut self, event: &[Prop]) -> bool {
        let Some(shown) = &self.codes.shown else {
            return false;
        };
        let mut props = Vec::new();
        let (request, target) = match &shown.meaning {
            Meaning::Link { address, .. } | Meaning::Pass(address) => {
                props.push(val("url", uri::ascii(address)));
                ("open", "apps:opener")
            }
            // What is in the code doesn't go there. Devices are only added from within Settings.
            Meaning::Device => ("launch", "apps:byo-preferences"),
            Meaning::Text(text) => {
                self.codes.offer = text.clone();
                self.codes.is_offered = true;
                self.offer_code(get(event, "seat").unwrap_or_default());
                return true;
            }
        };
        props.extend(opening::asked_by(event));
        let seq = self.number();
        self.codes.opened.insert(seq);
        self.out
            .batch(|em| em.request(request, seq, target, &props));
        true
    }

    fn offer_code(&self, seat: &str) {
        let mut props = vec![val("at", "do-code"), val("window", "w")];
        props.extend((!seat.is_empty()).then(|| val("seat", seat)));
        self.page(|page| {
            page.put_with("popup", "popup", &props, |page| {
                page.put(
                    "menu-item",
                    "pop-copy-code",
                    &[val("label", tr!("Copy Text"))],
                );
            });
        });
    }

    pub fn copy_code(&mut self, seat: &str) {
        let text = std::mem::take(&mut self.codes.offer);
        self.codes.is_offered = false;
        if !text.is_empty() {
            let mut page = Page::new(());
            self.codes.copied.put(&mut page, text, seat);
            page.send(&self.out);
        }
    }
}
