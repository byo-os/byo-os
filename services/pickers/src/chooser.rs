//! What one chooses a color with. It is the same in a window, below a `color-well`, and in views of apps.

use std::any::Any;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::icons::{self, Picture};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, has, number};

use crate::color::{Cmyk, Color, Hsb};
use crate::crayons;
use crate::cx::{Answer, Cx, Pictures};
use crate::saved::Palette;

/// How wide it is, and how high with everything there is
pub const WIDTH: f64 = 288.0;
pub const HEIGHT: f64 = 536.0;

const PAGE: f64 = 348.0;
const WHEEL: f64 = 232.0;
/// How long the sliders are that have a label and a number next to them
const SLIDER: f64 = 196.0;
const IMAGE: (f64, f64) = (WIDTH, 260.0);
const IN_ROW: usize = 11;

/// Pictures are read about as large as they are shown.
const DETAIL: u32 = 576;

/// Names, icons and labels. Next to each other, words would need more space than there is.
const PAGES: [(&str, &str, &str); 5] = [
    ("wheel", "sf:paintpalette fd:color-select", "Wheel"),
    (
        "sliders",
        "sf:slider.horizontal.3 fd:preferences-system",
        "Sliders",
    ),
    ("palettes", "sf:square.grid.3x3 fd:view-grid", "Palettes"),
    ("image", "sf:photo fd:image-x-generic", "Image"),
    ("crayons", "sf:pencil fd:document-edit", "Crayons"),
];
const SLIDERS: &str = "rgb=RGB\nhsb=HSB\ncmyk=CMYK\ngray=Gray";

/// Palettes that are always there
const BUILT_IN: [(&str, &[u32]); 3] = [
    (
        "Basic",
        &[
            0xef4444, 0xf97316, 0xf59e0b, 0xeab308, 0x84cc16, 0x22c55e, 0x10b981, 0x14b8a6,
            0x06b6d4, 0x0ea5e9, 0x3b82f6, 0x6366f1, 0x8b5cf6, 0xa855f7, 0xd946ef, 0xec4899,
            0xf43f5e, 0x78350f, 0x000000, 0x3f3f46, 0x71717a, 0xa1a1aa, 0xe4e4e7, 0xffffff,
        ],
    ),
    (
        "Pastel",
        &[
            0xfecaca, 0xfed7aa, 0xfde68a, 0xfef08a, 0xd9f99d, 0xbbf7d0, 0xa7f3d0, 0x99f6e4,
            0xa5f3fc, 0xbae6fd, 0xbfdbfe, 0xc7d2fe, 0xddd6fe, 0xe9d5ff, 0xf5d0fe, 0xfbcfe8,
        ],
    ),
    (
        "Dark",
        &[
            0x7f1d1d, 0x7c2d12, 0x78350f, 0x713f12, 0x365314, 0x14532d, 0x064e3b, 0x134e4a,
            0x164e63, 0x0c4a6e, 0x1e3a8a, 0x312e81, 0x4c1d95, 0x581c87, 0x701a75, 0x831843,
        ],
    ),
];

/// What the app should hear about
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Told {
    Nothing,
    /// The color is another one, but may still change.
    Input,
    Change,
}

pub struct Chooser {
    number: u64,
    pub color: Color,
    /// These keep what gets lost in the color, such as the hue of black.
    hsb: Hsb,
    cmyk: Cmyk,
    /// What it was at first
    before: Color,
    pub has_alpha: bool,
    /// The window that a dialog belongs to
    pub parent: Option<String>,
    page: String,
    sliders: String,
    /// The built-in ones come first.
    palette: usize,
    is_renaming: bool,
    crayon: Option<usize>,
    /// What the pointer is dragging
    dragged: Option<String>,
    /// The swatch that the menu is about
    swatch: Option<String>,
    own: Option<(PathBuf, Option<Picture>)>,
    /// Someone is choosing a file or a color of the screen, and has to see what is there.
    pub is_away: bool,
    has_chosen: bool,
    pictures: Pictures,
}

struct Channel {
    name: &'static str,
    label: &'static str,
    /// What 1 is shown as
    most: f64,
}

fn channel(name: &'static str, label: &'static str, most: f64) -> Channel {
    Channel { name, label, most }
}

fn px(length: f64) -> String {
    format!("{length:.1}")
}

/// Whatever is behind a color that one can see through
fn checker(x: usize, y: usize) -> Color {
    match (x / 4 + y / 4) % 2 {
        0 => Color::WHITE,
        _ => Color::new(0.8, 0.8, 0.8),
    }
}

fn picture(width: usize, height: usize, f: impl Fn(usize, usize) -> [u8; 4]) -> Picture {
    let pixels = (0..height).flat_map(|y| (0..width).map(move |x| (x, y)));
    Picture {
        width: width as u32,
        height: height as u32,
        rgba: pixels.flat_map(|(x, y)| f(x, y)).collect(),
    }
}

/// Hue around the center, and saturation from there to the edge
fn wheel_at(x: f64, y: f64) -> (f64, f64) {
    (y.atan2(x).to_degrees().rem_euclid(360.0), x.hypot(y))
}

fn wheel(size: usize) -> Picture {
    let radius = size as f64 / 2.0;
    picture(size, size, |x, y| {
        let (dx, dy) = (x as f64 + 0.5 - radius, y as f64 + 0.5 - radius);
        let (h, away) = wheel_at(dx, dy);
        let color = Hsb {
            h,
            s: (away / radius).min(1.0),
            b: 1.0,
        };
        let edge = (radius - away).clamp(0.0, 1.0);
        color.color().with_alpha(edge).bytes()
    })
}

