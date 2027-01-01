//! `print-dialog`: how to print what an app has, and what goes on after that.

use std::any::Any;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::parser::parse;
use byo::{Command, Prop};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::icons::Picture;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, flag_if, shorten};
use byo_kit::props::{get, number};
use byo_kit::{tr, tr_now, trc, trn};

use crate::cx::{Answer, Cx, Frame, Item, Pictures, height};
use crate::impose::{self, Content};
use crate::printers::{self, Abilities, Printer};
use crate::sheets::{self, MOST_COPIES, PAPERS, PER_SHEET, Settings, Sheet, Sides, Way};
use crate::{paper, pixels};

const SIZE: (f64, f64) = (780.0, 520.0);

/// The longer side of the preview, in pixels
const PREVIEW: u32 = 1100;
/// A window that is less wide than that, as on a phone, has the preview above the form, and this is how high it is then.
const NARROW: f64 = 560.0;
const ABOVE: f64 = 240.0;

/// Saving is only shown to everyone if it takes longer than that.
const SOON: Duration = Duration::from_millis(700);

/// After that, nobody still looks, so they are told that it is done.
const LONG: Duration = Duration::from_secs(8);

/// How often the printer is asked, and when nobody waits for it any more
const EVERY: Duration = Duration::from_secs(3);
const FOREVER: Duration = Duration::from_secs(6 * 3600);

const MOST_PRESETS: usize = 50;

/// What people have saved, and what they have chosen the last time
#[derive(Debug, Clone, Default, PartialEq)]
struct Presets {
    printer: String,
    last: Option<Settings>,
    all: Vec<(String, Settings)>,
}

impl Presets {
    fn path() -> PathBuf {
        crate::saved::folder().join("print.txt")
    }

    fn write(&self) -> String {
        let mut page = Page::new(());
        page.put("printer", "_", &[val("name", &*self.printer)]);
        if let Some(last) = &self.last {
            page.put("last", "_", &last.props());
        }
        for (name, settings) in &self.all {
            let mut props = settings.props();
            props.push(val("name", &**name));
            page.put("preset", "_", &props);
        }
        String::from_utf8_lossy(&page.commands).trim().to_owned()
    }

    fn read(text: &str) -> Self {
        let mut presets = Self::default();
        for command in parse(text).unwrap_or_default() {
            let Command::Upsert { kind, props, .. } = command else {
                continue;
            };
            let name = get(&props, "name").unwrap_or_default().to_owned();
            match &*kind {
                "printer" => presets.printer = name,
                "last" => presets.last = Some(Settings::parse(&props)),
                "preset" if !name.is_empty() && presets.all.len() < MOST_PRESETS => {
                    presets.all.push((name, Settings::parse(&props)));
                }
                _ => {}
            }
        }
        presets
    }

    fn load() -> Self {
        Self::read(&std::fs::read_to_string(Self::path()).unwrap_or_default())
    }

    fn store(&self) {
        let written = byo_kit::files::store(&Self::path(), self.write().as_bytes());
        if let Err(e) = written {
            tracing::warn!("can't keep how to print: {e}");
        }
    }

    fn put(&mut self, name: &str, settings: Settings) {
        self.all.retain(|(n, _)| n != name);
        self.all.push((name.to_owned(), settings));
        self.all.sort_by_key(|(n, _)| n.to_lowercase());
    }
}

/// What threads say
struct Found(Vec<Printer>);
struct Knows(String, Abilities);
struct Opened(Vec<PathBuf>, Result<(Content, Vec<(f64, f64)>), String>);
struct Previewed(u64, Result<Picture, String>);

pub struct Print {
    number: u64,
    object: String,
    title: String,
    parent: Option<String>,
    /// The page that someone sees in the app
    current: Option<usize>,
    size: (f64, f64),
    has_corners: bool,
    paths: Vec<PathBuf>,
    content: Option<(Content, Vec<(f64, f64)>)>,
    error: Option<String>,
    printers: Option<Vec<Printer>>,
    /// Its name. None is to save a PDF.
    printer: Option<String>,
    abilities: Abilities,
    presets: Presets,
    /// The name of the preset that was chosen
    preset: String,
    is_naming: bool,
    settings: Settings,
    /// `all`, `current` or `some`
    which: &'static str,
    sheets: Vec<Sheet>,
    /// Which one is shown, from 0
    shown: usize,
    preview: Option<(u64, Picture)>,
    /// What was asked for last
    wanted: u64,
    is_previewing: bool,
    is_stale: bool,
    is_choosing_file: bool,
    pictures: Pictures,
    frame: Frame,
}

