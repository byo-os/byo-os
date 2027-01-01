//! The combinations of colors that a theme has, and the sheet in which people make their own. What each of them looks
//! like is in the `desktop-theme` object, and what follows from the few colors here is up to `byo-settings`.

use std::collections::HashMap;

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::icons::Picture;
use byo_kit::out::{Image, SharedOut, flag, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later, tr_now};

use crate::parts::{button, card, row, select_with_icons, wide_row};

/// What the colors are called, in the order that `desktop-theme` has them in
const ROLES: [&str; 14] = [
    "face",
    "text",
    "window",
    "window-text",
    "title",
    "title-end",
    "title-text",
    "inactive-title",
    "inactive-title-end",
    "inactive-title-text",
    "selection",
    "selected-text",
    "desktop",
    "tooltip",
];

/// It follows from the others.
const HIDDEN: &str = "window-text";

/// The rows of the sheet, and which colors are in each: those of one bar are next to each other.
const ROWS: [(&str, &[&str]); 11] = [
    (tr_later!("Windows and buttons"), &["face"]),
    (tr_later!("Text"), &["text"]),
    (tr_later!("Fields and lists"), &["window"]),
    (tr_later!("Title bar"), &["title", "title-end"]),
    // Translators: The color of the title of a window
    (tr_later!("Title"), &["title-text"]),
    (
        tr_later!("Inactive title bar"),
        &["inactive-title", "inactive-title-end"],
    ),
    (tr_later!("Inactive title"), &["inactive-title-text"]),
    (tr_later!("Selection"), &["selection"]),
    (tr_later!("Selected text"), &["selected-text"]),
    (tr_later!("Desktop"), &["desktop"]),
    (tr_later!("Tooltips"), &["tooltip"]),
];

const SHEET: &str = "colors-sheet";

type Colors = Vec<String>;

/// One of those that people can choose
struct Combination<'a> {
    id: &'a str,
    name: &'a str,
    colors: Colors,
}

fn combinations(theme: &[Prop]) -> Vec<Combination<'_>> {
    let lines = get(theme, "colors").unwrap_or_default().lines();
    let all = lines.filter_map(|line| {
        let mut parts = line.splitn(ROLES.len() + 2, ' ');
        let id = parts.next()?;
        let colors: Colors = parts
            .by_ref()
            .take(ROLES.len())
            .map(str::to_owned)
            .collect();
        Some(Combination {
            id,
            name: parts.next()?,
            colors,
        })
    });
    all.collect()
}

fn of<'a>(colors: &'a [String], role: &str) -> &'a str {
    let at = ROLES.iter().position(|r| *r == role);
    at.and_then(|i| colors.get(i))
        .map_or("#808080", String::as_str)
}

fn channels(color: &str) -> [f64; 3] {
    let part = |i: usize| {
        let part = color.get(i..i + 2);
        part.and_then(|p| u8::from_str_radix(p, 16).ok())
            .map_or(0.0, f64::from)
    };
    [part(1), part(3), part(5)]
}

/// As `byo-settings` does it for the standard gray of most themes: two thirds as bright, or a bit lighter if that would
/// be too dark to see
fn shade(color: &str) -> String {
    let channels = channels(color);
    let is_dark = channels.iter().all(|c| *c < 72.0);
    let [r, g, b] = channels.map(|c| match is_dark {
        true => c + (255.0 - c) / 3.0,
        false => c * 2.0 / 3.0,
    });
    format!(
        "#{r:02x}{g:02x}{b:02x}",
        r = r as u8,
        g = g as u8,
        b = b as u8
    )
}