/// All hues next to each other, from white over the color itself to black
fn spectrum_at(x: f64, y: f64) -> Color {
    let y = y.clamp(0.0, 1.0) * 2.0;
    let color = Hsb {
        h: x.clamp(0.0, 1.0) * 359.9,
        s: y.min(1.0),
        b: (2.0 - y).min(1.0),
    };
    color.color()
}

/// Where a picture is in the space for it, as left, top, width and height
fn fit(picture: &Picture, (width, height): (f64, f64)) -> [f64; 4] {
    let (w, h) = (f64::from(picture.width), f64::from(picture.height));
    let scale = (width / w).min(height / h);
    let (w, h) = (w * scale, h * scale);
    [(width - w) / 2.0, (height - h) / 2.0, w, h]
}

fn color_of_code(code: u32) -> Color {
    let [_, r, g, b] = code.to_be_bytes();
    Color::from_bytes([r, g, b, 255])
}

impl Chooser {
    pub fn new(number: u64, color: Color, cx: &Cx) -> Self {
        let or = |text: &str, or: &str, all: &str| {
            let is_known = all.lines().any(|l| l.split('=').next() == Some(text));
            if is_known { text } else { or }.to_owned()
        };
        Self {
            number,
            color,
            hsb: color.hsb(),
            cmyk: color.cmyk(),
            before: color,
            has_alpha: false,
            parent: None,
            page: PAGES
                .iter()
                .find(|(name, ..)| *name == cx.saved.page)
                .map_or("wheel", |(name, ..)| name)
                .to_owned(),
            sliders: or(&cx.saved.sliders, "rgb", SLIDERS),
            palette: 0,
            is_renaming: false,
            crayon: None,
            dragged: None,
            swatch: None,
            own: None,
            is_away: false,
            has_chosen: false,
            pictures: Pictures::default(),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    /// Another color, also from the app
    pub fn set(&mut self, color: Color) {
        let alpha = if self.has_alpha { color.a } else { 1.0 };
        self.color = color.with_alpha(alpha);
        let mut hsb = color.hsb();
        // Gray has no hue, and black no saturation. They come back if it gets lighter again.
        if hsb.s == 0.0 {
            hsb.h = self.hsb.h;
        }
        if hsb.b == 0.0 {
            hsb.s = self.hsb.s;
        }
        self.hsb = hsb;
        self.cmyk = color.cmyk();
        if self
            .crayon
            .is_some_and(|c| crayons::color(c).hex() != color.with_alpha(1.0).hex())
        {
            self.crayon = None;
        }
    }

    /// The app has another one, which is where people start from.
    pub fn start_with(&mut self, color: Color) {
        self.set(color);
        self.before = self.color;
        self.has_chosen = false;
    }

    // -- Sliders ----------------------------------------------------------------

    fn channels(&self) -> Vec<Channel> {
        match &*self.sliders {
            "hsb" => vec![
                channel("h", "H", 360.0),
                channel("s", "S", 100.0),
                channel("v", "B", 100.0),
            ],
            "cmyk" => vec![
                channel("c", "C", 100.0),
                channel("m", "M", 100.0),
                channel("y", "Y", 100.0),
                channel("k", "K", 100.0),
            ],
            "gray" => vec![channel("w", "W", 100.0)],
            _ => vec![
                channel("r", "R", 255.0),
                channel("g", "G", 255.0),
                channel("b", "B", 255.0),
            ],
        }
    }

    /// Where a slider is, from 0 to 1
    fn value(&self, name: &str) -> f64 {
        match name {
            "r" => self.color.r,
            "g" => self.color.g,
            "b" => self.color.b,
            "a" => self.color.a,
            "h" => self.hsb.h / 360.0,
            "s" => self.hsb.s,
            "v" => self.hsb.b,
            "c" => self.cmyk.c,
            "m" => self.cmyk.m,
            "y" => self.cmyk.y,
            "k" => self.cmyk.k,
            _ => self.color.gray(),
        }
    }

    /// The color with a slider somewhere else, and in the other ways to say it
    fn moved(&self, name: &str, to: f64) -> (Color, Hsb, Cmyk) {
        let to = to.clamp(0.0, 1.0);
        let (mut color, mut hsb, mut cmyk) = (self.color, self.hsb, self.cmyk);
        match name {
            "r" => color.r = to,
            "g" => color.g = to,
            "b" => color.b = to,
            "a" => color.a = to,
            "h" => hsb.h = to * 360.0,
            "s" => hsb.s = to,
            "v" => hsb.b = to,
            "c" => cmyk.c = to,
            "m" => cmyk.m = to,
            "y" => cmyk.y = to,
            "k" => cmyk.k = to,
            _ => color = Color::new(to, to, to).with_alpha(color.a),
        }
        match name {
            "h" | "s" | "v" => color = hsb.color().with_alpha(color.a),
            "c" | "m" | "y" | "k" => color = cmyk.color().with_alpha(color.a),
            _ => {}
        }
        (color, hsb, cmyk)
    }

    fn slide(&mut self, name: &str, to: f64) {
        let (color, hsb, cmyk) = self.moved(name, to);
        self.set(color);
        match name {
            "h" | "s" | "v" => self.hsb = hsb,
            "c" | "m" | "y" | "k" => self.cmyk = cmyk,
            _ => {}
        }
    }

    /// A slider that shows which color there is at each place
    fn strip(&mut self, name: &str, label: &str, length: f64, cx: &Cx) -> Part {
        const POINTS: usize = 96;
        let colors: Vec<Color> = (0..POINTS)
            .map(|i| self.moved(name, i as f64 / (POINTS - 1) as f64).0)
            .collect();
        let is_alpha = name == "a";
        let key: String = [0, POINTS / 4, POINTS / 2, POINTS - 1]
            .map(|i| colors[i].hex())
            .concat();
        let image = self.pictures.get(&cx.out, &format!("{name}-{key}"), || {
            // Squares can only be seen where the opacity is chosen.
            picture(POINTS * 2, if is_alpha { 16 } else { 1 }, |x, y| {
                let color = colors[x / 2];
                match is_alpha {
                    true => color.over(checker(x, y)).bytes(),
                    false => color.with_alpha(1.0).bytes(),
                }
            })
        });
        let at = self.value(name).clamp(0.0, 1.0) * (length - 16.0);
        Part::new("view", self.id(&format!("s-{name}")), |id, page| {
            let class = format!(
                "relative h-4 w-[{length}px] shrink-0 rounded-full border border-line-faint"
            );
            let props = [
                val("class", class),
                val("events", "pointerdown,pointermove,pointerup,keydown"),
                val("label", label),
                flag("focusable"),
                image,
            ];
            page.put_with("view", id, &props, |page| {
                let class = "absolute top-[-1px] w-4 h-4 rounded-full border-2 border-white shadow-md \
                             pointer-events-none";
                let props = [val("class", class), val("left", px(at - 1.0))];
                page.put("view", &format!("{id}-knob"), &props);
            });
        })
    }

    // -- Drawing ------------------------------------------------------------------

    /// Everything, in a column that is [`WIDTH`] wide
    pub fn parts(&mut self, cx: &Cx) -> Vec<Part> {
        self.pictures.begin();
        let mut parts = vec![Part::new("button-group", self.id("tabs"), |id, page| {
            page.put_with("button-group", id, &[val("size", "sm")], |page| {
                for (name, icon, label) in PAGES {
                    let mut props = vec![val("icon", icon), val("label", label)];
                    flag_if(&mut props, "selected", self.page == name);
                    page.put("button", &self.id(&format!("tab-{name}")), &props);
                }
            });
        })];
        let content = match &*self.page {
            "sliders" => self.draw_sliders(cx),
            "palettes" => self.draw_palettes(cx),
            "image" => self.draw_image(cx),
            "crayons" => self.draw_crayons(cx),
            _ => self.draw_wheel(cx),
        };
        // Each page has a name of its own, so that none has parts of another.
        let page_id = self.id(&format!("page-{}", self.page));
        parts.push(Part::new("view", page_id, |id, page| {
            let class =
                format!("w-full h-[{PAGE}px] shrink-0 flex-col items-center gap-3 overflow-clip");
            page.view(id, &class, |page| {
                content.into_iter().for_each(|part| part.draw(page));
            });
        }));
        if self.has_alpha {
            parts.push(self.strip("a", "Opacity", WIDTH, cx));
        }
        parts.push(self.draw_foot(cx));
        parts.push(self.draw_row("recent", "Recent", &cx.saved.recent));
        parts.push(self.draw_row("saved", "Saved", &cx.saved.colors));
        parts
    }

    /// Once that is sent
    pub fn sent(&mut self, cx: &Cx) {
        self.pictures.end(&cx.out);
    }

    pub fn end(&mut self, cx: &Cx) {
        self.pictures.clear(&cx.out);
        let (menu, file) = (self.id("menu"), self.id("file"));
        cx.page(|page| {
            if self.swatch.is_some() {
                page.remove("popup", &menu);
            }
            if self.is_away {
                page.remove("file-dialog", &file);
            }
        });
    }

    fn draw_wheel(&mut self, cx: &Cx) -> Vec<Part> {
        let image = self
            .pictures
            .get(&cx.out, "wheel", || wheel(WHEEL as usize * 2));
        let (hsb, radius) = (self.hsb, WHEEL / 2.0);
        let (sin, cos) = hsb.h.to_radians().sin_cos();
        let (x, y) = (cos * hsb.s * radius, sin * hsb.s * radius);
        let color = self.color.with_alpha(1.0).hex();
        let wheel = Part::new("view", self.id("wheel"), |id, page| {
            let class = "relative shrink-0 rounded-full mt-3";
            let props = [
                val("class", class),
                val("width", px(WHEEL)),
                val("height", px(WHEEL)),
                val("events", "pointerdown,pointermove,pointerup,keydown"),
                val("label", "Hue and saturation"),
                flag("focusable"),
                image,
            ];
            page.put_with("view", id, &props, |page| {
                let class = "absolute left-0 top-0 w-full h-full rounded-full bg-black \
                             pointer-events-none";
                let dark = [
                    val("class", class),
                    val("opacity", format!("{:.3}", 1.0 - hsb.b)),
                ];
                page.put("view", &format!("{id}-dark"), &dark);
                let knob = [
                    val(
                        "class",
                        "absolute w-5 h-5 rounded-full border-2 border-white shadow-md \
                         pointer-events-none",
                    ),
                    val("background-color", &*color),
                    val("left", px(radius + x - 10.0)),
                    val("top", px(radius + y - 10.0)),
                ];
                page.put("view", &format!("{id}-knob"), &knob);
            });
        });
        vec![wheel, self.strip("v", "Brightness", WIDTH, cx)]
    }

    fn draw_sliders(&mut self, cx: &Cx) -> Vec<Part> {
        let mut parts = vec![Part::new("segmented", self.id("kinds"), |id, page| {
            let props = [
                val("options", SLIDERS),
                val("value", &*self.sliders),
                val("size", "sm"),
                val("class", "w-full mt-2"),
            ];
            page.put("segmented", id, &props);
        })];
        for channel in self.channels() {
            let strip = self.strip(channel.name, channel.label, SLIDER, cx);
            let value = (self.value(channel.name) * channel.most).round();
            let field = self.id(&format!("n-{}", channel.name));
            parts.push(Part::new(
                "view",
                self.id(&format!("row-{}", channel.name)),
                |id, page| {
                    page.view(id, "w-full flex-row items-center gap-2.5", |page| {
                        page.text(
                            &format!("{id}-label"),
                            channel.label,
                            "text-sm text-fg-muted w-4",
                        );
                        strip.draw(page);
                        let props = [
                            val("value", format!("{value}")),
                            val("spelling", "off"),
                            val("events", "change"),
                            val("class", "flex-1 min-w-0"),
                        ];
                        page.put("text-field", &field, &props);
                    });
                },
            ));
        }
        parts
    }

    fn draw_image(&mut self, cx: &Cx) -> Vec<Part> {
        let (name, image, at) = match &self.own {
            Some((path, Some(own))) => {
                let key = format!("own-{}", path.display());
                let image = self.pictures.get(&cx.out, &key, || own.clone());
                ("own", image, fit(own, IMAGE))
            }
            _ => {
                let image = self.pictures.get(&cx.out, "spectrum", || {
                    let (width, height) = (IMAGE.0 as usize, IMAGE.1 as usize);
                    picture(width, height, |x, y| {
                        spectrum_at(x as f64 / width as f64, y as f64 / height as f64).bytes()
                    })
                });
                ("spectrum", image, [0.0, 0.0, IMAGE.0, IMAGE.1])
            }
        };
        let [left, top, width, height] = at;
        let is_own = self.own.is_some();
        let cannot = matches!(&self.own, Some((_, None)));
        let part = self.id(name);
        let place = Part::new("view", self.id("image"), |id, page| {
            let class = "relative w-full shrink-0 rounded-lg overflow-clip bg-control/30 mt-2";
            let props = [val("class", class), val("height", px(IMAGE.1))];
            page.put_with("view", id, &props, |page| {
                let props = [
                    val("class", "absolute"),
                    val("left", px(left)),
                    val("top", px(top)),
                    val("width", px(width)),
                    val("height", px(height)),
                    val("events", "pointerdown,pointermove,pointerup"),
                    val("cursor", "crosshair"),
                    image,
                ];
                page.put("view", &part, &props);
            });
        });
        let (open, back) = (self.id("open"), self.id("spectrum-again"));
        let buttons = Part::new("view", self.id("image-row"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-2", |page| {
                let props = [val("label", "Choose a picture…")];
                page.put("button", &open, &props);
                if is_own {
                    let props = [val("label", "Spectrum"), val("variant", "ghost")];
                    page.put("button", &back, &props);
                }
                if cannot {
                    let class = "text-xs text-fg-muted truncate";
                    page.text(&format!("{id}-note"), "It can't be read", class);
                }
            });
        });
        vec![place, buttons]
    }

