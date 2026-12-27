//! Which themes there are, from the `desktop-theme` objects of `byo-settings`, and small windows that look
//! like them to choose one with.

use byo::{Command, Prop};
use byo_kit::out::val;
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::parts::stacked_row;

pub const OBSERVED: &str = "desktop-theme";

/// What our own look is called. It isn't in a file.
const STANDARD: &str = "Default";

#[derive(Default)]
pub struct Themes {
    /// Their IDs and props, in the order of their names
    all: Vec<(String, Vec<Prop>)>,
}

impl Themes {
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { id, props, .. } => {
                self.all.retain(|(i, _)| *i != *id);
                self.all.push((id.to_string(), props));
            }
            Command::Patch { id, props, .. } => {
                let Some((_, old)) = self.all.iter_mut().find(|(i, _)| *i == *id) else {
                    return;
                };
                for prop in props {
                    old.retain(|p| p.key() != prop.key());
                    if !matches!(prop, Prop::Remove { .. }) {
                        old.push(prop);
                    }
                }
            }
            Command::Destroy { id, .. } => self.all.retain(|(i, _)| *i != *id),
            _ => {}
        }
        let name = |props: &[Prop]| get(props, "name").unwrap_or_default().to_lowercase();
        self.all.sort_by_key(|(_, props)| name(props));
    }

    /// The props of the one that an `appearance` has, or `None` for ours
    pub fn of(&self, look: &[Prop]) -> Option<&[Prop]> {
        let id = get(look, "theme")?;
        let mut all = self.all.iter().map(|(_, props)| props.as_slice());
        all.find(|props| get(props, "theme") == Some(id))
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub fn draw(&self, look: &[Prop], page: &mut Page) {
        let chosen = self.of(look);
        let mistakes = chosen.and_then(|theme| get(theme, "mistakes"));
        let first = mistakes.and_then(|m| m.lines().next());
        let note =
            first.map(|m| format!("Parts of this theme’s file are invalid and were ignored. {m}"));
        stacked_row("theme", "Theme", &note.unwrap_or_default(), page, |page| {
            page.view(
                "themes",
                "flex flex-row flex-wrap gap-x-3 gap-y-4 pt-1 pb-3 -ml-[7px]",
                |page| {
                    preview(0, STANDARD, &ours(look), chosen.is_none(), page);
                    for (i, (_, theme)) in self.all.iter().enumerate() {
                        let name = get(theme, "name").unwrap_or_default();
                        let is_chosen =
                            chosen.is_some_and(|c| get(c, "theme") == get(theme, "theme"));
                        preview(i + 1, name, theme, is_chosen, page);
                    }
                },
            );
        });
    }

    /// What to change in the `appearance` object
    pub fn event(&self, kind: &str, id: &str, look: &[Prop]) -> Option<Prop> {
        if kind == "pointerdown"
            && let Some(i) = id.strip_prefix("theme-accent-")
        {
            let all = accents(self.of(look)?);
            let [id, ..] = all.get(i.parse::<usize>().ok()?)?;
            return Some(val("theme-accent", *id));
        }
        let i: usize = id.strip_prefix("style-")?.parse().ok()?;
        match (kind, i.checked_sub(1)) {
            ("pointerdown", None) => Some(Prop::remove("theme")),
            ("pointerdown", Some(i)) => {
                let id = get(&self.all.get(i)?.1, "theme")?;
                Some(val("theme", id))
            }
            _ => None,
        }
    }
}

/// The accent colors that a theme has: their IDs, colors and names
pub fn accents(theme: &[Prop]) -> Vec<[&str; 3]> {
    let lines = get(theme, "accents").unwrap_or_default().lines();
    let all = lines.filter_map(|line| {
        let mut parts = line.splitn(3, ' ');
        Some([parts.next()?, parts.next()?, parts.next()?])
    });
    all.collect()
}