impl Print {
    pub fn new(number: u64, object: &str) -> Self {
        let presets = Presets::load();
        let locale = ["LC_ALL", "LC_PAPER", "LANG"]
            .iter()
            .find_map(|name| std::env::var(name).ok().filter(|l| !l.is_empty()));
        let settings = presets.last.clone().unwrap_or_else(|| Settings {
            paper: sheets::usual_paper(&locale.unwrap_or_default()).to_owned(),
            ..Settings::default()
        });
        Self {
            number,
            object: object.to_owned(),
            title: String::new(),
            parent: None,
            current: None,
            size: SIZE,
            has_corners: true,
            paths: Vec::new(),
            content: None,
            error: None,
            printers: None,
            printer: None,
            abilities: Abilities::default(),
            presets,
            preset: String::new(),
            is_naming: false,
            settings,
            which: "all",
            sheets: Vec::new(),
            shown: 0,
            preview: None,
            wanted: 0,
            is_previewing: false,
            is_stale: false,
            is_choosing_file: false,
            pictures: Pictures::default(),
            frame: Frame::new("app-window", format!("p{number}-window")),
        }
    }

    fn id(&self, part: &str) -> String {
        format!("p{}-{part}", self.number)
    }

    /// What was asked for, as it can be printed, or what is wrong with it
    fn lay_out(&self) -> Result<Vec<Sheet>, String> {
        let Some((_, sizes)) = &self.content else {
            return Ok(Vec::new());
        };
        let current = self.current.unwrap_or(1).to_string();
        let range: &str = match self.which {
            "some" if self.settings.range.trim().is_empty() => {
                return Err(tr!("Enter page numbers, such as 1-3, 5").into());
            }
            "some" => &self.settings.range,
            "current" => &current,
            _ => "",
        };
        let pages = sheets::pages(range, sizes.len())?;
        Ok(sheets::lay_out(sizes, &pages, &self.settings))
    }

    /// Something is different, so the sheets are, too.
    fn refresh(&mut self, cx: &Cx) {
        if self.content.is_none() {
            return;
        }
        let sheets = self.lay_out();
        self.error = sheets.as_ref().err().cloned();
        let sheets = sheets.unwrap_or_default();
        if sheets != self.sheets {
            self.sheets = sheets;
            self.shown = self.shown.min(self.sheets.len().saturating_sub(1));
            self.ask_for_preview(cx);
        }
    }

    /// One after the other. While one is made, only the last wish counts.
    fn ask_for_preview(&mut self, cx: &Cx) {
        self.is_stale = self.is_previewing;
        let (false, Some((content, sizes)), Some(sheet)) = (
            self.is_previewing,
            &self.content,
            self.sheets.get(self.shown),
        ) else {
            return;
        };
        self.is_previewing = true;
        self.wanted += 1;
        let (content, sizes, sheet, wanted) =
            (content.clone(), sizes.clone(), sheet.clone(), self.wanted);
        cx.work(self.number, move |_| {
            let made = impose::make(&content, &sizes, &[sheet], |_| true);
            Previewed(wanted, made.and_then(|data| paper::draw(&data, PREVIEW)))
        });
    }

    fn choose_printer(&mut self, name: Option<String>, cx: &Cx) {
        self.printer = name;
        self.abilities = Abilities::default();
        // What one of another device can do is only known there.
        let name = self.printer.clone();
        if let Some(name) = name.filter(|n| !cx.shared_printers.contains_key(n)) {
            cx.work(self.number, move |_| {
                let abilities = printers::abilities(&name);
                Knows(name, abilities)
            });
        }
    }

    // -- Drawing ----------------------------------------------------------------

    /// The preview is above the form then, not next to it.
    fn is_narrow(&self) -> bool {
        self.size.0 < NARROW
    }

    fn window(&self) -> Vec<Prop> {
        let mut props = vec![
            val("title", tr!("Print")),
            val("width", self.size.0.to_string()),
            val("height", self.size.1.to_string()),
            val("min-width", NARROW.to_string()),
            val("min-height", "360"),
        ];
        if let Some(parent) = &self.parent {
            props.extend([val("parent", &**parent), flag("modal"), flag("sheet")]);
        }
        props
    }

