//! Changing a picture: light and colors, filters, and which part of it stays. All of it is a [`Recipe`], and the original isn't
//! changed. `painter.rs` draws it.

use std::sync::mpsc::Sender;
use std::time::Duration;

use byo::Prop;
use byo_kit::form;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, number};
use byo_kit::titles;
use byo_kit::{tr, tr_later, tr_now};

use crate::crop::{self, Handle, Rect, SHAPES};
use crate::draw::{button, tool};
use crate::library::File;
use crate::look::{Crop, FILTERS, Recipe, STEEPEST, VALUES, Values};
use crate::painter::{self, Canvas, Loaded, News, Wish};
use crate::scan::name_of;

/// So many pictures can be on their way to the screen.
const PICTURES: usize = 3;

/// Around the picture, in pixels, while one crops it, and otherwise
const WIDE: f64 = 32.0;
const NARROW: f64 = 16.0;

/// How long memory stays after the compositor was told that it goes
const LAST: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Tab {
    Adjust,
    Filters,
    Crop,
}

const TABS: [(Tab, &str, &str); 3] = [
    // Translators: A tab with sliders for the light and colors of a photo
    (Tab::Adjust, "adjust", tr_later!("Adjust")),
    (Tab::Filters, "filters", tr_later!("Filters")),
    (Tab::Crop, "crop", tr_later!("Crop")),
];

/// The picture that is shown
struct Shown {
    canvas: Canvas,
    frame: u64,
    /// How wide and high it is, and whether that is without the crop
    size: (f64, f64),
    is_whole: bool,
}

/// Someone drags a part of the crop.
struct Held {
    handle: Handle,
    from: (f64, f64),
    crop: Crop,
}

pub struct Editor {
    pub file: File,
    /// Counts editors, so that nobody mixes them up
    pub number: u64,
    pub recipe: Recipe,
    /// What it was at first
    old: Recipe,
    tab: Tab,
    shape: &'static str,
    /// The space for the picture, and its scale
    space: (f64, f64, f64),
    wishes: Sender<Wish>,
    loaded: Option<Loaded>,
    examples: Vec<Image>,
    shown: Option<Shown>,
    is_drawing: bool,
    /// There is something newer to draw after that.
    is_due: bool,
    frame: u64,
    released: u64,
    /// Those that the compositor may still read
    leaving: Vec<(u64, Canvas)>,
    spare: Option<Canvas>,
    held: Option<Held>,
    /// What the pointer looks like on the picture
    cursor: &'static str,
    trouble: String,
}

impl Editor {
    pub fn new(file: File, number: u64, recipe: Recipe, wishes: Sender<Wish>) -> Self {
        Self {
            file,
            number,
            recipe,
            old: recipe,
            tab: Tab::Adjust,
            shape: "free",
            space: (0.0, 0.0, 1.0),
            wishes,
            loaded: None,
            examples: Vec::new(),
            shown: None,
            is_drawing: false,
            is_due: false,
            frame: 0,
            released: 0,
            leaving: Vec::new(),
            spare: None,
            held: None,
            cursor: "default",
            trouble: String::new(),
        }
    }

    pub fn is_changed(&self) -> bool {
        self.recipe != self.old
    }

    pub fn is_ready(&self) -> bool {
        self.loaded.is_some()
    }

    fn buffer(&self) -> String {
        format!("edited{}", self.number)
    }

    fn margin(&self) -> f64 {
        match self.tab {
            Tab::Crop => WIDE,
            _ => NARROW,
        }
    }

    /// Have it drawn again, as soon as that is possible.
    fn paint(&mut self) {
        let (width, height, scale) = self.space;
        if self.loaded.is_none() || width < 1.0 || height < 1.0 {
            return;
        }
        self.is_due = self.is_drawing || self.leaving.len() >= PICTURES;
        if self.is_due {
            return;
        }
        let free = |side: f64| (side - 2.0 * self.margin()).max(1.0) * scale;
        let wish = Wish {
            recipe: self.recipe,
            is_whole: self.tab == Tab::Crop,
            space: (free(width), free(height)),
            spare: self.spare.take(),
        };
        self.is_drawing = self.wishes.send(wish).is_ok();
    }

