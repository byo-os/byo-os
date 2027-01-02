//! `annotation-view`: a picture, or a page of a document, that one can draw on.

use std::any::Any;
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};

use byo::Prop;
use byo_kit::icons::Picture;
use byo_kit::keys::is_shortcut;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

use crate::color::Color;
use crate::cx::{Answer, Cx, Item, Pictures};
use crate::ink;
use crate::marks::{self, History, Kind, Mark, Rect, Spot};
use crate::pdf::Document;
use crate::pixels::{self, Format};
use crate::{paint, paper, stamps};

const RED: Color = Color::new(0.9, 0.2, 0.17);
const YELLOW: Color = Color::new(1.0, 0.84, 0.0);

/// How many pixels the picture has, if the app doesn't say it
const DETAIL: f64 = 2000.0;

/// How close to a mark or a handle one has to be, in pixels of the screen
const NEAR: f64 = 8.0;
const HANDLE: f64 = 10.0;

/// Points that are closer than that say nothing new.
const STEP: f64 = 1.5;

/// How large the sheet for a signature is
const PAD: (f64, f64) = (328.0, 140.0);

/// All tools, with their icons, in the groups that they are shown in. A mark is made with the tool of its name.
static TOOLS: [&[(&str, &str, &str)]; 4] = [
    &[
        (
            "select",
            "sf:cursorarrow fd:edit-select",
            tr_later!("Select"),
        ),
        ("pen", "sf:pencil.tip fd:draw-freehand", tr_later!("Pen")),
        (
            "marker",
            "sf:highlighter fd:draw-highlight",
            tr_later!("Highlighter"),
        ),
        ("eraser", "sf:eraser fd:draw-eraser", tr_later!("Eraser")),
    ],
    &[
        ("line", "sf:line.diagonal fd:draw-line", tr_later!("Line")),
        (
            "arrow",
            "sf:arrow.up.right fd:draw-arrow",
            tr_later!("Arrow"),
        ),
        (
            "rect",
            "sf:rectangle fd:draw-rectangle",
            tr_later!("Rectangle"),
        ),
        ("oval", "sf:circle fd:draw-ellipse", tr_later!("Oval")),
    ],
    &[
        ("text", "sf:textformat fd:draw-text", tr_later!("Text")),
        (
            "note",
            "sf:note.text fd:note",
            tr_later!("annotation", "Note"),
        ),
        (
            "number",
            "sf:1.circle fd:draw-number",
            trc_later!("mark", "Number"),
        ),
        (
            "signature",
            "sf:signature fd:document-sign",
            tr_later!("Signature"),
        ),
    ],
    &[
        // Translators: A tool that makes a part of a picture unreadable
        ("blur", "sf:drop.halffull fd:blurfx", tr_later!("Blur")),
        (
            "pixels",
            "sf:mosaic fd:pixelart-trace",
            // Translators: A tool that hides a part of a picture under large squares
            tr_later!("Pixelate"),
        ),
        (
            "cover",
            "sf:rectangle.fill fd:draw-rectangle-filled",
            // Translators: The verb: a tool that covers a part of a picture with black
            tr_later!("Black Out"),
        ),
    ],
];

/// How much of what an app was told is remembered, as many never say it back
const MOST_TOLD: usize = 64;

/// Lines, as the options of a `select`
fn widths() -> String {
    let all = [
        (1, tr!("Hairline")),
        (2, tr!("Thin")),
        // Translators: How wide a line is
        (4, trc!("line", "Medium")),
        (8, tr!("Thick")),
        (16, tr!("Very thick")),
    ];
    all.map(|(width, label)| format!("{width}={label}"))
        .join("\n")
}

/// What the file has
struct Base {
    picture: Picture,
    /// In the units of marks
    size: (f64, f64),
    marks: Vec<Mark>,
    pages: usize,
    is_document: bool,
}

struct Loaded(Source, Result<Base, String>);
struct Saved(u64, Result<(PathBuf, bool), String>);

/// What is shown. If any of it is different, it has to be read again.
#[derive(Debug, Clone, Default, PartialEq)]
struct Source {
    path: PathBuf,
    kind: String,
    page: u32,
    modified: String,
    detail: u32,
}

impl Source {
    fn parse(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default().to_owned();
        let detail = number(props, "detail").unwrap_or(DETAIL);
        Self {
            path: PathBuf::from(text("path")),
            kind: text("type"),
            page: number(props, "page").map_or(1, |p| (p as u32).max(1)),
            modified: text("modified"),
            detail: detail.clamp(256.0, 6000.0) as u32,
        }
    }

    fn is_document(&self) -> bool {
        is_document(&self.path, &self.kind)
    }
}

fn is_document(path: &Path, kind: &str) -> bool {
    match kind {
        "" => path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf")),
        kind => kind == "application/pdf",
    }
}

fn load(source: &Source) -> Result<Base, String> {
    if !source.is_document() {
        let picture = pixels::read(&source.path, u32::MAX)?;
        let size = (f64::from(picture.width), f64::from(picture.height));
        return Ok(Base {
            picture: picture.shrink(source.detail),
            size,
            marks: Vec::new(),
            pages: 1,
            is_document: false,
        });
    }
    let data = std::fs::read(&source.path)
        .map_err(|e| tr!("This file can’t be opened: {error}", error = e))?;
    let one = stamps::single(&data, source.page)?;
    let picture = paper::draw(&one, source.detail)?;
    let document = Document::read(data)?;
    let sheet = stamps::sheet(&document, source.page)?;
    Ok(Base {
        picture,
        size: stamps::size(&sheet),
        marks: stamps::read(&document, &sheet),
        pages: document.sheets().len(),
        is_document: true,
    })
}

/// Write a file with these marks. Returns whether they can't be changed any more, as they are part of a picture.
fn save(
    source: &Source,
    to: &Path,
    format: Option<Format>,
    pages: &BTreeMap<u32, Vec<Mark>>,
) -> Result<bool, String> {
    let (data, is_flattened) = if source.is_document() {
        let data = std::fs::read(&source.path)
            .map_err(|e| tr!("This file can’t be opened: {error}", error = e))?;
        stamps::save(&data, pages, paper::draw)?
    } else {
        let format = format.or_else(|| Format::of(to));
        let format = format.ok_or(tr!("Images can only be saved as PNG, JPEG or WebP"))?;
        let about = pixels::about(&source.path);
        if about.is_animated && to == source.path {
            return Err(tr!("Animated images can only be saved as a copy").into());
        }
        let mut picture = pixels::read(&source.path, u32::MAX)?;
        if let Some(marks) = pages.get(&1) {
            paint::flatten(&mut picture, marks, 1.0);
        }
        (pixels::encode(&picture, format, about.profile)?, true)
    };
    byo_kit::files::write(to, &data)
        .map_err(|e| tr!("The file can’t be saved: {error}", error = e))?;
    Ok(is_flattened)
}