    fn draw(&mut self, cx: &Cx) -> (Vec<Prop>, Vec<Part>) {
        self.pictures.begin();
        let preview = self.draw_preview(cx);
        let form = self.draw_form(cx);
        // Another window says its title itself, also on a phone.
        let title = self.parent.as_ref().map_or("", |_| tr!("Print"));
        let dialog_id = self.id("dialog");
        let dialog = Dialog::new(&dialog_id, title, self.actions());
        let dialog = dialog.fills().title_in_bar().at_edge(true);
        let way = match self.is_narrow() {
            true => "flex-col",
            false => "flex-row",
        };
        let corners = match (self.has_corners, self.parent.is_some()) {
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
                let class = format!("w-full flex-1 min-h-0 {way}");
                dialog.draw(page, |page| {
                    page.view(&format!("{id}-main"), &class, |page| {
                        preview.draw(page);
                        form.draw(page);
                    });
                });
            });
        });
        (self.window(), vec![body])
    }

    fn draw_preview(&mut self, cx: &Cx) -> Part {
        let image = self.preview.as_ref().map(|(name, picture)| {
            let name = format!("preview{name}");
            let size = (f64::from(picture.width), f64::from(picture.height));
            let image = self.pictures.get(&cx.out, &name, || picture.clone());
            (image, size)
        });
        // As large as fits next to the form
        let is_narrow = self.is_narrow();
        let space = match is_narrow {
            true => ((self.size.0 - 32.0).max(100.0), ABOVE - 60.0),
            false => (
                (self.size.0 - 300.0 - 48.0).max(100.0),
                (self.size.1 - 56.0 - 40.0 - 48.0).max(100.0),
            ),
        };
        let (count, shown) = (self.sheets.len(), self.shown);
        let error = self.error.clone();
        let part = |name: &str| format!("p{}-{name}", self.number);
        let has_sheet = error.is_none() && count > 0;
        Part::new("view", part("preview"), |id, page| {
            let place = match is_narrow {
                true => format!("w-full h-[{ABOVE:.0}px] shrink-0 gap-2 p-3"),
                false => "flex-1 min-w-0 h-full gap-3 p-6".to_owned(),
            };
            let class = format!("{place} flex-col items-center justify-center skin-canvas");
            page.view(id, &class, |page| {
                if let Some((image, (width, height))) = image.filter(|_| has_sheet) {
                    let scale = (space.0 / width).min(space.1 / height);
                    let props = [
                        val(
                            "class",
                            "shrink-0 bg-white shadow-md border border-line-faint",
                        ),
                        val("width", format!("{:.0}", width * scale)),
                        val("height", format!("{:.0}", height * scale)),
                        image,
                    ];
                    page.put("view", &format!("{id}-sheet"), &props);
                }
                let text = match &error {
                    Some(error) => error.clone(),
                    None if count == 0 => tr!("Opening…").to_owned(),
                    None => tr!(
                        "Sheet {number, number} of {count, number}",
                        number = shown + 1,
                        count
                    ),
                };
                page.view(
                    &format!("{id}-steps"),
                    "flex-row items-center gap-3",
                    |page| {
                        if count > 1 {
                            let icon = "sf:chevron.left fd:go-previous";
                            let mut props =
                                vec![val("icon", icon), val("label", tr!("Previous Sheet"))];
                            props.extend([val("variant", "ghost"), val("size", "sm")]);
                            flag_if(&mut props, "disabled", shown == 0);
                            page.put("button", &part("previous"), &props);
                        }
                        let class = "text-sm text-fg-muted text-center";
                        page.text(&format!("{id}-text"), &text, class);
                        if count > 1 {
                            let icon = "sf:chevron.right fd:go-next";
                            let mut props =
                                vec![val("icon", icon), val("label", tr!("Next Sheet"))];
                            props.extend([val("variant", "ghost"), val("size", "sm")]);
                            flag_if(&mut props, "disabled", shown + 1 >= count);
                            page.put("button", &part("next"), &props);
                        }
                    },
                );
            });
        })
    }

    fn draw_form(&self, cx: &Cx) -> Part {
        let part = |name: &str| self.id(name);
        let settings = &self.settings;
        let printers = self.printers.as_deref().unwrap_or_default();
        let has_printer = self.printer.is_some();
        let shared = cx.shared_printers.clone();
        let row = |page: &mut Page, name: &str, label: &str, f: &dyn Fn(&mut Page)| {
            let id = part(&format!("row-{name}"));
            page.view(&id, "w-full flex-row items-center gap-3", |page| {
                let class = "w-20 shrink-0 text-sm text-fg-muted text-end";
                page.text(&format!("{id}-label"), label, class);
                let class = "flex-1 min-w-0 flex-col gap-2";
                page.view(&format!("{id}-value"), class, |page| f(page));
            });
        };
        let select = |page: &mut Page, name: &str, options: &str, value: &str| {
            let props = [
                val("options", options),
                val("value", value),
                val("class", "w-full"),
            ];
            page.put("select", &part(name), &props);
        };
        Part::new("scroll-view", self.id("form"), |id, page| {
            let class = match self.is_narrow() {
                true => "w-full flex-1 min-h-0 border-t border-line-faint",
                false => "w-[300px] shrink-0 h-full border-s border-line-faint",
            };
            let props = [val("class", class), val("events", "none")];
            page.put_with("scroll-view", id, &props, |page| {
                page.view(
                    &format!("{id}-rows"),
                    "w-full self-start flex-col gap-3 p-4 shrink-0",
                    |page| {
                        row(page, "printer", tr!("Printer"), &|page| {
                            let names = printers.iter().map(|p| {
                                let label = clean_label(&p.label);
                                format!("{}={label}", p.name)
                            });
                            let mut options: Vec<String> = names.collect();
                            let others = shared.iter();
                            options
                                .extend(others.map(|(id, l)| format!("{id}={}", clean_label(l))));
                            options.push(format!(":pdf={}", tr!("Save as PDF")));
                            let value = self.printer.as_deref().unwrap_or(":pdf");
                            select(page, "printer", &options.join("\n"), value);
                            if shared.is_empty()
                                && self.printers.as_ref().is_some_and(Vec::is_empty)
                            {
                                let class = "text-xs text-fg-muted";
                                page.text(&part("no-printer"), tr!("No printers found"), class);
                            }
                        });
                        row(page, "preset", tr!("Preset"), &|page| {
                            self.draw_presets(page)
                        });
                        if has_printer {
                            // Translators: How many copies to print
                            row(page, "copies", tr!("Copies"), &|page| {
                                let props = [
                                    val("min", "1"),
                                    val("max", MOST_COPIES.to_string()),
                                    val("value", settings.copies.to_string()),
                                ];
                                page.put("stepper", &part("copies"), &props);
                                if settings.copies > 1 {
                                    let mut props = vec![val("label", tr!("Collate copies"))];
                                    flag_if(&mut props, "checked", settings.is_collated);
                                    page.put("checkbox", &part("collate"), &props);
                                }
                            });
                        }
                        row(page, "pages", tr!("Pages"), &|page| {
                            let mut options = format!("all={}\n", tr!("All"));
                            if let Some(current) = self.current {
                                let label = tr!("Page {number, number}", number = current);
                                options += &format!("current={label}\n");
                            }
                            // Translators: Only some pages, such as 1–3
                            options += &format!("some={}", tr!("Range"));
                            select(page, "which", &options, self.which);
                            if self.which == "some" {
                                let props = [
                                    val("value", &*settings.range),
                                    val("placeholder", "1-3, 5"),
                                    val("events", "input,change"),
                                    val("class", "w-full"),
                                ];
                                page.put("text-field", &part("range"), &props);
                            }
                        });
                        if has_printer && self.abilities.has_sides {
                            // Translators: Whether to print on one or both sides of the paper
                            row(page, "sides", tr!("Sides"), &|page| {
                                let options = format!(
                                    "one={}\nlong={}\nshort={}",
                                    tr!("One-sided"),
                                    tr!("Two-sided, long edge"),
                                    tr!("Two-sided, short edge")
                                );
                                select(page, "sides", &options, settings.sides.name());
                            });
                        }
                        row(page, "paper", tr!("Paper"), &|page| {
                            let papers = PAPERS.iter();
                            let papers = papers.filter(|p| self.abilities.papers.contains(&p.name));
                            let options =
                                papers.map(|p| format!("{}={}", p.name, tr_now!(p.label)));
                            let options = options.collect::<Vec<_>>().join("\n");
                            select(page, "paper", &options, &settings.paper);
                        });
                        row(page, "way", trc!("paper", "Orientation"), &|page| {
                            let options = format!(
                                "auto={}\nportrait={}\nlandscape={}",
                                tr!("Automatic"),
                                // Translators: The paper is higher than wide
                                tr!("Portrait"),
                                // Translators: The paper is wider than high
                                tr!("Landscape")
                            );
                            select(page, "way", &options, settings.way.name());
                        });
                        row(page, "per-sheet", tr!("Per sheet"), &|page| {
                            let options = PER_SHEET.map(|n| {
                                format!("{n}={}", trn!("{count} page", "{count} pages", n))
                            });
                            let value = settings.per_sheet.to_string();
                            select(page, "per-sheet", &options.join("\n"), &value);
                        });
                        if settings.per_sheet == 1 {
                            // Translators: How large the page is printed, in percent
                            row(page, "scale", tr!("Scale"), &|page| {
                                let options =
                                    format!("fit={}\nscale={}", tr!("Fit to paper"), tr!("Custom"));
                                let value = if settings.scale.is_some() {
                                    "scale"
                                } else {
                                    "fit"
                                };
                                select(page, "fit", &options, value);
                                if let Some(scale) = settings.scale {
                                    let props = [
                                        val("min", "10"),
                                        val("max", "400"),
                                        val("step", "5"),
                                        val("unit", "%"),
                                        val("value", scale.to_string()),
                                    ];
                                    page.put("stepper", &part("scale"), &props);
                                }
                            });
                        }
                        if has_printer && self.abilities.has_color {
                            row(page, "color", tr!("Color"), &|page| {
                                let value = if settings.has_color { "color" } else { "gray" };
                                let options = format!(
                                    "color={}\ngray={}",
                                    tr!("Color"),
                                    tr!("Black and white")
                                );
                                select(page, "color", &options, value);
                            });
                        }
                    },
                );
            });
        })
    }

    fn draw_presets(&self, page: &mut Page) {
        if self.is_naming {
            let props = [
                val("placeholder", tr!("Preset name")),
                val("events", "change"),
                val("class", "w-full"),
                flag("autofocus"),
            ];
            return page.put("text-field", &self.id("preset-name"), &props);
        }
        let mut options = vec![format!("none={}", tr!("None")), "-".to_owned()];
        let names = self.presets.all.iter().enumerate();
        options.extend(names.map(|(i, (name, _))| format!("{i}={}", clean_label(name))));
        options.push("-".into());
        options.push(format!("save={}", tr!("Save as Preset…")));
        let at = self.presets.all.iter().position(|(n, _)| *n == self.preset);
        if at.is_some() {
            options.push(format!("delete={}", tr!("Delete Preset")));
        }
        let value = at.map_or("none".to_owned(), |i| i.to_string());
        let props = [
            val("options", options.join("\n")),
            val("value", value),
            val("class", "w-full"),
        ];
        page.put("select", &self.id("preset"), &props);
    }

    fn actions(&self) -> Actions {
        let can_print = self.error.is_none() && !self.sheets.is_empty();
        let has_printer = self.printer.is_some();
        let part = |name: &str| self.id(name);
        let label = if has_printer {
            tr!("Print")
        } else {
            tr!("Save as PDF…")
        };
        Actions::new()
            .when(has_printer, |all| {
                all.extra(&part("pdf"), tr!("Save as PDF…"))
                    .disabled_if(!can_print)
            })
            .cancel(&part("cancel"), tr!("Cancel"))
            .confirm(&part("print"), label)
            .disabled_if(!can_print)
    }

    fn redraw(&mut self, cx: &mut Cx) {
        let (props, parts) = self.draw(cx);
        cx.page(|page| self.frame.update(props, parts, page));
        self.pictures.end(&cx.out);
    }

    // -- What people do -----------------------------------------------------------

    /// The primary button
    fn go_on(&mut self, cx: &mut Cx) {
        if self.error.is_some() || self.sheets.is_empty() {
            return;
        }
        match self.printer.clone() {
            Some(printer) if cx.shared_printers.contains_key(&printer) => {
                self.begin(Where::Shared(printer), cx);
            }
            Some(printer) => self.begin(Where::Printer(printer), cx),
            None => self.ask_for_file(cx),
        }
    }

    fn ask_for_file(&mut self, cx: &Cx) {
        self.is_choosing_file = true;
        let name = self.title.replace('/', "-");
        let name = name.strip_suffix(".pdf").unwrap_or(&name);
        let mut props = vec![
            val("mode", "save"),
            val("title", tr!("Save as PDF")),
            val("name", format!("{name}.pdf")),
            val("filters", "PDF:*.pdf"),
        ];
        props.push(val("parent", self.id("window")));
        cx.page(|page| page.put("file-dialog", &self.id("file"), &props));
    }

    fn begin(&mut self, to: Where, cx: &mut Cx) {
        let Some((content, sizes)) = self.content.clone() else {
            return;
        };
        self.presets.last = Some(Settings {
            copies: 1,
            range: String::new(),
            ..self.settings.clone()
        });
        if let Where::Printer(name) = &to {
            self.presets.printer.clone_from(name);
        }
        self.presets.store();
        let place = match &to {
            Where::Printer(name) | Where::Shared(name) => val("printer", &**name),
            Where::File(path) => val("path", path.to_string_lossy()),
        };
        let copies = val("copies", self.settings.copies.to_string());
        let wish = Wish {
            title: self.title.clone(),
            content,
            sizes,
            sheets: self.sheets.clone(),
            settings: self.settings.clone(),
            to,
        };
        cx.begun.push(Box::new(move |number| {
            Box::new(Job::new(number, wish)) as Box<dyn Item>
        }));
        cx.emit("print", &self.object, &[place, copies]);
    }

    fn change_preset(&mut self, value: &str) {
        match value {
            "save" => self.is_naming = true,
            "delete" => {
                self.presets.all.retain(|(n, _)| *n != self.preset);
                self.preset.clear();
                self.presets.store();
            }
            _ => {
                let index = value.parse::<usize>().ok();
                let Some((name, settings)) = index.and_then(|i| self.presets.all.get(i)) else {
                    return self.preset.clear();
                };
                self.preset.clone_from(name);
                self.settings = settings.clone();
                self.which = match self.settings.range.is_empty() {
                    true => "all",
                    false => "some",
                };
            }
        }
    }

    fn name_preset(&mut self, name: &str) {
        self.is_naming = false;
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        let mut settings = self.settings.clone();
        if self.which != "some" {
            settings.range.clear();
        }
        self.presets.put(name, settings);
        name.clone_into(&mut self.preset);
        self.presets.store();
    }

    fn change(&mut self, part: &str, value: &str, props: &[Prop], cx: &Cx) -> bool {
        let settings = &mut self.settings;
        match part {
            "printer" => {
                let name = (value != ":pdf").then(|| value.to_owned());
                self.choose_printer(name, cx);
            }
            "preset" => self.change_preset(value),
            "preset-name" => self.name_preset(value),
            "copies" => {
                settings.copies = value.parse().unwrap_or(1).clamp(1, MOST_COPIES);
            }
            "collate" => settings.is_collated = get(props, "checked") == Some("true"),
            "which" => {
                self.which = match value {
                    "current" => "current",
                    "some" => "some",
                    _ => "all",
                };
            }
            "range" => value.clone_into(&mut settings.range),
            "sides" => settings.sides = Sides::parse(value),
            "paper" => value.clone_into(&mut settings.paper),
            "way" => settings.way = Way::parse(value),
            "per-sheet" => settings.per_sheet = value.parse().unwrap_or(1),
            "fit" => settings.scale = (value == "scale").then_some(100.0),
            "scale" => settings.scale = value.parse().ok().map(|s: f64| s.clamp(10.0, 400.0)),
            "color" => settings.has_color = value != "gray",
            _ => return false,
        }
        true
    }

    fn step(&mut self, by: isize, cx: &Cx) {
        let last = self.sheets.len().saturating_sub(1);
        let to = self.shown.saturating_add_signed(by).min(last);
        if to != self.shown {
            self.shown = to;
            self.ask_for_preview(cx);
        }
    }
}