    pub fn hear(&mut self, news: News, out: &SharedOut) {
        match news {
            News::Loaded(mut loaded) => {
                let examples = std::mem::take(&mut loaded.examples);
                self.examples = examples.iter().map(|e| out.lock().upload(e)).collect();
                self.loaded = Some(loaded);
                self.paint();
            }
            News::Failed(trouble) => {
                self.is_drawing = false;
                self.trouble = trouble;
            }
            News::Drawn(canvas, size, is_whole) => {
                self.is_drawing = false;
                self.frame += 1;
                let mut page = Page::new(());
                page.put("buffer", &self.buffer(), &canvas.props(self.frame));
                page.send(out);
                let new = Shown {
                    canvas,
                    frame: self.frame,
                    size,
                    is_whole,
                };
                match self.shown.replace(new) {
                    Some(old) if old.frame <= self.released => self.spare = Some(old.canvas),
                    Some(old) => self.leaving.push((old.frame, old.canvas)),
                    None => {}
                }
                if self.is_due {
                    self.paint();
                }
            }
        }
    }

    /// The compositor has read all pictures up to this one.
    pub fn release(&mut self, buffer: &str, frame: u64) {
        if buffer != self.buffer() {
            return;
        }
        self.released = self.released.max(frame);
        for (_, canvas) in self.leaving.extract_if(.., |(old, _)| *old <= frame) {
            self.spare = Some(canvas);
        }
        if self.is_due {
            self.paint();
        }
    }

    /// The window shows something else now. The memory has to stay for a moment.
    pub fn end(self, out: &SharedOut) {
        out.batch(|em| em.destroy("buffer", &self.buffer()));
        for image in self.examples {
            out.lock().forget(image);
        }
        let canvases = (self.shown, self.leaving);
        std::thread::spawn(move || {
            std::thread::sleep(LAST);
            drop(canvases);
        });
    }

    /// Where the picture without the crop is
    fn whole(&self) -> Option<Rect> {
        let shown = self.shown.as_ref().filter(|s| s.is_whole)?;
        Some(Rect::fit(shown.size, (self.space.0, self.space.1), WIDE))
    }

    fn upright(&self) -> Option<(f64, f64)> {
        let loaded = self.loaded.as_ref()?;
        Some(self.recipe.upright(loaded.width, loaded.height))
    }

    fn set_shape(&mut self, name: &str) {
        let Some(size) = self.upright() else { return };
        if let Some((name, ..)) = SHAPES.iter().find(|(n, ..)| *n == name) {
            self.shape = *name;
            self.recipe.crop = crop::shaped(name, size).0;
        }
    }

    /// Go back to the original.
    pub fn start_over(&mut self) {
        self.recipe = Recipe::default();
        self.shape = "free";
        self.paint();
    }

    /// Something that a button does. Returns whether there is such a thing.
    pub fn act(&mut self, name: &str) -> bool {
        match name {
            "right" => self.recipe.turn(),
            "left" => (0..3).for_each(|_| self.recipe.turn()),
            "flip" => self.recipe.flip(),
            "enhance" => {
                let Some(loaded) = &self.loaded else {
                    return false;
                };
                // The same button takes it back.
                self.recipe.values = match self.recipe.values == loaded.enhanced {
                    true => Values::default(),
                    false => loaded.enhanced,
                };
            }
            "reset-adjust" => self.recipe.values = Values::default(),
            "reset-crop" => {
                self.shape = "free";
                self.recipe = Recipe {
                    filter: self.recipe.filter,
                    values: self.recipe.values,
                    ..Recipe::default()
                };
            }
            _ => return false,
        }
        self.paint();
        true
    }