/// A prop of the app only counts if it says something else than before, as people can change it, too.
#[derive(Default)]
struct Given(HashMap<&'static str, Option<String>>);

impl Given {
    fn news<'a>(&mut self, name: &'static str, props: &'a [Prop]) -> Option<&'a str> {
        let value = get(props, name);
        let old = self.0.insert(name, value.map(str::to_owned));
        let is_same = old.is_some_and(|o| o.as_deref() == value);
        value.filter(|_| !is_same)
    }
}

/// What the pointer does while its button is held
enum Held {
    Draw(Mark),
    Erase,
    Move {
        from: Spot,
        mark: Mark,
    },
    /// A corner, or an end of a line, by its number
    Resize {
        corner: usize,
        mark: Mark,
    },
}

struct Editing {
    number: u64,
    /// What was in it at first
    text: String,
}

/// Where someone writes a signature
#[derive(Default)]
struct Pad {
    strokes: Vec<Vec<Spot>>,
    /// Where on the page to put it
    at: Option<Spot>,
}

pub struct Annotate {
    number: u64,
    object: String,
    source: Source,
    given: Given,
    class: String,
    has_tools: bool,
    is_read_only: bool,
    base: Option<Base>,
    error: Option<String>,
    /// Marks from the app, or from before a crash, for when it is loaded
    waiting: Option<Vec<Mark>>,
    marks: Vec<Mark>,
    /// What the app was told, and hasn't said back yet
    told: VecDeque<String>,
    history: History,
    tool: String,
    color: Color,
    marker: Color,
    /// In the units of marks, times [`Self::unit`]
    width: f64,
    is_filled: bool,
    selected: Option<u64>,
    /// Whether the app knows that something is
    has_told_selected: bool,
    held: Option<Held>,
    editing: Option<Editing>,
    pad: Option<Pad>,
    space: (f64, f64),
    /// Someone is still choosing a color for what is selected.
    is_coloring: bool,
    pictures: Pictures,
    names: HashMap<u64, (Mark, String)>,
    /// The bar and what is around the page
    outer: Parts,
    root: Vec<Prop>,
    /// What is on the page
    inner: Parts,
}

/// Where the corners of a rectangle are, or the ends of a line
fn handles(mark: &Mark) -> Vec<Spot> {
    if mark.kind.is_line() {
        return vec![mark.first(), mark.last()];
    }
    let [left, top, width, height] = mark.frame();
    let (right, bottom) = (left + width, top + height);
    [(left, top), (right, top), (left, bottom), (right, bottom)]
        .map(|(x, y)| Spot::new(x, y))
        .into()
}

/// Move a corner to a point. The one across from it stays.
fn resized(mark: &Mark, corner: usize, to: Spot, is_even: bool) -> Mark {
    let mut new = mark.clone();
    if mark.kind.is_line() {
        let stroke = new.strokes.first_mut().map(|s| s.as_mut_slice());
        if let Some(spot) = stroke.and_then(|s| s.get_mut(corner)) {
            *spot = Spot {
                press: spot.press,
                ..to
            };
        }
        return new;
    }
    let frame = mark.frame();
    let all = handles(mark);
    let across = all[3 - corner.min(3)];
    let least = 4.0;
    let mut width = (to.x - across.x).abs().max(least);
    let mut height = (to.y - across.y).abs().max(least);
    let keeps_shape =
        is_even || mark.kind.has_text() || matches!(mark.kind, Kind::Number | Kind::Signature);
    if keeps_shape && frame[2] > 0.0 && frame[3] > 0.0 {
        let scale = (width / frame[2]).max(height / frame[3]);
        (width, height) = (frame[2] * scale, frame[3] * scale);
    }
    let left = if corner % 2 == 0 {
        across.x - width
    } else {
        across.x
    };
    let top = if corner < 2 {
        across.y - height
    } else {
        across.y
    };
    new.fit_into(frame, [left, top, width, height]);
    new
}

fn signature_path() -> PathBuf {
    crate::saved::folder().join("signature.txt")
}

/// So many times larger than on the screen: in steps, so that not all pictures are made again for each pixel
fn sharpness(scale: f64) -> f64 {
    ((scale * 2.0).max(0.01).log2() * 2.0).ceil().exp2().sqrt()
}

impl Annotate {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            number,
            object: object.to_owned(),
            source: Source::default(),
            given: Given::default(),
            class: String::new(),
            has_tools: false,
            is_read_only: false,
            base: None,
            error: None,
            waiting: None,
            marks: Vec::new(),
            told: VecDeque::new(),
            history: History::default(),
            tool: "select".into(),
            color: RED,
            marker: YELLOW,
            width: 4.0,
            is_filled: false,
            selected: None,
            has_told_selected: false,
            held: None,
            editing: None,
            pad: None,
            space: (0.0, 0.0),
            is_coloring: false,
            pictures: Pictures::default(),
            names: HashMap::new(),
            outer: Parts::default(),
            root: Vec::new(),
            inner: Parts::default(),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    /// Where the page is on the stage, and how large one of its units is
    fn place(&self) -> Option<(f64, f64, f64)> {
        let (width, height) = self.base.as_ref()?.size;
        if self.space.0 < 1.0 || self.space.1 < 1.0 || width <= 0.0 || height <= 0.0 {
            return None;
        }
        let scale = (self.space.0 / width).min(self.space.1 / height);
        let left = (self.space.0 - width * scale) / 2.0;
        let top = (self.space.1 - height * scale) / 2.0;
        Some((left, top, scale))
    }

    /// A line that is one wide looks the same on small and large pages.
    fn unit(&self) -> f64 {
        let size = self.base.as_ref().map_or((1000.0, 1000.0), |b| b.size);
        (size.0.max(size.1) / 1000.0).max(0.2)
    }

    fn color_now(&self) -> Color {
        let selected = self.selected.and_then(|n| self.mark(n));
        match selected {
            Some(mark) => mark.color,
            None if self.tool == "marker" => self.marker,
            None => self.color,
        }
    }

    fn mark(&self, number: u64) -> Option<&Mark> {
        self.marks.iter().find(|m| m.number == number)
    }

    fn can_edit(&self) -> bool {
        !self.is_read_only && self.base.is_some()
    }

    // -- Drawing ----------------------------------------------------------------

    fn root(&self) -> Vec<Prop> {
        let class = match self.class.is_empty() {
            true => "w-full h-full",
            false => &self.class,
        };
        vec![val("class", format!("relative flex-col {class}"))]
    }

    /// The bar, the page without what is on it, and the sheet for a signature
    fn outer(&mut self, cx: &Cx, inside: Vec<Part>) -> Vec<Part> {
        let mut parts = Vec::new();
        parts.extend((self.has_tools && !self.is_read_only).then(|| self.draw_bar()));
        parts.push(self.draw_stage(inside));
        parts.extend(self.draw_pad(cx));
        parts
    }

    fn draw_stage(&self, inside: Vec<Part>) -> Part {
        let place = self.place();
        let size = self.base.as_ref().map_or((0.0, 0.0), |b| b.size);
        let error = self.error.clone();
        let sheet = self.id("sheet");
        let can_edit = self.can_edit();
        let cursor = match &*self.tool {
            "select" => "default",
            "text" | "note" => "text",
            _ => "crosshair",
        };
        Part::new("view", self.id("stage"), |id, page| {
            let class = "relative w-full flex-1 min-h-0 overflow-clip";
            let mut props = vec![val("class", class)];
            if can_edit {
                let events =
                    "resize,pointerdown,pointermove,pointerup,pointercancel,dblclick,keydown";
                props.extend([
                    val("events", events),
                    val("cursor", cursor),
                    flag("focusable"),
                    flag("focus-enter"),
                ]);
            } else {
                props.push(val("events", "resize"));
            }
            page.put_with("view", id, &props, |page| {
                let (left, top, scale) = place.unwrap_or_default();
                let props = [
                    val("class", "absolute overflow-clip pointer-events-none"),
                    val("left", format!("{left:.2}")),
                    val("top", format!("{top:.2}")),
                    val("width", format!("{:.2}", size.0 * scale)),
                    val("height", format!("{:.2}", size.1 * scale)),
                ];
                page.put_with("view", &sheet, &props, |page| {
                    inside.into_iter().for_each(|part| part.draw(page));
                });
                if let Some(error) = error {
                    let class = "absolute inset-0 items-center justify-center p-4";
                    page.view(&format!("{id}-error"), class, |page| {
                        let class = "text-sm text-fg-muted text-center";
                        page.text(&format!("{id}-why"), &error, class);
                    });
                }
            });
        })
    }

    fn draw_bar(&self) -> Part {
        let is_disabled = !self.can_edit();
        let (can_undo, can_redo) = self.history.can();
        let selected = self.selected.and_then(|n| self.mark(n));
        let is_filled = selected.map_or(self.is_filled, |m| m.is_filled);
        let color = self.color_now().hex();
        let part = |name: &str| self.id(name);
        let button =
            |page: &mut Page, name: &str, icon: &str, label: &str, flags: &[(&str, bool)]| {
                let mut props = vec![val("icon", icon), val("label", label)];
                for (name, is_set) in flags {
                    flag_if(&mut props, name, *is_set);
                }
                page.put("button", &part(name), &props);
            };
        // What there is no space for goes into a menu, those with the lowest priority first.
        let group = |label: &str, priority: i32| {
            vec![
                val("size", "sm"),
                val("label", label),
                val("priority", priority.to_string()),
            ]
        };
        Part::new("toolbar", self.id("bar"), |id, page| {
            let class = [val("class", "w-full h-12 px-2 shrink-0")];
            page.put_with("toolbar", id, &class, |page| {
                let space = [flag("flexible")];
                page.put("toolbar-space", &format!("{id}-before"), &space);
                let abouts = [
                    // Translators: The activity, not a picture: a group of tools
                    (tr!("Drawing"), 4),
                    (tr!("Shapes"), 1),
                    (tr!("Text"), 2),
                    // Translators: Tools that hide parts of a picture or document, such as with a black bar
                    (tr!("Redaction"), 0),
                ];
                for (i, (tools, (label, priority))) in TOOLS.iter().zip(abouts).enumerate() {
                    let props = group(label, priority);
                    page.put_with("button-group", &format!("{id}-tools{i}"), &props, |page| {
                        for (name, icon, label) in *tools {
                            let flags =
                                [("selected", self.tool == *name), ("disabled", is_disabled)];
                            button(page, &format!("tool-{name}"), icon, tr_now!(label), &flags);
                        }
                    });
                }
                let bubble = val("variant", "bubble");
                let mut props = vec![
                    val("value", &*color),
                    flag("alpha"),
                    val("label", tr!("Color")),
                    bubble.clone(),
                ];
                flag_if(&mut props, "disabled", is_disabled);
                let item = [val("label", tr!("Color")), val("priority", "5")];
                page.put_with("toolbar-item", &format!("{id}-color"), &item, |page| {
                    page.put("color-well", &part("color"), &props);
                });
                let mut props = vec![
                    val("options", widths()),
                    val("value", self.width.to_string()),
                    val("label", tr!("Line Width")),
                    bubble,
                ];
                flag_if(&mut props, "disabled", is_disabled);
                let item = [val("label", tr!("Line Width")), val("priority", "5")];
                page.put_with("toolbar-item", &format!("{id}-width"), &item, |page| {
                    page.put("select", &part("width"), &props);
                });
                let props = group(tr!("Filled Shapes"), 1);
                page.put_with("button-group", &format!("{id}-fill"), &props, |page| {
                    let icon = "sf:square.fill fd:fill-color";
                    let flags = [("selected", is_filled), ("disabled", is_disabled)];
                    button(page, "do-fill", icon, tr!("Filled Shapes"), &flags);
                });
                let mut props = group(tr!("Undo"), 3);
                props.push(flag("separators"));
                page.put_with("button-group", &format!("{id}-past"), &props, |page| {
                    let undo = "sf:arrow.uturn.backward fd:edit-undo";
                    button(
                        page,
                        "do-undo",
                        undo,
                        tr!("Undo"),
                        &[("disabled", !can_undo)],
                    );
                    let redo = "sf:arrow.uturn.forward fd:edit-redo";
                    button(
                        page,
                        "do-redo",
                        redo,
                        tr!("Redo"),
                        &[("disabled", !can_redo)],
                    );
                    let bin = "sf:trash fd:edit-delete";
                    button(
                        page,
                        "do-delete",
                        bin,
                        tr!("Delete"),
                        &[("disabled", selected.is_none())],
                    );
                });
                if self.tool == "signature" {
                    let mut props = group(tr!("New Signature…"), 3);
                    props.push(val("icon", "sf:plus fd:list-add"));
                    page.put("button", &part("do-sign"), &props);
                }
                page.put("toolbar-space", &format!("{id}-after"), &space);
            });
        })
    }

    fn draw_pad(&mut self, cx: &Cx) -> Option<Part> {
        let pad = self.pad.as_ref()?;
        let mark = Mark::new(Kind::Signature, pad.strokes.clone(), Color::BLACK, 3.0);
        let name = format!("pad {}", marks::write_one(&mark));
        let is_empty = pad.strokes.is_empty();
        let area = [0.0, 0.0, PAD.0, PAD.1];
        let make = || paint::picture(&ink::shapes(&mark), area, 2.0);
        let image = self.pictures.get(&cx.out, &name, make);
        let part = |name: &str| format!("p{}-{name}", self.number);
        Some(Part::new("view", part("pad"), |id, page| {
            let props = [
                val(
                    "class",
                    "absolute inset-0 items-center justify-center bg-black/30",
                ),
                val("events", "pointerdown,keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                let class =
                    "flex-col gap-3 p-card rounded-xl border border-line-faint bg-raised shadow-xl";
                page.view(&part("pad-box"), class, |page| {
                    let class = "text-sm text-fg-muted";
                    page.text(&part("pad-title"), tr!("Sign here"), class);
                    let props = [
                        val("class", "rounded-lg border border-line bg-white"),
                        val("width", PAD.0.to_string()),
                        val("height", PAD.1.to_string()),
                        val("events", "pointerdown,pointermove,pointerup,pointercancel"),
                        val("cursor", "crosshair"),
                        image,
                    ];
                    page.put("view", &part("pad-paper"), &props);
                    page.view(
                        &part("pad-foot"),
                        "flex-row justify-end gap-buttons",
                        |page| {
                            page.put("button", &part("pad-clear"), &[val("label", tr!("Clear"))]);
                            page.put(
                                "button",
                                &part("pad-cancel"),
                                &[val("label", tr!("Cancel"))],
                            );
                            let mut props =
                                vec![val("label", tr!("Done")), val("variant", "primary")];
                            flag_if(&mut props, "disabled", is_empty);
                            page.put("button", &part("pad-done"), &props);
                        },
                    );
                });
            });
        }))
    }

    /// A name for the picture of a mark that only depends on what it looks like, not on where it is
    fn name_of(&mut self, mark: &Mark) -> String {
        if let Some((_, name)) = self.names.get(&mark.number).filter(|(m, _)| m == mark) {
            return name.clone();
        }
        let [left, top, ..] = mark.bounds();
        let mut moved = mark.clone();
        moved.shift(-left, -top);
        let name = marks::write_one(&moved);
        self.names.insert(mark.number, (mark.clone(), name.clone()));
        name
    }

    fn inner(&mut self, cx: &Cx) -> Vec<Part> {
        let Some((_, _, scale)) = self.place() else {
            return Vec::new();
        };
        let Some((size, base_scale)) = self
            .base
            .as_ref()
            .map(|b| (b.size, f64::from(b.picture.width) / b.size.0))
        else {
            return Vec::new();
        };
        let number = self.number;
        let image_at = |name: String, [x, y, w, h]: Rect, image: Prop| {
            Part::new("view", format!("p{number}-{name}"), |id, page| {
                let props = [
                    val("class", "absolute pointer-events-none"),
                    val("left", format!("{:.2}", x * scale)),
                    val("top", format!("{:.2}", y * scale)),
                    val("width", format!("{:.2}", w * scale)),
                    val("height", format!("{:.2}", h * scale)),
                    image,
                ];
                page.put("view", id, &props);
            })
        };
        let mut parts = Vec::new();
        if let Some(base) = &self.base {
            let source = &self.source;
            let name = format!(
                "base {} {} {}",
                source.path.display(),
                source.page,
                source.modified
            );
            let name = format!("{name} {}", source.detail);
            let image = self.pictures.get(&cx.out, &name, || base.picture.clone());
            parts.push(image_at("base".into(), [0.0, 0.0, size.0, size.1], image));
        }
        let held = match &self.held {
            Some(Held::Move { mark, .. } | Held::Resize { mark, .. }) => Some(mark.number),
            _ => None,
        };
        let edited = self.editing.as_ref().map(|e| e.number);
        let mut marks = self.marks.clone();
        // Someone is making it.
        let live = match &self.held {
            Some(Held::Draw(mark)) => Some(mark.clone()),
            _ => None,
        };
        marks.extend(live.iter().filter(|m| !m.kind.is_stroke()).cloned());
        // Whatever hides something is always directly above the page.
        marks.sort_by_key(|m| !m.kind.hides());
        for mark in marks.iter().filter(|m| Some(m.number) != edited) {
            let id = format!("m{}", mark.number);
            if mark.kind.hides() {
                let is_new = live.as_ref().is_some_and(|l| l.number == mark.number);
                if is_new || held == Some(mark.number) {
                    // What it looks like takes a moment to find out.
                    let frame = mark.frame();
                    parts.push(outline(
                        &format!("p{number}-{id}"),
                        frame,
                        scale,
                        "bg-black/50",
                    ));
                    continue;
                }
                let name = format!("hide {} {}", self.source.detail, marks::write_one(mark));
                let Some(base) = &self.base else {
                    continue;
                };
                let place = mark.frame();
                let make = || match paint::hidden(mark, &base.picture, base_scale) {
                    Some((_, picture)) => picture,
                    None => paint::picture(&[], [0.0, 0.0, 1.0, 1.0], 1.0),
                };
                let image = self.pictures.get(&cx.out, &name, make);
                // It has whole pixels of the picture.
                let edge = |at: f64, most: f64| (at * base_scale).clamp(0.0, most * base_scale);
                let (left, top) = (
                    edge(place[0], size.0).floor(),
                    edge(place[1], size.1).floor(),
                );
                let right = edge(place[0] + place[2], size.0).ceil();
                let bottom = edge(place[1] + place[3], size.1).ceil();
                let place = [left, top, right - left, bottom - top].map(|n| n / base_scale);
                parts.push(image_at(id, place, image));
                continue;
            }
            let sharp = sharpness(scale);
            let [left, top, width, height] = mark.bounds();
            // Only whole pixels, so that nothing is stretched
            let whole = |length: f64| (length * sharp).ceil().max(1.0) / sharp;
            let area = [left, top, whole(width), whole(height)];
            let name = format!("{sharp:.3} {}", self.name_of(mark));
            let make = || paint::picture(&ink::shapes(mark), area, sharp);
            let image = self.pictures.get(&cx.out, &name, make);
            parts.push(image_at(id, area, image));
        }
        if let Some(mark) = live.as_ref().filter(|m| m.kind.is_stroke()) {
            parts.push(self.draw_live(mark, scale, cx));
        }
        if let Some(mark) = self
            .selected
            .filter(|_| edited.is_none())
            .and_then(|n| self.mark(n))
        {
            parts.push(self.draw_selection(mark, scale));
        }
        parts.extend(self.draw_field(scale));
        self.names
            .retain(|n, _| marks.iter().any(|m| m.number == *n));
        parts
    }

    /// A line that is being drawn. Only its end changes, so only that is sent.
    fn draw_live(&mut self, mark: &Mark, scale: f64, cx: &Cx) -> Part {
        let sharp = sharpness(scale);
        let alpha = match mark.kind {
            Kind::Marker => mark.color.a * ink::MARKER,
            _ => mark.color.a,
        };
        let mut images = Vec::new();
        for (about, shape) in ink::pieces(mark) {
            let [left, top, width, height] = about.bounds();
            let more = mark.width;
            let whole = |length: f64| ((length + 2.0 * more) * sharp).ceil() / sharp;
            let area = [left - more, top - more, whole(width), whole(height)];
            let name = format!("live {sharp:.3} {}", marks::write_one(&about));
            let make = || paint::picture(&[shape], area, sharp);
            images.push((area, self.pictures.get(&cx.out, &name, make)));
        }
        Part::new("view", self.id("live"), |id, page| {
            // One doesn't see where the pieces overlap.
            let class = format!("absolute inset-0 pointer-events-none opacity-[{alpha:.2}]");
            page.view(id, &class, |page| {
                for (i, ([x, y, w, h], image)) in images.into_iter().enumerate() {
                    let props = [
                        val("class", "absolute"),
                        val("left", format!("{:.2}", x * scale)),
                        val("top", format!("{:.2}", y * scale)),
                        val("width", format!("{:.2}", w * scale)),
                        val("height", format!("{:.2}", h * scale)),
                        image,
                    ];
                    page.put("view", &format!("{id}-{i}"), &props);
                }
            });
        })
    }

    fn draw_selection(&self, mark: &Mark, scale: f64) -> Part {
        let [x, y, w, h] = mark.frame().map(|n| n * scale);
        let is_line = mark.kind.is_line();
        let dots = handles(mark);
        Part::new("view", self.id("selection"), |id, page| {
            page.view(id, "absolute inset-0 pointer-events-none", |page| {
                if !is_line {
                    let props = [
                        val("class", "absolute border border-accent"),
                        val("left", format!("{x:.2}")),
                        val("top", format!("{y:.2}")),
                        val("width", format!("{w:.2}")),
                        val("height", format!("{h:.2}")),
                    ];
                    page.put("view", &format!("{id}-frame"), &props);
                }
                for (i, dot) in dots.iter().enumerate() {
                    let at = |place: f64| format!("{:.2}", place * scale - HANDLE / 2.0);
                    let props = [
                        val(
                            "class",
                            "absolute rounded-full rounded-always bg-white border-2 border-accent shadow",
                        ),
                        val("left", at(dot.x)),
                        val("top", at(dot.y)),
                        val("width", HANDLE.to_string()),
                        val("height", HANDLE.to_string()),
                    ];
                    page.put("view", &format!("{id}-dot{i}"), &props);
                }
            });
        })
    }

    /// Where the text of a mark is typed
    fn draw_field(&self, scale: f64) -> Option<Part> {
        let editing = self.editing.as_ref()?;
        let mark = self.mark(editing.number)?;
        let is_note = mark.kind == Kind::Note;
        let [x, y, w, h] = mark.frame().map(|n| n * scale);
        let letters = mark.width * scale;
        let space = if is_note {
            letters * marks::NOTE_SPACE
        } else {
            0.0
        };
        // There is always room for the next letter.
        let more = if is_note { 0.0 } else { letters * 3.0 };
        let hex = match is_note {
            true => "#211f14".to_owned(),
            false => mark.color.with_alpha(1.0).hex(),
        };
        // Each mark has its own, so that nothing that is said about one ends up in another.
        let field = self.id(&format!("field{}", mark.number));
        Some(Part::new(
            "view",
            self.id(&format!("edit{}", mark.number)),
            |id, page| {
                let look = match is_note {
                    true => "bg-[#fff199]",
                    false => "border-b border-accent",
                };
                let props = [
                    val(
                        "class",
                        format!("absolute p-[{space:.1}px] pointer-events-auto {look}"),
                    ),
                    val("left", format!("{x:.2}")),
                    val("top", format!("{y:.2}")),
                    val("width", format!("{:.2}", w + more)),
                    val("height", format!("{h:.2}")),
                ];
                page.put_with("view", id, &props, |page| {
                    let props = [
                        val("value", &*editing.text),
                        flag("multiline"),
                        val("variant", "plain"),
                        val("events", "input,change"),
                        val("class", "w-full h-full"),
                        val(
                            "text-class",
                            format!("text-[{letters:.1}px] leading-[1.3] text-[{hex}]"),
                        ),
                    ];
                    page.put("text-field", &field, &props);
                });
            },
        ))
    }

    fn redraw(&mut self, cx: &mut Cx) {
        self.pictures.begin();
        let root = self.root();
        let outer = self.outer(cx, Vec::new());
        let inner = self.inner(cx);
        let (root_id, sheet) = (self.id("root"), self.id("sheet"));
        let mut page = Page::new(());
        if root != self.root {
            page.put("view", &root_id, &root);
            self.root = root;
        }
        self.outer.update(&root_id, outer, &mut page);
        self.inner.update(&sheet, inner, &mut page);
        page.send(&cx.out);
        self.pictures.end(&cx.out);
        let has_selected = self.selected.is_some();
        if has_selected != self.has_told_selected {
            self.has_told_selected = has_selected;
            let mut props = Vec::new();
            flag_if(&mut props, "selected", has_selected);
            cx.emit("select", &self.object, &props);
        }
    }

    // -- Files --------------------------------------------------------------------

    fn read(&mut self, cx: &Cx) {
        let source = self.source.clone();
        cx.work(self.number, move |_| {
            let base = match source.path.as_os_str().is_empty() {
                true => Err(tr!("No file is open").to_owned()),
                false => load(&source),
            };
            Loaded(source, base)
        });
    }

    fn loaded(&mut self, base: Result<Base, String>, cx: &mut Cx) {
        match base {
            Ok(mut base) => {
                let own = std::mem::take(&mut base.marks);
                let has_own = !own.is_empty();
                let data = marks::write(self.source.page, &own);
                if let Some(marks) = self.waiting.take() {
                    self.marks = marks;
                } else if self.base.is_none() {
                    self.marks = own;
                }
                let kind = if base.is_document {
                    "application/pdf"
                } else {
                    "image"
                };
                let mut about = vec![
                    val("kind", kind),
                    val("pages", base.pages.to_string()),
                    val("width", base.size.0.round().to_string()),
                    val("height", base.size.1.round().to_string()),
                ];
                about.extend(has_own.then(|| val("data", data)));
                self.base = Some(base);
                self.error = None;
                cx.emit("load", &self.object, &about);
            }
            Err(error) => {
                cx.emit("load", &self.object, &[val("error", &*error)]);
                self.base = None;
                self.error = Some(error);
            }
        }
    }

    /// The ID of what is kept for after a crash
    fn state(&self) -> String {
        let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        let name: String = self
            .object
            .chars()
            .map(|c| if is_plain(c) { c } else { '-' })
            .collect();
        format!("marks-{name}")
    }

    fn keep(&self, cx: &Cx) {
        let props = [
            val("for", &*self.object),
            val("path", self.source.path.to_string_lossy()),
            val("page", self.source.page.to_string()),
            val("data", marks::write(self.source.page, &self.marks)),
        ];
        cx.page(|page| page.put("state", &self.state(), &props));
    }

    /// Something was changed, and is done.
    fn changed(&mut self, cx: &mut Cx) {
        self.is_coloring = false;
        self.tell(false, cx);
    }

    fn tell(&mut self, is_unfinished: bool, cx: &mut Cx) {
        let data = marks::write(self.source.page, &self.marks);
        if self.told.len() >= MOST_TOLD {
            self.told.pop_front();
        }
        self.told.push_back(data.clone());
        let mut props = vec![val("data", data)];
        flag_if(&mut props, "unfinished", is_unfinished);
        let (can_undo, can_redo) = self.history.can();
        flag_if(&mut props, "undo", can_undo);
        flag_if(&mut props, "redo", can_redo);
        cx.emit("change", &self.object, &props);
        self.keep(cx);
    }

    fn save(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) {
        self.finish_text(cx);
        let mut pages = marks::read(get(props, "data").unwrap_or_default());
        if self.base.is_some() {
            pages.insert(self.source.page, self.marks.clone());
        }
        let source = self.source.clone();
        let format = get(props, "format").and_then(Format::parse);
        let to = get(props, "to").map(PathBuf::from);
        let to = to.unwrap_or_else(|| {
            let ending = match source.is_document() {
                true => "pdf",
                false => format
                    .or_else(|| Format::of(&source.path))
                    .unwrap_or(Format::Png)
                    .ending(),
            };
            pixels::temporary(ending)
        });
        cx.work(self.number, move |_| {
            let done = match to.is_absolute() {
                true => save(&source, &to, format, &pages),
                false => Err(tr!("The path has to be absolute").to_owned()),
            };
            Saved(seq, done.map(|is_flattened| (to, is_flattened)))
        });
    }

    fn saved(&mut self, seq: u64, result: Result<(PathBuf, bool), String>, cx: &mut Cx) {
        let (path, is_flattened) = match result {
            Ok(done) => done,
            Err(error) => return cx.respond("save", seq, &[val("error", error)]),
        };
        let mut props = vec![val("path", path.to_string_lossy())];
        flag_if(&mut props, "flattened", is_flattened);
        cx.respond("save", seq, &props);
        cx.page(|page| page.remove("state", &self.state()));
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        if is_flattened && real(&path) == real(&self.source.path) {
            // The marks are in the file now, and would be there twice.
            self.start_anew();
            self.read(cx);
        }
    }

    /// Forget everything about what was open.
    fn start_anew(&mut self) {
        self.base = None;
        self.error = None;
        self.marks.clear();
        self.told.clear();
        self.waiting = None;
        self.history = History::default();
        self.selected = None;
        self.held = None;
        self.editing = None;
        self.pad = None;
        self.names.clear();
    }

    // -- What people do -------------------------------------------------------------

    fn set_tool(&mut self, tool: &str, cx: &mut Cx) -> bool {
        let is_known = TOOLS.iter().flat_map(|g| g.iter()).any(|t| t.0 == tool);
        if !is_known || self.tool == tool {
            return false;
        }
        self.finish_text(cx);
        tool.clone_into(&mut self.tool);
        self.selected = None;
        true
    }

    /// Change what is selected. `is_done` is false while someone still chooses.
    fn change_selected(&mut self, is_done: bool, f: impl FnOnce(&mut Mark), cx: &mut Cx) {
        let Some(number) = self.selected else {
            return;
        };
        if !self.is_coloring {
            self.history.note(&self.marks);
        }
        self.is_coloring = !is_done;
        if let Some(mark) = self.marks.iter_mut().find(|m| m.number == number) {
            f(mark);
        }
        if is_done && !self.history.forget(&self.marks) {
            self.changed(cx);
        }
    }

    fn set_color(&mut self, color: Color, is_done: bool, cx: &mut Cx) {
        match (self.selected.is_some(), &*self.tool) {
            (true, _) => self.change_selected(is_done, |mark| mark.color = color, cx),
            (_, "marker") => self.marker = color,
            _ => self.color = color,
        }
    }

    /// For new marks, and the one that is selected
    fn set_width(&mut self, width: f64, cx: &mut Cx) {
        if !width.is_finite() {
            return;
        }
        self.width = width.clamp(0.5, 64.0);
        let factor = self.width * self.unit();
        let scale = |mark: &mut Mark| {
            mark.width = match mark.kind {
                Kind::Marker | Kind::Text | Kind::Note | Kind::Number => factor * 5.0,
                _ => factor,
            };
        };
        self.change_selected(true, scale, cx);
    }

    fn act(&mut self, name: &str, cx: &mut Cx) -> bool {
        self.finish_text(cx);
        match name {
            "undo" | "redo" => {
                let is_done = match name {
                    "undo" => self.history.undo(&mut self.marks),
                    _ => self.history.redo(&mut self.marks),
                };
                if !is_done {
                    return false;
                }
                if self.selected.is_some_and(|n| self.mark(n).is_none()) {
                    self.selected = None;
                }
                self.changed(cx);
            }
            "delete" => {
                let Some(number) = self.selected.take() else {
                    return false;
                };
                self.history.note(&self.marks);
                self.marks.retain(|m| m.number != number);
                self.changed(cx);
            }
            "clear" if !self.marks.is_empty() => {
                self.history.note(&self.marks);
                self.marks.clear();
                self.selected = None;
                self.changed(cx);
            }
            "fill" => {
                let selected = self.selected.and_then(|n| self.mark(n));
                self.is_filled = !selected.map_or(self.is_filled, |m| m.is_filled);
                let is_filled = self.is_filled;
                self.change_selected(true, |mark| mark.is_filled = is_filled, cx);
            }
            "sign" => self.pad = Some(Pad::default()),
            _ => return false,
        }
        true
    }

    fn spot(&self, props: &[Prop]) -> Option<Spot> {
        let (left, top, scale) = self.place()?;
        let of = |name| number(props, name);
        Some(Spot {
            x: (of("x")? - left) / scale,
            y: (of("y")? - top) / scale,
            // Only pens say it, and half of what they can is the usual.
            press: match get(props, "pointer-type") {
                Some("pen") => of("pressure").map_or(1.0, |p| (0.3 + p * 1.4).clamp(0.3, 1.7)),
                _ => 1.0,
            },
        })
    }

    fn mark_at(&self, at: Spot) -> Option<&Mark> {
        let near = NEAR / self.place()?.2;
        // The highest one, and those that hide something are below all others.
        let mut all: Vec<&Mark> = self.marks.iter().collect();
        all.sort_by_key(|m| !m.kind.hides());
        all.into_iter().rev().find(|m| m.is_at(at, near))
    }

    fn new_mark(&self, kind: Kind, spots: Vec<Spot>) -> Mark {
        let width = self.width * self.unit();
        let (color, width) = match kind {
            Kind::Marker => (self.marker, width * 5.0),
            Kind::Text | Kind::Note | Kind::Number => (self.color, width * 5.0),
            _ => (self.color, width),
        };
        let mut mark = Mark::new(kind, vec![spots], color, width);
        mark.is_filled = self.is_filled && matches!(kind, Kind::Rect | Kind::Oval);
        mark
    }

    fn press(&mut self, props: &[Prop], cx: &mut Cx) -> Answer {
        self.finish_text(cx);
        let (Some(at), Some((_, _, scale))) = (self.spot(props), self.place()) else {
            return Answer::No;
        };
        let seat = get(props, "seat").unwrap_or_default();
        match (&*self.tool, Kind::parse(&self.tool)) {
            ("select", _) => {
                let near = (NEAR + HANDLE / 2.0) / scale;
                if let Some(mark) = self.selected.and_then(|n| self.mark(n)) {
                    let dots = handles(mark);
                    if let Some(corner) = dots.iter().position(|d| d.distance(at) <= near) {
                        let mark = mark.clone();
                        self.history.note(&self.marks);
                        self.held = Some(Held::Resize { corner, mark });
                        return Answer::Capture;
                    }
                }
                let mark = self.mark_at(at).cloned();
                self.selected = mark.as_ref().map(|m| m.number);
                if let Some(mark) = mark {
                    self.history.note(&self.marks);
                    self.held = Some(Held::Move { from: at, mark });
                    return Answer::Capture;
                }
            }
            ("eraser", _) => {
                self.history.note(&self.marks);
                self.held = Some(Held::Erase);
                self.erase(at);
                return Answer::Capture;
            }
            ("signature", _) => match std::fs::read_to_string(signature_path()) {
                Ok(text) => self.sign(&text, at, cx),
                Err(_) => {
                    self.pad = Some(Pad {
                        at: Some(at),
                        ..Pad::default()
                    });
                }
            },
            (_, Some(kind)) if kind.has_text() => {
                let there = self.mark_at(at).filter(|m| m.kind == kind);
                match there.map(|m| m.number) {
                    Some(number) => {
                        self.history.note(&self.marks);
                        self.edit_text(number, seat, cx);
                    }
                    None => {
                        let at = Spot {
                            // The first line is where someone has pressed.
                            y: at.y - self.width * self.unit() * 3.0,
                            ..Spot::new(at.x, at.y)
                        };
                        let mark = self.new_mark(kind, vec![at]);
                        let number = mark.number;
                        self.history.note(&self.marks);
                        self.marks.push(mark);
                        self.edit_text(number, seat, cx);
                    }
                }
            }
            (_, Some(Kind::Number)) => {
                let numbers = self.marks.iter().filter(|m| m.kind == Kind::Number);
                let last = numbers.filter_map(|m| m.text.parse::<u32>().ok()).max();
                let mut mark = self.new_mark(Kind::Number, vec![Spot::new(at.x, at.y)]);
                mark.text = last.map_or(1, |l| l.saturating_add(1)).to_string();
                self.history.note(&self.marks);
                self.marks.push(mark);
                self.changed(cx);
            }
            (_, Some(kind)) => {
                let spots = match kind.is_stroke() {
                    true => vec![at],
                    false => vec![Spot::new(at.x, at.y); 2],
                };
                self.held = Some(Held::Draw(self.new_mark(kind, spots)));
                return Answer::Capture;
            }
            _ => return Answer::No,
        }
        Answer::Yes
    }

    fn drag(&mut self, props: &[Prop]) -> bool {
        let (Some(at), Some((_, _, scale))) = (self.spot(props), self.place()) else {
            return false;
        };
        let is_even = has(props, "mod-shift");
        let mut held = self.held.take();
        match &mut held {
            None => return false,
            Some(Held::Erase) => self.erase(at),
            Some(Held::Draw(mark)) if mark.kind.is_stroke() => {
                let spots = &mut mark.strokes[0];
                if ink::is_worth_it(spots, at, STEP / scale) {
                    spots.push(at);
                }
            }
            Some(Held::Draw(mark)) => {
                let from = mark.first();
                mark.strokes[0][1] = match is_even {
                    true => straight(from, at, mark.kind.is_line()),
                    false => Spot::new(at.x, at.y),
                };
            }
            Some(Held::Move { from, mark }) => {
                let mut new = mark.clone();
                new.shift(at.x - from.x, at.y - from.y);
                self.put_back(new);
            }
            Some(Held::Resize { corner, mark }) => {
                let new = resized(mark, *corner, Spot::new(at.x, at.y), is_even);
                self.put_back(new);
            }
        }
        self.held = held;
        true
    }

    fn put_back(&mut self, new: Mark) {
        if let Some(mark) = self.marks.iter_mut().find(|m| m.number == new.number) {
            *mark = new;
        }
    }

    fn erase(&mut self, at: Spot) {
        if let Some(number) = self.mark_at(at).map(|m| m.number) {
            self.marks.retain(|m| m.number != number);
        }
    }

    fn release(&mut self, cx: &mut Cx) -> bool {
        match self.held.take() {
            None => return false,
            Some(Held::Draw(mark)) => {
                let least = 3.0 / self.place().map_or(1.0, |p| p.2);
                // Something without a size was only a click.
                if !mark.kind.is_stroke() && mark.first().distance(mark.last()) < least {
                    return true;
                }
                self.history.note(&self.marks);
                self.marks.push(mark);
                self.changed(cx);
            }
            Some(_) => {
                if !self.history.forget(&self.marks) {
                    self.changed(cx);
                }
            }
        }
        true
    }

    // -- Text ---------------------------------------------------------------------

    fn edit_text(&mut self, number: u64, seat: &str, cx: &mut Cx) {
        let Some(mark) = self.mark(number) else {
            return;
        };
        self.editing = Some(Editing {
            number,
            text: mark.text.clone(),
        });
        self.selected = None;
        self.redraw(cx);
        let field = self.id(&format!("field{number}"));
        cx.page(|page| page.focus(&field, seat));
    }

    fn typed(&mut self, text: &str, cx: &mut Cx) {
        let number = self.editing.as_ref().map(|e| e.number);
        let mark = self.marks.iter_mut().find(|m| Some(m.number) == number);
        if let Some(mark) = mark.filter(|m| m.text != text) {
            text.clone_into(&mut mark.text);
            // The app may save or crash before someone is done with it.
            self.tell(true, cx);
        }
    }

    fn finish_text(&mut self, cx: &mut Cx) {
        let Some(editing) = self.editing.take() else {
            return;
        };
        // Without text, there is nothing to see.
        self.marks
            .retain(|m| m.number != editing.number || !m.text.trim().is_empty());
        if !self.history.forget(&self.marks) {
            self.changed(cx);
        }
    }

    // -- Signatures ---------------------------------------------------------------

    /// Put a signature on the page, with its middle at a point.
    fn sign(&mut self, text: &str, at: Spot, cx: &mut Cx) {
        let Some(mut mark) = marks::read(text).into_values().flatten().next() else {
            self.pad = Some(Pad {
                at: Some(at),
                ..Pad::default()
            });
            return;
        };
        let from = mark.frame();
        let page = self.base.as_ref().map_or(1000.0, |b| b.size.0);
        let scale = page * 0.25 / PAD.0;
        let (width, height) = (from[2] * scale, from[3] * scale);
        mark.fit_into(
            from,
            [at.x - width / 2.0, at.y - height / 2.0, width, height],
        );
        mark.width *= scale;
        self.history.note(&self.marks);
        self.selected = Some(mark.number);
        self.marks.push(mark);
        // It has to be moved to its line now.
        self.tool = "select".into();
        cx.emit("tool", &self.object, &[val("value", "select")]);
        self.changed(cx);
    }

    fn pad_event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let Some(pad) = &mut self.pad else {
            return Answer::No;
        };
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = Spot::new(of("x"), of("y"));
        match (part, kind) {
            ("pad-paper", "pointerdown") => {
                pad.strokes.push(vec![at]);
                self.redraw(cx);
                return Answer::Capture;
            }
            ("pad-paper", "pointermove") => {
                let is_held = of("buttons") as u32 & 1 != 0;
                match pad.strokes.last_mut().filter(|_| is_held) {
                    Some(stroke) if ink::is_worth_it(stroke, at, STEP) => stroke.push(at),
                    _ => return Answer::No,
                }
            }
            ("pad-clear", "press") => pad.strokes.clear(),
            ("pad-cancel", "press") => self.pad = None,
            ("pad", "keydown") if get(props, "key") == Some("Escape") => self.pad = None,
            ("pad-done", "press") => {
                let strokes = std::mem::take(&mut pad.strokes);
                let at = pad.at;
                self.pad = None;
                let mark = Mark::new(Kind::Signature, strokes, Color::BLACK, 3.0);
                let text = marks::write_one(&mark);
                let written = byo_kit::files::store(&signature_path(), text.as_bytes());
                if let Err(e) = written {
                    tracing::warn!("can't keep a signature: {e}");
                }
                if let Some(at) = at {
                    self.sign(&text, at, cx);
                }
            }
            // Nothing below gets it.
            ("pad", "pointerdown") => return Answer::Yes,
            _ => return Answer::No,
        }
        self.redraw(cx);
        Answer::Yes
    }

    // -- Keys -----------------------------------------------------------------------

    fn key(&mut self, props: &[Prop], cx: &mut Cx) -> bool {
        let is = |keys| is_shortcut(keys, props);
        if is("Ctrl+Z") {
            return self.act("undo", cx);
        }
        if is("Ctrl+Shift+Z") || is("Ctrl+Y") {
            return self.act("redo", cx);
        }
        if is("Delete") || is("Backspace") {
            return self.act("delete", cx);
        }
        if get(props, "key") == Some("Escape") {
            let had = self.editing.is_some() || self.selected.is_some();
            self.finish_text(cx);
            self.selected = None;
            return had;
        }
        let step = if has(props, "mod-shift") { 10.0 } else { 1.0 };
        let step = step * self.unit();
        let (x, y) = match get(props, "key") {
            Some("ArrowLeft") => (-step, 0.0),
            Some("ArrowRight") => (step, 0.0),
            Some("ArrowUp") => (0.0, -step),
            Some("ArrowDown") => (0.0, step),
            _ => return false,
        };
        if self.selected.is_none() || self.editing.is_some() {
            return false;
        }
        self.change_selected(true, |mark| mark.shift(x, y), cx);
        true
    }
}

