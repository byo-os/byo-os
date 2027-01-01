//! Wallpapers from the web, on the page “Desktop”. `byo-wallpapers` gets them, and says which sources and topics there are.

use std::collections::BTreeMap;

use byo::{Command, Prop};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, tr_later};

use crate::parts::{button, label, later, plain_row, row, select, switch, with_own};
use crate::settings::Settings;

/// All that there is, and each picture that is shown
pub const OBSERVED: [&str; 2] = ["wallpapers", "wallpaper"];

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
            let own = options(&[(OFF, tr!("Your Own Image"))]);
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
    pub fn event(&mut self, kind: &str, id: &str, out: &SharedOut) -> Option<Option<String>> {
        if kind != "press" {
            return None;
        }
        if id == "wall-next" {
            if let Some((place, _)) = &self.place {
                self.next += 1;
                out.batch(|em| em.request("next", self.next, place, &[] as &[Prop]));
            }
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