/// Our look, as if it was a theme. The colors have to be here, as another theme may be on now.
fn ours(look: &[Prop]) -> Vec<Prop> {
    // The scheme can be that of a theme, so it isn't always the one that someone would get.
    let colors = match get(look, "color-scheme") {
        Some("light") => ["#bae6fd", "#fafafa", "#e4e4e7", "#a1a1aa", "#d4d4d8"],
        _ => ["#1e293b", "#18181b", "#3f3f46", "#71717a", "#3f3f46"],
    };
    let names = ["backdrop", "surface", "titlebar", "fg", "line-strong"];
    let mut props: Vec<Prop> = names
        .into_iter()
        .zip(colors)
        .map(|(n, c)| val(n, c))
        .collect();
    props.push(val("accent", "#3b82f6"));
    props.push(val("window-radius", "12"));
    props.push(val("control-radius", "6"));
    props
}

/// A small window with the colors and corners of a theme. All of them are props, not classes, as classes have
/// those of the theme that is on.
fn preview(i: usize, name: &str, theme: &[Prop], is_chosen: bool, page: &mut Page) {
    let color = |name: &str, other: &'static str| get(theme, name).unwrap_or(other).to_owned();
    let radius = |name: &str, share: f64| {
        let radius = get(theme, name).and_then(|r| r.parse::<f64>().ok());
        val("border-radius", (radius.unwrap_or(0.0) * share).to_string())
    };
    let ring = match is_chosen {
        true => "border-accent",
        false => "border-line",
    };
    let part = |name: &str| format!("style-{i}-{name}");
    let surface = color("surface", "#fafafa");
    let bar = color("titlebar", "#e4e4e7");
    let bar_end = get(theme, "titlebar-end").map_or(bar.clone(), str::to_owned);
    let button = color("control", "#e4e4e7");
    let line = color("line-strong", "#71717a");
    let class = "flex flex-col items-center gap-1 w-[110px]";
    page.press(&format!("style-{i}"), class, |page| {
        let class = format!(
            "w-[96px] h-[60px] shrink-0 rounded-lg rounded-always border-2 {ring} p-2 overflow-clip"
        );
        let props = [
            val("class", class),
            val("background-color", color("backdrop", "#a1a1aa")),
        ];
        page.put_with("view", &part("back"), &props, |page| {
            let props = [
                val(
                    "class",
                    "w-full h-full flex flex-col border rounded-always overflow-clip",
                ),
                val("background-color", surface),
                val("border-color", &*line),
                radius("window-radius", 0.4),
            ];
            page.put_with("view", &part("window"), &props, |page| {
                let to = match get(theme, "window-buttons") {
                    Some("right") => "justify-end",
                    Some("split") => "justify-between",
                    _ => "justify-start",
                };
                let class =
                    format!("w-full h-2.5 shrink-0 flex flex-row items-center gap-px px-0.5 {to}");
                let gradient = format!("linear-gradient(to right, {bar}, {bar_end})");
                let props = [val("class", class), val("background-gradient", gradient)];
                page.put_with("view", &part("bar"), &props, |page| {
                    for n in 0..3 {
                        let round = if has(theme, "window-buttons") {
                            0.0
                        } else {
                            1.0
                        };
                        let props = [
                            val("class", "w-1.5 h-1.5 shrink-0 rounded-always border"),
                            val("background-color", &*button),
                            val("border-color", &*line),
                            val("border-radius", (round * 3.0).to_string()),
                        ];
                        page.put("view", &part(&format!("sign{n}")), &props);
                    }
                });
                let props = [
                    val("class", "w-10 h-1 m-1 shrink-0"),
                    val("background-color", color("fg", "#71717a")),
                ];
                page.put("view", &part("text"), &props);
                let props = [
                    val("class", "w-6 h-2.5 mx-1 shrink-0 rounded-always"),
                    val("background-color", color("accent", "#3b82f6")),
                    radius("control-radius", 0.5),
                ];
                page.put("view", &part("button"), &props);
            });
        });
        page.text(&part("label"), name, "text-xs text-fg-muted text-center");
    });
}