/// With Shift, boxes have equal sides, and lines go straight or across.
fn straight(from: Spot, to: Spot, is_line: bool) -> Spot {
    let (dx, dy) = (to.x - from.x, to.y - from.y);
    if !is_line {
        let side = dx.abs().max(dy.abs());
        return Spot::new(from.x + side.copysign(dx), from.y + side.copysign(dy));
    }
    let step = std::f64::consts::FRAC_PI_4;
    let angle = (dy.atan2(dx) / step).round() * step;
    let length = dx.hypot(dy);
    Spot::new(from.x + angle.cos() * length, from.y + angle.sin() * length)
}

fn outline(id: &str, frame: Rect, scale: f64, class: &str) -> Part {
    let [x, y, w, h] = frame.map(|n| n * scale);
    Part::new("view", id, |id, page| {
        let props = [
            val("class", format!("absolute pointer-events-none {class}")),
            val("left", format!("{x:.2}")),
            val("top", format!("{y:.2}")),
            val("width", format!("{w:.2}")),
            val("height", format!("{h:.2}")),
        ];
        page.put("view", id, &props);
    })
}

impl Item for Annotate {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        let source = Source::parse(props);
        let old = std::mem::replace(&mut self.source, source);
        let is_same_page = {
            let new = &self.source;
            (&old.path, old.page, &old.modified) == (&new.path, new.page, &new.modified)
        };
        if !is_same_page {
            self.start_anew();
            self.given.0.remove("data");
        }
        let data = self.given.news("data", props);
        if let Some(i) = data.and_then(|d| self.told.iter().position(|t| t == d)) {
            // The app says what we have told it, and there may be something newer here.
            self.told.drain(..=i);
        } else if let Some(data) = data {
            self.told.clear();
            let marks = marks::read(data).remove(&self.source.page);
            match (marks, self.base.is_some()) {
                (Some(marks), true) if marks != self.marks => {
                    self.marks = marks;
                    self.history = History::default();
                    self.selected = None;
                    self.held = None;
                    self.editing = None;
                }
                (Some(marks), false) => self.waiting = Some(marks),
                _ => {}
            }
        }
        if let Some(kept) = cx.restored.remove(&self.object) {
            let is_ours = get(&kept, "path") == Some(&*self.source.path.to_string_lossy())
                && number(&kept, "page") == Some(f64::from(self.source.page));
            if is_ours {
                let data = get(&kept, "data").unwrap_or_default();
                self.waiting = marks::read(data).remove(&self.source.page);
            }
        }
        if old != self.source {
            self.read(cx);
        }
        if let Some(tool) = self.given.news("tool", props) {
            self.set_tool(tool, cx);
        }
        if let Some(color) = self.given.news("color", props).and_then(Color::parse) {
            match &*self.tool {
                "marker" => self.marker = color,
                _ => self.color = color,
            }
        }
        if let Some(width) = self.given.news("width", props).and_then(|w| w.parse().ok()) {
            self.width = f64::clamp(width, 0.5, 64.0);
        }
        if let Some(fill) = self.given.news("fill", props) {
            self.is_filled = fill != "false";
        }
        self.has_tools = has(props, "tools");
        self.is_read_only = has(props, "read-only");
        self.class = get(props, "class").unwrap_or_default().to_owned();