    /// Returns whether it was handled.
    pub fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (id, kind) {
            ("edit-stage", "resize") => {
                let side = |name| number(props, name).unwrap_or(0.0);
                let scale = number(props, "scale").unwrap_or(1.0).max(1.0);
                self.space = (side("width"), side("height"), scale);
                self.paint();
            }
            ("edit-stage", _) => return self.pointer(kind, props),
            ("edit-tabs", "change") => {
                self.cursor = "default";
                let Some((tab, ..)) = TABS.iter().find(|(_, name, _)| *name == value) else {
                    return false;
                };
                self.tab = *tab;
                self.paint();
            }
            ("edit-angle", "input" | "change") => {
                let angle = value.parse().unwrap_or(0.0f64);
                self.recipe.angle = angle.clamp(-STEEPEST, STEEPEST);
                self.paint();
            }
            ("edit-shape", "change") => self.set_shape(value),
            (_, "input" | "change") if id.starts_with("edit-value-") => {
                let name = id.trim_start_matches("edit-value-");
                let Some(at) = VALUES.iter().position(|(v, _)| *v == name) else {
                    return false;
                };
                self.recipe.values[at] = value.parse().unwrap_or(0.0f64) as i32;
                self.paint();
            }
            (_, "pointerdown") if id.starts_with("edit-filter-") => {
                let at = id.trim_start_matches("edit-filter-").parse::<usize>().ok();
                let Some(at) = at.filter(|at| *at < FILTERS.len()) else {
                    return false;
                };
                self.recipe.filter = at;
                self.paint();
            }
            _ => return false,
        }
        true
    }

    /// Whether someone holds the crop, and should go on to do so wherever the pointer is
    pub fn is_held(&self) -> bool {
        self.held.is_some()
    }

    fn pointer(&mut self, kind: &str, props: &[Prop]) -> bool {
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        let Some(whole) = self.whole().filter(|_| self.tab == Tab::Crop) else {
            return false;
        };
        let shape = self
            .upright()
            .and_then(|size| crop::shaped(self.shape, size).1);
        match kind {
            "pointerdown" if at("button") == 0.0 => {
                let rect = whole.part(self.recipe.crop);
                self.held = crop::hit(rect, point, shape.is_some()).map(|handle| Held {
                    handle,
                    from: point,
                    crop: self.recipe.crop,
                });
                self.held.is_some()
            }
            "pointermove" => {
                let Some(held) = &self.held else {
                    let rect = whole.part(self.recipe.crop);
                    let handle = crop::hit(rect, point, shape.is_some());
                    self.cursor = handle.map_or("default", crop::cursor);
                    return false;
                };
                let by = (
                    (point.0 - held.from.0) / whole.width,
                    (point.1 - held.from.1) / whole.height,
                );
                self.recipe.crop = crop::drag(held.crop, held.handle, by, shape);
                true
            }
            "pointerup" | "pointercancel" => self.held.take().is_some(),
            _ => false,
        }
    }
}

// -- What it looks like ---------------------------------------------------------

pub fn tools(editor: &Editor) -> Vec<Part> {
    let name = name_of(&editor.file);
    let mut done = vec![val("tone", "accent"), flag("always")];
    flag_if(&mut done, "disabled", !editor.is_ready());
    let mut revert = Vec::new();
    flag_if(&mut revert, "disabled", editor.recipe.is_nothing());
    vec![
        titles::item("w", Some(&editor.file), &name, ""),
        tool("start-over", "", tr!("Revert to Original"), &revert),
        tool("cancel", "", tr!("Cancel"), &[flag("always")]),
        tool("done", "", tr!("Done"), &done),
    ]
}

/// What the rest is in, which stays as it is
pub fn frame(editor: &Editor, is_tight: bool) -> Part {
    // With little space, the tools are below the picture.
    let (class, side) = match is_tight {
        true => (
            "absolute inset-0 flex-col bg-surface rounded-b-concentric overflow-clip",
            "w-full h-[45%] shrink-0 border-t border-line-faint bg-raised",
        ),
        false => (
            "absolute inset-0 flex-row bg-surface rounded-b-concentric overflow-clip",
            "w-72 h-full shrink-0 border-s border-line-faint bg-raised",
        ),
    };
    let stage = match is_tight {
        true => "relative w-full flex-1 min-h-0 overflow-clip skin-canvas",
        false => "relative flex-1 min-w-0 h-full overflow-clip skin-canvas",
    };
    Part::new("view", "edit", |id, page| {
        page.view(id, class, |page| {
            let stage = [
                val("class", stage),
                val("touch-action", "none"),
                val(
                    "events",
                    "resize,pointerdown,pointermove,pointerup,pointercancel",
                ),
                val("cursor", editor.cursor),
            ];
            page.put_with("view", "edit-stage", &stage, |_| ());
            page.scroll(
                "edit-panel",
                side,
                "flex-col p-page gap-stack pb-safe",
                |_| (),
            );
        });
    })
}