/// In lists of options, each has a line.
fn clean_label(label: &str) -> String {
    let label: String = label
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    shorten(&label, 40)
}

impl Item for Print {
    fn language_changed(&mut self, cx: &mut Cx) {
        self.redraw(cx);
    }

    fn expand(&mut self, props: &[Prop], cx: &mut Cx) -> Vec<u8> {
        let paths = get(props, "paths").or(get(props, "path"));
        let paths: Vec<PathBuf> = paths
            .unwrap_or_default()
            .lines()
            .filter(|l| !l.is_empty())
            .map(PathBuf::from)
            .collect();
        let name = paths.first().and_then(|p| p.file_name());
        let name = name.map(|n| n.to_string_lossy().into_owned());
        self.title = get(props, "title")
            .map(str::to_owned)
            .or(name)
            .unwrap_or_else(|| tr!("Document").into());
        self.parent = get(props, "parent").map(|p| crate::whole(p, &self.object));
        let current = number(props, "page").map(|p| p as usize);
        self.current = current.filter(|p| *p > 0);
        if self.paths != paths || (self.content.is_none() && self.error.is_none()) {
            self.paths.clone_from(&paths);
            self.content = None;
            self.sheets.clear();
            cx.work(self.number, move |_| {
                let opened = impose::open(&paths);
                Opened(paths, opened)
            });
        }
        if self.printers.is_none() {
            cx.work(self.number, |_| Found(printers::all()));
        }
        let (props, parts) = self.draw(cx);
        self.frame.whole(props, parts)
    }