    fn draw_crayons(&mut self, cx: &Cx) -> Vec<Part> {
        let red = crayons::pictures();
        let (width, height) = crayons::size();
        let mut all = Vec::new();
        for i in 0..crayons::ALL.len() {
            let stage = crayons::stage(cx.saved.uses(i));
            let Some(red) = red.get(stage) else {
                continue;
            };
            let name = format!("crayon-{i}-{stage}");
            let image = self
                .pictures
                .get(&cx.out, &name, || crayons::tint(red, crayons::color(i)));
            let wide = crayons::HEIGHT * f64::from(red.width) / f64::from(red.height);
            let (x, y) = crayons::place(i);
            let lift = if self.crayon == Some(i) {
                crayons::LIFT
            } else {
                0.0
            };
            all.push([
                val(
                    "class",
                    "absolute pointer-events-none transition-transform duration-150",
                ),
                val("left", px(x + (crayons::APART - wide) / 2.0)),
                val("top", px(y)),
                val("width", px(wide)),
                val("height", px(crayons::HEIGHT)),
                val("translate-y", px(-lift)),
                image,
            ]);
        }
        let crayons = Part::new("view", self.id("box"), |id, page| {
            let props = [
                val("class", "relative shrink-0 rounded-b-md overflow-clip"),
                val("width", px(width)),
                val("height", px(height)),
                val("events", "pointerdown,keydown"),
                val("label", "Crayons"),
                flag("focusable"),
            ];
            page.put_with("view", id, &props, |page| {
                for (i, props) in all.iter().enumerate() {
                    page.put("view", &format!("{id}-{i}"), props);
                }
            });
        });
        let name = self.crayon.and_then(|c| crayons::ALL.get(c));
        let name = name.map_or("Choose a crayon", |c| c.0);
        let is_used = cx.saved.crayons.iter().any(|n| *n > 0);
        let new = self.id("new-box");
        let foot = Part::new("view", self.id("box-row"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-2 mt-[-8px]", |page| {
                let class = "text-sm text-fg flex-1 min-w-0 truncate";
                page.text(&format!("{id}-name"), name, class);
                let mut props = vec![
                    val("label", "New box"),
                    val("size", "sm"),
                    val("variant", "ghost"),
                ];
                flag_if(&mut props, "disabled", !is_used);
                page.put("button", &new, &props);
            });
        });
        vec![crayons, foot]
    }

    /// The palette that is shown, if it is one of the person's own
    fn own_palette(&self, cx: &Cx) -> Option<usize> {
        let own = self.palette.checked_sub(BUILT_IN.len())?;
        (own < cx.saved.palettes.len()).then_some(own)
    }

    fn colors_in_palette(&self, cx: &Cx) -> Vec<Color> {
        if let Some(own) = self.own_palette(cx) {
            return cx.saved.palettes[own].colors.clone();
        }
        let (_, codes) = BUILT_IN[self.palette.min(BUILT_IN.len() - 1)];
        codes.iter().map(|c| color_of_code(*c)).collect()
    }

    fn draw_palettes(&mut self, cx: &Cx) -> Vec<Part> {
        let own = self.own_palette(cx);
        let names = BUILT_IN.iter().map(|p| p.0);
        let names = names.chain(cx.saved.palettes.iter().map(|p| &*p.name));
        let options: String = names
            .enumerate()
            .map(|(i, n)| format!("{i}={n}\n"))
            .collect();
        let palette = if own.is_some() || self.palette < BUILT_IN.len() {
            self.palette
        } else {
            0
        };
        let (select, rename) = (self.id("palette"), self.id("rename"));
        let (add, more) = (self.id("add"), self.id("more"));
        let is_renaming = self.is_renaming && own.is_some();
        let top = Part::new("view", self.id("palette-row"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-2 mt-2", |page| {
                if let (true, Some(own)) = (is_renaming, own) {
                    let props = [
                        val("value", &*cx.saved.palettes[own].name),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                        flag("autofocus"),
                    ];
                    page.put("text-field", &rename, &props);
                } else {
                    let props = [
                        val("options", &*options),
                        val("value", palette.to_string()),
                        val("class", "flex-1 min-w-0"),
                    ];
                    page.put("select", &select, &props);
                }
                if own.is_some() {
                    page.put("button", &add, &[val("label", "Add color")]);
                }
                page.put("button", &more, &[val("label", "…")]);
            });
        });
        let colors = self.colors_in_palette(cx);
        let current = self.color.hex();
        let part = |i: usize| self.id(&format!("swatch-{i}"));
        let grid = Part::new("scroll-view", self.id("palette-colors"), |id, page| {
            let class = [val("class", "w-full flex-1 min-h-0")];
            page.put_with("scroll-view", id, &class, |page| {
                let class = "w-full flex-row flex-wrap content-start items-start gap-2 p-1";
                page.view(&format!("{id}-all"), class, |page| {
                    if colors.is_empty() {
                        let class = "text-sm text-fg-muted";
                        page.text(&format!("{id}-none"), "There is no color in it yet", class);
                    }
                    for (i, color) in colors.iter().enumerate() {
                        swatch(page, &part(i), *color, "w-7 h-7", color.hex() == current);
                    }
                });
            });
        });
        vec![top, grid]
    }

    fn draw_foot(&self, cx: &Cx) -> Part {
        let has_eyedropper = cx.eyedropper.is_some();
        Part::new("view", self.id("foot"), |id, page| {
            let class = "w-full flex-row items-center gap-2 shrink-0";
            page.view(id, class, |page| {
                let class = "relative w-14 h-control shrink-0 rounded-control overflow-clip \
                             border border-line";
                page.view(&format!("{id}-pair"), class, |page| {
                    // One half is as it was, and brings that back.
                    let class = "absolute top-0 left-0 w-1/2 h-full";
                    let new = [
                        val("class", class),
                        val("background-color", self.color.hex()),
                    ];
                    page.put("view", &self.id("new"), &new);
                    let class = "absolute top-0 left-1/2 w-1/2 h-full";
                    let old = [
                        val("class", class),
                        val("background-color", self.before.hex()),
                        val("events", "pointerdown"),
                        val("cursor", "pointer"),
                    ];
                    page.put("view", &self.id("before"), &old);
                });
                let props = [
                    val("value", self.color.hex()),
                    val("spelling", "off"),
                    val("events", "change"),
                    val("class", "flex-1 min-w-0"),
                    val("text-class", "font-mono"),
                ];
                page.put("text-field", &self.id("hex"), &props);
                if has_eyedropper {
                    let props = [
                        val("label", "Pick…"),
                        val("tooltip", "Pick a color from the screen"),
                        val("class", "shrink-0"),
                    ];
                    page.put("button", &self.id("eyedropper"), &props);
                }
                page.put("button", &self.id("keep"), &[val("label", "Save")]);
            });
        })
    }

    fn draw_row(&self, name: &str, title: &str, colors: &[Color]) -> Part {
        let current = self.color.hex();
        Part::new("view", self.id(name), |id, page| {
            page.view(id, "w-full flex-col gap-1 shrink-0", |page| {
                page.text(&format!("{id}-title"), title, "text-xs text-fg-muted");
                let class = "w-full h-5 flex-row gap-1.5";
                page.view(&format!("{id}-all"), class, |page| {
                    // The newest ones, if there are more than fit
                    let first = match name {
                        "saved" => colors.len().saturating_sub(IN_ROW),
                        _ => 0,
                    };
                    let shown = colors.iter().enumerate().skip(first).take(IN_ROW);
                    for (i, color) in shown {
                        let is_current = color.hex() == current;
                        swatch(page, &format!("{id}-{i}"), *color, "w-5 h-5", is_current);
                    }
                });
            });
        })
    }

    // -- What people do -------------------------------------------------------------

    pub fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        let (answer, told) = self.handle(kind, part, props, cx);
        if told == Told::Change {
            self.note(cx);
        }
        (answer, told)
    }

    fn note(&mut self, cx: &mut Cx) {
        cx.saved.note(self.color, self.has_chosen);
        self.has_chosen = true;
        cx.save_colors();
    }

    fn handle(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        const NONE: (Answer, Told) = (Answer::Yes, Told::Nothing);
        const CHANGED: (Answer, Told) = (Answer::Yes, Told::Change);
        let value = get(props, "value").unwrap_or_default();
        let seat = get(props, "seat").unwrap_or_default();
        match (kind, part) {
            ("pointerdown", "wheel" | "own" | "spectrum") => {
                if number(props, "button").unwrap_or(0.0) != 0.0 {
                    return NONE;
                }
                self.dragged = Some(part.to_owned());
                self.point(part, props);
                return (Answer::Capture, Told::Input);
            }
            ("pointerdown", _) if part.starts_with("s-") => {
                self.dragged = Some(part.to_owned());
                self.point(part, props);
                return (Answer::Capture, Told::Input);
            }
            ("pointermove", _) if self.dragged.as_deref() == Some(part) => {
                self.point(part, props);
                return (Answer::Yes, Told::Input);
            }
            ("pointerup", _) if self.dragged.as_deref() == Some(part) => {
                self.dragged = None;
                return CHANGED;
            }
            ("keydown", "wheel" | "box") => return self.arrow(part, props, cx),
            ("keydown", _) if part.starts_with("s-") => return self.arrow(part, props, cx),
            ("press", _) if part.starts_with("tab-") => {
                let name = &part[4..];
                name.clone_into(&mut self.page);
                name.clone_into(&mut cx.saved.page);
                cx.saved.store();
                if name == "image" && self.own.is_none() {
                    self.read_picture(cx.saved.picture.clone(), cx);
                }
            }
            ("change", "kinds") => {
                value.clone_into(&mut self.sliders);
                value.clone_into(&mut cx.saved.sliders);
                cx.saved.store();
            }
            ("change", "hex") => {
                let Some(color) = Color::parse(value) else {
                    self.show_again(part, &self.color.hex(), cx);
                    return NONE;
                };
                // Six digits say nothing about how much one sees through it.
                let alpha = if color.a < 1.0 { color.a } else { self.color.a };
                self.set(color.with_alpha(alpha));
                return CHANGED;
            }
            ("change", _) if part.starts_with("n-") => {
                let name = &part[2..];
                let channel = self.channels().into_iter().find(|c| c.name == name);
                let to = value
                    .trim()
                    .trim_end_matches(['%', '°'])
                    .parse::<f64>()
                    .ok();
                let Some((channel, to)) = channel.zip(to.filter(|n| n.is_finite())) else {
                    return NONE;
                };
                self.slide(channel.name, to / channel.most);
                return CHANGED;
            }
            ("pointerdown", "before") => {
                self.set(self.before);
                return CHANGED;
            }
            ("pointerdown", "box") => {
                let at = number(props, "x").zip(number(props, "y"));
                if let Some(crayon) = at.and_then(|(x, y)| crayons::at(x, y, |c| cx.saved.uses(c)))
                {
                    return self.take_crayon(crayon, cx);
                }
            }
            ("press", "new-box") => {
                cx.saved.crayons.clear();
                cx.save_colors();
            }
            ("press", "keep") => {
                let hex = self.color.hex();
                cx.saved.colors.retain(|c| c.hex() != hex);
                cx.saved.colors.push(self.color);
                cx.save_colors();
            }
            ("press", "eyedropper") => {
                if let Some(target) = cx.eyedropper.clone() {
                    self.is_away = true;
                    let seat = [val("seat", seat)];
                    cx.ask("color", &target, &seat, (self.number, "color"));
                }
            }
            ("press", "open") => self.ask_for_picture(cx),
            ("press", "spectrum-again") => {
                self.own = None;
                cx.saved.picture = None;
                cx.saved.store();
            }
            ("select" | "close", "file") => {
                self.is_away = false;
                let id = self.id("file");
                cx.page(|page| page.remove("file-dialog", &id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                if let Some(path) = path.filter(|_| kind == "select") {
                    self.read_picture(Some(path.into()), cx);
                }
            }
            ("change", "palette") => {
                self.palette = value.parse().unwrap_or(0);
                self.is_renaming = false;
            }
            ("change", "rename") => {
                let name = value.trim();
                if let Some(own) = self.own_palette(cx).filter(|_| self.is_renaming)
                    && !name.is_empty()
                {
                    name.clone_into(&mut cx.saved.palettes[own].name);
                    cx.save_colors();
                }
                self.is_renaming = false;
            }
            ("press", "add") => {
                if let Some(own) = self.own_palette(cx) {
                    cx.saved.palettes[own].colors.push(self.color);
                    cx.save_colors();
                }
            }
            ("press", "more") => self.open_menu(None, props, cx),
            ("close", "menu") => {
                self.swatch = None;
                let id = self.id("menu");
                cx.page(|page| page.remove("popup", &id));
            }
            ("activate", _) if part.starts_with("do-") => self.act(&part[3..], cx),
            ("pointerdown", _) => {
                let Some(color) = self.color_of(part, cx) else {
                    return (Answer::No, Told::Nothing);
                };
                if number(props, "button") == Some(2.0) {
                    self.open_menu(Some(part), props, cx);
                    return NONE;
                }
                self.set(color);
                return CHANGED;
            }
            _ => return (Answer::No, Told::Nothing),
        }
        NONE
    }

    /// What was typed makes no sense, so the field has to show again what counts.
    fn show_again(&self, part: &str, text: &str, cx: &Cx) {
        let id = self.id(part);
        // It only takes what is different from what we said before.
        cx.page(|page| page.patch("text-field", &id, &[val("value", "")]));
        cx.page(|page| page.patch("text-field", &id, &[val("value", text)]));
    }

    /// The pointer is somewhere on something that it drags.
    fn point(&mut self, part: &str, props: &[Prop]) {
        let of = |name| number(props, name).unwrap_or(0.0);
        let (x, y) = (of("x"), of("y"));
        if let Some(name) = part.strip_prefix("s-") {
            let length = of("width").max(17.0);
            return self.slide(name, (x - 8.0) / (length - 16.0));
        }
        let (across, down) = (x / of("width").max(1.0), y / of("height").max(1.0));
        let alpha = self.color.a;
        match part {
            "wheel" => {
                let radius = WHEEL / 2.0;
                let (h, away) = wheel_at(x - radius, y - radius);
                let hsb = Hsb {
                    h,
                    s: (away / radius).min(1.0),
                    // In the dark, one wouldn't see any difference.
                    b: if self.hsb.b < 0.02 { 1.0 } else { self.hsb.b },
                };
                self.set(hsb.color().with_alpha(alpha));
                self.hsb = hsb;
            }
            "spectrum" => self.set(spectrum_at(across, down).with_alpha(alpha)),
            _ => {
                let Some((_, Some(own))) = &self.own else {
                    return;
                };
                let at = |part: f64, all: u32| {
                    ((part * f64::from(all)).max(0.0) as usize).min(all as usize - 1)
                };
                let i = at(down, own.height) * own.width as usize + at(across, own.width);
                let pixel = own.rgba.as_chunks::<4>().0.get(i).copied();
                if let Some([r, g, b, _]) = pixel {
                    self.set(Color::from_bytes([r, g, b, 255]).with_alpha(alpha));
                }
            }
        }
    }

    fn arrow(&mut self, part: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        const NO: (Answer, Told) = (Answer::No, Told::Nothing);
        if ["mod-ctrl", "mod-alt", "mod-meta"]
            .iter()
            .any(|m| has(props, m))
        {
            return NO;
        }
        let key = get(props, "key").unwrap_or_default();
        if part == "box" {
            return match crayons::step(self.crayon.unwrap_or(0), key) {
                Some(next) => self.take_crayon(next, cx),
                None => NO,
            };
        }
        let (across, down) = match key {
            "ArrowLeft" => (-1.0, 0.0),
            "ArrowRight" => (1.0, 0.0),
            "ArrowUp" => (0.0, -1.0),
            "ArrowDown" => (0.0, 1.0),
            _ => return NO,
        };
        let step = if has(props, "mod-shift") { 0.1 } else { 0.01 };
        if let Some(name) = part.strip_prefix("s-") {
            let to = self.value(name) + (across - down) * step;
            self.slide(name, to);
        } else {
            let (sin, cos) = self.hsb.h.to_radians().sin_cos();
            let x = cos * self.hsb.s + across * step;
            let y = sin * self.hsb.s + down * step;
            let (h, s) = wheel_at(x, y);
            let hsb = Hsb {
                h,
                s: s.min(1.0),
                b: self.hsb.b,
            };
            self.set(hsb.color().with_alpha(self.color.a));
            self.hsb = hsb;
        }
        (Answer::Yes, Told::Change)
    }

    fn take_crayon(&mut self, crayon: usize, cx: &mut Cx) -> (Answer, Told) {
        self.set(crayons::color(crayon).with_alpha(self.color.a));
        // Holding it isn't drawing with it.
        if self.crayon.replace(crayon) != Some(crayon) {
            cx.saved.wear(crayon);
        }
        (Answer::Yes, Told::Change)
    }

    /// That of a small square in one of the rows, or in a palette
    fn color_of(&self, part: &str, cx: &Cx) -> Option<Color> {
        let (row, i) = part.rsplit_once('-')?;
        let i: usize = i.parse().ok()?;
        match row {
            "recent" => cx.saved.recent.get(i).copied(),
            "saved" => cx.saved.colors.get(i).copied(),
            "swatch" => self.colors_in_palette(cx).get(i).copied(),
            _ => None,
        }
    }

    fn open_menu(&mut self, swatch: Option<&str>, props: &[Prop], cx: &Cx) {
        let own = self.own_palette(cx).is_some();
        let mut items: Vec<(&str, &str)> = Vec::new();
        match swatch.map(|s| s.split('-').next().unwrap_or_default()) {
            None => {
                items.push(("palette-new", "New palette"));
                if own {
                    items.push(("palette-rename", "Rename"));
                    items.push(("palette-delete", "Delete palette"));
                }
            }
            Some("saved") => items.push(("remove", "Remove")),
            Some("swatch") if own => items.push(("remove", "Remove")),
            _ => return,
        }
        let mut place = vec![val("seat", get(props, "seat").unwrap_or_default())];
        match (swatch, get(props, "client-x"), get(props, "client-y")) {
            (Some(_), Some(x), Some(y)) => place.extend([val("x", x), val("y", y)]),
            _ => place.push(val("at", self.id("more"))),
        }
        self.swatch = Some(swatch.unwrap_or_default().to_owned());
        cx.page(|page| {
            page.put_with("popup", &self.id("menu"), &place, |page| {
                for (name, label) in items {
                    let mut props = vec![val("label", label)];
                    flag_if(&mut props, "danger", name == "palette-delete");
                    page.put("menu-item", &self.id(&format!("do-{name}")), &props);
                }
            });
        });
    }

    fn act(&mut self, name: &str, cx: &mut Cx) {
        let own = self.own_palette(cx);
        match (name, own) {
            ("palette-new", _) => {
                let name = cx.saved.free_name("My colors");
                cx.saved.palettes.push(Palette {
                    name,
                    colors: vec![self.color],
                });
                self.palette = BUILT_IN.len() + cx.saved.palettes.len() - 1;
                self.is_renaming = true;
            }
            ("palette-rename", Some(_)) => {
                self.is_renaming = true;
                return;
            }
            ("palette-delete", Some(own)) => {
                cx.saved.palettes.remove(own);
                self.palette = 0;
            }
            ("remove", _) => {
                let swatch = self.swatch.clone().unwrap_or_default();
                let Some((row, i)) = swatch.rsplit_once('-') else {
                    return;
                };
                let i: usize = i.parse().unwrap_or(usize::MAX);
                let colors = match (row, own) {
                    ("saved", _) => &mut cx.saved.colors,
                    ("swatch", Some(own)) => &mut cx.saved.palettes[own].colors,
                    _ => return,
                };
                if i < colors.len() {
                    colors.remove(i);
                }
            }
            _ => return,
        }
        cx.save_colors();
    }

    fn ask_for_picture(&mut self, cx: &Cx) {
        self.is_away = true;
        let mut props = vec![
            val("mode", "open"),
            val("title", "Take colors from a picture"),
            val("filters", crate::PICTURES),
        ];
        props.extend(self.parent.as_deref().map(|p| val("parent", p)));
        if let Some(folder) = self.own.as_ref().and_then(|(path, _)| path.parent()) {
            props.push(val("folder", folder.to_string_lossy()));
        }
        cx.page(|page| page.put("file-dialog", &self.id("file"), &props));
    }

    fn read_picture(&mut self, path: Option<PathBuf>, cx: &mut Cx) {
        let Some(path) = path else {
            return;
        };
        cx.work(self.number, move |_| {
            let data = std::fs::read(&path).ok();
            let read = || icons::decode(&data?, DETAIL);
            let picture = std::panic::catch_unwind(read).ok().flatten();
            OwnPicture(path, picture)
        });
    }

    /// Something that a thread has read
    pub fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        let Ok(done) = done.downcast::<OwnPicture>() else {
            return;
        };
        let OwnPicture(path, picture) = *done;
        if picture.is_some() {
            cx.saved.picture = Some(path.clone());
            cx.saved.store();
        }
        self.own = Some((path, picture));
    }

    /// The color that someone has picked on the screen, if they have
    pub fn answered(&mut self, tag: &str, props: &[Prop], cx: &mut Cx) -> Told {
        if tag != "color" {
            return Told::Nothing;
        }
        self.is_away = false;
        let Some(color) = get(props, "value").and_then(Color::parse) else {
            return Told::Nothing;
        };
        self.set(color.with_alpha(self.color.a));
        self.note(cx);
        Told::Change
    }
}