/// The picture, and what is on it
pub fn stage(editor: &Editor) -> Vec<Part> {
    if editor.shown.is_none() || !editor.trouble.is_empty() {
        let text = match &*editor.trouble {
            "" => tr!("Loading…"),
            trouble => trouble,
        };
        return vec![Part::new("view", "edit-wait", |id, page| {
            let class = "absolute inset-0 flex-row items-center justify-center p-6";
            page.view(id, class, |page| {
                page.text("edit-wait-text", text, "text-sm text-fg-muted text-center");
            });
        })];
    }
    let mut parts = Vec::new();
    if let Some(shown) = &editor.shown {
        let space = (editor.space.0, editor.space.1);
        let margin = if shown.is_whole { WIDE } else { NARROW };
        let rect = Rect::fit(shown.size, space, margin);
        let picture = format!("$buf({})", editor.buffer());
        parts.push(Part::new("view", "edit-picture", |id, page| {
            let mut props = place(rect, "absolute pointer-events-none").to_vec();
            props.push(val("background-image", picture));
            page.put("view", id, &props);
        }));
    }
    if let Some(whole) = editor.whole().filter(|_| editor.tab == Tab::Crop) {
        parts.extend(cropping(whole, whole.part(editor.recipe.crop)));
    }
    parts
}

fn place(rect: Rect, class: &str) -> [Prop; 5] {
    let side = |length: f64| format!("{length:.1}");
    [
        val("class", class),
        val("left", side(rect.x)),
        val("top", side(rect.y)),
        val("width", side(rect.width.max(0.0))),
        val("height", side(rect.height.max(0.0))),
    ]
}

/// A shade on what goes away, and the edges of what stays
fn cropping(whole: Rect, crop: Rect) -> Vec<Part> {
    let shade = |name: &str, x: f64, y: f64, width: f64, height: f64| {
        let rect = Rect {
            x,
            y,
            width,
            height,
        };
        Part::new("view", format!("crop-{name}"), |id, page| {
            page.put(
                "view",
                id,
                &place(rect, "absolute bg-black/60 pointer-events-none"),
            );
        })
    };
    let (right, bottom) = (crop.x + crop.width, crop.y + crop.height);
    let mut parts = vec![
        shade("above", whole.x, whole.y, whole.width, crop.y - whole.y),
        shade(
            "below",
            whole.x,
            bottom,
            whole.width,
            whole.y + whole.height - bottom,
        ),
        shade("before", whole.x, crop.y, crop.x - whole.x, crop.height),
        shade(
            "after",
            right,
            crop.y,
            whole.x + whole.width - right,
            crop.height,
        ),
    ];
    parts.push(Part::new("view", "crop-frame", |id, page| {
        let class = "absolute border border-white pointer-events-none";
        page.put_with("view", id, &place(crop, class), |page| {
            // Thirds
            for (n, look) in [
                "left-1/3 top-0 w-px h-full",
                "left-2/3 top-0 w-px h-full",
                "top-1/3 left-0 h-px w-full",
                "top-2/3 left-0 h-px w-full",
            ]
            .iter()
            .enumerate()
            {
                let class = format!("absolute bg-white/40 {look}");
                page.view(&format!("crop-line-{n}"), &class, |_| ());
            }
            for (n, look) in [
                "-left-1 -top-1 border-l-4 border-t-4",
                "-right-1 -top-1 border-r-4 border-t-4",
                "-left-1 -bottom-1 border-l-4 border-b-4",
                "-right-1 -bottom-1 border-r-4 border-b-4",
            ]
            .iter()
            .enumerate()
            {
                let class = format!("absolute w-5 h-5 border-white {look}");
                page.view(&format!("crop-corner-{n}"), &class, |_| ());
            }
        });
    }));
    parts
}

pub fn panel(editor: &Editor) -> Vec<Part> {
    if !editor.is_ready() {
        return Vec::new();
    }
    let tabs = Part::new("segmented", "edit-tabs", |id, page| {
        let options = TABS.map(|(_, name, label)| format!("{name}={}", tr_now!(label)));
        let now = TABS.iter().find(|(tab, ..)| *tab == editor.tab);
        let props = [
            val("options", options.join("\n")),
            val("value", now.map_or("", |(_, name, _)| name)),
            val("label", tr!("Tools")),
            val("class", "w-full shrink-0"),
        ];
        page.put("segmented", id, &props);
    });
    let mut parts = vec![tabs];
    match editor.tab {
        Tab::Adjust => parts.extend(adjusting(editor)),
        Tab::Filters => parts.push(filters(editor)),
        Tab::Crop => parts.push(turning(editor)),
    }
    parts
}

