//! Wallpapers from the web, on the pages “Desktop” and “Online Wallpapers”. `byo-wallpapers` gets them, and says which sources and
//! topics there are.

use std::collections::{BTreeMap, BTreeSet};

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, flag, options, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has, number};
use byo_kit::{tr, tr_later};

use crate::gallery::{self, Gallery, Of};
use crate::parts::{button, card, label, later, link, plain_row, row, select, switch, with_own};
use crate::settings::Settings;

/// All that there is, each picture that is shown, and those that one can choose
pub const OBSERVED: [&str; 3] = ["wallpapers", "wallpaper", "wallpaper-choice"];

/// The page where one can look for them
pub const NAME: &str = "online-wallpapers";

/// How wide the pictures to choose from are
const TILE: &str = "flex-1 min-w-[224px] max-w-[300px] vertical-ui:min-w-[160px]";

/// The source that is chosen there at first
const FIRST: &str = "collection";

const OFF: &str = "off";

const CHANGES: [(&str, &str); 4] = [
    ("hour", tr_later!("Every hour")),
    ("day", tr_later!("Every day")),
    ("week", tr_later!("Every week")),
    ("manual", tr_later!("Manually")),
];

#[derive(Default)]
pub struct Wallpapers {
    /// The object of `byo-wallpapers`, if it runs, and what is in it
    place: Option<(String, Vec<Prop>)>,
    pictures: BTreeMap<String, Vec<Prop>>,
    choices: BTreeMap<String, Vec<Prop>>,
    /// The sources that someone has agreed to, as these see who asks
    agreed: BTreeSet<String>,
    /// The source that is chosen on the page, as long as nothing of it is shown
    source: Option<String>,
    /// The picture that was chosen last, and the number of the request for it. Without one, it has failed.
    chosen: Option<(String, Option<u64>)>,
    error: String,
    next: u64,
}

impl Wallpapers {
    /// It always sends all of an object.
    pub fn update(&mut self, command: Command) {
        match command {
            Command::Upsert { kind, id, props } if kind == OBSERVED[0] => {
                self.place = Some((id.to_string(), props));
            }
            Command::Destroy { kind, .. } if kind == OBSERVED[0] => self.place = None,
            Command::Upsert { kind, id, props } if kind == OBSERVED[2] => {
                self.choices.insert(id.to_string(), props);
            }
            Command::Destroy { kind, id } if kind == OBSERVED[2] => {
                self.choices.remove(&*id);
            }
            Command::Upsert { id, props, .. } => {
                self.pictures.insert(id.to_string(), props);
            }
            Command::Destroy { id, .. } => drop(self.pictures.remove(&*id)),
            _ => {}
        }
    }

    /// The path of the first one, if they are what someone wants
    pub fn shown(&self, settings: &Settings) -> Option<&str> {
        let first = self.pictures.values().next();
        let first = first.filter(|_| settings.get("wallpapers-source") != OFF);
        get(first?, "path").filter(|p| !p.is_empty())
    }

    /// Whether something has them
    pub fn is_there(&self) -> bool {
        self.place.is_some()
    }

    fn of(&self, name: &str) -> &str {
        let about = self.place.as_ref().map(|(_, about)| about);
        about.and_then(|about| get(about, name)).unwrap_or_default()
    }

    // -- The page to look for them ----------------------------------------------

    /// The source that one looks at, or would
    fn looks_at<'a>(&'a self, settings: &'a Settings) -> &'a str {
        let now = [self.of("browse-source"), settings.get("wallpapers-source")];
        let now = now.into_iter().find(|s| !s.is_empty() && *s != OFF);
        self.source.as_deref().or(now).unwrap_or(FIRST)
    }