    fn sent(&mut self, cx: &mut Cx) {
        self.pictures.end(&cx.out);
    }

    fn event(&mut self, kind: &str, part: &str, props: &[Prop], cx: &mut Cx) -> Answer {
        let key = get(props, "key").unwrap_or_default();
        match (part, kind) {
            ("window", "close") | ("cancel", "press") => cx.emit("close", &self.object, &[]),
            ("body", "keydown") if key == "Escape" => cx.emit("close", &self.object, &[]),
            ("body", "keydown") if key == "Enter" => self.go_on(cx),
            ("body", "keydown") if key == "PageUp" => self.step(-1, cx),
            ("body", "keydown") if key == "PageDown" => self.step(1, cx),
            ("window", "configure") => {
                let of = |name| number(props, name);
                self.size = (
                    of("width").unwrap_or(self.size.0),
                    height(props).unwrap_or(self.size.1),
                );
                self.has_corners = of("radius") != Some(0.0);
            }
            ("window", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                cx.page(|page| page.focus(&self.id("body"), seat));
            }
            ("print", "press") => self.go_on(cx),
            ("pdf", "press") => self.ask_for_file(cx),
            ("previous", "press") => self.step(-1, cx),
            ("next", "press") => self.step(1, cx),
            ("file", "select" | "close") => {
                self.is_choosing_file = false;
                cx.page(|page| page.remove("file-dialog", &self.id("file")));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                if let Some(path) = path.filter(|_| kind == "select") {
                    self.begin(Where::File(path.into()), cx);
                }
            }
            (_, "change" | "input") => {
                let value = get(props, "value").unwrap_or_default();
                if !self.change(part, value, props, cx) {
                    return Answer::No;
                }
                self.refresh(cx);
            }
            _ => return Answer::No,
        }
        self.redraw(cx);
        Answer::Yes
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        let done = match done.downcast::<Previewed>() {
            Ok(previewed) => {
                let Previewed(number, picture) = *previewed;
                self.is_previewing = false;
                match picture {
                    Ok(picture) => self.preview = Some((number, picture)),
                    Err(e) => tracing::warn!("can't show a sheet: {e}"),
                }
                if self.is_stale {
                    self.ask_for_preview(cx);
                }
                return self.redraw(cx);
            }
            Err(other) => other,
        };
        let done = match done.downcast::<Opened>() {
            Ok(opened) => {
                let Opened(paths, result) = *opened;
                if paths != self.paths {
                    return;
                }
                match result {
                    Ok(content) => {
                        self.content = Some(content);
                        self.refresh(cx);
                    }
                    Err(error) => self.error = Some(error),
                }
                return self.redraw(cx);
            }
            Err(other) => other,
        };
        let done = match done.downcast::<Found>() {
            Ok(found) => {
                let all = found.0;
                let last = all.iter().find(|p| p.name == self.presets.printer);
                let usual = last.or_else(|| all.iter().find(|p| p.is_default));
                let name = usual.or(all.first()).map(|p| p.name.clone());
                self.printers = Some(all);
                self.choose_printer(name, cx);
                return self.redraw(cx);
            }
            Err(other) => other,
        };
        if let Ok(knows) = done.downcast::<Knows>() {
            let Knows(name, abilities) = *knows;
            if self.printer.as_ref() != Some(&name) {
                return;
            }
            // It may not have the paper that was used the last time.
            if !abilities.papers.contains(&&*self.settings.paper) {
                let paper = abilities.paper.or(abilities.papers.first().copied());
                if let Some(paper) = paper {
                    paper.clone_into(&mut self.settings.paper);
                }
            }
            if !abilities.has_sides {
                self.settings.sides = Sides::One;
            }
            self.abilities = abilities;
            self.refresh(cx);
            self.redraw(cx);
        }
    }

