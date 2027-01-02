//! Small pictures to choose from: wallpapers and screen savers that are drawn by code, and files. They are made in a thread
//! once a page with them is shown.

use byo_kit::tr;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::wallpaper::{self, Fit};
use byo_scenes::draw::Sheet;
use byo_scenes::savers::{self, Now};
use byo_scenes::walls;

use crate::parts::ring;

/// How wide tiles are at least. As many are next to each other as there is space for, and they share what is left. If text goes down,
/// they are below each other, and the pictures aren't turned, so each only needs the height of one.
pub const TILE: &str = "flex-1 min-w-[144px] max-w-[200px] vertical-ui:min-w-[90px]";

/// How large a picture is in its tile, always with the shape of a screen, and with how many pixels
pub const SIZE: &str = "w-[144px] h-[90px]";
const PIXELS: (u32, u32) = (316, 198);

/// What one sees of a screen saver is how it is after a while.
const LATER: usize = 130;
const STEP: f32 = 0.07;

/// More don't fit next to each other.
const MOST_IN_ROW: usize = 12;

/// How often new ones are shown while there are more to come
const EVERY: Duration = Duration::from_millis(300);

/// What a picture is of
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Of {
    /// The ID, and whether it is the light one
    Wall(&'static str, bool),
    Saver(&'static str),
    File(PathBuf),
}

pub type Made = Vec<(Of, Option<Picture>)>;

#[derive(Default)]
pub struct Gallery {
    tell: Option<Arc<dyn Fn(Made) + Send + Sync>>,
    images: BTreeMap<Of, Image>,
    /// Those that are made, or can't be
    asked: BTreeSet<Of>,
    /// Those that were missing while a page was drawn
    missing: RefCell<Vec<Of>>,
    /// The groups that are shown with all that is in them
    open: BTreeSet<String>,
}

/// What the pictures of `byo-scenes` are called
pub const SCENES: byo_kit::localized::Domain = byo_kit::localized::Domain("byo-scenes");

fn saver(id: &str) -> Option<Picture> {
    let about = savers::find(id)?;
    let mut ask = savers::Ask::new(PIXELS, 11);
    ask.pieces = Some(byo_kit::scenes::pieces());
    let (mut saver, mut sheet) = (about.make(&ask), Sheet::new(PIXELS.0, PIXELS.1));
    let now = jiff::Zoned::now();
    let of = |format| byo_kit::formats::drawn_time(&now, format);
    let mut now = Now {
        time: 0.0,
        step: 0.0,
        clock: of("%H:%M"),
        date: of("%A, %-d %B"),
    };
    for _ in 0..LATER {
        saver.draw(&mut sheet, &now);
        now.step = STEP;
        now.time += STEP;
    }
    Some(Picture {
        width: PIXELS.0,
        height: PIXELS.1,
        rgba: sheet.into_rgba(),
    })
}

fn make(of: &Of) -> Option<Picture> {
    match of {
        // The one that is there without any
        Of::Wall("own", is_light) => Some(wallpaper::own(PIXELS, *is_light)),
        Of::Wall(id, is_light) => {
            let path = format!("{}{id}", walls::SCHEME);
            wallpaper::of(Path::new(&path), PIXELS, Fit::Cover, [0; 3], *is_light)
        }
        Of::Saver(id) => saver(id),
        Of::File(path) => wallpaper::of_file(path, PIXELS, Fit::Cover, [0; 3]),
    }
}

impl Gallery {
    /// Who gets the pictures, which has to call [`Self::add`] then.
    pub fn tell(&mut self, tell: impl Fn(Made) + Send + Sync + 'static) {
        self.tell = Some(Arc::new(tell));
    }

    /// A page is about to be drawn.
    pub fn begin(&self) {
        self.missing.borrow_mut().clear();
    }

    /// Have those made that it needed.
    pub fn finish(&mut self) {
        let mut wanted = std::mem::take(&mut *self.missing.borrow_mut());
        let Some(tell) = self.tell.clone() else {
            return;
        };
        wanted.retain(|of| self.asked.insert(of.clone()));
        if wanted.is_empty() {
            return;
        }
        std::thread::spawn(move || {
            let (mut made, mut last) = (Vec::new(), Instant::now());
            for of in wanted {
                let draw = || make(&of);
                // A file can be broken in ways that nobody has thought of.
                let picture = std::panic::catch_unwind(std::panic::AssertUnwindSafe(draw));
                made.push((of, picture.ok().flatten()));
                if last.elapsed() > EVERY {
                    last = Instant::now();
                    tell(std::mem::take(&mut made));
                }
            }
            tell(made);
        });
    }

    /// Returns whether there is something new to see.
    pub fn add(&mut self, made: Made, out: &SharedOut) -> bool {
        let old = self.images.len();
        for (of, picture) in made {
            // The window may have been closed.
            if let Some(picture) = picture.filter(|_| self.asked.contains(&of)) {
                let image = out.lock().upload(&picture);
                self.images.insert(of, image);
            }
        }
        self.images.len() > old
    }

    /// Nobody looks at them any more.
    pub fn forget(&mut self, out: &SharedOut) {
        self.asked.clear();
        for (_, image) in std::mem::take(&mut self.images) {
            out.lock().forget(image);
        }
    }

    pub fn is_open(&self, group: &str) -> bool {
        self.open.contains(group)
    }

    /// Show all of a group, or only the first ones again. Returns whether that was pressed.
    pub fn event(&mut self, kind: &str, id: &str) -> bool {
        let Some(group) = id.strip_prefix("gallery-all-").filter(|_| kind == "press") else {
            return false;
        };
        if !self.open.remove(group) {
            self.open.insert(group.to_owned());
        }
        true
    }

    /// Only the picture. `class` says how large it is.
    pub fn picture(&self, id: &str, of: &Of, class: &str, is_chosen: bool, page: &mut Page) {
        let class = format!(
            // It has the same shape wherever text goes.
            "flow-horizontal shrink-0 {} overflow-clip pointer-events-none flex {class}",
            ring(is_chosen)
        );
        page.view(id, &class, |page| {
            let mut props = vec![val(
                "class",
                "w-full h-full rounded-concentric bg-control/40",
            )];
            match self.images.get(of) {
                Some(image) => props.push(image.prop("background-image")),
                None => self.missing.borrow_mut().push(of.clone()),
            }
            page.put("view", &format!("{id}-image"), &props);
        });
    }

    /// A picture that can be chosen, with its name below
    pub fn tile(&self, id: &str, of: &Of, label: &str, is_chosen: bool, page: &mut Page) {
        let props = [
            val(
                "class",
                format!("flex flex-col items-center gap-1 mb-3 {TILE}"),
            ),
            val("events", "pointerdown"),
            val("cursor", "pointer"),
            val("aria-label", label),
        ];
        page.put_with("view", id, &props, |page| {
            self.picture(&format!("{id}-screen"), of, SIZE, is_chosen, page);
            name(id, label, is_chosen, page);
        });
    }
}

pub fn name(id: &str, label: &str, is_chosen: bool, page: &mut Page) {
    let color = if is_chosen {
        "text-fg font-medium"
    } else {
        "text-fg-muted"
    };
    let class = format!("text-xs {color} text-center break-words max-w-full");
    page.text(&format!("{id}-label"), label, &class);
}

/// Where tiles are next to each other, in as many rows as they need
pub fn grid(id: &str, tile: &str, page: &mut Page, tiles: impl FnOnce(&mut Page)) {
    byo_kit::form::plain_row(id, page, |page| {
        let class = "w-full flex flex-row flex-wrap gap-x-3 gap-y-0 pt-1";
        page.view(&format!("{id}-grid"), class, |page| {
            tiles(page);
            // Without these, the last ones would be wider than those above them.
            for i in 0..MOST_IN_ROW {
                page.view(&format!("{id}-rest-{i}"), &format!("{tile} h-0"), |_| ());
            }
        });
    });
}

/// The button below a group that has more than one sees
pub fn more(group: &str, is_open: bool, count: usize, page: &mut Page) {
    let label = match is_open {
        true => tr!("Show Less").to_owned(),
        false => tr!("Show All {count, number}", count),
    };
    let props = [
        val("label", label),
        val("size", "sm"),
        val("variant", "ghost"),
        flag("plain"),
    ];
    page.put("button", &format!("gallery-all-{group}"), &props);
}