    pub fn draw_page(&self, settings: &Settings, gallery: &Gallery, page: &mut Page) {
        if !self.is_there() {
            let text =
                tr!("Online wallpapers aren’t available because byo-wallpapers isn’t running");
            return page.text("no-web", text, "text-sm text-fg-muted");
        }
        let source = self.looks_at(settings);
        let is_shown = self.source.is_none() && self.of("browse-source") == source;
        card("web", "", page, |page| {
            let note = tr!("Online sources can see your IP address");
            row("web-source-r", tr!("Source"), note, page, |page| {
                select("web-source", self.of("sources"), source, page);
            });
            if is_shown {
                // Translators: What the wallpapers show, such as landscapes
                row("web-topic-r", tr!("Topic"), "", page, |page| {
                    let topic = self.of("browse-topic");
                    select("web-topic", self.of("browse-topics"), topic, page);
                });
                return;
            }
            let all = self.of("sources").lines().filter_map(|l| l.split_once('='));
            let label = all
                .filter(|(name, _)| *name == source)
                .map(|(_, label)| label)
                .next();
            let label = label.unwrap_or_default();
            let note = tr!("Nothing is downloaded before you press this button");
            row(
                "web-show-r",
                &tr!("Images from {source}", source = label),
                note,
                page,
                |page| {
                    button("web-show", tr!("Show Images"), "primary", page);
                },
            );
        });
        if !is_shown {
            return;
        }
        let of = |(id, props): (&String, &Vec<Prop>)| {
            let n = number(props, "n").unwrap_or(0.0) as usize;
            (n, id.clone(), props.clone())
        };
        let mut all: Vec<_> = self.choices.iter().map(of).collect();
        all.sort_by_key(|(n, ..)| *n);
        let state = self.of("browse-state");
        card("web-all", "", page, |page| {
            if !all.is_empty() {
                gallery::grid("web-all-g", TILE, page, |page| {
                    for (n, id, props) in &all {
                        self.draw_choice(*n, id, props, gallery, page);
                    }
                });
            }
            let note = match state {
                "loading" => tr!("Downloading…"),
                "trouble" => self.of("browse-trouble"),
                _ if all.is_empty() => tr!("No images fit this display"),
                _ => tr!("Choose an image to use it as your wallpaper"),
            };
            let about = self.place.as_ref().map(|(_, about)| about);
            let has_more = about.is_some_and(|a| has(a, "browse-more"));
            let label = if self.error.is_empty() {
                note
            } else {
                &self.error
            };
            row("web-more-r", label, "", page, |page| {
                if has_more && state != "loading" {
                    let label = if state == "trouble" {
                        tr!("Try Again")
                    } else {
                        tr!("Load More")
                    };
                    button("web-more", label, "default", page);
                }
            });
        });
    }

    fn draw_choice(&self, n: usize, id: &str, props: &[Prop], gallery: &Gallery, page: &mut Page) {
        let of = |name| get(props, name).unwrap_or_default();
        let picture = local(id);
        let is_shown = |p: &Vec<Prop>| get(p, "picture") == Some(picture);
        let chosen = self.chosen.as_ref().filter(|(p, _)| p == picture);
        let is_loading = chosen.is_some_and(|(_, seq)| seq.is_some());
        let is_chosen = is_loading || self.pictures.values().any(is_shown);
        let tile = format!("web-pick-{n}");
        page.view(
            &format!("{tile}-all"),
            &format!("{TILE} flex flex-col gap-1 mb-3"),
            |page| {
                let look = [
                    val("class", "w-full flex flex-col"),
                    val("events", "pointerdown"),
                    val("cursor", "pointer"),
                    val("aria-label", of("title")),
                ];
                page.put_with("view", &tile, &look, |page| {
                    let file = Of::File(of("path").into());
                    let size = "w-[224px] h-[140px]";
                    gallery.picture(&format!("{tile}-screen"), &file, size, is_chosen, page);
                });
                let class = "w-full flex flex-row items-center gap-1";
                page.view(&format!("{tile}-about"), class, |page| {
                    page.view(
                        &format!("{tile}-what"),
                        "flex-1 min-w-0 flex flex-col",
                        |page| {
                            let title = if is_loading {
                                tr!("Downloading…")
                            } else {
                                of("title")
                            };
                            page.text(
                                &format!("{tile}-title"),
                                title,
                                "text-xs text-fg truncate max-w-full",
                            );
                            let by = [of("by"), of("date"), of("license")];
                            let by: Vec<_> = by.into_iter().filter(|b| !b.is_empty()).collect();
                            let class = "text-xs text-fg-muted truncate max-w-full";
                            page.text(&format!("{tile}-by"), &by.join(" · "), class);
                        },
                    );
                    let props = [
                        val("class", "p-1 shrink-0"),
                        val("events", "pointerdown"),
                        val("cursor", "pointer"),
                        val("aria-label", tr!("Web Page")),
                    ];
                    page.put_with("view", &format!("web-page-{n}"), &props, |page| {
                        let names = "sf:info.circle fd:help-about";
                        page.any_icon(&format!("web-page-{n}-icon"), names, 14.0, "text-fg-muted");
                    });
                });
            },
        );
    }

