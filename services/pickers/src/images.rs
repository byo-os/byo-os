//! `image-picker`: a window in which someone chooses a picture, and the part of it that an app gets.

use std::any::Any;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use byo::Prop;
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::icons::Picture;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if, shorten};
use byo_kit::props::{get, has, number};
use byo_kit::types;
use byo_kit::{tr, trc};

use crate::crop::{self, Crop, Edges};
use crate::cx::{Answer, Cx, Frame, Item, Pictures, height};
use crate::pixels::{self, Format};

const SIZE: (f64, f64) = (780.0, 540.0);

/// How large the picture is made that one sees while choosing the part
const DETAIL: u32 = 1600;

/// Around the part, so that one sees what is next to it, and can grab its edges
const MARGIN: f64 = 36.0;

/// How close to an edge one has to be to grab it
const NEAR: f64 = 14.0;

/// So many pictures are shown at first, and remembered
const MOST: usize = 200;
const REMEMBERED: usize = 40;

/// How many files of a folder are looked at to find the newest pictures
const LOOKED_AT: usize = 5000;

fn ratios() -> String {
    format!(
        "free={}\noriginal={}\n1:1={}\n4:3=4:3\n3:4=3:4\n3:2=3:2\n2:3=2:3\n16:9=16:9\n9:16=9:16",
        // Translators: A picture can be cut to any shape
        tr!("Freeform"),
        // Translators: A picture keeps the shape it has
        trc!("shape", "Original"),
        tr!("Square")
    )
}

/// The slider for the zoom goes from 0 to 100, which is so much larger.
const MOST_ZOOM: f64 = 20.0;

#[derive(Debug, Clone, Default, PartialEq)]
struct Wish {
    title: String,
    accept: String,
    parent: Option<String>,
    ratio: Option<f64>,
    is_round: bool,
    /// The corners are cut off in the file as well.
    is_cut_out: bool,
    exact: Option<(u32, u32)>,
    most: Option<u32>,
    format: Option<Format>,
}

impl Wish {
    fn parse(props: &[Prop], object: &str) -> Self {
        let side = |name| number(props, name).map(|n| (n as u32).clamp(1, 16_384));
        let exact = side("width").zip(side("height"));
        let is_round = get(props, "shape") == Some("round");
        let ratio = match exact {
            Some((width, height)) => Some(f64::from(width) / f64::from(height)),
            None => get(props, "ratio").and_then(crop::parse_ratio),
        };
        let text = |name, or: &str| get(props, name).unwrap_or(or).to_owned();
        Self {
            title: text("title", tr!("Choose Image")),
            accept: text("accept", tr!("Choose")),
            parent: get(props, "parent").map(|p| crate::whole(p, object)),
            ratio: ratio.or(is_round.then_some(1.0)),
            is_round,
            is_cut_out: is_round && has(props, "cut-out"),
            exact,
            most: side("max-size"),
            format: get(props, "format").and_then(Format::parse),
        }
    }
}

/// What someone sees while choosing the part
struct Editor {
    path: PathBuf,
    picture: Picture,
    /// Whether that is flipped already
    is_flipped: bool,
    crop: Crop,
    /// The entry in the menu for the shape
    shape: String,
    /// The part, the scale and the edges when someone grabbed them, and where that was
    held: Option<Held>,
    /// Where the pointer was last, if it drags the picture
    panned: Option<(f64, f64)>,
}

struct Held {
    part: crop::Part,
    scale: f64,
    edges: Edges,
    from: (f64, f64),
}

/// Where things are on the stage: a rectangle as left, top, width and height
type Rect = [f64; 4];

impl Editor {
    /// How many pixels of the stage one of the picture has, and what is in the middle of the stage, as one sees it
    fn camera(&self, space: (f64, f64)) -> (f64, (f64, f64)) {
        if let Some(held) = &self.held {
            return (held.scale, self.crop.to_turned(held.part.center));
        }
        let part = self.crop.part();
        let fit = |space: f64, size: f64| (space - 2.0 * MARGIN).max(40.0) / size;
        let scale = fit(space.0, part.width).min(fit(space.1, part.height));
        (scale, self.crop.to_turned(part.center))
    }

    fn part_on(&self, space: (f64, f64)) -> Rect {
        let part = self.crop.part();
        let (scale, middle) = self.camera(space);
        let (x, y) = self.crop.to_turned(part.center);
        let (width, height) = (part.width * scale, part.height * scale);
        [
            space.0 / 2.0 + (x - middle.0) * scale - width / 2.0,
            space.1 / 2.0 + (y - middle.1) * scale - height / 2.0,
            width,
            height,
        ]
    }