        self.pictures.begin();
        let root = self.root();
        let inner = self.inner(cx);
        let whole = self.outer(cx, inner.clone());
        let mut page = Page::new(());
        page.put_with("view", &self.id("root"), &root, |page| {
            whole.into_iter().for_each(|part| part.draw(page));
        });
        // Remember what was sent, and that what is on the page changes by itself.
        let outer = self.outer(cx, Vec::new());
        let (root_id, sheet) = (self.id("root"), self.id("sheet"));
        self.outer.clear();
        self.outer.update(&root_id, outer, &mut Page::new(()));
        self.inner.clear();
        self.inner.update(&sheet, inner, &mut Page::new(()));
        self.root = root;
        page.commands
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.pictures.end(&cx.out);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        if part.starts_with("pad") {
            return self.pad_event(kind, part, props, cx);
        }
        let value = get(props, "value").unwrap_or_default();
        let is_left = number(props, "button").unwrap_or(0.0) == 0.0;
        let answer = match (part, kind) {
            ("stage", "resize") => {
                let of = |name| number(props, name).unwrap_or(0.0);
                self.space = (of("width"), of("height"));
                self.redraw(cx);
                return Answer::No;
            }
            (_, "input" | "change") if part.starts_with("field") => {
                let number = self.editing.as_ref().map(|e| e.number);
                if part[5..].parse().ok() == number && number.is_some() {
                    self.typed(value, cx);
                    if kind == "change" {
                        self.finish_text(cx);
                    }
                }
                Answer::Yes
            }
            _ if !self.can_edit() => return Answer::No,
            ("stage", "pointerdown") if is_left => self.press(props, cx),
            ("stage", "pointermove") => match self.drag(props) {
                true => Answer::Yes,
                false => return Answer::No,
            },
            // Such as if a second finger makes it larger
            ("stage", "pointercancel") if matches!(self.held, Some(Held::Draw(_))) => {
                self.held = None;
                Answer::Yes
            }
            ("stage", "pointerup" | "pointercancel") => match self.release(cx) {
                true => Answer::Yes,
                false => return Answer::No,
            },
            ("stage", "dblclick") => {
                let at = self.spot(props).filter(|_| self.tool == "select");
                let mark = at
                    .and_then(|at| self.mark_at(at))
                    .filter(|m| m.kind.has_text());
                let Some(number) = mark.map(|m| m.number) else {
                    return Answer::No;
                };
                if self.held.take().is_some() {
                    self.history.forget(&self.marks);
                }
                self.history.note(&self.marks);
                self.edit_text(number, get(props, "seat").unwrap_or_default(), cx);
                Answer::Yes
            }
            ("stage", "keydown") => match self.key(props, cx) {
                true => Answer::Yes,
                false => return Answer::No,
            },
            ("color", "input" | "change") => {
                if let Some(color) = Color::parse(value) {
                    self.set_color(color, kind == "change", cx);
                }
                Answer::Yes
            }
            ("width", "change") => {
                if let Ok(width) = value.parse() {
                    self.set_width(width, cx);
                }
                Answer::Yes
            }
            (_, "press") => {
                if let Some(tool) = part.strip_prefix("tool-") {
                    if self.set_tool(tool, cx) {
                        cx.emit("tool", &self.object, &[val("value", tool)]);
                    }
                } else if let Some(name) = part.strip_prefix("do-") {
                    self.act(name, cx);
                }
                Answer::Yes
            }
            _ => return Answer::No,
        };
        self.redraw(cx);
        answer
    }

    fn message(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) {
        match kind {
            "do" if self.can_edit() => {
                let value = get(props, "value").unwrap_or_default();
                match get(props, "name").unwrap_or_default() {
                    "color" => {
                        if let Some(color) = Color::parse(value) {
                            self.change_selected(true, |mark| mark.color = color, cx);
                        }
                    }
                    "width" => {
                        if let Ok(width) = value.parse::<f64>() {
                            self.set_width(width, cx);
                        }
                    }
                    "deselect" => {
                        self.finish_text(cx);
                        self.selected = None;
                    }
                    name => {
                        self.act(name, cx);
                    }
                }
                self.redraw(cx);
            }
            "focus" => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("stage"), seat));
            }
            _ => {}
        }
    }

    fn request(&mut self, kind: &str, seq: u64, props: &[Prop], cx: &mut Cx) {
        match kind {
            "save" => {
                self.save(seq, props, cx);
                self.redraw(cx);
            }
            _ => cx.respond(kind, seq, &[val("error", "unhandled")]),
        }
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        let done = match done.downcast::<Loaded>() {
            Ok(loaded) => {
                let Loaded(source, base) = *loaded;
                // Someone may want to see another page by now.
                if source == self.source {
                    self.loaded(base, cx);
                    self.redraw(cx);
                }
                return;
            }
            Err(other) => other,
        };
        if let Ok(saved) = done.downcast::<Saved>() {
            let Saved(seq, result) = *saved;
            self.saved(seq, result, cx);
            self.redraw(cx);
        }
    }

    fn end(&mut self, cx: &mut Cx) {
        cx.page(|page| page.remove("state", &self.state()));
        self.pictures.clear(&cx.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners() {
        let spots = vec![Spot::new(10.0, 10.0), Spot::new(30.0, 20.0)];
        let mark = Mark::new(Kind::Rect, vec![spots], RED, 2.0);
        let new = resized(&mark, 3, Spot::new(50.0, 50.0), false);
        assert_eq!(new.frame(), [10.0, 10.0, 40.0, 40.0]);
        let new = resized(&mark, 0, Spot::new(0.0, 0.0), false);
        assert_eq!(new.frame(), [0.0, 0.0, 30.0, 20.0]);
        let new = resized(&mark, 3, Spot::new(50.0, 11.0), true);
        assert_eq!(new.frame(), [10.0, 10.0, 40.0, 20.0]);
        let mut line = mark;
        line.kind = Kind::Line;
        let new = resized(&line, 1, Spot::new(5.0, 6.0), false);
        assert_eq!(new.last(), Spot::new(5.0, 6.0));
    }

    #[test]
    fn with_shift() {
        let from = Spot::new(0.0, 0.0);
        assert_eq!(
            straight(from, Spot::new(10.0, -4.0), false),
            Spot::new(10.0, -10.0)
        );
        let line = straight(from, Spot::new(10.0, 1.0), true);
        assert!(line.y.abs() < 1e-9 && line.x > 10.0);
    }

    #[test]
    fn pictures_stay_when_little_changes() {
        assert_eq!(sharpness(1.0), 2.0);
        assert_eq!(sharpness(0.72), sharpness(0.9));
        assert!(sharpness(0.5) >= 1.0);
    }

    #[test]
    fn documents() {
        assert!(is_document(Path::new("/a.PDF"), ""));
        assert!(is_document(Path::new("/a"), "application/pdf"));
        assert!(!is_document(Path::new("/a.pdf"), "image/png"));
    }

    #[test]
    fn saved_pictures() {
        let folder = std::env::temp_dir().join(format!("byo-marks-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let (from, to) = (folder.join("a.png"), folder.join("b.png"));
        let white = Picture {
            width: 40,
            height: 40,
            rgba: vec![255; 40 * 40 * 4],
        };
        let data = pixels::encode(&white, Format::Png, None).unwrap();
        std::fs::write(&from, &data).unwrap();
        let source = Source {
            path: from.clone(),
            page: 1,
            detail: 2000,
            ..Source::default()
        };
        let spots = vec![Spot::new(10.0, 10.0), Spot::new(30.0, 30.0)];
        let mark = Mark::new(Kind::Cover, vec![spots], RED, 2.0);
        let pages = BTreeMap::from([(1, vec![mark])]);
        assert_eq!(save(&source, &to, None, &pages), Ok(true));
        assert_eq!(std::fs::read(&from).unwrap(), data);
        let new = pixels::read(&to, 100).unwrap();
        assert_eq!(new.rgba[(20 * 40 + 20) * 4..][..4], [0, 0, 0, 255]);
        assert!(save(&source, &folder.join("a.gif"), None, &pages).is_err());
        // What the colors mean stays the same.
        let mut profile = vec![0; 128];
        profile[16..20].copy_from_slice(b"RGB ");
        for format in [Format::Png, Format::Jpeg, Format::Webp] {
            let data = pixels::encode(&white, format, Some(profile.clone())).unwrap();
            let from = folder.join(format!("p.{}", format.ending()));
            std::fs::write(&from, &data).unwrap();
            let source = Source {
                path: from.clone(),
                ..source.clone()
            };
            assert_eq!(save(&source, &from, None, &pages), Ok(true));
            assert_eq!(pixels::about(&from).profile.as_ref(), Some(&profile));
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
