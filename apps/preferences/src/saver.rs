//! “Screen Saver”, and when the display and the computer sleep. `byo-screensaver` does all of it, and also draws the live picture.

use byo::Prop;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_scenes::savers::{self, About, Group};

use crate::gallery::{self, Gallery, Of};
use crate::parts::{button, card, link, plain_row, row, select, with_own};
use crate::settings::Settings;

pub const NAME: &str = "screensaver";

const RANDOM: &str = "random";
/// The object of `byo-screensaver` that takes messages
const SERVICE: &str = "screensaver:all";

fn minutes(value: &str) -> String {
    let options = "1=After 1 minute\n2=After 2 minutes\n5=After 5 minutes\n10=After 10 minutes\n\
                   15=After 15 minutes\n20=After 20 minutes\n30=After 30 minutes\n60=After 1 hour\n\
                   120=After 2 hours\n0=Never";
    with_own(options, value, || format!("After {value} minutes"))
}

fn time_row(id: &str, label: &str, note: &str, key: &str, settings: &Settings, page: &mut Page) {
    row(id, label, note, page, |page| {
        let value = settings.get(key);
        select(&format!("opt-{key}"), &minutes(value), value, page);
    });
}

/// What is on the page “Power”. Only with a battery, there are two times.
pub fn draw_sleep(settings: &Settings, has_battery: bool, page: &mut Page) {
    let note = "When the computer isn’t in use. Videos and presentations keep it awake.";
    byo_kit::form::card_with_note("sleep", "Display and Sleep", note, page, |page| {
        let time = |id: &str, label: &str, key: &str, page: &mut Page| {
            time_row(id, label, "", key, settings, page);
        };
        let key = "screensaver-display-off";
        time("display-off-r", "Turn the display off", key, page);
        if has_battery {
            let key = "screensaver-sleep-battery";
            time("sleep-battery-r", "Sleep on battery power", key, page);
        }
        let label = match has_battery {
            true => "Sleep when plugged in",
            false => "Sleep",
        };
        time("sleep-power-r", label, "screensaver-sleep-power", page);
    });
}

pub fn draw(settings: &Settings, gallery: &Gallery, theme: Option<(&str, &str)>, page: &mut Page) {
    let id = settings.get("screensaver-saver");
    let chosen = savers::find(id);
    card("saver", "", page, |page| {
        plain_row("saver-now", page, |page| {
            let class = "w-full flex flex-row flex-wrap items-center gap-4 py-1";
            page.view("saver-box", class, |page| {
                let props = [
                    val("saver", id),
                    val("text", settings.get("screensaver-text")),
                    val(
                        "class",
                        "w-[272px] h-[170px] shrink-0 rounded-lg border border-line",
                    ),
                ];
                page.put("screensaver-view", "saver-live", &props);
                let class = "flex-1 min-w-[140px] flex flex-col items-start gap-2";
                page.view("saver-side", class, |page| {
                    let label = chosen.map_or("Random", |a| a.label);
                    let note = chosen.map_or("Another one each time.", |a| a.note);
                    page.text(
                        "saver-name",
                        label,
                        "text-base font-semibold skin-form-label",
                    );
                    page.text("saver-note", note, "text-sm skin-form-note");
                    button("saver-start", "Start Now", "default", page);
                });
            });
        });
        if id == "message" {
            row("saver-text-r", "Message", "", page, |page| {
                let props = [
                    val("value", settings.get("screensaver-text")),
                    val("placeholder", "BYO/OS"),
                    val("class", "w-[180px] @md:w-[260px]"),
                    val("events", "change"),
                ];
                page.put("text-field", "opt-screensaver-text", &props);
            });
        }
        if id == "pictures" {
            let folder = settings.get("screensaver-folder");
            let note = match folder {
                "" => "Pictures",
                folder => folder
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or(folder),
            };
            row("saver-folder-r", "Folder", note, page, |page| {
                button("saver-folder", "Choose Folder…", "default", page);
            });
        }
        let note = "When the computer isn’t in use";
        time_row(
            "saver-after-r",
            "Start",
            note,
            "screensaver-after",
            settings,
            page,
        );
        let icons = "sf:battery.100 fd:battery";
        link("power", icons, "Display and Sleep", "", page);
    });
    let look = (settings, gallery);
    if let Some((id, name)) = theme {
        let all: Vec<_> = savers::all().filter(|a| a.themes.contains(&id)).collect();
        draw_group(("theme", &format!("Matches {name}")), &all, look, page);
    }
    for group in Group::ALL {
        let all: Vec<_> = savers::all().filter(|a| a.group == group).collect();
        let name = format!("{group:?}").to_lowercase();
        draw_group((&name, group.label()), &all, look, page);
    }
}

fn draw_group(
    (name, label): (&str, &str),
    all: &[&'static About],
    (settings, gallery): (&Settings, &Gallery),
    page: &mut Page,
) {
    if all.is_empty() {
        return;
    }
    let chosen = settings.get("screensaver-saver");
    card(&format!("savers-{name}"), label, page, |page| {
        gallery::grid(&format!("savers-{name}-g"), gallery::TILE, page, |page| {
            if name == "basic" {
                // A picture of any would say that it is that one.
                let id = "saver-pick-basic-random";
                let class = format!("flex flex-col items-center gap-1 mb-3 {}", gallery::TILE);
                page.press(id, &class, |page| {
                    let class = format!(
                        "w-full h-[90px] shrink-0 {} bg-control/40 flex items-center \
                         justify-center overflow-clip pointer-events-none",
                        crate::parts::ring(chosen == RANDOM)
                    );
                    page.view(&format!("{id}-screen"), &class, |page| {
                        let icon = [
                            val("name", "sf:shuffle fd:media-playlist-shuffle"),
                            val("size", "28"),
                        ];
                        page.put("icon", &format!("{id}-icon"), &icon);
                    });
                    gallery::name(id, "Random", chosen == RANDOM, page);
                });
            }
            for about in all {
                let id = format!("saver-pick-{name}-{}", about.id);
                let of = Of::Saver(about.id);
                gallery.tile(&id, &of, about.label, chosen == about.id, page);
            }
        });
    });
}

/// Returns whether it was about this.
pub fn event(
    kind: &str,
    id: &str,
    props: &[Prop],
    settings: &mut Settings,
    out: &SharedOut,
) -> bool {
    match (kind, id) {
        ("press", "saver-start") => {
            out.batch(|em| em.message("start", SERVICE, &[] as &[Prop]));
        }
        ("press", "saver-folder") => {
            let props = [
                val("mode", "folder"),
                val("title", "Choose Folder"),
                val("parent", "settings"),
            ];
            out.batch(|em| em.upsert("file-dialog", "file-saver", &props));
        }
        ("select" | "close", "file-saver") => {
            out.batch(|em| em.destroy("file-dialog", id));
            let path = get(props, "paths").and_then(|p| p.lines().next());
            if let Some(path) = path.filter(|_| kind == "select") {
                settings.set("screensaver-folder", path, out);
            }
        }
        ("pointerdown", id) => {
            let rest = id
                .strip_prefix("saver-pick-")
                .and_then(|r| r.split_once('-'));
            let Some((_, saver)) = rest else { return false };
            if saver != RANDOM && savers::find(saver).is_none() {
                return false;
            }
            settings.set("screensaver-saver", saver, out);
        }
        _ => return false,
    }
    true
}