    /// The picture before it is turned around its center
    fn picture_on(&self, space: (f64, f64)) -> Rect {
        let (scale, middle) = self.camera(space);
        let size = self.crop.size();
        let (width, height) = (size.0 * scale, size.1 * scale);
        [
            space.0 / 2.0 - middle.0 * scale - width / 2.0,
            space.1 / 2.0 - middle.1 * scale - height / 2.0,
            width,
            height,
        ]
    }

    fn press(&mut self, at: (f64, f64), space: (f64, f64)) {
        let part = self.part_on(space);
        match edges_at(part, at) {
            Some(edges) => {
                self.held = Some(Held {
                    part: self.crop.part(),
                    scale: self.camera(space).0,
                    edges,
                    from: at,
                });
            }
            None => self.panned = Some(at),
        }
    }

    /// Returns whether anything is different.
    fn drag(&mut self, at: (f64, f64), space: (f64, f64)) -> bool {
        if let Some(held) = &self.held {
            let by = (
                (at.0 - held.from.0) / held.scale,
                (at.1 - held.from.1) / held.scale,
            );
            self.crop.drag(held.part, held.edges, by);
            return true;
        }
        let Some(from) = self.panned.replace(at) else {
            return false;
        };
        let (scale, _) = self.camera(space);
        self.crop
            .pan(((at.0 - from.0) / scale, (at.1 - from.1) / scale));
        true
    }

    fn zoom_at(&mut self, by: f64, at: (f64, f64), space: (f64, f64)) {
        let (scale, _) = self.camera(space);
        let from_middle = (
            (at.0 - space.0 / 2.0) / scale,
            (at.1 - space.1 / 2.0) / scale,
        );
        self.crop.zoom(by, from_middle);
    }

    fn act(&mut self, name: &str) {
        match name {
            "left" => self.crop.turn(false),
            "right" => self.crop.turn(true),
            "mirror" => self.crop.flip(false),
            "upside" => self.crop.flip(true),
            "reset" => self.crop.reset(),
            _ => {}
        }
        if self.is_flipped != self.crop.is_flipped {
            self.picture = crop::mirrored(&self.picture);
            self.is_flipped = self.crop.is_flipped;
        }
    }
}

/// The edges of a rectangle that are close to a point
fn edges_at([left, top, width, height]: Rect, (x, y): (f64, f64)) -> Option<Edges> {
    let side = |at: f64, start: f64, size: f64| {
        // Small ones still have to have something in the middle.
        let near = NEAR.min(size / 4.0);
        match () {
            () if (at - start).abs() <= near => -1,
            () if (at - start - size).abs() <= near => 1,
            () => 0,
        }
    };
    let is_around = (left - NEAR..=left + width + NEAR).contains(&x)
        && (top - NEAR..=top + height + NEAR).contains(&y);
    let edges = (side(x, left, width), side(y, top, height));
    (is_around && edges != (0, 0)).then_some(edges)
}

/// Black that one sees through, except for a circle in the middle
fn hole(size: u32) -> Picture {
    let mut round = Picture {
        width: size,
        height: size,
        rgba: vec![255; (size * size * 4) as usize],
    };
    crop::cut_round(&mut round);
    for pixel in round.rgba.as_chunks_mut::<4>().0 {
        *pixel = [0, 0, 0, ((255 - u32::from(pixel[3])) * 11 / 20) as u8];
    }
    round
}

enum Step {
    Choose,
    /// The file is being read.
    Read,
    Adjust(Box<Editor>),
    /// The result is being made.
    Make(Box<Editor>),
}

pub struct ImagePicker {
    number: u64,
    object: String,
    wish: Wish,
    /// The file that the app has asked for
    given: Option<PathBuf>,
    size: (f64, f64),
    has_corners: bool,
    step: Step,
    /// The recent ones, or folders
    source: &'static str,
    recent: Vec<PathBuf>,
    /// Which of those the list wants
    range: (usize, usize),
    /// The file that is selected
    selected: Option<PathBuf>,
    folder: Option<PathBuf>,
    error: Option<String>,
    space: (f64, f64),
    pictures: Pictures,
    frame: Frame,
    has_looked: bool,
}

/// What threads say
struct Found(Vec<PathBuf>);
struct Opened(PathBuf, Result<(Picture, (u32, u32)), String>);
struct Made(PathBuf, Result<(PathBuf, (u32, u32), Format), String>);

fn list_path() -> PathBuf {
    crate::saved::folder().join("pictures.txt")
}

fn remembered() -> Vec<PathBuf> {
    let text = std::fs::read_to_string(list_path()).unwrap_or_default();
    let paths = text.lines().map(PathBuf::from).filter(|p| p.is_file());
    paths.take(REMEMBERED).collect()
}