    fn printers_changed(&mut self, cx: &mut Cx) {
        let is_known = |p: &String| {
            let own = self.printers.as_deref().unwrap_or_default();
            cx.shared_printers.contains_key(p) || own.iter().any(|o| o.name == *p)
        };
        // Its device isn't there any more.
        if self.printers.is_some() && self.printer.as_ref().is_some_and(|p| !is_known(p)) {
            let own = self.printers.as_ref().and_then(|own| own.first());
            self.choose_printer(own.map(|p| p.name.clone()), cx);
        }
        self.redraw(cx);
    }

    fn end(&mut self, cx: &mut Cx) {
        if self.is_choosing_file {
            cx.page(|page| page.remove("file-dialog", &self.id("file")));
        }
        self.pictures.clear(&cx.out);
    }
}

// -- What goes on after the dialog -----------------------------------------------------

enum Where {
    Printer(String),
    /// One of another device, by its object. `byo-together` sends the document there.
    Shared(String),
    File(PathBuf),
}

struct Wish {
    title: String,
    content: Content,
    sizes: Vec<(f64, f64)>,
    sheets: Vec<Sheet>,
    settings: Settings,
    to: Where,
}

/// What its thread says
enum Said {
    Sheet(usize),
    /// The printer has it now.
    Sent,
    /// The document is in this file, for the printer of another device.
    Ready(PathBuf),
}

