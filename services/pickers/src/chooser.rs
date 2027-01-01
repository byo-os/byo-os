//! What one chooses a color with. It is the same in the panel, below a `color-well`, and in views of apps. The pieces
//! that it is made of are in [`crate::pieces`].

use std::any::Any;
use std::path::PathBuf;

use byo::Prop;
use byo_kit::icons::{self, Picture};
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if};
use byo_kit::props::{get, number};
use byo_kit::{tr, tr_later, tr_now, trc};

use crate::color::Color;
use crate::crayons;
use crate::cx::{Answer, Cx, Pictures, Told};
use crate::palettes::Palette;
use crate::pieces::{self, Drag, Look, Surface, px};
use crate::saved;
use crate::tone::{Channel, Tone};

/// As wide as the box of crayons, which can't get any smaller
pub const WIDTH: f64 = 232.0;

/// All pages are as high as the crayons with what is below them, so nothing moves if one goes to another.
const PAGE: f64 = 236.0;

/// Where a picture is shown, with the buttons below it
const IMAGE: (f64, f64) = (WIDTH, 200.0);

/// Swatches in a row of a palette. Their size has to fit to it.
const IN_ROW: usize = 10;
const SWATCH: &str = "w-[19px] h-[19px]";

/// How many colors are in the row at the bottom
const RECENT: usize = 5;
const SAVED: usize = 4;

/// Pictures are read about as large as they are shown.
const DETAIL: u32 = 464;

/// Names, icons and labels. Next to each other, words would need more space than there is.
const PAGES: [(&str, &str, &str); 5] = [
    (
        "wheel",
        "sf:paintpalette fd:color-select",
        // Translators: A circle with all colors to choose from
        tr_later!("Wheel"),
    ),
    (
        "sliders",
        "sf:slider.horizontal.3 fd:preferences-system",
        tr_later!("Sliders"),
    ),
    (
        "palettes",
        "sf:square.grid.3x3 fd:view-grid",
        tr_later!("Palettes"),
    ),
    ("image", "sf:photo fd:image-x-generic", tr_later!("Image")),
    (
        "crayons",
        "fd:org.byo.ColorPicker sf:pencil fd:document-edit",
        tr_later!("Crayons"),
    ),
];

/// What can be below them
const PARTS: [&str; 4] = ["field", "eyedropper", "recent", "saved"];

fn sliders() -> String {
    format!(
        "rgb=RGB\nhsb=HSB\ncmyk=CMYK\ngray={}",
        trc!("color model", "Gray")
    )
}

pub struct Chooser {
    number: u64,
    pub tone: Tone,
    /// What it was at first
    before: Color,
    pub has_alpha: bool,
    pub is_disabled: bool,
    /// The window that a dialog belongs to
    pub parent: Option<String>,
    /// Those that there are, by their place in [`PAGES`]
    pages: Vec<usize>,
    /// What there is below them
    parts: Vec<&'static str>,
    page: &'static str,
    sliders: String,
    palette: Palette,
    is_renaming: bool,
    drag: Drag,
    /// The pointer drags on the picture that someone has chosen.
    is_on_picture: bool,
    /// The crayon below the pointer
    pointed: Option<usize>,
    /// Whether someone really wants new crayons is the page now.
    is_asking: bool,
    /// The swatch that the menu is about, or nothing if it is about everything
    menu: Option<String>,
    own: Option<(PathBuf, Option<Picture>)>,
    /// Someone is choosing a file or a color of the screen, and has to see what is there.
    pub is_away: bool,
    has_chosen: bool,
    pictures: Pictures,
}

/// Where a picture is in the space for it, as left, top, width and height
fn fit(picture: &Picture, (width, height): (f64, f64)) -> [f64; 4] {
    let (w, h) = (f64::from(picture.width), f64::from(picture.height));
    let scale = (width / w).min(height / h);
    let (w, h) = (w * scale, h * scale);
    [(width - w) / 2.0, (height - h) / 2.0, w, h]
}

/// The names in a list with commas
fn names(list: &str) -> impl Iterator<Item = &str> {
    list.split([',', ' ']).filter(|n| !n.is_empty())
}

impl Chooser {
    /// One that isn't shown yet, see [`Self::begin`]
    pub fn new(number: u64) -> Self {
        Self {
            number,
            tone: Color::BLACK.into(),
            before: Color::BLACK,
            has_alpha: false,
            is_disabled: false,
            parent: None,
            pages: Vec::new(),
            parts: PARTS.to_vec(),
            page: PAGES[0].0,
            sliders: "rgb".to_owned(),
            palette: Palette::BuiltIn(0),
            is_renaming: false,
            drag: Drag::default(),
            is_on_picture: false,
            pointed: None,
            is_asking: false,
            menu: None,
            own: None,
            is_away: false,
            has_chosen: false,
            pictures: Pictures::default(),
        }
    }