    fn ask(&mut self, kind: &str, props: &[Prop], out: &SharedOut) -> Option<u64> {
        let (place, _) = self.place.as_ref()?;
        self.next += 1;
        out.batch(|em| em.request(kind, self.next, place, props));
        Some(self.next)
    }

    fn look(&mut self, source: &str, topic: &str, out: &SharedOut) {
        self.source = None;
        self.error.clear();
        self.agreed.insert(source.to_owned());
        let props = [val("source", source), val("topic", topic)];
        self.ask("browse", &props, out);
    }

    /// The answer to `?choose`. Returns whether it was for us.
    pub fn answer(&mut self, kind: &str, seq: u64, props: &[Prop]) -> bool {
        let error = get(props, "error");
        match kind {
            "choose" => {
                if let Some((_, asked)) = &mut self.chosen
                    && *asked == Some(seq)
                {
                    *asked = None;
                    self.error = error.unwrap_or_default().to_owned();
                }
            }
            "browse" => self.error = error.unwrap_or_default().to_owned(),
            _ => return false,
        }
        true
    }

    /// The page is left, or the window closed.
    pub fn leave(&mut self, out: &SharedOut) {
        if !self.of("browse-source").is_empty() {
            self.ask("browse", &[], out);
        }
        (self.source, self.chosen) = (None, None);
        self.error.clear();
    }