fn remember(path: &Path) {
    let mut all = remembered();
    all.retain(|p| p != path);
    all.insert(0, path.to_owned());
    let lines = all.iter().take(REMEMBERED).filter_map(|p| p.to_str());
    let text: String = lines
        .filter(|l| !l.contains('\n'))
        .map(|l| format!("{l}\n"))
        .collect();
    if let Err(e) = byo_kit::files::store(&list_path(), text.as_bytes()) {
        tracing::warn!("can't remember a picture: {e}");
    }
}

fn is_picture(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    !name.starts_with('.') && types::by_name(&name).is_some_and(|k| k.starts_with("image/"))
}

/// What was chosen last, and then the newest ones of where pictures usually are
fn look_for_pictures() -> Vec<PathBuf> {
    let mut found = remembered();
    let roles = ["pictures", "downloads", "desktop"];
    let folders = byo_kit::folders::special().into_iter();
    let folders = folders.filter(|(_, role)| roles.contains(role));
    let mut new: Vec<(SystemTime, PathBuf)> = Vec::new();
    for (folder, _) in folders {
        let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
        let files = entries.take(LOOKED_AT).filter_map(|entry| {
            let path = entry.path();
            let info = is_picture(&path).then(|| entry.metadata().ok())??;
            info.is_file().then_some((info.modified().ok()?, path))
        });
        new.extend(files);
    }
    new.sort_by(|a, b| b.cmp(a));
    new.dedup();
    let new = new.into_iter().map(|(_, path)| path);
    let new: Vec<_> = new.filter(|p| !found.contains(p)).collect();
    found.extend(new);
    found.truncate(MOST);
    found
}

