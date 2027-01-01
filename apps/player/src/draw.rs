//! What the window looks like.

use std::path::Path;

use byo::Prop;
use byo_kit::activity;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part};
use byo_kit::share;
use byo_kit::{tr, tr_later, tr_now, trc_later};

use super::{APP, Player, SIZE, name_of};

/// How wide the list of files is
pub const LIST: f64 = 240.0;

/// The menu bar, as in Files: a name, a label and keys for each item. A dash is a line.
type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
pub const MENUS: [(&str, &[Item]); 3] = [
    (
        trc_later!("menu", "File"),
        &[
            ("open", tr_later!("Open…"), "Ctrl+O"),
            LINE,
            ("share", share::LABEL, ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Playback"),
        &[
            ("play-pause", tr_later!("Play or Pause"), "Space"),
            ("next", tr_later!("Next"), "Ctrl+Right"),
            ("previous", tr_later!("Previous"), "Ctrl+Left"),
            LINE,
            ("forward", tr_later!("Skip Forward 10 Seconds"), ""),
            ("back", tr_later!("Skip Back 10 Seconds"), ""),
            LINE,
            ("faster", tr_later!("Faster"), "Ctrl+Shift+Right"),
            ("slower", tr_later!("Slower"), "Ctrl+Shift+Left"),
            ("normal", tr_later!("Normal Speed"), ""),
            LINE,
            ("repeat", tr_later!("Repeat"), "Ctrl+R"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("full", tr_later!("Full Screen"), "Ctrl+Shift+F"),
            ("size", tr_later!("Actual Size"), "Ctrl+0"),
            ("list", tr_later!("Playlist"), "Ctrl+L"),
        ],
    ),
];

pub fn window(page: &mut Page) {
    let window = [
        val("title", ""),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", SIZE.0.to_string()),
        val("height", SIZE.1.to_string()),
        val("decorations", "overlay"),
        val("bar-height", "toolbar-sm"),
        val("min-width", "420"),
        val("min-height", "240"),
    ];
    page.put_with("app-window", "w", &window, |page| {
        let class = "w-full h-full flex-row bg-black rounded-concentric overflow-clip";
        let props = [
            val("class", class),
            val("events", "keydown"),
            flag("focusable"),
        ];
        page.put_with("view", "body", &props, |page| {
            page.put(
                "media-view",
                "media",
                &MEDIA.map(|(name, value)| val(name, value)),
            );
            let side = [val("class", "hidden"), val("events", "pointerdown")];
            page.put("view", "side", &side);
            // Only on a phone. It is the last one, as it is in front of the video.
            page.view("top", "hidden", |_| ());
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// What the video and its controls always have
const MEDIA: [(&str, &str); 7] = [
    ("window", "w"),
    ("controls", "true"),
    ("show-title", "true"),
    ("autoplay", "true"),
    // It goes on where it was the last time.
    ("resume", "true"),
    ("events", "state,position,tracks"),
    ("class", STAGE),
];

const STAGE: &str = "flex-1 min-w-0 h-full";

/// On a phone, the menus are in a toolbar, and the window is there before a file is.
fn phone(player: &mut Player, page: &mut Page) {
    let is_empty = player.files.is_empty();
    let look = (player.is_phone && !player.is_full, is_empty);
    let old = std::mem::replace(&mut player.top, look);
    if old == look {
        return;
    }
    let (has_bar, is_empty) = look;
    if old.0 {
        page.remove("toolbar", "phone-bar");
    }
    if old.1 {
        page.remove("view", "none");
    }
    let class = match has_bar || is_empty {
        true => "absolute inset-0 flex-col pointer-events-none",
        false => "hidden",
    };
    page.patch("view", "top", &[val("class", class)]);
    page.patch_with("view", "top", |page| {
        if is_empty {
            let class = "absolute inset-0 flex-col items-center justify-center gap-4 p-6 bg-surface \
                         pointer-events-auto";
            page.view("none", class, |page| {
                let icon = [val("name", "fd:applications-multimedia sf:play.circle"), val("size", "72")];
                page.put("icon", "none-icon", &icon);
                let class = "text-sm text-fg-muted text-center";
                page.text("none-text", tr!("Open videos or music to play them"), class);
                let open = [val("label", tr!("Open…")), val("variant", "primary")];
                page.put("button", "none-open", &open);
            });
        }
        if has_bar {
            let class = "w-full h-safe-top-or-toolbar-sm px-safe-top-or-toolbar shrink-0 \
                         pointer-events-auto";
            let bar = [val("class", class), val("window", "w"), flag("solid")];
            page.put_with("toolbar", "phone-bar", &bar, |page| {
                page.put("toolbar-space", "phone-space", &[flag("flexible")]);
            });
        }
    });
}

pub fn all(player: &mut Player, page: &mut Page) {
    let p = &player.playing;
    page.patch("app-window", "w", &[val("title", &*p.title)]);
    media(player, page);
    phone(player, page);
    side(player, page);
    let menus = menus(player);
    player.menus.update_in("menu", "bar", menus, page);
    let doing = match player.files.get(player.at) {
        Some(file) if file.contains("://") => {
            vec![val("url", file.as_str()), val("title", name_of(file))]
        }
        Some(file) => activity::document(Path::new(file)),
        None => Vec::new(),
    };
    player.doing.show("w", doing, page);
}

/// Give the media daemon the props that are different now.
fn media(player: &mut Player, page: &mut Page) {
    let round = match player.has_side() {
        true => "rounded-s-concentric",
        false => "rounded-concentric",
    };
    let buttons = match player.files.len() {
        0 | 1 => "previous next share full",
        _ => "previous next list share full",
    };
    let path = player.files.get(player.at).map_or("", String::as_str);
    let props = vec![
        val("class", format!("{STAGE} {round}")),
        val("buttons", buttons),
        val("path", path),
    ];
    let is_new = |prop: &&Prop| !player.media.contains(prop);
    let new: Vec<Prop> = props.iter().filter(is_new).cloned().collect();
    if !new.is_empty() {
        page.patch("media-view", "media", &new);
        player.media = props;
    }
}

/// The list of files, if there are several
fn side(player: &mut Player, page: &mut Page) {
    let is_shown = player.has_side();
    let class = match is_shown {
        // It is in front of the video then.
        true if player.is_phone => {
            "absolute left-0 top-safe-offset-11 w-full h-1/2 flex-col bg-surface border-t border-b border-line-faint"
                .to_owned()
        }
        true => format!(
            "w-[{LIST}px] h-full shrink-0 flex-col bg-surface border-s border-line-faint rounded-e-concentric pt-11"
        ),
        false => "hidden".to_owned(),
    };
    page.patch("view", "side", &[val("class", class)]);
    let props = [
        val("count", player.files.len().to_string()),
        val("selected", player.at.to_string()),
        val("item-height", "32"),
        val("class", "w-full flex-1 min-h-0"),
    ];
    if !std::mem::replace(&mut player.list, true) {
        page.patch_with("view", "side", |page| page.put("list-view", "list", &props));
    } else {
        page.patch("list-view", "list", &props[..2]);
    }
    let range = player.range.0..player.range.1.min(player.files.len());
    let items = range.map(|i| {
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex flex-row items-center px-3 gap-2";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let look = if i == player.at { "font-semibold" } else { "" };
                let class = format!("text-sm text-fg truncate flex-1 {look}");
                page.text(&format!("{id}-t"), &name_of(&player.files[i]), &class);
            });
        })
    });
    let items = items.collect();
    player.items.update_in("list-view", "list", items, page);
}

fn menus(player: &Player) -> Vec<Part> {
    let p = &player.playing;
    let mut all = Vec::new();
    for (title, items) in MENUS {
        all.push(Part::new(
            "menu-item",
            format!("title-{title}"),
            |id, page| {
                page.put_with(
                    "menu-item",
                    id,
                    &byo_kit::bar::title(byo_kit::here!(), title),
                    |page| {
                        for (i, (name, label, keys)) in items.iter().enumerate() {
                            if *name == "-" {
                                let line = [val("type", "separator")];
                                page.put("menu-item", &format!("line-{title}-{i}"), &line);
                                continue;
                            }
                            let mut props = vec![val("label", tr_now!(label))];
                            props.extend((!keys.is_empty()).then(|| val("shortcut", *keys)));
                            let checked = match *name {
                                "repeat" => Some(p.repeats),
                                "full" => Some(player.is_full),
                                "list" => Some(player.has_list),
                                _ => None,
                            };
                            props.extend(checked.map(|_| val("type", "checkbox")));
                            props.extend(checked.filter(|c| *c).map(|_| flag("checked")));
                            let is_empty = player.files.is_empty();
                            props.extend((*name == "share" && is_empty).then(|| flag("disabled")));
                            page.put("menu-item", &format!("menu-{name}"), &props);
                        }
                    },
                );
            },
        ));
    }
    for (title, kind) in [
        (trc_later!("menu", "Audio"), "audio"),
        (trc_later!("menu", "Subtitles"), "sub"),
    ] {
        let tracks = p.tracks.iter().filter(|t| t.kind == kind);
        let tracks: Vec<_> = tracks.collect();
        let part = Part::new("menu-item", format!("title-{title}"), |id, page| {
            page.put_with(
                "menu-item",
                id,
                &byo_kit::bar::title(byo_kit::here!(), title),
                |page| {
                    if kind == "audio" {
                        for (name, label, keys) in [
                            ("louder", tr!("Volume Up"), "Up"),
                            ("quieter", tr!("Volume Down"), "Down"),
                            ("mute", tr!("Mute"), "M"),
                        ] {
                            let mut props = vec![val("label", label), val("shortcut", keys)];
                            props.extend((name == "mute").then(|| val("type", "checkbox")));
                            props.extend((name == "mute" && p.is_mute).then(|| flag("checked")));
                            page.put("menu-item", &format!("menu-{name}"), &props);
                        }
                        if !tracks.is_empty() {
                            page.put("menu-item", "line-tracks", &[val("type", "separator")]);
                        }
                    } else {
                        let mut props = vec![val("label", tr!("None")), val("type", "radio")];
                        let is_none = !tracks.iter().any(|t| t.is_chosen);
                        props.extend(is_none.then(|| flag("checked")));
                        page.put("menu-item", "menu-no-subtitles", &props);
                    }
                    for track in &tracks {
                        let mut props = vec![val("label", &*track.label), val("type", "radio")];
                        props.extend(track.is_chosen.then(|| flag("checked")));
                        page.put("menu-item", &format!("menu-{kind}-{}", track.id), &props);
                    }
                },
            );
        });
        all.insert(all.len() - 1, part);
    }
    all
}