fn luminance(color: &str) -> f64 {
    let [r, g, b] = channels(color).map(|c| {
        let c = c / 255.0;
        match c <= 0.04045 {
            true => c / 12.92,
            false => ((c + 0.055) / 1.055).powf(2.4),
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Text that can't be read is black or white, as `byo-settings` does it.
fn readable(text: &str, back: &str, least: f64) -> String {
    let back = luminance(back);
    let contrast = |text: f64| (text.max(back) + 0.05) / (text.min(back) + 0.05);
    if contrast(luminance(text)) >= least {
        return text.to_owned();
    }
    match contrast(1.0) >= contrast(0.0) {
        true => "#ffffff".into(),
        false => "#000000".into(),
    }
}

/// `colors` as they are in the settings
fn written(colors: &[String]) -> String {
    let all = ROLES.iter().zip(colors).filter(|(r, _)| **r != HIDDEN);
    let all = all.map(|(role, color)| format!("{role}={color}"));
    all.collect::<Vec<_>>().join(" ")
}

/// What people are making
struct Draft {
    /// The ID of the theme that it is for
    theme: String,
    colors: Colors,
    /// What there was at first, and what Restore Defaults goes back to
    old: Colors,
    usual: Colors,
}

#[derive(Default)]
pub struct Sheet {
    draft: Option<Draft>,
    /// Someone is asked for a name, or whether to delete one: its line in `saved-colors`.
    is_naming: bool,
    deleting: Option<usize>,
}

/// What to do after an event
#[derive(Default)]
pub struct Answered {
    /// What to change in the `appearance` object
    pub changes: Vec<Prop>,
    /// The names of other settings that should be as if nobody had chosen anything, and those that get a value
    pub unset: Vec<&'static str>,
    pub set: Vec<(&'static str, String)>,
    pub page: Option<Page>,
}

/// How large the pictures of combinations in the menu are, twice what one sees
const SWATCH: u32 = 32;

/// Some of the colors next to each other, for the menu
fn swatch(colors: &[String]) -> Picture {
    let stripes = ["title", "face", "desktop"].map(|role| channels(of(colors, role)));
    let edge = 2;
    let inside = edge..SWATCH - edge;
    let pixels = (0..SWATCH * SWATCH).flat_map(|i| {
        let (x, y) = (i % SWATCH, i / SWATCH);
        let color = match inside.contains(&x) && inside.contains(&y) {
            true => stripes[((x - edge) * 3 / inside.len() as u32) as usize],
            // It can be seen on dark and light.
            false => [128.0; 3],
        };
        let [r, g, b] = color.map(|c| c as u8);
        [r, g, b, 255]
    });
    Picture {
        width: SWATCH,
        height: SWATCH,
        rgba: pixels.collect(),
    }
}

/// The colors of the present theme that someone has made, or that aren't one of its combinations
fn shown(theme: &[Prop]) -> Colors {
    let shown = get(theme, "colors-shown").unwrap_or_default();
    shown.split_whitespace().map(str::to_owned).collect()
}

/// The pictures for the menu, by their colors
#[derive(Default)]
pub struct Swatches {
    images: HashMap<Colors, Image>,
    /// Those of the theme that is on
    needed: Vec<Colors>,
}

impl Swatches {
    /// Have those of a theme, which can be none.
    pub fn load(&mut self, theme: &[Prop], out: &SharedOut) {
        self.needed = combinations(theme).into_iter().map(|c| c.colors).collect();
        if !self.needed.is_empty() {
            self.needed.push(shown(theme));
        }
        for colors in &self.needed {
            if !self.images.contains_key(colors) {
                let image = out.lock().upload(&swatch(colors));
                self.images.insert(colors.clone(), image);
            }
        }
    }

    /// Forget all others, once nothing shows them any more.
    pub fn clean(&mut self, out: &SharedOut) {
        let old = self.images.extract_if(|c, _| !self.needed.contains(c));
        for (_, image) in old {
            out.lock().forget(image);
        }
    }

    /// What it is called as an icon
    fn icon(&self, colors: &Colors) -> String {
        let prop = self.images.get(colors).map(|image| image.prop("icon"));
        let name = prop
            .as_ref()
            .and_then(|p| get(std::slice::from_ref(p), "icon"));
        name.unwrap_or_default().to_owned()
    }
}

/// The row in the settings. It isn't there if the theme has no combinations.
pub fn draw(theme: &[Prop], swatches: &Swatches, page: &mut Page) {
    let mut all = combinations(theme);
    if all.is_empty() {
        return;
    }
    let now = get(theme, "colors-now").unwrap_or_default();
    if all.iter().all(|c| c.id != now) {
        all.push(Combination {
            id: now,
            name: tr!("Custom"),
            colors: shown(theme),
        });
    }
    let lines = |line: &dyn Fn(&Combination) -> String| {
        let lines: Vec<String> = all.iter().map(line).collect();
        lines.join("\n")
    };
    let options = lines(&|c| format!("{}={}", c.id, c.name));
    let icons = lines(&|c| swatches.icon(&c.colors));
    wide_row("combos", tr!("Color scheme"), "", page, |page| {
        let class = "flex flex-row flex-wrap items-center justify-end gap-2";
        page.view("combos", class, |page| {
            select_with_icons("combo", &options, &icons, now, page);
            button("combos-custom", tr!("Customize…"), "default", page);
            if now.starts_with("saved:") {
                button("combos-delete", tr!("Delete…"), "default", page);
            }
        });
    });
}

fn gradient(from: &str, to: &str) -> Prop {
    val(
        "background-gradient",
        format!("linear-gradient(to right, {from}, {to})"),
    )
}

/// Some text in a color, for the larger picture. It isn't larger if all other text is.
fn words(id: &str, text: &str, class: &str, color: &str, page: &mut Page) {
    let props = [
        val("content", text),
        val("class", format!("text-xs whitespace-nowrap {class}")),
        val("color", color),
    ];
    page.put("text", id, &props);
}

/// Two windows on the desktop, with some of everything in them
fn large(colors: &[String], page: &mut Page) {
    let color = |role: &str| of(colors, role);
    let face = color("face");
    let raised = val("edges", format!("#ffffff {}", shade(face)));
    let class =
        "relative w-full h-[150px] shrink-0 border border-line overflow-clip pointer-events-none";
    let desktop = [
        val("class", class),
        val("background-color", color("desktop")),
    ];
    page.put_with("view", "preview", &desktop, |page| {
        let window =
            |id: &str, at: &str, title: [&str; 4], page: &mut Page, inside: &dyn Fn(&mut Page)| {
                let [name, from, to, text] = title;
                let [from, to] = [from, to].map(color);
                let props = [
                    val("class", format!("absolute {at} flex flex-col p-[3px]")),
                    val("background-color", face),
                    raised.clone(),
                ];
                page.put_with("view", &format!("preview-{id}"), &props, |page| {
                    let class = "w-full h-[18px] shrink-0 flex flex-row items-center px-1";
                    let bar = [val("class", class), gradient(from, to)];
                    page.put_with("view", &format!("preview-{id}-bar"), &bar, |page| {
                        let text = readable(color(text), from, 3.0);
                        words(
                            &format!("preview-{id}-title"),
                            name,
                            "font-bold",
                            &text,
                            page,
                        );
                    });
                    inside(page);
                });
            };
        let titles = [
            // Translators: The title of a small window that doesn’t have the focus, to show its colors
            tr!("Inactive"),
            "inactive-title",
            "inactive-title-end",
            "inactive-title-text",
        ];
        window(
            "back",
            "left-3 top-2 w-[200px] h-[70px]",
            titles,
            page,
            &|_| (),
        );
        // Translators: Title of a small picture of the active window
        let titles = [tr!("Active"), "title", "title-end", "title-text"];
        window(
            "front",
            "left-8 top-8 w-[220px] h-[106px]",
            titles,
            page,
            &|page| {
                let class = "w-full flex-1 min-h-0 flex flex-row gap-2 p-1.5";
                page.view("preview-body", class, |page| {
                    let list = [
                        val(
                            "class",
                            "flex-1 min-w-0 h-full flex flex-col p-[2px] overflow-clip",
                        ),
                        val("background-color", color("window")),
                        val("edges", format!("{} #ffffff", shade(face))),
                    ];
                    page.put_with("view", "preview-list", &list, |page| {
                        let text = readable(color("text"), color("window"), 4.5);
                        words("preview-text", tr!("Text"), "px-1", &text, page);
                        let chosen = [
                            val("class", "w-full shrink-0 flex flex-row px-1"),
                            val("background-color", color("selection")),
                        ];
                        page.put_with("view", "preview-chosen", &chosen, |page| {
                            let text = readable(color("selected-text"), color("selection"), 3.0);
                            // Translators: An example of text that is selected
                            words("preview-selected", tr!("Selected"), "", &text, page);
                        });
                    });
                    let button = [
                        val(
                            "class",
                            "h-[23px] px-3 shrink-0 flex items-center justify-center",
                        ),
                        val("background-color", face),
                        raised.clone(),
                    ];
                    page.put_with("view", "preview-button", &button, |page| {
                        let text = readable(color("text"), face, 4.5);
                        // Translators: An example of a button in a window
                        words("preview-label", tr!("Button"), "", &text, page);
                    });
                });
            },
        );
        let tip = [
            val("class", "absolute end-3 top-3 px-1.5 py-0.5"),
            val("background-color", color("tooltip")),
            val("edges", "#000000"),
        ];
        page.put_with("view", "preview-tip", &tip, |page| {
            let text = readable(color("text"), color("tooltip"), 4.5);
            words("preview-tip-text", tr!("Tooltip"), "", &text, page);
        });
    });
}

fn wells(draft: &Draft, page: &mut Page) {
    for (i, (label, roles)) in ROWS.into_iter().enumerate() {
        let label = tr_now!(label);
        row(&format!("custom-{i}"), label, "", page, |page| {
            for role in roles {
                let label = match role.strip_suffix("-end") {
                    Some(_) => tr!("{color} (Right)", color = label),
                    None => label.to_owned(),
                };
                let props = [
                    val("label", label),
                    val("value", of(&draft.colors, role)),
                    val("size", "sm"),
                    flag("popover"),
                ];
                page.put("color-well", &format!("well-{role}"), &props);
            }
        });
    }
}

fn sheet(draft: &Draft, page: &mut Page) {
    let window = [
        val("title", tr!("Color Scheme")),
        val("app-id", crate::APP),
        val("parent", "settings"),
        flag("sheet"),
        flag("modal"),
        val("width", "420"),
        flag("fit-height"),
    ];
    page.put_with("app-window", SHEET, &window, |page| {
        let class = "w-full h-full flex flex-col gap-3 p-dialog skin-window-content dir-auto \
                     rounded-concentric overflow-clip";
        let body = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
            flag("autofocus"),
        ];
        let actions = Actions::new()
            .extra("colors-usual", tr!("Restore Defaults"))
            .also("colors-save", tr!("Save As…"))
            .cancel("colors-cancel", tr!("Cancel"))
            .confirm("colors-apply", tr!("Apply"))
            .all_with(&val("size", "sm"));
        let dialog = Dialog::new("colors-dialog", tr!("Color Scheme"), actions);
        let dialog = dialog.fills().title_in_bar();
        let inside = |page: &mut Page| {
            page.view("colors-top", "w-full shrink-0 flex flex-col", |page| {
                large(&draft.colors, page);
            });
            page.scroll_fit(
                "colors-rows",
                "w-full flex-1 min-h-0",
                "flex flex-col",
                |page| {
                    card("colors-card", "", page, |page| wells(draft, page));
                },
            );
        };
        page.put_with("view", "colors-body", &body, |page| {
            dialog.draw(page, inside);
        });
    });
}

impl Sheet {
    /// Everything about one theme. `None` if it was about something else.
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        theme: Option<&[Prop]>,
    ) -> Option<Answered> {
        let mut answered = Answered::default();
        let mut page = Page::new(());
        match (kind, id) {
            ("change", "combo") => {
                let chosen = get(props, "value").unwrap_or_default();
                answered.changes = choose(theme?, chosen).unwrap_or_default();
                return Some(answered);
            }
            ("press", "combos-custom") => {
                let theme = theme?;
                let shown = get(theme, "colors-shown")?.split(' ');
                let colors: Colors = shown.map(str::to_owned).collect();
                let usual = combinations(theme).into_iter().next()?.colors;
                let draft = Draft {
                    theme: get(theme, "theme")?.to_owned(),
                    old: colors.clone(),
                    colors,
                    usual,
                };
                sheet(&draft, &mut page);
                self.draft = Some(draft);
            }
            ("press", "combos-delete") => {
                let i = get(theme?, "colors-now")?.strip_prefix("saved:")?;
                self.deleting = Some(i.parse().ok()?);
                let all = combinations(theme?);
                let now = get(theme?, "colors-now");
                let name = all
                    .iter()
                    .find(|c| Some(c.id) == now)
                    .map_or("", |c| c.name);
                Alert::new(&tr!("Delete “{name}”?", name))
                    .text(tr!("You can’t undo this action."))
                    .danger("delete", tr!("Delete"))
                    .cancel()
                    .parent("settings")
                    .put("colors-ask", &mut page);
            }
            ("press", "colors-ask") => {
                page.remove("alert", "colors-ask");
                let i = self.deleting.take();
                if let (Some(i), "delete") = (i, Answer::of(props).button) {
                    answered.changes = without(theme?, i);
                }
            }
            ("input" | "change", id) if id.starts_with("well-") => {
                let role = &id["well-".len()..];
                let at = ROLES.iter().position(|r| *r == role)?;
                let draft = self.draft.as_mut()?;
                let color = get(props, "value").filter(|v| v.len() == 7)?;
                draft.colors[at] = color.to_owned();
                page.patch_with("view", "colors-top", |page| large(&draft.colors, page));
            }
            ("press", "colors-usual") => {
                let draft = self.draft.as_mut()?;
                draft.colors.clone_from(&draft.usual);
                page.patch_with("view", "colors-top", |page| large(&draft.colors, page));
                for (role, color) in ROLES.iter().zip(&draft.colors) {
                    if *role != HIDDEN {
                        let id = format!("well-{role}");
                        page.patch("color-well", &id, &[val("value", &**color)]);
                    }
                }
            }
            ("press", "colors-save") => {
                self.draft.as_ref()?;
                self.is_naming = true;
                Alert::new(tr!("Save Color Scheme"))
                    .field("", tr!("Name"))
                    .button("save", tr!("Save"))
                    .cancel()
                    .parent(SHEET)
                    .put("colors-name", &mut page);
            }
            ("press", "colors-name") => {
                page.remove("alert", "colors-name");
                let answer = Answer::of(props);
                let name = answer.text.replace(char::is_control, " ");
                let name = name.trim();
                let is_saved = std::mem::take(&mut self.is_naming) && answer.button == "save";
                if is_saved && !name.is_empty() {
                    let draft = self.draft.take()?;
                    answered.changes = with(theme, &draft, name);
                    page.remove("app-window", SHEET);
                }
            }
            ("press", "colors-apply") => {
                let draft = self.draft.take()?;
                page.remove("app-window", SHEET);
                if draft.colors == draft.usual {
                    answered.changes = vec![
                        Prop::remove(format!("colors-{}", draft.theme)),
                        Prop::remove("theme-accent"),
                    ];
                } else if draft.colors != draft.old {
                    answered.changes = now(&draft.theme, &written(&draft.colors));
                }
            }
            ("press", "colors-cancel") | ("close", SHEET) => self.close(&mut page),
            ("keydown", "colors-body") => match get(props, "key") {
                Some("Escape") => self.close(&mut page),
                _ => return None,
            },
            ("activate", SHEET) => {
                page.focus("colors-body", get(props, "seat").unwrap_or_default());
            }
            ("configure", SHEET) => {
                let size = ["width", "height"].map(|name| Some(val(name, get(props, name)?)));
                let size: Vec<Prop> = size.into_iter().flatten().collect();
                page.patch("app-window", SHEET, &size);
            }
            _ => return None,
        }
        answered.page = Some(page);
        Some(answered)
    }

    /// The window has gone, and the sheet with it.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    fn close(&mut self, page: &mut Page) {
        self.forget();
        page.remove("app-window", SHEET);
    }
}

/// An accent color was for the old colors.
fn now(theme: &str, colors: &str) -> Vec<Prop> {
    vec![
        val(&format!("colors-{theme}"), colors),
        Prop::remove("theme-accent"),
    ]
}

/// The lines of those that people have saved
fn saved(theme: &[Prop]) -> Vec<&str> {
    get(theme, "saved-colors")
        .unwrap_or_default()
        .lines()
        .collect()
}

/// Another combination, by its ID. That of colors that someone has now is `custom`, which changes nothing.
fn choose(theme: &[Prop], chosen: &str) -> Option<Vec<Prop>> {
    let id = get(theme, "theme")?;
    combinations(theme).iter().find(|c| c.id == chosen)?;
    let Some(i) = chosen.strip_prefix("saved:") else {
        return Some(now(id, chosen));
    };
    let line = *saved(theme).get(i.parse::<usize>().ok()?)?;
    let (_, colors) = line.rsplit_once(": ")?;
    Some(now(id, colors))
}

fn save(id: &str, lines: &[String]) -> Prop {
    let key = format!("saved-colors-{id}");
    match lines.is_empty() {
        true => Prop::remove(key),
        false => val(&key, lines.join("\n")),
    }
}

/// Save what someone has made. Another one with that name is replaced.
fn with(theme: Option<&[Prop]>, draft: &Draft, name: &str) -> Vec<Prop> {
    let colors = written(&draft.colors);
    let theme = theme.filter(|t| get(t, "theme") == Some(draft.theme.as_str()));
    let old = saved(theme.unwrap_or_default()).into_iter();
    let old = old.filter(|line| line.rsplit_once(": ").is_none_or(|(n, _)| n != name));
    let mut lines: Vec<String> = old.map(str::to_owned).collect();
    lines.push(format!("{name}: {colors}"));
    let mut changes = now(&draft.theme, &colors);
    changes.push(save(&draft.theme, &lines));
    changes
}

/// Delete one. The colors go back to those of the theme.
fn without(theme: &[Prop], i: usize) -> Vec<Prop> {
    let Some(id) = get(theme, "theme") else {
        return Vec::new();
    };
    let mut lines: Vec<String> = saved(theme).into_iter().map(str::to_owned).collect();
    if i < lines.len() {
        lines.remove(i);
    }
    vec![Prop::remove(format!("colors-{id}")), save(id, &lines)]
}