struct Ended(Result<(), String>);

/// What can stop the thread, and the number that the printing system has given to the job
#[derive(Default)]
struct Control {
    is_canceled: AtomicBool,
    job: Mutex<Option<String>>,
}

impl Control {
    fn cancel(&self) {
        self.is_canceled.store(true, Ordering::Relaxed);
        let job = self.job.lock().expect("nobody panics with it").take();
        if let Some(job) = job {
            // It may take a while to answer.
            std::thread::spawn(move || printers::cancel(&job));
        }
    }

    fn is_canceled(&self) -> bool {
        self.is_canceled.load(Ordering::Relaxed)
    }
}

/// Printing or saving, which everyone can see as a `task`
pub struct Job {
    number: u64,
    title: String,
    is_printed: bool,
    count: usize,
    wish: Option<Wish>,
    /// The request for a printer of another device, without where the document is
    shared: Vec<Prop>,
    /// The document, until `byo-together` has opened it
    ready: Option<PathBuf>,
    control: Arc<Control>,
    started: Instant,
    is_shown: bool,
    is_over: bool,
}

fn write(wish: &Wish, control: &Control, tell: &dyn Fn(Said)) -> Result<(), String> {
    let data = impose::make(&wish.content, &wish.sizes, &wish.sheets, |done| {
        tell(Said::Sheet(done));
        !control.is_canceled()
    })?;
    let printer = match &wish.to {
        Where::File(path) => {
            return byo_kit::files::write(path, &data)
                .map_err(|e| tr!("The file can’t be saved: {error}", error = e));
        }
        Where::Printer(printer) => Some(printer),
        Where::Shared(_) => None,
    };
    let file = pixels::temporary("pdf");
    byo_kit::files::store(&file, &data)
        .map_err(|e| tr!("The print job can’t be prepared: {error}", error = e))?;
    let Some(printer) = printer else {
        tell(Said::Ready(file));
        return Ok(());
    };
    // The printing system makes a copy of it.
    let job = printers::print(&file, &wish.settings, printer, &wish.title);
    let _ = std::fs::remove_file(&file);
    let job = job?;
    *control.job.lock().expect("nobody panics with it") = Some(job.clone());
    if control.is_canceled() {
        // That was too early to be heard.
        control.cancel();
        return Ok(());
    }
    tell(Said::Sent);
    let start = Instant::now();
    while !control.is_canceled() && start.elapsed() < FOREVER && printers::is_printing(&job) {
        std::thread::sleep(EVERY);
    }
    Ok(())
}

/// What `byo-together` gets, see `services/together/TOGETHER.md`
fn shared(printer: &str, wish: &Wish) -> Vec<Prop> {
    let settings = &wish.settings;
    let sides = match settings.sides {
        Sides::One => "one",
        Sides::Long => "long",
        Sides::Short => "short",
    };
    let mut props = vec![
        val("printer", printer),
        val("title", &*wish.title),
        val("copies", settings.copies.to_string()),
        val("sides", sides),
        val("paper", &*settings.paper),
    ];
    flag_if(&mut props, "gray", !settings.has_color);
    flag_if(&mut props, "collated", settings.is_collated);
    props
}