fn slider(id: &str, label: &str, range: (f64, f64, f64), value: f64, page: &mut Page) {
    let mut props = vec![
        val("label", label),
        val("min", range.0.to_string()),
        val("max", range.1.to_string()),
        val("step", range.2.to_string()),
        val("value", value.to_string()),
        val("events", "input,change"),
        val("class", "w-full"),
    ];
    if range.0 < 0.0 {
        props.push(val("from", "0"));
    }
    page.put("slider", id, &props);
}

fn adjusting(editor: &Editor) -> Vec<Part> {
    let values = &editor.recipe.values;
    let is_enhanced = editor
        .loaded
        .as_ref()
        .is_some_and(|l| l.enhanced == *values);
    let enhance = Part::new("button", "do-enhance", |id, page| {
        let mut props = vec![
            // Translators: The verb, on a button: improves a photo automatically
            val("label", tr!("Enhance")),
            val("icon", "sf:wand.and.stars fd:tools-wizard"),
            val("class", "w-full shrink-0"),
        ];
        flag_if(&mut props, "pressed", is_enhanced);
        page.put("button", id, &props);
    });
    let sliders = Part::new("form-group", "edit-values", |id, page| {
        form::card(id, "", page, |page| {
            for ((name, label), value) in VALUES.iter().zip(values) {
                let id = format!("edit-value-{name}");
                form::plain_row(&format!("{id}-row"), page, |page| {
                    slider(
                        &id,
                        tr_now!(label),
                        (-100.0, 100.0, 1.0),
                        f64::from(*value),
                        page,
                    );
                });
            }
        });
    });
    let reset = Part::new("button", "do-reset-adjust", |id, page| {
        button(id, tr!("Reset Adjustments"), "", page);
    });
    vec![enhance, sliders, reset]
}

fn filters(editor: &Editor) -> Part {
    Part::new("view", "edit-filters", |id, page| {
        page.view(id, "w-full flex-row flex-wrap gap-2 shrink-0", |page| {
            for (i, filter) in FILTERS.iter().enumerate() {
                let is_on = editor.recipe.filter == i;
                let look = if is_on { "bg-selected" } else { "" };
                let class = format!("w-20 p-1 rounded-md flex-col items-center gap-1 {look}");
                page.press(&format!("edit-filter-{i}"), &class, |page| {
                    let mut props = vec![val(
                        "class",
                        "w-[72px] h-[72px] rounded overflow-clip bg-control pointer-events-none",
                    )];
                    let example = editor.examples.get(i);
                    props.extend(example.map(|e| e.prop("background-image")));
                    page.put("view", &format!("edit-example-{i}"), &props);
                    let class = "text-xs text-fg pointer-events-none";
                    page.text(
                        &format!("edit-filter-name-{i}"),
                        tr_now!(filter.label),
                        class,
                    );
                });
            }
        });
    })
}

fn turning(editor: &Editor) -> Part {
    Part::new("view", "edit-crop", |id, page| {
        page.view(id, "w-full flex-col gap-stack shrink-0", |page| {
            form::card("edit-crop-card", "", page, |page| {
                form::plain_row("edit-angle-row", page, |page| {
                    let range = (-STEEPEST, STEEPEST, 0.5);
                    slider(
                        "edit-angle",
                        tr!("Straighten"),
                        range,
                        editor.recipe.angle,
                        page,
                    );
                });
                form::row("edit-shape-r", tr!("Aspect ratio"), "", page, |page| {
                    let options =
                        SHAPES.map(|(name, label, _)| format!("{name}={}", tr_now!(label)));
                    let props = [
                        val("options", options.join("\n")),
                        val("value", editor.shape),
                        val("class", "w-28 shrink-0"),
                    ];
                    page.put("select", "edit-shape", &props);
                });
            });
            page.view("edit-turns", "w-full flex-row flex-wrap gap-2", |page| {
                button("do-left", tr!("Rotate Left"), "", page);
                button("do-right", tr!("Rotate Right"), "", page);
                // Translators: The verb: mirror a photo
                button("do-flip", tr!("Flip"), "", page);
            });
            page.view("edit-crop-reset", "w-full flex-row", |page| {
                button("do-reset-crop", tr!("Reset Crop"), "", page);
            });
        });
    })
}

/// Start to change a picture.
pub fn open(
    file: File,
    number: u64,
    recipe: Recipe,
    tell: impl Fn(News) -> bool + Send + 'static,
) -> Editor {
    let wishes = painter::start(file.to_path_buf(), tell);
    Editor::new(file, number, recipe, wishes)
}