impl ImagePicker {
    pub fn new(number: u64, object: &str) -> Self {
        Self {
            number,
            object: object.to_owned(),
            wish: Wish::default(),
            given: None,
            size: SIZE,
            has_corners: true,
            step: Step::Choose,
            source: "recent",
            recent: Vec::new(),
            range: (0, 30),
            selected: None,
            folder: None,
            error: None,
            space: (0.0, 0.0),
            pictures: Pictures::default(),
            frame: Frame::new("app-window", format!("p{number}-window")),
            has_looked: false,
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    // -- Drawing ----------------------------------------------------------------

    fn window(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", &*self.wish.title),
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("min-width", "480"),
            val("min-height", "400"),
        ];
        if let Some(parent) = &self.wish.parent {
            props.extend([val("parent", &**parent), flag("modal"), flag("sheet")]);
        }
        props
    }

    fn draw(&mut self, cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        self.pictures.begin();
        let content = match &self.step {
            Step::Choose | Step::Read => self.draw_choice(),
            Step::Adjust(_) | Step::Make(_) => self.draw_editor(cx),
        };
        // Another window says its title itself, also on a phone.
        let title = self.wish.parent.as_ref().map_or("", |_| &*self.wish.title);
        let dialog = Dialog::new(&self.id("dialog"), title, self.actions())
            .fills()
            .title_in_bar()
            .at_edge(false)
            .part(content);
        let corners = match (self.has_corners, self.wish.parent.is_some()) {
            (false, _) => "",
            (true, true) => "rounded-concentric",
            (true, false) => "rounded-b-concentric",
        };
        let body = Part::new("view", self.id("body"), |id, page| {
            let class = format!(
                "w-full h-full flex-col skin-window-content dir-auto overflow-clip {corners}"
            );
            let props = [
                val("class", class),
                val("events", "keydown"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                dialog.draw(page);
            });
        });
        (self.window(), vec![body])
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.pictures.end(&cx.out);
    }

    fn draw_choice(&self) -> Vec<Part> {
        let (tabs, source) = (self.id("source"), self.source);
        let top = Part::new("view", self.id("top"), |id, page| {
            page.view(id, "w-full flex-row justify-center p-3 shrink-0", |page| {
                let props = [
                    val(
                        "options",
                        format!("recent={}\nfolders={}", tr!("Recent"), tr!("Folders")),
                    ),
                    val("value", source),
                ];
                page.put("segmented", &tabs, &props);
            });
        });
        let content = match self.source {
            "folders" => Part::new("file-browser", self.id("browser"), |id, page| {
                let mut props = vec![
                    val("view", "grid"),
                    val("filter", crate::PATTERNS),
                    val("class", "w-full flex-1 min-h-0 border-t border-line-faint"),
                ];
                if let Some(folder) = &self.folder {
                    props.push(val("path", folder.to_string_lossy()));
                }
                page.put("file-browser", id, &props);
            }),
            _ if self.recent.is_empty() => Part::new("view", self.id("none"), |id, page| {
                let class = "w-full flex-1 min-h-0 items-center justify-center p-6";
                page.view(id, class, |page| {
                    let text = match self.has_looked {
                        true => tr!("No Recent Images"),
                        false => "",
                    };
                    page.text(&format!("{id}-text"), text, "text-sm text-fg-muted");
                });
            }),
            _ => self.draw_recent(),
        };
        vec![top, content]
    }

    fn draw_recent(&self) -> Part {
        let count = self.recent.len();
        let selected = self.selected.as_ref();
        let selected = selected.and_then(|s| self.recent.iter().position(|p| p == s));
        Part::new("grid-view", self.id("grid"), |id, page| {
            let props = [
                val("count", count.to_string()),
                val("item-width", "128"),
                val("item-height", "136"),
                val(
                    "selected",
                    selected.map_or(String::new(), |i| i.to_string()),
                ),
                val(
                    "class",
                    "w-full flex-1 min-h-0 px-3 border-t border-line-faint",
                ),
            ];
            page.put_with("grid-view", id, &props, |page| {
                let shown = self.range.0.min(count)..self.range.1.min(count);
                for i in shown {
                    draw_file(&format!("{id}-{i}"), i, &self.recent[i], page);
                }
            });
        })
    }

    fn draw_editor(&mut self, cx: &Cx) -> Vec<Part> {
        let (Step::Adjust(editor) | Step::Make(editor)) = &self.step else {
            return Vec::new();
        };
        let space = self.space;
        let key = format!("{}-{}", editor.path.display(), editor.is_flipped);
        let image = self.pictures.get(&cx.out, &key, || editor.picture.clone());
        let hole = self
            .wish
            .is_round
            .then(|| self.pictures.get(&cx.out, "hole", || hole(512)));
        let [left, top, width, height] = editor.picture_on(space);
        let part = editor.part_on(space);
        let angle = editor.crop.angle();
        let is_known = space.0 > 0.0;
        let px = |length: f64| format!("{length:.2}");
        let stage = Part::new("view", format!("p{}-stage", self.number), |id, page| {
            let props = [
                val(
                    "class",
                    "relative w-full flex-1 min-h-0 overflow-clip skin-canvas",
                ),
                val(
                    "events",
                    "pointerdown,pointermove,pointerup,pointercancel,scroll,pinch,resize,dblclick",
                ),
                val("cursor", "move"),
            ];
            page.put_with("view", id, &props, |page| {
                if !is_known {
                    return;
                }
                let props = [
                    val("class", "absolute pointer-events-none"),
                    val("left", px(left)),
                    val("top", px(top)),
                    val("width", px(width)),
                    val("height", px(height)),
                    val("rotate", format!("{angle}deg")),
                    image,
                ];
                page.put("view", &format!("{id}-picture"), &props);
                draw_part(id, part, space, hole, page);
            });
        });
        let zoom = editor.crop.zoomed().max(1.0).ln() / MOST_ZOOM.ln() * 100.0;
        let percent = format!("{:.0}%", editor.crop.zoomed().max(1.0) * 100.0);
        // Without a minus before a zero
        let tilt = editor.crop.tilt + 0.0;
        let has_shape = self.wish.ratio.is_none();
        let shape = editor.shape.clone();
        let is_busy = matches!(self.step, Step::Make(_));
        let part_id = |name: &str| format!("p{}-{name}", self.number);
        let tools = Part::new("view", part_id("tools"), |id, page| {
            let class = "w-full flex-row flex-wrap items-center justify-center gap-x-4 gap-y-2 \
                         px-3 pt-3 shrink-0";
            page.view(id, class, |page| {
                let icons = [
                    (
                        "left",
                        "sf:rotate.left fd:object-rotate-left",
                        tr!("Rotate Left"),
                    ),
                    (
                        "right",
                        "sf:rotate.right fd:object-rotate-right",
                        tr!("Rotate Right"),
                    ),
                    (
                        "mirror",
                        "sf:arrow.left.and.right.righttriangle.left.righttriangle.right \
                         fd:object-flip-horizontal",
                        tr!("Flip Horizontal"),
                    ),
                    (
                        "upside",
                        "sf:arrow.up.and.down.righttriangle.up.righttriangle.down \
                         fd:object-flip-vertical",
                        tr!("Flip Vertical"),
                    ),
                ];
                let group = [flag("separators"), val("size", "sm")];
                page.put_with("button-group", &part_id("turns"), &group, |page| {
                    for (name, icon, label) in icons {
                        let mut props = vec![val("icon", icon), val("label", label)];
                        flag_if(&mut props, "disabled", is_busy);
                        page.put("button", &part_id(name), &props);
                    }
                });
                // The control would say these as plain numbers.
                let slider =
                    |page: &mut Page, name: &str, label: &str, text: &str, more: &[Prop]| {
                        let id = part_id(name);
                        let class = "w-44 shrink-0 flex-col gap-1";
                        page.view(&format!("{id}-box"), class, |page| {
                            let class = "w-full flex-row items-center justify-between gap-2";
                            page.view(&format!("{id}-head"), class, |page| {
                                let class = "text-sm text-fg-muted";
                                page.text(&format!("{id}-label"), label, class);
                                let class = "text-sm text-fg tabular-nums";
                                page.text(&format!("{id}-text"), text, class);
                            });
                            let mut props = vec![val("label", label), flag("plain")];
                            props.extend_from_slice(more);
                            page.put("slider", &id, &props);
                        });
                    };
                let straighten = [
                    val("min", (-crop::TILT).to_string()),
                    val("max", crop::TILT.to_string()),
                    val("from", "0"),
                    val("step", "0.5"),
                    val("value", tilt.to_string()),
                ];
                let text = format!("{tilt}°");
                slider(page, "tilt", tr!("Straighten"), &text, &straighten);
                let zoom = [
                    val("min", "0"),
                    val("max", "100"),
                    val("step", "1"),
                    val("value", format!("{zoom:.1}")),
                ];
                slider(page, "zoom", tr!("Zoom"), &percent, &zoom);
                if has_shape {
                    let props = [val("options", ratios()), val("value", &*shape)];
                    page.put("select", &part_id("shape"), &props);
                }
                let props = [val("label", tr!("Reset")), val("variant", "ghost")];
                page.put("button", &part_id("reset"), &props);
            });
        });
        vec![stage, tools]
    }

    fn actions(&self) -> Actions {
        let part = |name: &str| self.id(name);
        let is_choosing = matches!(self.step, Step::Choose | Step::Read);
        let can_go_on = match &self.step {
            Step::Choose => self.selected.is_some(),
            Step::Adjust(_) => true,
            Step::Read | Step::Make(_) => false,
        };
        let name = self.selected.as_deref().and_then(Path::file_name);
        let note = match (&self.error, &self.step) {
            (Some(error), _) => error.clone(),
            (_, Step::Read) => tr!("Opening…").to_owned(),
            (_, Step::Make(_)) => tr!("Saving…").to_owned(),
            _ => name.map_or(String::new(), |n| shorten(&n.to_string_lossy(), 40)),
        };
        let accept = if is_choosing {
            tr!("Continue")
        } else {
            &*self.wish.accept
        };
        Actions::new()
            .when(!is_choosing, |all| {
                all.extra(&part("back"), tr!("Choose Another…"))
            })
            .note(&part("note"), &note)
            .cancel(&part("cancel"), tr!("Cancel"))
            .confirm(&part("accept"), accept)
            .disabled_if(!can_go_on)
    }

    // -- What people do -----------------------------------------------------------

    fn look(&self, cx: &Cx) {
        cx.work(self.number, |_| Found(look_for_pictures()));
    }

    fn read(&mut self, path: PathBuf, cx: &Cx) {
        self.error = None;
        self.selected = Some(path.clone());
        self.step = Step::Read;
        cx.work(self.number, move |_| {
            let whole = pixels::read(&path, u32::MAX);
            let opened = whole.map(|picture| {
                let size = (picture.width, picture.height);
                (picture.shrink(DETAIL), size)
            });
            Opened(path, opened)
        });
    }

    fn go_on(&mut self, cx: &Cx) {
        match std::mem::replace(&mut self.step, Step::Choose) {
            Step::Choose => {
                if let Some(path) = self.selected.clone() {
                    self.read(path, cx);
                }
            }
            Step::Adjust(editor) => {
                self.error = None;
                self.make(&editor, cx);
                self.step = Step::Make(editor);
            }
            busy => self.step = busy,
        }
    }

    fn make(&self, editor: &Editor, cx: &Cx) {
        let (path, crop, wish) = (editor.path.clone(), editor.crop.clone(), self.wish.clone());
        cx.work(self.number, move |_| {
            let made = pixels::read(&path, u32::MAX).and_then(|picture| {
                let size = crop.result(wish.exact, wish.most);
                let mut result = crop.render(&picture, size);
                drop(picture);
                if wish.is_cut_out {
                    crop::cut_round(&mut result);
                }
                let format = match (wish.format, pixels::is_opaque(&result)) {
                    (Some(Format::Jpeg) | None, false) if wish.is_cut_out => Format::Png,
                    (Some(format), _) => format,
                    (None, true) => Format::Jpeg,
                    (None, false) => Format::Png,
                };
                let data = pixels::encode(&result, format, pixels::about(&path).profile)?;
                let to = pixels::temporary(format.ending());
                byo_kit::files::store(&to, &data)
                    .map_err(|e| tr!("The image can’t be saved: {error}", error = e))?;
                Ok((to, size, format))
            });
            if made.is_ok() {
                remember(&path);
            }
            Made(path, made)
        });
    }

    /// Something that is done to the part. Returns whether there is one.
    fn edit(&mut self, f: impl FnOnce(&mut Editor, (f64, f64))) -> bool {
        let space = self.space;
        match &mut self.step {
            Step::Adjust(editor) => f(editor, space),
            _ => return false,
        }
        true
    }

    fn stage_event(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let of = |name| number(props, name).unwrap_or(0.0);
        let at = (of("x"), of("y"));
        let is_done = match kind {
            "resize" => {
                let space = (of("width"), of("height"));
                if self.space != space {
                    self.space = space;
                    self.redraw(cx);
                }
                return Answer::No;
            }
            "pointerdown" if of("button") == 0.0 => {
                return match self.edit(|editor, space| editor.press(at, space)) {
                    true => Answer::Capture,
                    false => Answer::No,
                };
            }
            "pointermove" => {
                let mut is_other = false;
                self.edit(|editor, space| is_other = editor.drag(at, space));
                is_other
            }
            "pointerup" | "pointercancel" => self.edit(|editor, _| {
                editor.held = None;
                editor.panned = None;
            }),
            "pinch" => {
                let by = number(props, "delta").unwrap_or(1.0);
                self.edit(|editor, space| {
                    editor.panned = None;
                    editor.zoom_at(by, at, space);
                })
            }
            "scroll" if has(props, "mod-ctrl") => {
                let by = (of("delta-y") / 200.0).exp();
                self.edit(|editor, space| editor.zoom_at(by, at, space))
            }
            "scroll" => {
                let by = (of("delta-x"), of("delta-y"));
                self.edit(|editor, space| {
                    let (scale, _) = editor.camera(space);
                    editor.crop.pan((by.0 / scale, by.1 / scale));
                })
            }
            "dblclick" => self.edit(|editor, _| editor.crop.take_all()),
            _ => false,
        };
        if !is_done {
            return Answer::No;
        }
        self.redraw(cx);
        Answer::Yes
    }

    fn key(&mut self, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        let step = if has(props, "mod-shift") { 40.0 } else { 8.0 };
        let pan = |x: f64, y: f64| {
            move |editor: &mut Editor, space: (f64, f64)| {
                let (scale, _) = editor.camera(space);
                editor.crop.pan((x * step / scale, y * step / scale));
            }
        };
        let zoom =
            |by: f64| move |editor: &mut Editor, _: (f64, f64)| editor.crop.zoom(by, (0.0, 0.0));
        let is_done = match key {
            "Escape" => {
                cx.emit("close", &self.object, &[]);
                return Answer::Yes;
            }
            "Enter" => {
                self.go_on(cx);
                true
            }
            // The part moves, so the picture goes the other way.
            "ArrowLeft" => self.edit(pan(1.0, 0.0)),
            "ArrowRight" => self.edit(pan(-1.0, 0.0)),
            "ArrowUp" => self.edit(pan(0.0, 1.0)),
            "ArrowDown" => self.edit(pan(0.0, -1.0)),
            "+" | "=" => self.edit(zoom(1.2)),
            "-" => self.edit(zoom(1.0 / 1.2)),
            _ => false,
        };
        if is_done {
            self.redraw(cx);
            return Answer::Yes;
        }
        Answer::No
    }

    fn configure(&mut self, props: &[Prop]) {
        let of = |name| number(props, name);
        self.size = (
            of("width").unwrap_or(self.size.0),
            height(props).unwrap_or(self.size.1),
        );
        self.has_corners = of("radius") != Some(0.0);
    }
}

/// What is around the part is dark. There are lines in it for thirds, and handles at its corners.
fn draw_part(id: &str, part: Rect, space: (f64, f64), hole: Option<Prop>, page: &mut Page) {
    let [left, top, width, height] = part;
    let mut place = |name: &str, class: &str, [x, y, w, h]: Rect, more: Option<Prop>| {
        let mut props = vec![
            val("class", format!("absolute pointer-events-none {class}")),
            val("left", format!("{x:.2}")),
            val("top", format!("{y:.2}")),
            val("width", format!("{:.2}", w.max(0.0))),
            val("height", format!("{:.2}", h.max(0.0))),
        ];
        props.extend(more);
        page.put("view", &format!("{id}-{name}"), &props);
    };
    let (right, bottom) = (left + width, top + height);
    let dark = "bg-black/55";
    place("above", dark, [0.0, 0.0, space.0, top], None);
    place(
        "below",
        dark,
        [0.0, bottom, space.0, space.1 - bottom],
        None,
    );
    place("before", dark, [0.0, top, left, height], None);
    place("after", dark, [right, top, space.0 - right, height], None);
    if hole.is_some() {
        place("hole", "", part, hole);
    }
    for i in 1..3 {
        let (x, y) = (
            left + width * f64::from(i) / 3.0,
            top + height * f64::from(i) / 3.0,
        );
        place(
            &format!("column{i}"),
            "bg-white/35",
            [x, top, 1.0, height],
            None,
        );
        place(
            &format!("row{i}"),
            "bg-white/35",
            [left, y, width, 1.0],
            None,
        );
    }
    place("edge", "border border-white/90", part, None);
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    for (i, (x, y)) in corners.into_iter().enumerate() {
        let class = "rounded-full rounded-always bg-white shadow-md";
        place(
            &format!("corner{i}"),
            class,
            [x - 5.0, y - 5.0, 10.0, 10.0],
            None,
        );
    }
}

fn draw_file(id: &str, index: usize, path: &Path, page: &mut Page) {
    let class = "w-full h-full flex-col items-center justify-center gap-1.5 px-1";
    let props = [val("index", index.to_string()), val("class", class)];
    page.put_with("list-item", id, &props, |page| {
        let props = [val("path", path.to_string_lossy()), val("size", "96")];
        page.put_with("thumbnail", &format!("{id}-picture"), &props, |page| {
            let props = [val("path", path.to_string_lossy()), val("size", "48")];
            page.put("file-icon", &format!("{id}-icon"), &props);
        });
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let class = "text-xs text-fg truncate max-w-full text-center";
        page.text(&format!("{id}-name"), &shorten(&name, 18), class);
    });
}

impl Item for ImagePicker {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        let wish = Wish::parse(props, &self.object);
        if let Step::Adjust(editor) = &mut self.step
            && wish.ratio != self.wish.ratio
        {
            editor.crop.set_ratio(wish.ratio);
        }
        self.wish = wish;
        self.folder = get(props, "folder")
            .map(PathBuf::from)
            .or(self.folder.take());
        let given = get(props, "path").map(PathBuf::from);
        if given != self.given {
            self.given.clone_from(&given);
            if let Some(path) = given {
                self.read(path, cx);
            }
        }
        if !self.has_looked && self.recent.is_empty() {
            self.look(cx);
        }
        let (props, parts) = self.draw(cx);
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.pictures.end(&cx.out);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let value = get(props, "value").unwrap_or_default();
        match (part, kind) {
            ("stage", _) => return self.stage_event(kind, props, cx),
            ("body", "keydown") => return self.key(props, cx),
            ("window", "close") | ("cancel", "press") => {
                cx.emit("close", &self.object, &[]);
                return Answer::Yes;
            }
            ("window", "configure") => self.configure(props),
            ("window", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("body"), seat));
                return Answer::Yes;
            }
            ("source", "change") => {
                self.source = if value == "folders" {
                    "folders"
                } else {
                    "recent"
                };
                self.selected = None;
                self.error = None;
            }
            ("grid", "range") => {
                let of = |name| number(props, name).unwrap_or(0.0) as usize;
                self.range = (of("first"), of("last") + 1);
            }
            ("grid", "select" | "open") => {
                let name = if kind == "open" { "index" } else { "current" };
                let at = number(props, name).map(|i| i as usize);
                self.selected = at.and_then(|i| self.recent.get(i)).cloned();
                self.error = None;
                if kind == "open" {
                    self.go_on(cx);
                }
            }
            ("browser", "select") => {
                let paths = get(props, "paths").unwrap_or_default();
                let first = paths.lines().next().map(PathBuf::from);
                self.selected = first.filter(|p| p.is_file());
                self.error = None;
            }
            ("browser", "open") => {
                self.selected = get(props, "path").map(PathBuf::from);
                self.go_on(cx);
            }
            ("accept", "press") => self.go_on(cx),
            ("back", "press") => {
                if !matches!(self.step, Step::Make(_)) {
                    self.step = Step::Choose;
                }
            }
            ("left" | "right" | "mirror" | "upside" | "reset", "press") => {
                self.edit(|editor, _| editor.act(part));
            }
            ("tilt", "input" | "change") => {
                let degrees = value.parse().unwrap_or(0.0);
                self.edit(|editor, _| editor.crop.set_tilt(degrees));
            }
            ("zoom", "input" | "change") => {
                let to = MOST_ZOOM.powf(value.parse().unwrap_or(0.0) / 100.0);
                self.edit(|editor, _| {
                    let by = to / editor.crop.zoomed();
                    editor.crop.zoom(by, (0.0, 0.0));
                });
            }
            ("shape", "change") => {
                self.edit(|editor, _| {
                    let (width, height) = editor.crop.size();
                    let ratio = match value {
                        "original" => Some(width / height),
                        other => crop::parse_ratio(other),
                    };
                    value.clone_into(&mut editor.shape);
                    editor.crop.set_ratio(ratio);
                });
            }
            _ => return Answer::No,
        }
        self.redraw(cx);
        Answer::Yes
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        let done = match done.downcast::<Found>() {
            Ok(found) => {
                self.recent = found.0;
                self.has_looked = true;
                return self.redraw(cx);
            }
            Err(other) => other,
        };
        let done = match done.downcast::<Opened>() {
            Ok(opened) => {
                let Opened(path, result) = *opened;
                // Someone may have gone on to another one.
                if !matches!(self.step, Step::Read) || self.selected.as_ref() != Some(&path) {
                    return;
                }
                self.step = match result {
                    Ok((picture, size)) => {
                        let crop = Crop::new(size.0, size.1, self.wish.ratio);
                        Step::Adjust(Box::new(Editor {
                            path,
                            picture,
                            is_flipped: false,
                            crop,
                            shape: "free".into(),
                            held: None,
                            panned: None,
                        }))
                    }
                    Err(error) => {
                        self.error = Some(error);
                        Step::Choose
                    }
                };
                return self.redraw(cx);
            }
            Err(other) => other,
        };
        let Ok(made) = done.downcast::<Made>() else {
            return;
        };
        let Made(source, result) = *made;
        if let Step::Make(editor) = std::mem::replace(&mut self.step, Step::Choose) {
            self.step = Step::Adjust(editor);
        }
        match result {
            Ok((path, (width, height), format)) => {
                let props = [
                    val("path", path.to_string_lossy()),
                    val("type", format.mime()),
                    val("width", width.to_string()),
                    val("height", height.to_string()),
                    val("source", source.to_string_lossy()),
                ];
                cx.emit("select", &self.object, &props);
            }
            Err(error) => self.error = Some(error),
        }
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        self.pictures.clear(&cx.out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor() -> Editor {
        Editor {
            path: "/a.png".into(),
            picture: Picture {
                width: 1,
                height: 1,
                rgba: vec![0; 4],
            },
            is_flipped: false,
            crop: Crop::new(400, 200, None),
            shape: "free".into(),
            held: None,
            panned: None,
        }
    }

    #[test]
    fn where_it_is_on_the_stage() {
        let space = (472.0, 472.0);
        let mut editor = editor();
        assert_eq!(editor.part_on(space), [36.0, 136.0, 400.0, 200.0]);
        assert_eq!(editor.picture_on(space), [36.0, 136.0, 400.0, 200.0]);
        // The part always fills the stage, and the picture is around it.
        editor.zoom_at(2.0, (236.0, 236.0), space);
        assert_eq!(editor.part_on(space), [36.0, 136.0, 400.0, 200.0]);
        assert_eq!(editor.picture_on(space), [-164.0, 36.0, 800.0, 400.0]);
    }

    #[test]
    fn edges_can_be_grabbed() {
        let part = [100.0, 100.0, 200.0, 100.0];
        assert_eq!(edges_at(part, (95.0, 150.0)), Some((-1, 0)));
        assert_eq!(edges_at(part, (305.0, 195.0)), Some((1, 1)));
        assert_eq!(edges_at(part, (200.0, 150.0)), None);
        assert_eq!(edges_at(part, (100.0, 400.0)), None);
        let space = (472.0, 472.0);
        let mut editor = editor();
        editor.press((36.0, 236.0), space);
        editor.drag((86.0, 236.0), space);
        // It doesn't jump into the middle until it is released.
        assert_eq!(editor.part_on(space), [86.0, 136.0, 350.0, 200.0]);
        editor.held = None;
        let [left, _, width, _] = editor.part_on(space);
        assert_eq!((left.round(), width.round()), (36.0, 400.0));
    }

    #[test]
    fn what_an_app_wants() {
        let props = [
            val("width", "200"),
            val("height", "100"),
            val("parent", "main"),
            val("format", "webp"),
        ];
        let wish = Wish::parse(&props, "notes:p");
        assert_eq!(wish.parent.as_deref(), Some("notes:main"));
        assert_eq!((wish.ratio, wish.exact), (Some(2.0), Some((200, 100))));
        assert_eq!(wish.format, Some(Format::Webp));
        let wish = Wish::parse(&[val("shape", "round")], "notes:p");
        assert!(wish.is_round && !wish.is_cut_out && wish.ratio == Some(1.0));
    }
}