impl Job {
    fn new(number: u64, wish: Wish) -> Self {
        let shared = match &wish.to {
            Where::Shared(printer) => shared(printer, &wish),
            _ => Vec::new(),
        };
        Self {
            number,
            title: shorten(&wish.title, 60),
            is_printed: !matches!(wish.to, Where::File(_)),
            count: wish.sheets.len(),
            wish: Some(wish),
            shared,
            ready: None,
            control: Arc::default(),
            started: Instant::now(),
            is_shown: false,
            is_over: false,
        }
    }

    fn id(&self) -> String {
        format!("p{}-task", self.number)
    }

    fn show(&mut self, more: Vec<Prop>, cx: &Cx) {
        self.is_shown = true;
        let title = if self.is_printed {
            tr!("Printing “{name}”", name = self.title)
        } else {
            tr!("Saving “{name}”", name = self.title)
        };
        let mut props = vec![
            val("title", title),
            val("icon", "sf:printer fd:document-print"),
        ];
        props.extend(more);
        cx.page(|page| page.put("task", &self.id(), &props));
    }

    /// Whoever has opened it has it.
    fn tidy(&mut self) {
        if let Some(file) = self.ready.take() {
            let _ = std::fs::remove_file(file);
        }
    }

    fn finish(&mut self, cx: &Cx) {
        self.tidy();
        if self.is_shown {
            cx.page(|page| page.remove("task", &self.id()));
        }
        self.is_over = true;
    }
}

impl Item for Job {
    fn expand(&mut self, _: &[Prop], _: &mut Cx) -> Vec<u8> {
        Vec::new()
    }

    /// It begins with this, as nobody asks for what it looks like.
    fn sent(&mut self, cx: &mut Cx) {
        let Some(wish) = self.wish.take() else {
            return;
        };
        if self.is_printed {
            self.show(vec![val("can", "cancel")], cx);
        }
        let control = self.control.clone();
        cx.work(self.number, move |tell| {
            Ended(write(&wish, &control, &|said| tell(Box::new(said))))
        });
    }

    fn event(&mut self, kind: &str, part: &str, _: &[Prop], cx: &mut Cx) -> Answer {
        match (part, kind) {
            ("task", "cancel") => {
                self.control.cancel();
                self.finish(cx);
            }
            ("task", "close") => self.finish(cx),
            _ => return Answer::No,
        }
        Answer::Yes
    }

    /// `byo-together` has the document now, or doesn't want it. It shows how far that is.
    fn answered(&mut self, _: &str, props: &[Prop], cx: &mut Cx) {
        self.tidy();
        match get(props, "error") {
            _ if self.is_over => {}
            Some(error) => {
                let status = match error {
                    "unhandled" => tr!("Printers of other devices can’t be used now"),
                    error => error,
                };
                self.show(vec![val("state", "failed"), val("status", status)], cx);
            }
            None => self.finish(cx),
        }
    }

    fn done(&mut self, done: Box<dyn Any + Send>, cx: &mut Cx) {
        if self.is_over {
            // Someone has canceled it just before.
            if let Ok(said) = done.downcast::<Said>()
                && let Said::Ready(file) = *said
            {
                self.ready = Some(file);
                self.tidy();
            }
            return;
        }
        let done = match done.downcast::<Said>() {
            Ok(said) => {
                let more = match *said {
                    Said::Ready(file) => {
                        let mut props = std::mem::take(&mut self.shared);
                        props.push(val("path", file.to_string_lossy()));
                        self.ready = Some(file);
                        let for_whom = (self.number, "print");
                        return cx.ask("print", "together:together", &props, for_whom);
                    }
                    Said::Sheet(done) => vec![
                        val("done", done.to_string()),
                        val("total", self.count.to_string()),
                        val("unit", "sheets"),
                        val("can", "cancel"),
                    ],
                    Said::Sent => vec![
                        val("status", tr!("Sent to the printer")),
                        val("can", "cancel"),
                    ],
                };
                if self.is_shown || self.started.elapsed() > SOON {
                    self.show(more, cx);
                }
                return;
            }
            Err(other) => other,
        };
        let Ok(ended) = done.downcast::<Ended>() else {
            return;
        };
        match ended.0 {
            // The other device comes next.
            Ok(()) if self.ready.is_some() => {}
            Err(error) => self.show(vec![val("state", "failed"), val("status", error)], cx),
            Ok(()) if self.is_shown && self.started.elapsed() > LONG => {
                self.show(vec![val("state", "done")], cx);
            }
            Ok(()) => self.finish(cx),
        }
    }

    fn is_over(&self) -> bool {
        self.is_over
    }

    fn end(&mut self, _: &mut Cx) {
        self.tidy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_come_back() {
        let mut presets = Presets {
            printer: "Office".into(),
            last: Some(Settings::default()),
            all: Vec::new(),
        };
        let two = Settings {
            per_sheet: 2,
            ..Settings::default()
        };
        presets.put("two\n\"on\" one", two.clone());
        presets.put("Another", Settings::default());
        presets.put("Another", two);
        assert_eq!(presets.all.len(), 2);
        assert_eq!(Presets::read(&presets.write()), presets);
        assert_eq!(Presets::read("}{"), Presets::default());
    }
}