    fn page_event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &Settings,
        out: &SharedOut,
    ) -> bool {
        let value = get(props, "value").unwrap_or_default();
        match (kind, id) {
            ("change", "web-source") => {
                let is_on = settings.get("wallpapers-source") == value;
                match is_on || self.agreed.contains(value) {
                    true => self.look(value, "", out),
                    false => self.source = Some(value.to_owned()),
                }
            }
            ("change", "web-topic") => {
                let source = self.of("browse-source").to_owned();
                self.look(&source, value, out);
            }
            ("press", "web-show") => {
                let source = self.looks_at(settings).to_owned();
                self.look(&source, "", out);
            }
            ("press", "web-more") => {
                self.error.clear();
                self.ask("browse", &[flag("more")], out);
            }
            ("pointerdown", id) => {
                let n = id
                    .strip_prefix("web-pick-")
                    .and_then(|n| n.parse::<f64>().ok());
                let mut all = self.choices.iter();
                let found = all.find(|(_, p)| n.is_some() && number(p, "n") == n);
                let Some(picture) = found.map(|(id, _)| local(id).to_owned()) else {
                    return false;
                };
                self.error.clear();
                let asked = self.ask("choose", &[val("picture", &*picture)], out);
                self.chosen = Some((picture, asked));
            }
            _ => return false,
        }
        true
    }

    /// The row that leads to the page
    pub fn draw_link(&self, page: &mut Page) {
        if self.is_there() {
            let icons = "sf:photo.on.rectangle fd:folder-pictures";
            link(NAME, icons, tr!("Online Wallpapers"), "", page);
        }
    }

    /// The rows about it. Returns whether there are pictures from the web, so that others don't matter.
    pub fn draw(&self, settings: &Settings, page: &mut Page) -> bool {
        let source = settings.get("wallpapers-source");
        let Some((_, about)) = &self.place else {
            return false;
        };
        let of = |name| get(about, name).unwrap_or_default();
        let is_on = source != OFF && !of("host").is_empty();
        let note = match is_on {
            true => tr!(
                "Images come from {server}, which can see your IP address",
                server = of("host")
            ),
            false => tr!("Online sources can see your IP address").to_owned(),
        };
        row("wall-source-r", tr!("Source"), &note, page, |page| {
            let own = options(&[(OFF, tr!("Your Choice"))]);
            let options = format!("{own}\n{}", of("sources"));
            let options = with_own(&options, source, || source.to_owned());
            select("opt-wallpapers-source", &options, source, page);
        });
        if !is_on {
            return false;
        }
        row("wall-topic-r", tr!("Topic"), "", page, |page| {
            select("opt-wallpapers-topic", of("topics"), of("topic"), page);
        });
        row("wall-change-r", tr!("Change image"), "", page, |page| {
            let change = settings.get("wallpapers-change");
            let options = with_own(&later(&CHANGES), change, || change.to_owned());
            select("opt-wallpapers-change", &options, change, page);
        });
        let switches = [
            ("dark", tr!("Dark images in Dark Mode")),
            ("per-screen", tr!("Different image on each display")),
        ];
        for (key, label) in switches {
            let name = format!("wallpapers-{key}");
            row(&format!("wall-{key}-r"), label, "", page, |page| {
                switch(&format!("opt-{name}"), settings.is(&name), page);
            });
        }
        for (i, picture) in self.pictures.values().enumerate() {
            draw_picture(i, picture, page);
        }
        let note = match of("state") {
            "loading" => tr!("Downloading…"),
            _ => of("trouble"),
        };
        row("wall-next-r", tr!("Next image"), note, page, |page| {
            button("wall-next", tr!("Next Picture"), "default", page);
        });
        true
    }

    /// The address that should be opened, if it was about one. `None` if it isn't about this at all
    pub fn event(
        &mut self,
        kind: &str,
        id: &str,
        props: &[Prop],
        settings: &Settings,
        out: &SharedOut,
    ) -> Option<Option<String>> {
        if self.page_event(kind, id, props, settings, out) {
            return Some(None);
        }
        if let Some(n) = id.strip_prefix("web-page-") {
            let n = n.parse::<f64>().ok();
            let mut all = self.choices.values();
            let found = all.find(|p| number(p, "n") == n)?;
            let url = get(found, "url").filter(|u| u.starts_with("https://"));
            return Some(url.map(str::to_owned));
        }
        if kind != "press" {
            return None;
        }
        if id == "wall-next" {
            self.ask("next", &[], out);
            return Some(None);
        }
        let (name, i) = match id.strip_prefix("wall-page-") {
            Some(i) => ("url", i),
            None => ("license-url", id.strip_prefix("wall-license-")?),
        };
        let picture = self.pictures.values().nth(i.parse().ok()?)?;
        let url = get(picture, name).filter(|u| u.starts_with("https://"));
        Some(url.map(str::to_owned))
    }
}

fn local(id: &str) -> &str {
    id.rsplit(':').next().unwrap_or(id)
}

/// Who made it, as that has to be said wherever it is about the picture
fn draw_picture(i: usize, picture: &[Prop], page: &mut Page) {
    let of = |name| get(picture, name).unwrap_or_default();
    let id = format!("wall-now-{i}");
    let facts = [of("by"), of("date"), of("license")];
    let facts: Vec<_> = facts.into_iter().filter(|f| !f.is_empty()).collect();
    plain_row(&format!("{id}-row"), page, |page| {
        page.view(&id, "w-full flex flex-row items-center gap-3", |page| {
            let props = [
                val("path", of("path")),
                val("size", "56"),
                val("class", "shrink-0"),
            ];
            page.put("thumbnail", &format!("{id}-picture"), &props);
            label(&id, of("title"), &facts.join(", "), page);
            if !of("url").is_empty() {
                button(&format!("wall-page-{i}"), tr!("Web Page"), "default", page);
            }
            if !of("license-url").is_empty() {
                button(
                    &format!("wall-license-{i}"),
                    tr!("License"),
                    "default",
                    page,
                );
            }
        });
    });
}