struct OwnPicture(PathBuf, Option<Picture>);

fn swatch(page: &mut Page, id: &str, color: Color, size: &str, is_current: bool) {
    let ring = if is_current { "ring-2 ring-accent" } else { "" };
    let class = format!("{size} shrink-0 rounded-md border border-line {ring}");
    let props = [
        val("class", class),
        val("background-color", color.hex()),
        val("events", "pointerdown"),
        val("cursor", "pointer"),
    ];
    page.put("view", id, &props);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hues_are_where_they_are_drawn() {
        let picture = wheel(200);
        let at = |x: usize, y: usize| {
            let i = (y * 200 + x) * 4;
            [0, 1, 2, 3].map(|c| picture.rgba[i + c])
        };
        assert_eq!(at(0, 0)[3], 0);
        let [r, g, b, a] = at(198, 100);
        assert!(
            r == 255 && g < 6 && b < 6 && a == 255,
            "red is at the right"
        );
        let [r, g, b, _] = at(100, 100);
        assert!(r > 250 && g > 250 && b > 250);
        assert_eq!(wheel_at(0.0, 0.5), (90.0, 0.5));
    }

    #[test]
    fn a_spectrum() {
        assert_eq!(spectrum_at(0.0, 0.0), Color::WHITE);
        assert_eq!(spectrum_at(0.0, 0.5).hex(), "#ff0000");
        assert_eq!(spectrum_at(0.7, 1.0).hex(), "#000000");
        assert_eq!(spectrum_at(9.0, 9.0).hex(), "#000000");
    }

    #[test]
    fn in_the_middle() {
        let wide = picture(4, 2, |_, _| [0; 4]);
        assert_eq!(fit(&wide, (100.0, 100.0)), [0.0, 25.0, 100.0, 50.0]);
    }
}