    /// Go on with what people had the last time.
    pub fn begin(&mut self, cx: &Cx) {
        let is_known = |l: &str| l.split('=').next() == Some(&*cx.saved.sliders);
        if sliders().lines().any(is_known) {
            self.sliders.clone_from(&cx.saved.sliders);
        }
        self.choose_pages(None, cx);
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    /// Which pages there are, as in `wheel,crayons`. Without that, or if none of them exists, all are there.
    pub fn choose_pages(&mut self, list: Option<&str>, cx: &Cx) {
        let find = |name| PAGES.iter().position(|(n, ..)| *n == name);
        let mut pages: Vec<usize> = names(list.unwrap_or_default()).filter_map(find).collect();
        if pages.is_empty() {
            pages = (0..PAGES.len()).collect();
        }
        if pages == self.pages {
            return;
        }
        let last = pages.iter().find(|i| PAGES[**i].0 == cx.saved.page);
        self.page = PAGES[*last.unwrap_or(&pages[0])].0;
        self.pages = pages;
        if self.page == "image" {
            self.read_picture(cx.saved.picture.clone(), cx);
        }
    }

    /// What is below the pages, as in `field,saved`. Without that, everything is.
    pub fn choose_parts(&mut self, list: Option<&str>) {
        let is_there = |part: &&str| list.is_none_or(|l| names(l).any(|n| n == *part));
        self.parts = PARTS.into_iter().filter(is_there).collect();
    }

    fn has_part(&self, name: &str) -> bool {
        self.parts.contains(&name)
    }

    /// Another color, also from the app
    pub fn set(&mut self, tone: Tone) {
        let alpha = if self.has_alpha { tone.color.a } else { 1.0 };
        self.tone = tone.with_alpha(alpha);
    }

    fn set_color(&mut self, color: Color) {
        self.set(self.tone.with(color));
    }

    /// The app has another one, which is where people start from.
    pub fn start_with(&mut self, tone: Tone) {
        self.set(tone);
        self.before = self.tone.color;
        self.has_chosen = false;
    }

    // -- Drawing ------------------------------------------------------------------

    /// About how high it is without the tabs, before anyone knows it exactly
    pub fn height(&self) -> f64 {
        let has_foot = self.has_part("field") || self.has_part("eyedropper");
        let has_row = self.has_part("recent") || self.has_part("saved");
        let below = [(self.has_alpha, 24.0), (has_foot, 32.0), (has_row, 26.0)];
        PAGE + below.iter().filter(|b| b.0).map(|b| b.1).sum::<f64>()
    }

    /// The buttons for the pages, if there are several, and a menu
    pub fn tabs(&self) -> Option<Part> {
        (self.pages.len() > 1).then(|| {
            Part::new("view", self.id("tabs"), |id, page| {
                page.view(id, "flex-row items-center gap-1 shrink-0", |page| {
                    let group = format!("{id}-group");
                    page.put_with("button-group", &group, &[val("size", "sm")], |page| {
                        for (name, icon, label) in self.pages.iter().map(|i| PAGES[*i]) {
                            let mut props = vec![val("icon", icon), val("label", tr_now!(label))];
                            flag_if(&mut props, "selected", self.page == name);
                            flag_if(&mut props, "disabled", self.is_disabled);
                            page.put("button", &self.id(&format!("tab-{name}")), &props);
                        }
                    });
                    self.draw_more(page);
                });
            })
        })
    }

    /// The menu with what is needed less often
    fn draw_more(&self, page: &mut Page) {
        let mut props = vec![
            val("icon", "sf:ellipsis fd:view-more-symbolic"),
            val("tooltip", tr!("More")),
            val("variant", "ghost"),
            val("size", "sm"),
        ];
        flag_if(&mut props, "disabled", self.is_disabled);
        page.put("button", &self.id("more"), &props);
    }

    /// Everything else, for a column that is [`WIDTH`] wide
    pub fn body(&mut self, cx: &Cx) -> Vec<Part> {
        self.pictures.begin();
        let (name, content) = match self.page {
            _ if self.is_asking => ("asking", vec![self.draw_question()]),
            "sliders" => ("sliders", self.draw_sliders(cx)),
            "palettes" => ("palettes", self.draw_palettes(cx)),
            "image" => ("image", self.draw_image(cx)),
            "crayons" => ("crayons", self.draw_crayons(cx)),
            _ => ("wheel", self.draw_wheel(cx)),
        };
        // Each page has a name of its own, so that none has parts of another.
        let page_id = self.id(&format!("page-{name}"));
        let mut parts = vec![Part::new("view", page_id, |id, page| {
            let class = format!("w-full h-[{PAGE}px] shrink-0 flex-col items-center gap-2");
            page.view(id, &class, |page| {
                content.into_iter().for_each(|part| part.draw(page));
            });
        })];
        if self.has_alpha {
            parts.push(self.slider(Channel::Alpha, "", cx));
        }
        parts.extend(self.draw_foot(cx));
        parts.extend(self.draw_row(cx));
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
            if self.menu.is_some() {
                page.remove("popup", &menu);
            }
            if self.is_away {
                page.remove("file-dialog", &file);
            }
        });
    }

    fn look(&self, part: &str, label: &'static str, class: &'static str) -> Look<'static> {
        Look {
            id: self.id(part),
            label,
            class,
            is_disabled: self.is_disabled,
        }
    }

    fn slider(&mut self, channel: Channel, class: &'static str, cx: &Cx) -> Part {
        let look = self.look(&format!("s-{}", channel.name()), channel.label(), class);
        let drawn = pieces::slider(
            &mut self.pictures,
            &cx.out,
            &self.tone,
            channel,
            false,
            &look,
        );
        pieces::part(look.id, drawn)
    }

    fn draw_wheel(&mut self, cx: &Cx) -> Vec<Part> {
        let look = self.look("wheel", tr!("Hue and saturation"), "mt-2.5 mb-2");
        let wheel = pieces::wheel(&mut self.pictures, &cx.out, &self.tone, &look);
        vec![
            pieces::part(look.id, wheel),
            self.slider(Channel::Brightness, "", cx),
        ]
    }

    fn draw_sliders(&mut self, cx: &Cx) -> Vec<Part> {
        let mut parts = vec![Part::new("segmented", self.id("kinds"), |id, page| {
            let mut props = vec![
                val("options", sliders()),
                val("value", &*self.sliders),
                val("size", "sm"),
                val("class", "w-full mt-1 mb-1"),
            ];
            flag_if(&mut props, "disabled", self.is_disabled);
            page.put("segmented", id, &props);
        })];
        for channel in Channel::of_kind(&self.sliders) {
            let strip = self.slider(*channel, "flex-1 min-w-0", cx);
            let value = (self.tone.value(*channel) * channel.most()).round();
            let name = channel.name();
            let field = self.id(&format!("n-{name}"));
            let row = self.id(&format!("row-{name}"));
            parts.push(Part::new("view", row, |id, page| {
                page.view(id, "w-full h-7 flex-row items-center gap-2", |page| {
                    let class = "text-xs text-fg-muted w-3 shrink-0";
                    page.text(&format!("{id}-label"), channel.short(), class);
                    strip.draw(page);
                    let mut props = vec![
                        val("value", format!("{value}")),
                        val("label", channel.label()),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "px-1.5"),
                        val("text-class", "text-xs"),
                    ];
                    flag_if(&mut props, "disabled", self.is_disabled);
                    // The field fills the view that it is in.
                    let class = "w-[38px] shrink-0";
                    page.view(&format!("{id}-number"), class, |page| {
                        page.put("text-field", &field, &props);
                    });
                });
            }));
        }
        parts
    }

    fn draw_image(&mut self, cx: &Cx) -> Vec<Part> {
        let own = match &self.own {
            Some((path, Some(own))) => {
                let key = format!("own-{}", path.display());
                let image = self.pictures.get(&cx.out, &key, || own.clone());
                Some((image, fit(own, IMAGE)))
            }
            _ => None,
        };
        let place = match own {
            None => {
                let look = self.look("spectrum", tr!("Spectrum"), "w-full h-[200px]");
                let spectrum = pieces::spectrum(&mut self.pictures, &cx.out, &self.tone, &look);
                pieces::part(look.id, spectrum)
            }
            Some((image, [left, top, width, height])) => {
                let part = self.id("own");
                Part::new("view", self.id("image"), |id, page| {
                    let class = "relative w-full shrink-0 rounded-lg overflow-clip bg-control/30";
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
                })
            }
        };
        let is_own = self.own.is_some();
        let cannot = matches!(&self.own, Some((_, None)));
        let (open, back) = (self.id("open"), self.id("spectrum-again"));
        let buttons = Part::new("view", self.id("image-row"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-2", |page| {
                let mut props = vec![val("label", tr!("Open Image…"))];
                flag_if(&mut props, "disabled", self.is_disabled);
                page.put("button", &open, &props);
                if is_own {
                    let props = [val("label", tr!("Spectrum")), val("variant", "ghost")];
                    page.put("button", &back, &props);
                }
                if cannot {
                    let class = "text-xs text-fg-muted flex-1 min-w-0 truncate";
                    page.text(&format!("{id}-note"), tr!("Can’t open"), class);
                }
            });
        });
        vec![place, buttons]
    }

    fn draw_crayons(&mut self, cx: &Cx) -> Vec<Part> {
        let look = self.look("box", tr!("Crayons"), "");
        let all = pieces::crayons(&mut self.pictures, &cx.out, &cx.saved, &self.tone, &look);
        let shown = self.pointed.or_else(|| crayons::of(self.tone.color));
        let name = shown.and_then(|c| crayons::ALL.get(c));
        let name = name.map_or(tr!("Choose a crayon"), |c| tr_now!(c.0));
        let foot = Part::new("text", self.id("box-name"), |id, page| {
            page.text(
                id,
                name,
                "text-xs text-fg-muted text-center w-full truncate",
            );
        });
        vec![pieces::part(look.id, all), foot]
    }

    /// In place of a page, as it has to fit into everything that this can be in
    fn draw_question(&self) -> Part {
        Part::new("view", self.id("question"), |id, page| {
            let class = "w-full flex-1 flex-col items-center justify-center gap-2 px-3";
            page.view(id, class, |page| {
                let class = "text-sm font-semibold text-fg text-center w-full";
                let title = tr!("Start a new box of crayons?");
                page.text(&format!("{id}-title"), title, class);
                let class = "text-xs text-fg-muted text-center w-full";
                let text = tr!("All crayons will be full length again, in all apps.");
                page.text(&format!("{id}-text"), text, class);
                page.view(&format!("{id}-row"), "flex-row gap-2 mt-2", |page| {
                    page.put(
                        "button",
                        &self.id("old-box"),
                        &[val("label", tr!("Cancel"))],
                    );
                    let props = [val("label", tr!("New Box")), val("variant", "primary")];
                    page.put("button", &self.id("new-box"), &props);
                });
            });
        })
    }

    /// The palette that is shown. Another window may have removed it.
    fn palette(&self, cx: &Cx) -> Palette {
        match self.palette {
            Palette::Own(i) if i >= cx.saved.palettes.len() => Palette::BuiltIn(0),
            palette => palette,
        }
    }

    /// If it is one of the person's own
    fn own_palette(&self, cx: &Cx) -> Option<usize> {
        match self.palette(cx) {
            Palette::Own(own) => Some(own),
            _ => None,
        }
    }

    fn draw_palettes(&mut self, cx: &Cx) -> Vec<Part> {
        let own = self.own_palette(cx);
        let palette = self.palette(cx);
        let options: String = Palette::all(&cx.saved)
            .iter()
            .map(|(palette, name)| format!("{}={name}\n", palette.key()))
            .collect();
        let renamed = own.filter(|_| self.is_renaming);
        let top = Part::new("view", self.id("palette-row"), |id, page| {
            page.view(id, "w-full flex-row items-center gap-1.5 mt-1", |page| {
                if let Some(own) = renamed {
                    let props = [
                        val("value", &*cx.saved.palettes[own].name),
                        val("spelling", "off"),
                        val("events", "change"),
                        val("class", "flex-1 min-w-0"),
                        flag("autofocus"),
                    ];
                    page.put("text-field", &self.id("rename"), &props);
                } else {
                    let mut props = vec![
                        val("options", &*options),
                        val("value", palette.key()),
                        val("class", "flex-1 min-w-0"),
                    ];
                    flag_if(&mut props, "disabled", self.is_disabled);
                    page.put("select", &self.id("palette"), &props);
                }
                if own.is_some() {
                    let mut props = vec![
                        val("label", "+"),
                        val("tooltip", tr!("Add Color to Palette")),
                    ];
                    flag_if(&mut props, "disabled", self.is_disabled);
                    page.put("button", &self.id("add"), &props);
                }
                // Otherwise it is next to the tabs.
                if self.pages.len() == 1 {
                    self.draw_more(page);
                }
            });
        });
        let colors = palette.colors(&cx.saved);
        let id = self.id("swatch");
        let swatches = pieces::swatches(&id, &colors, &self.tone, SWATCH, self.is_disabled);
        let all = self.look("palette-all", tr!("Colors"), "w-full");
        let grid = Part::new("scroll-view", self.id("palette-colors"), |id, page| {
            let class = [val("class", "w-full flex-1 min-h-0")];
            page.put_with("scroll-view", id, &class, |page| {
                page.put_with("view", &all.id, &pieces::swatches_root(&all), |page| {
                    if colors.is_empty() {
                        let class = "text-sm text-fg-muted";
                        page.text(&format!("{id}-none"), tr!("No Colors"), class);
                    }
                    swatches.into_iter().for_each(|s| s.draw(page));
                });
            });
        });
        vec![top, grid]
    }

    /// The color as text, and what it was
    fn draw_foot(&self, cx: &Cx) -> Option<Part> {
        let has_field = self.has_part("field");
        let has_eyedropper = self.has_part("eyedropper") && cx.eyedropper.is_some();
        (has_field || has_eyedropper).then(|| {
            Part::new("view", self.id("foot"), |id, page| {
                let class = "w-full flex-row items-center gap-1.5 shrink-0";
                page.view(id, class, |page| {
                    if has_field {
                        self.draw_field(id, page);
                    }
                    if has_eyedropper {
                        let mut props = vec![
                            val("icon", "sf:eyedropper fd:color-select"),
                            val("label", tr!("Pick Color from Screen")),
                            val("variant", "bubble"),
                            val("class", "shrink-0"),
                        ];
                        flag_if(&mut props, "disabled", self.is_disabled);
                        page.put("button", &self.id("eyedropper"), &props);
                    }
                });
            })
        })
    }

    fn draw_field(&self, id: &str, page: &mut Page) {
        let class =
            "relative w-11 h-control shrink-0 rounded-control overflow-clip border border-line";
        page.view(&format!("{id}-pair"), class, |page| {
            // One half is as it was, and brings that back.
            let class = "absolute top-0 left-0 w-1/2 h-full";
            let new = [
                val("class", class),
                val("background-color", self.tone.color.hex()),
            ];
            page.put("view", &self.id("new"), &new);
            let class = "absolute top-0 left-1/2 w-1/2 h-full";
            let old = [
                val("class", class),
                val("background-color", self.before.hex()),
                val("label", tr!("Previous Color")),
                val("events", "pointerdown"),
                val("cursor", "pointer"),
            ];
            page.put("view", &self.id("before"), &old);
        });
        let mut props = vec![
            val("value", self.tone.color.hex()),
            val("label", tr!("Color")),
            val("spelling", "off"),
            val("events", "change"),
            val("class", "flex-1 min-w-0"),
            val("text-class", "font-mono text-xs"),
        ];
        flag_if(&mut props, "disabled", self.is_disabled);
        page.put("text-field", &self.id("hex"), &props);
    }

    /// Recent colors, a line, and those that were saved last. All of them are in the palettes, too.
    fn draw_row(&self, cx: &Cx) -> Option<Part> {
        let (has_recent, has_saved) = (self.has_part("recent"), self.has_part("saved"));
        let of = |name, colors: &[Color]| {
            let id = self.id(name);
            let size = "w-[18px] h-[18px]";
            pieces::swatches(&id, colors, &self.tone, size, self.is_disabled)
        };
        let recent = match has_recent {
            true => {
                let most = if has_saved { RECENT } else { IN_ROW };
                of(
                    "recent",
                    &cx.saved.recent[..cx.saved.recent.len().min(most)],
                )
            }
            false => Vec::new(),
        };
        let saved: Vec<Part> = match has_saved {
            true => {
                // The newest ones, if there are more than fit. There has to be space for the plus.
                let most = if has_recent { SAVED } else { IN_ROW - 1 };
                let first = cx.saved.colors.len().saturating_sub(most);
                of("saved", &cx.saved.colors)
                    .into_iter()
                    .skip(first)
                    .collect()
            }
            false => Vec::new(),
        };
        (has_recent || has_saved).then(|| {
            Part::new("view", self.id("row"), |id, page| {
                let class = "w-full h-[18px] flex-row items-center gap-1 shrink-0";
                page.view(id, class, |page| {
                    let has_line = has_saved && !recent.is_empty();
                    recent.into_iter().for_each(|s| s.draw(page));
                    if has_line {
                        let class = "w-px h-3.5 mx-1 bg-line shrink-0";
                        page.view(&format!("{id}-line"), class, |_| ());
                    }
                    saved.into_iter().for_each(|s| s.draw(page));
                    if has_saved && !self.is_disabled {
                        self.draw_keep(page);
                    }
                });
            })
        })
    }

    fn draw_keep(&self, page: &mut Page) {
        let id = self.id("keep");
        let class = "w-[18px] h-[18px] shrink-0 rounded-sm border border-line items-center \
                     justify-center";
        let props = [
            val("class", class),
            val("events", "pointerdown,keydown"),
            val("cursor", "pointer"),
            val("label", tr!("Save Color")),
            val("tooltip", tr!("Save Color")),
            flag("focusable"),
        ];
        page.put_with("view", &id, &props, |page| {
            let class = "text-xs text-fg-muted pointer-events-none";
            page.text(&format!("{id}-plus"), "+", class);
        });
    }

    // -- What people do -------------------------------------------------------------

    pub fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        if self.is_disabled {
            return (Answer::No, Told::Nothing);
        }
        let (answer, told) = self.handle(kind, part, props, cx);
        if told == Told::Change {
            self.note(cx);
        }
        (answer, told)
    }

    fn note(&mut self, cx: &mut Cx) {
        cx.saved.note(self.tone.color, self.has_chosen);
        self.has_chosen = true;
        cx.save_colors();
    }

    fn surface(part: &str) -> Option<Surface> {
        match part {
            "wheel" => Some(Surface::Wheel),
            "spectrum" => Some(Surface::Spectrum),
            _ => Some(Surface::Slider {
                channel: Channel::from_name(part.strip_prefix("s-")?)?,
                is_vertical: false,
            }),
        }
    }

    fn handle(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        const NONE: (Answer, Told) = (Answer::Yes, Told::Nothing);
        const CHANGED: (Answer, Told) = (Answer::Yes, Told::Change);
        const NO: (Answer, Told) = (Answer::No, Told::Nothing);
        let value = get(props, "value").unwrap_or_default();
        let seat = get(props, "seat").unwrap_or_default();
        if let Some(surface) = Self::surface(part) {
            let chosen = self.drag.event(surface, kind, &self.tone, props);
            let Some((answer, told, tone)) = chosen else {
                return NO;
            };
            self.set(tone);
            return (answer, told);
        }
        match (kind, part) {
            (_, "own") => return self.point_at_picture(kind, props),
            (_, "box") => return self.crayon_event(kind, props, cx),
            ("keydown", "palette-all") => {
                let colors = self.palette(cx).colors(&cx.saved);
                let next = pieces::step_swatch(&colors, &self.tone, IN_ROW, props);
                let Some(color) = next else {
                    return NO;
                };
                self.set_color(color);
                return CHANGED;
            }
            ("press", _) if part.starts_with("tab-") => self.go_to(&part[4..], cx),
            ("change", "kinds") => {
                value.clone_into(&mut self.sliders);
                value.clone_into(&mut cx.saved.sliders);
                cx.saved.store();
            }
            ("change", "hex") => {
                let Some(color) = Color::parse(value) else {
                    self.show_again(part, &self.tone.color.hex(), cx);
                    return NONE;
                };
                // Six digits say nothing about how much one sees through it.
                let alpha = match color.a < 1.0 {
                    true => color.a,
                    false => self.tone.color.a,
                };
                self.set_color(color.with_alpha(alpha));
                return CHANGED;
            }
            ("change", _) if part.starts_with("n-") => {
                let channel = Channel::from_name(&part[2..]);
                let to = value.trim().trim_end_matches(['%', '°']);
                let to = to.parse::<f64>().ok().filter(|n| n.is_finite());
                let Some((channel, to)) = channel.zip(to) else {
                    return NONE;
                };
                self.set(self.tone.moved(channel, to / channel.most()));
                return CHANGED;
            }
            ("pointerdown", "before") => {
                self.set_color(self.before);
                return CHANGED;
            }
            ("press", "old-box") => self.is_asking = false,
            ("press", "new-box") => {
                self.is_asking = false;
                cx.saved.crayons.clear();
                cx.save_colors();
            }
            ("pointerdown", "keep") => self.keep(cx),
            ("keydown", "keep") if matches!(get(props, "key"), Some("Enter" | " ")) => {
                self.keep(cx);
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
                self.palette = Palette::find(value, &cx.saved).unwrap_or(Palette::BuiltIn(0));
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
                    cx.saved.palettes[own].colors.push(self.tone.color);
                    cx.save_colors();
                }
            }
            ("press", "more") => self.open_menu(None, props, cx),
            ("close", "menu") => {
                self.menu = None;
                let id = self.id("menu");
                cx.page(|page| page.remove("popup", &id));
            }
            ("activate", _) if part.starts_with("do-") => self.act(&part[3..], cx),
            ("pointerdown", _) => {
                let Some(color) = self.color_of(part, cx) else {
                    return NO;
                };
                if number(props, "button") == Some(2.0) {
                    self.open_menu(Some(part), props, cx);
                    return NONE;
                }
                self.set_color(color);
                return CHANGED;
            }
            _ => return NO,
        }
        NONE
    }

    fn crayon_event(&mut self, kind: &str, props: &[Prop], cx: &mut Cx) -> (Answer, Told) {
        const NO: (Answer, Told) = (Answer::No, Told::Nothing);
        let is_right = number(props, "button") == Some(2.0);
        match kind {
            "pointermove" | "pointerleave" => {
                let at = pieces::crayon_at(props, &cx.saved);
                let at = at.filter(|_| kind == "pointermove");
                if at == self.pointed {
                    return NO;
                }
                self.pointed = at;
                (Answer::Yes, Told::Nothing)
            }
            "pointerdown" if is_right => {
                self.open_menu(Some("box"), props, cx);
                (Answer::Yes, Told::Nothing)
            }
            _ => match pieces::take_crayon(kind, props, &self.tone, cx) {
                Some(tone) => {
                    self.set(tone);
                    if kind == "keydown" {
                        // The pointer may be anywhere then, and the name is that of the new one.
                        self.pointed = None;
                    }
                    (Answer::Yes, Told::Change)
                }
                None => NO,
            },
        }
    }

    fn go_to(&mut self, name: &str, cx: &mut Cx) {
        let Some((name, ..)) = PAGES.iter().find(|(n, ..)| *n == name) else {
            return;
        };
        self.page = *name;
        self.is_asking = false;
        self.pointed = None;
        // Where only some are, it says nothing about the others.
        if self.pages.len() == PAGES.len() {
            (*name).clone_into(&mut cx.saved.page);
            cx.saved.store();
        }
        if *name == "image" && self.own.is_none() {
            self.read_picture(cx.saved.picture.clone(), cx);
        }
    }

    fn keep(&self, cx: &mut Cx) {
        let hex = self.tone.color.hex();
        cx.saved.colors.retain(|c| c.hex() != hex);
        cx.saved.colors.push(self.tone.color);
        cx.save_colors();
    }

    /// What was typed makes no sense, so the field has to show again what counts.
    fn show_again(&self, part: &str, text: &str, cx: &Cx) {
        let id = self.id(part);
        // It only takes what is different from what we said before.
        cx.page(|page| page.patch("text-field", &id, &[val("value", "")]));
        cx.page(|page| page.patch("text-field", &id, &[val("value", text)]));
    }

    /// Take the color of a pixel of the picture that someone has chosen.
    fn point_at_picture(&mut self, kind: &str, props: &[Prop]) -> (Answer, Told) {
        let is_left = number(props, "button").unwrap_or(0.0) == 0.0;
        let (answer, told) = match kind {
            "pointerdown" if is_left => (Answer::Capture, Told::Input),
            "pointermove" if self.is_on_picture => (Answer::Yes, Told::Input),
            "pointerup" if self.is_on_picture => {
                self.is_on_picture = false;
                return (Answer::Yes, Told::Change);
            }
            _ => return (Answer::No, Told::Nothing),
        };
        self.is_on_picture = true;
        let of = |name| number(props, name).unwrap_or(0.0);
        let across = of("x") / of("width").max(1.0);
        let down = of("y") / of("height").max(1.0);
        if let Some((_, Some(own))) = &self.own {
            let at = |part: f64, all: u32| {
                ((part * f64::from(all)).max(0.0) as usize).min(all as usize - 1)
            };
            let i = at(down, own.height) * own.width as usize + at(across, own.width);
            let pixel = own.rgba.as_chunks::<4>().0.get(i).copied();
            if let Some([r, g, b, _]) = pixel {
                let color = Color::from_bytes([r, g, b, 255]);
                self.set_color(color.with_alpha(self.tone.color.a));
            }
        }
        (answer, told)
    }

    /// That of a small square in the row, or in a palette
    fn color_of(&self, part: &str, cx: &Cx) -> Option<Color> {
        let (row, i) = part.rsplit_once('-')?;
        let i: usize = i.parse().ok()?;
        match row {
            "recent" => cx.saved.recent.get(i).copied(),
            "saved" => cx.saved.colors.get(i).copied(),
            "swatch" => self.palette(cx).colors(&cx.saved).get(i).copied(),
            _ => None,
        }
    }

    /// The menu of a swatch or the box of crayons, or that of the button for everything else
    fn open_menu(&mut self, about: Option<&str>, props: &[Prop], cx: &Cx) {
        let palette = self.palette(cx);
        let own = self.own_palette(cx).is_some();
        let mut items: Vec<(&str, &str)> = Vec::new();
        let shows = |name: &str| self.pages.iter().any(|i| PAGES[*i].0 == name);
        match about.map(|s| s.split('-').next().unwrap_or_default()) {
            None => {
                if shows("palettes") {
                    items.push(("palette-new", tr!("New Palette")));
                }
                if own && self.page == "palettes" {
                    items.push(("palette-rename", tr!("Rename Palette")));
                    items.push(("palette-delete", tr!("Delete Palette")));
                }
                if shows("crayons") {
                    items.push(("box", tr!("New Box of Crayons…")));
                }
            }
            Some("box") => items.push(("box", tr!("New Box of Crayons…"))),
            Some("saved") => items.push(("remove", tr!("Remove"))),
            Some("swatch") if own || palette == Palette::Saved => {
                items.push(("remove", tr!("Remove")))
            }
            _ => {}
        }
        if items.is_empty() {
            return;
        }
        let mut place = vec![val("seat", get(props, "seat").unwrap_or_default())];
        match (about, get(props, "client-x"), get(props, "client-y")) {
            (Some(_), Some(x), Some(y)) => place.extend([val("x", x), val("y", y)]),
            (Some("box"), ..) => place.push(val("at", self.id("box"))),
            _ => place.push(val("at", self.id("more"))),
        }
        let is_worn = cx.saved.crayons.iter().any(|n| *n > 0);
        self.menu = Some(about.unwrap_or_default().to_owned());
        cx.page(|page| {
            page.put_with("popup", &self.id("menu"), &place, |page| {
                for (name, label) in items {
                    let mut props = vec![val("label", label)];
                    flag_if(&mut props, "danger", name == "palette-delete");
                    flag_if(&mut props, "disabled", name == "box" && !is_worn);
                    page.put("menu-item", &self.id(&format!("do-{name}")), &props);
                }
            });
        });
    }

    fn act(&mut self, name: &str, cx: &mut Cx) {
        let (palette, own) = (self.palette(cx), self.own_palette(cx));
        match (name, own) {
            ("box", _) => {
                self.go_to("crayons", cx);
                self.is_asking = true;
                return;
            }
            ("palette-new", _) => {
                let name = cx.saved.free_name(tr!("My Colors"));
                cx.saved.palettes.push(saved::Palette {
                    name,
                    colors: vec![self.tone.color],
                });
                self.go_to("palettes", cx);
                self.palette = Palette::Own(cx.saved.palettes.len() - 1);
                self.is_renaming = true;
            }
            ("palette-rename", Some(_)) => {
                self.is_renaming = true;
                return;
            }
            ("palette-delete", Some(own)) => {
                cx.saved.palettes.remove(own);
                self.palette = Palette::BuiltIn(0);
            }
            ("remove", _) => {
                let swatch = self.menu.clone().unwrap_or_default();
                let Some((row, i)) = swatch.rsplit_once('-') else {
                    return;
                };
                let i: usize = i.parse().unwrap_or(usize::MAX);
                let colors = match (row, palette) {
                    ("saved", _) | ("swatch", Palette::Saved) => &mut cx.saved.colors,
                    ("swatch", Palette::Own(own)) => &mut cx.saved.palettes[own].colors,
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
            val("title", tr!("Choose Image")),
            val("filters", crate::pictures()),
        ];
        props.extend(self.parent.as_deref().map(|p| val("parent", p)));
        if let Some(folder) = self.own.as_ref().and_then(|(path, _)| path.parent()) {
            props.push(val("folder", folder.to_string_lossy()));
        }
        cx.page(|page| page.put("file-dialog", &self.id("file"), &props));
    }

    fn read_picture(&self, path: Option<PathBuf>, cx: &Cx) {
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
        self.set_color(color.with_alpha(self.tone.color.a));
        self.note(cx);
        Told::Change
    }
}

struct OwnPicture(PathBuf, Option<Picture>);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn in_the_middle() {
        let wide = Picture {
            width: 4,
            height: 2,
            rgba: vec![0; 32],
        };
        assert_eq!(fit(&wide, (100.0, 100.0)), [0.0, 25.0, 100.0, 50.0]);
    }

    #[test]
    fn lists() {
        assert!(names("wheel, crayons").eq(["wheel", "crayons"]));
        assert_eq!(names("").count(), 0);
    }

    #[test]
    fn it_is_as_wide_as_the_crayons() {
        let (width, height) = crayons::size();
        assert!(width <= WIDTH, "{width}");
        // A small gap, and the line with the name
        assert!(height + 8.0 + 16.0 <= PAGE, "{height}");
    }
}
