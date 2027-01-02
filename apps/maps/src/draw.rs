//! What is around the map.

use byo::Prop;
use byo_kit::form::remove;
use byo_kit::out::{flag, val};
use byo_kit::page::{Page, Part, cut, flag_if};
use byo_kit::{share, split};
use byo_kit::{tr, tr_later, tr_now, trc, trc_later};

use super::{APP, Maps, STOPS, Shelf, panel};
use crate::canvas::Canvas;
use crate::geo;
use crate::labels::Labels;
use crate::stage;
use crate::web::{Mode, Route, Spot};

/// Narrower windows have what is at the side at the bottom.
pub const NARROW: f64 = 640.0;
/// How wide the panel at the side is until someone changes it
const SIDE: f64 = 280.0;

type Item = (&'static str, &'static str, &'static str);
const LINE: Item = ("-", "", "");
/// The menu bar: a name, a label and keys for each item. A dash is a line.
pub const MENUS: [(&str, &[Item]); 4] = [
    (
        trc_later!("menu", "File"),
        &[
            ("favorite", tr_later!("Add to Favorites"), "Ctrl+D"),
            ("forget-recent", tr_later!("Clear Recent Places"), ""),
            LINE,
            ("share", tr_later!("Share…"), ""),
            LINE,
            ("settings", tr_later!("Settings…"), "Ctrl+,"),
            LINE,
            ("close", tr_later!("Close"), "Ctrl+W"),
        ],
    ),
    (
        trc_later!("menu", "Edit"),
        &[
            ("copy-link", tr_later!("Copy Link"), "Ctrl+Shift+C"),
            ("copy", tr_later!("Copy Coordinates"), "Ctrl+C"),
            LINE,
            ("find", tr_later!("Find…"), "Ctrl+F"),
        ],
    ),
    (
        trc_later!("menu", "View"),
        &[
            ("side", tr_later!("Hide Sidebar"), "Ctrl+B"),
            LINE,
            ("in", tr_later!("Zoom In"), "Ctrl++"),
            ("out", tr_later!("Zoom Out"), "Ctrl+-"),
            ("world", tr_later!("Show Entire World"), "Ctrl+0"),
            LINE,
            ("tilt-more", tr_later!("Tilt More"), ""),
            ("tilt-less", tr_later!("Tilt Less"), ""),
            ("turn-left", tr_later!("Rotate Left"), ""),
            ("turn-right", tr_later!("Rotate Right"), ""),
            ("north", tr_later!("Reset Rotation and Tilt"), ""),
            LINE,
            ("style", tr_later!("Map Style"), ""),
            ("points", tr_later!("Points of Interest"), ""),
            ("dark", tr_later!("Dark Map"), ""),
            ("buildings", tr_later!("Buildings"), ""),
            ("buildings-3d", "3D Buildings", ""),
            // Translators: Names of places on the map
            ("labels", tr_later!("Labels"), ""),
            LINE,
            ("toolbar", tr_later!("Customize Toolbar…"), ""),
        ],
    ),
    (
        trc_later!("menu", "Go"),
        &[
            ("directions", tr_later!("Get Directions"), "Ctrl+R"),
            ("swap", tr_later!("Reverse Route"), ""),
            ("add-stop", tr_later!("Add Stop"), ""),
            LINE,
            ("follow", tr_later!("Start Navigation"), "Ctrl+Shift+R"),
            ("next", tr_later!("Next Step"), "Ctrl+]"),
            ("previous", tr_later!("Previous Step"), "Ctrl+["),
            LINE,
            ("here", tr_later!("Current Location"), "Ctrl+L"),
        ],
    ),
];

/// What there is to choose from in an item of the menu
fn choices(name: &str) -> &'static [(&'static str, &'static str)] {
    match name {
        "style" => &[
            // Translators: The ordinary look of the map, next to “Quiet”
            ("standard", tr_later!("map", "Standard")),
            ("quiet", trc_later!("map", "Quiet")),
            // Translators: A style of the map
            ("classic", tr_later!("Classic")),
        ],
        "points" => &[
            ("none", tr_later!("None")),
            ("few", tr_later!("Few")),
            ("all", tr_later!("All")),
        ],
        "dark" => &[
            ("auto", tr_later!("Auto")),
            ("always", tr_later!("Always")),
            ("never", tr_later!("Never")),
        ],
        _ => &[],
    }
}

/// How large the compass and the button below it are, and how far from each other and the edges
pub const COMPASS: f64 = 32.0;
const SPACE: f64 = 8.0;

const ABSOLUTE: &str = "absolute flex-row items-center justify-center rounded-full";

pub fn window(page: &mut Page) {
    let window = [
        val("title", tr!("Maps")),
        val("app-id", APP),
        val("zoom", "fill"),
        val("width", "1000"),
        val("height", "680"),
        val("decorations", "overlay"),
        val("bar-height", "toolbar"),
        val("min-width", "360"),
        val("min-height", "360"),
    ];
    let body = [
        val(
            "class",
            "relative w-full h-full bg-surface rounded-concentric overflow-clip",
        ),
        // Tiles would stick out at the round corners of the window.
        val("clip-corners", "true"),
        val("events", "keydown,resize"),
        flag("focusable"),
    ];
    let map = [
        val(
            "class",
            "absolute left-0 top-0 w-full h-full overflow-clip bg-control/30",
        ),
        val(
            "events",
            "resize,pinch,scroll,dblclick,pointerdown,pointermove,pointerup,pointercancel,keydown",
        ),
        flag("focusable"),
    ];
    let split = [
        val("name", APP),
        val("sidebar-width", SIDE.to_string()),
        // Where someone looks is nothing for addresses, which are kept.
        flag("private"),
        val("panes", "both"),
        flag("collapsible"),
        // In a narrow window, the panel is in front of the map, and not a page before it.
        val("can-go-back", "false"),
        val("class", "w-full h-full"),
    ];
    let inside = |page: &mut Page| {
        page.slot("sidebar", |page| {
            let place = [val("class", BESIDE), val("events", "resize")];
            page.put_with("view", "side-place", &place, |page| {
                page.view("side", "hidden", |page| {
                    let class = "w-full flex-col shrink-0 px-3 gap-2 pb-2 flow-auto vertical-ui:w-auto \
                                 vertical-ui:h-full vertical-ui:max-w-full";
                    page.view("top", class, |_| ());
                    let list = [
                        val("count", "0"),
                        val("item-height", "48"),
                        val("class", "w-full flex-1 min-h-0"),
                    ];
                    page.put("list-view", "list", &list);
                });
            });
        });
        page.put_with("view", "map", &map, |page| {
            page.view(stage::VIEW, "absolute left-0 top-0 w-0 h-0", |_| ());
            Canvas::window(page);
            Labels::window(page);
            page.view("pins", "absolute left-0 top-0 w-0 h-0", |_| ());
            page.view("over", "hidden", |_| ());
            page.view("compass", "absolute left-0 top-0 w-0 h-0", |_| ());
            // Behind the buttons, so that one can read them on anything. It is half as high again as
            // the bar, and fades below that.
            let shade = "absolute left-0 top-0 w-full h-20 pointer-events-none skin-toolbar-shade";
            page.view("shade", shade, |_| ());
            // It is in the map, as bubbles only mirror what comes before them. What is between its buttons
            // moves the window, as the map leaves that alone.
            let place = [
                val("class", "absolute left-0 right-0 top-0 flex-col"),
                val("events", "resize"),
            ];
            page.put_with("view", "bar-place", &place, |page| {
                let class = "w-full h-safe-top-or-toolbar px-safe-top-or-toolbar";
                let bar = [
                    val("name", APP),
                    val("window", "w"),
                    val("class", class),
                    flag("solid"),
                ];
                page.put("toolbar", "bar-top", &bar);
            });
        });
    };
    page.put_with("app-window", "w", &window, |page| {
        page.put_with("view", "body", &body, |page| {
            page.put_with("navigation-view", "split", &split, inside);
        });
    });
    page.put("menu", "bar", &[val("window", "w")]);
}

/// The panel, if there is space for it next to the map
const BESIDE: &str = "w-full h-full flex-col vertical-ui:flex-row vertical-ui:pt-safe bg-raised";

/// Where the panel and the scale are
#[derive(Debug, Clone, PartialEq)]
pub struct Shape {
    is_narrow: bool,
    is_hidden: bool,
    place: String,
    side: String,
    over: String,
}

impl Shape {
    fn of(maps: &Maps, is_empty: bool) -> Self {
        let is_hidden = maps.is_side_hidden;
        let is_narrow = maps.is_narrow();
        let place = match (is_hidden, is_narrow, is_empty) {
            (_, false, _) => BESIDE.to_owned(),
            (true, ..) => "hidden".to_owned(),
            (_, true, _) => {
                let height = match (maps.pulled(), is_empty) {
                    (Some(pixels), _) => format!("h-[{pixels:.0}px]"),
                    (None, true) => String::new(),
                    (None, false) => "h-[50%]".to_owned(),
                };
                format!(
                    "absolute left-0 bottom-0 w-full {height} flex-col bg-raised border-t \
                     border-line-faint overflow-clip"
                )
            }
        };
        let [_, _, bottom, _] = maps.cover();
        // The panel has made that space already.
        let space = match bottom > 0.0 {
            true => "p-2",
            false => "p-2 pb-safe-or-2",
        };
        // With nothing in the list, it is only as high as what is above that.
        let height = match is_narrow && is_empty {
            true => "shrink-0",
            false => "flex-1 min-h-0",
        };
        Self {
            is_narrow,
            is_hidden,
            place,
            side: format!("w-full flex-col pb-safe {height}"),
            over: format!(
                "absolute left-0 right-0 bottom-[{bottom:.0}px] flex-row items-end justify-between \
                 gap-2 {space}"
            ),
        }
    }
}

/// All but the map
pub fn all(maps: &mut Maps, page: &mut Page) {
    let rows = match maps.is_low() {
        true => Vec::new(),
        false => maps.rows(),
    };
    let shape = Shape::of(maps, rows.is_empty());
    if maps.look.as_ref() != Some(&shape) {
        let panes = if shape.is_narrow { "content" } else { "both" };
        let split = [
            val("panes", panes),
            val("collapsed", shape.is_hidden.to_string()),
        ];
        page.patch("navigation-view", "split", &split);
        // It is next to the map, or at the bottom and in front of it.
        let place = [val("class", &*shape.place), val("events", "resize")];
        let put = |page: &mut Page| page.put("view", "side-place", &place);
        match shape.is_narrow {
            true => page.patch_with("view", "body", put),
            false => page.patch_with("navigation-view", "split", |page| page.slot("sidebar", put)),
        }
        page.patch("view", "side", &[val("class", &*shape.side)]);
        page.patch("view", "over", &[val("class", &*shape.over)]);
        maps.look = Some(shape);
    }
    let bar = bar(maps);
    maps.bar.update_in("toolbar", "bar-top", bar, page);
    let top = top(maps);
    maps.top.update("top", top, page);
    list(maps, &rows, page);
    let menus = menus(maps);
    maps.titles.update_in("menu", "bar", menus, page);
    let doing = maps.chosen.as_ref().map(|spot| {
        let link = spot.place.link(maps.mover.camera.zoom);
        vec![val("url", link), val("title", &*spot.name)]
    });
    maps.doing.show("w", doing.unwrap_or_default(), page);
}

fn icon_button(name: &str, icon: &str, label: &str, is_disabled: bool) -> Part {
    let mut props = vec![val("name", name), val("label", label), val("icon", icon)];
    flag_if(&mut props, "disabled", is_disabled);
    // There would be no way to get it back.
    flag_if(&mut props, "always", name == "side");
    Part::new("button", format!("do-{name}"), |id, page| {
        page.put("button", id, &props);
    })
}

fn bar(maps: &Maps) -> Vec<Part> {
    let space = Part::new("toolbar-space", "space", |id, page| {
        page.put("toolbar-space", id, &[flag("flexible")]);
    });
    let star = match maps.is_favorite() {
        true => "sf:star.fill fd:starred",
        false => "sf:star fd:non-starred",
    };
    let mut all = vec![
        icon_button(
            "side",
            "sf:sidebar.left fd:sidebar-show",
            tr!("Sidebar"),
            false,
        ),
        space,
        icon_button(
            "here",
            "sf:location fd:find-location",
            tr!("Current Location"),
            maps.is_locating,
        ),
        icon_button("out", "sf:minus fd:zoom-out", tr!("Zoom Out"), false),
        icon_button("in", "sf:plus fd:zoom-in", tr!("Zoom In"), false),
        // Translators: Adds this to the favorites, or removes it
        icon_button("favorite", star, tr!("Favorite"), maps.chosen.is_none()),
        icon_button(
            "directions",
            "sf:arrow.triangle.turn.up.right.diamond fd:route",
            // Translators: How to get to a place, a route
            tr!("Directions"),
            false,
        ),
        share::button("do-share", maps.chosen.is_some()),
    ];
    if maps.is_phone {
        // Fingers do these.
        all.retain(|part| !matches!(part.id(), "do-side" | "do-out" | "do-in"));
    }
    all
}

fn text(id: &'static str, content: &str, class: &str) -> Part {
    Part::new("text", id, |id, page| page.text(id, content, class))
}

fn field(id: &str, hint: &str, value: Option<&str>) -> Part {
    let mut props = vec![
        val("placeholder", hint),
        val("spelling", "off"),
        val("events", "input,change"),
        val("class", "w-full"),
    ];
    props.extend(value.map(|v| val("value", v)));
    Part::new("text-field", id, |id, page| {
        page.put("text-field", id, &props)
    })
}

/// What is above the list
pub fn top(maps: &Maps) -> Vec<Part> {
    let space = |class: &'static str| {
        Part::new("view", "top-space", |id, page| {
            page.view(id, class, |_| ());
        })
    };
    let mut all = match (maps.is_narrow(), maps.is_routing) {
        (true, _) => vec![panel::grip()],
        (_, true) => vec![space("w-full h-safe-top-or-3 vertical-ui:h-3 shrink-0")],
        // The row with the field has it.
        _ => Vec::new(),
    };
    match (maps.is_routing, &maps.chosen) {
        (true, _) if maps.is_following => all.extend(follow(maps)),
        (true, _) if maps.is_low() => all.extend(directions(maps).into_iter().take(1)),
        (true, _) => all.extend(directions(maps)),
        (false, chosen) => {
            let hint = tr!("Search for a place or address");
            let field = field("find", hint, maps.typed.as_deref());
            all.push(match maps.is_narrow() {
                true => field,
                false => split::search_row(field),
            });
            match chosen {
                _ if maps.is_low() => {}
                Some(spot) => all.push(details(maps, spot)),
                None if maps.results.is_none() => all.push(shelf(maps)),
                None => {}
            }
        }
    }
    let note = match (&*maps.note, &*maps.trouble) {
        ("", trouble) => trouble,
        (note, _) => note,
    };
    if !note.is_empty() {
        all.push(text("note", note, "text-xs text-fg-muted w-full px-1"));
    } else if maps.results.is_none()
        && maps.chosen.is_none()
        && !maps.is_routing
        && maps.shelf().is_empty()
        && !maps.is_low()
    {
        let hint = match maps.shelf {
            Shelf::Favorites => tr!("Your favorite places appear here"),
            Shelf::Recent => tr!("Places you searched for appear here"),
        };
        all.push(text("hint", hint, "text-xs text-fg-muted w-full px-1"));
    }
    all
}

fn shelf(maps: &Maps) -> Part {
    let props = [
        val(
            "options",
            // Translators: Places that someone has looked at lately
            format!(
                "favorites={}\nrecent={}",
                tr!("Favorites"),
                trc!("places", "Recent")
            ),
        ),
        val("value", maps.shelf.name()),
        val("class", "w-full"),
    ];
    Part::new("segmented", "shelf", |id, page| {
        page.put("segmented", id, &props);
    })
}

/// All about the chosen place
fn details(maps: &Maps, spot: &Spot) -> Part {
    let favorite = maps.saved.favorite(spot.place);
    let button = |name: &str, label: &str, variant: &str, page: &mut Page| {
        let props = [val("label", label), val("variant", variant)];
        page.put("button", &format!("side-{name}"), &props);
    };
    Part::new("view", "details", |id, page| {
        page.view(id, "w-full flex-col gap-2 pt-1", |page| {
            page.view("side-head", "w-full flex-row items-start gap-2", |page| {
                match favorite {
                    Some(_) => {
                        // People can give theirs another name.
                        let props = [
                            val("value", &*spot.name),
                            val("spelling", "off"),
                            val("events", "change"),
                            val("class", "flex-1 min-w-0"),
                        ];
                        page.put("text-field", "fav-name", &props);
                    }
                    None => {
                        let class = "flex-1 min-w-0 text-lg font-semibold text-fg";
                        page.text("name", &spot.name, class);
                    }
                }
                close(page);
            });
            if !spot.detail.is_empty() {
                page.text("address", &spot.detail, "text-sm text-fg-muted w-full");
            }
            page.text("at", &spot.place.label(), "text-xs text-fg-faint w-full");
            page.view("side-buttons", "w-full flex-row flex-wrap gap-2", |page| {
                // Translators: How to get to a place, a route
                button("to", tr!("Directions"), "primary", page);
                let label = match favorite {
                    Some(_) => tr!("Remove from Favorites"),
                    None => tr!("Add to Favorites"),
                };
                button("favorite", label, "default", page);
                button("copy", tr!("Copy Coordinates"), "default", page);
                button("share", tr!("Share…"), "default", page);
            });
        });
    })
}

/// A small button in the panel
fn tool(id: &str, icon: &str, label: &str, page: &mut Page) {
    let props = [
        val("icon", icon),
        val("label", label),
        val("variant", "bubble"),
        val("size", "sm"),
        val("class", "shrink-0"),
    ];
    page.put("button", id, &props);
}

/// The cross that closes what is in the panel
fn close(page: &mut Page) {
    let props = [
        val("sign", "close"),
        val("label", tr!("Close")),
        val("variant", "bubble"),
        val("size", "sm"),
        val("class", "shrink-0"),
    ];
    page.put("button", "side-back", &props);
}

/// A place of the route. With several, one can be put elsewhere or away.
fn stop(maps: &Maps, i: usize, page: &mut Page) {
    let (count, id) = (maps.ends.len(), maps.end_ids[i]);
    let hint = match i {
        // Translators: Where a route starts, above a field for the place
        0 => trc!("route", "From"),
        i if i + 1 == count => trc!("route", "To"),
        _ => trc!("route", "Stop"),
    };
    let name = maps.ends[i].as_ref().map_or("", |s| &*s.name);
    let mut row = vec![val("aria-label", hint)];
    flag_if(&mut row, "movable", count > 2);
    page.put_with("form-row", &format!("place-{id}"), &row, |page| {
        let class = "w-full flex-row items-center gap-1";
        page.view(&format!("place-{id}-in"), class, |page| {
            let props = [
                val("placeholder", hint),
                val("value", name),
                val("spelling", "off"),
                val("events", "change"),
                val("class", "flex-1 min-w-0"),
            ];
            page.put("text-field", &format!("stop-{id}"), &props);
            if count > 2 {
                remove(&format!("drop-{id}"), trc!("route", "Stop"), false, page);
            }
        });
    });
}

fn places(maps: &Maps) -> Part {
    Part::new("view", "route-places", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            let ids = maps.end_ids.iter().map(|id| format!("place-{id}"));
            let order: Vec<_> = ids.collect();
            let props = [
                flag("plain"),
                val("order", order.join("\n")),
                val("class", "flex-1 min-w-0"),
            ];
            page.put_with("form-group", "places", &props, |page| {
                (0..maps.ends.len()).for_each(|i| stop(maps, i, page));
            });
            let icon = "sf:arrow.up.arrow.down fd:object-flip-vertical";
            tool("side-swap", icon, tr!("Reverse Route"), page);
        });
    })
}

/// What one can tell the ways apart by
fn way(route: &Route, is_imperial: bool) -> String {
    let time = geo::duration(route.time);
    let length = geo::distance(route.length, is_imperial);
    match route.via.is_empty() {
        true => format!("{time} · {length}"),
        // Each has a line of its own.
        false => format!("{time} · {length} · {}", cut(&route.via, 24)),
    }
}

fn directions(maps: &Maps) -> Vec<Part> {
    let modes = Mode::ALL.map(|(_, name, label)| format!("{name}={}", tr_now!(label)));
    let modes = [
        val("options", modes.join("\n")),
        val("value", maps.mode.name()),
        val("class", "w-full"),
    ];
    let head = Part::new("view", "route-head", |id, page| {
        page.view(id, "w-full flex-row items-center gap-2", |page| {
            let class = "flex-1 min-w-0 text-base font-semibold text-fg truncate";
            // Translators: How to get to a place, a route
            page.text("route-title", tr!("Directions"), class);
            close(page);
        });
    });
    let mode = Part::new("segmented", "mode", |id, page| {
        page.put("segmented", id, &modes);
    });
    let mut all = vec![head, places(maps), mode];
    if maps.routes.len() > 1 {
        let line = |(i, route): (usize, &Route)| format!("{i}={}", way(route, maps.is_imperial));
        let options: Vec<String> = maps.routes.iter().enumerate().map(line).collect();
        let props = [
            val("options", options.join("\n")),
            val("value", maps.picked.to_string()),
            val("class", "w-full"),
        ];
        all.push(Part::new("radio-group", "alternative", |id, page| {
            page.put("radio-group", id, &props);
        }));
    }
    if let Some(route) = maps.route() {
        let time = geo::duration(route.time);
        let length = geo::distance(route.length, maps.is_imperial);
        let class = "text-lg font-semibold text-fg w-full";
        all.push(text("route-sum", &format!("{time} · {length}"), class));
        let class = "text-xs text-fg-muted";
        if !route.via.is_empty() {
            let via = tr!("Via {roads}", roads = cut(&route.via, 120));
            all.push(text("route-via", &via, "text-xs text-fg-muted w-full"));
        }
        all.push(Part::new("view", "route-by", |id, page| {
            page.view(id, "w-full flex-row flex-wrap gap-x-2", |page| {
                page.text("route-osrm", tr!("Directions by OSRM"), class);
                let class = format!("{class} underline");
                page.press("link-fix", "flex-row", |page| {
                    page.text("link-fix-text", tr!("Report a map problem"), &class);
                });
            });
        }));
    }
    // It wasn't allowed, or didn't work.
    let can_ask = maps.route().is_none() && !maps.stops().is_empty() && maps.asked.is_none();
    let can_follow = maps.route().is_some_and(|r| !r.steps.is_empty());
    let can_add = maps.ends.len() < STOPS;
    let buttons = [
        (can_follow, "follow", trc!("navigation", "Start"), "primary"),
        (can_ask, "route", tr!("Get Directions"), "primary"),
        (can_add, "add-stop", tr!("Add Stop"), "default"),
    ];
    all.push(Part::new("view", "route-buttons", |id, page| {
        page.view(id, "w-full flex-row flex-wrap gap-2", |page| {
            for (_, name, label, variant) in buttons.into_iter().filter(|b| b.0) {
                let props = [val("label", label), val("variant", variant)];
                page.put("button", &format!("side-{name}"), &props);
            }
        });
    }));
    all
}

/// About how many letters fit on the two lines that a step has, as nobody says how wide a text is
fn most_letters(maps: &Maps) -> usize {
    let width = match (maps.is_narrow(), maps.side_width > 0.0) {
        (true, _) => maps.width,
        (_, true) => maps.side_width,
        _ => SIDE,
    };
    // Without what is around them. Some of the first line is empty, if a long word doesn't fit there.
    let line = (width - 24.0).max(95.0) / 9.5;
    (line * 1.75) as usize
}

/// One step, large enough to see it at a glance
fn follow(maps: &Maps) -> Vec<Part> {
    let Some((i, step)) = maps.step() else {
        return Vec::new();
    };
    let steps = maps.steps();
    let far = |meters: f64| geo::distance(meters, maps.is_imperial);
    // How far it still is, or how far it is from the step before
    let before = i.checked_sub(1).and_then(|i| steps.get(i));
    let position = maps.position.filter(|p| p.next == i && !maps.is_astray(p));
    let when = match (position, before) {
        (Some(at), _) if at.rest < 15.0 => tr!("Now").to_owned(),
        (Some(at), _) => tr!("In {distance}", distance = far(at.rest)),
        (None, Some(before)) if before.length >= 1.0 => {
            tr!("After {distance}", distance = far(before.length))
        }
        _ => String::new(),
    };
    let then = steps
        .get(i + 1)
        .map(|s| tr!("Next: {instruction}", instruction = s.text));
    let what = cut(&step.text, most_letters(maps));
    let count = tr!(
        "Step {number} of {count, number}",
        number = i + 1,
        count = steps.len()
    );
    let pages = [
        ("previous", tr!("Back"), "default", i == 0),
        (
            "next",
            trc!("directions", "Next"),
            "primary",
            i + 1 == steps.len(),
        ),
    ];
    let others = [
        (
            maps.here.is_some(),
            "again",
            tr!("Reroute from Here"),
            "default",
            maps.asked.is_some(),
        ),
        (true, "follow", tr!("End Navigation"), "ghost", false),
    ];
    let button = |name: &str, label: &str, look: [Prop; 2], is_disabled: bool, page: &mut Page| {
        let mut props = vec![val("label", label)];
        props.extend(look);
        flag_if(&mut props, "disabled", is_disabled);
        page.put("button", &format!("side-{name}"), &props);
    };
    // Everything above the buttons has the same height at each step, so that they stay where they are.
    let card = Part::new("view", "follow", |id, page| {
        let props = [
            val("class", "w-full flex-col gap-2 pt-1"),
            // The screen shouldn't go dark on the way.
            flag("keep-awake"),
        ];
        page.put_with("view", id, &props, |page| {
            page.view(
                "follow-row",
                "w-full h-12 shrink-0 flex-row items-center gap-3",
                |page| {
                    let icon = [
                        val("name", step.icon),
                        val("size", "48"),
                        val("class", "shrink-0"),
                    ];
                    // Left is left in every language.
                    page.view("follow-way", "dir-ltr shrink-0", |page| {
                        page.put("icon", "follow-icon", &icon);
                    });
                    let class = "flex-1 min-w-0 truncate text-2xl font-semibold text-fg";
                    page.text("follow-when", &when, class);
                },
            );
            page.view(
                "follow-what",
                "w-full h-12 shrink-0 overflow-clip",
                |page| {
                    page.text("follow-text", &what, "text-lg leading-tight text-fg w-full");
                },
            );
            page.view(
                "follow-next",
                "w-full h-5 shrink-0 flex-row items-center",
                |page| {
                    let class = "flex-1 min-w-0 truncate text-sm text-fg-muted";
                    page.text("follow-then", then.as_deref().unwrap_or_default(), class);
                },
            );
            page.text(
                "follow-count",
                &count,
                "text-xs text-fg-faint w-full truncate",
            );
            page.view("follow-pages", "w-full shrink-0 flex-row gap-2", |page| {
                for (name, label, variant, is_disabled) in pages {
                    let look = [val("variant", variant), val("class", "flex-1")];
                    button(name, label, look, is_disabled, page);
                }
            });
            let class = "w-full flex-row flex-wrap gap-2";
            page.view("follow-buttons", class, |page| {
                for (_, name, label, variant, is_disabled) in others.into_iter().filter(|b| b.0) {
                    let look = [val("variant", variant), val("class", "shrink-0")];
                    button(name, label, look, is_disabled, page);
                }
            });
        });
    });
    vec![card]
}

/// One of the list
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
}

fn list(maps: &mut Maps, rows: &[Row], page: &mut Page) {
    // While there are none, it doesn't take any space, and something else can.
    let class = match rows.is_empty() {
        true => "hidden",
        false => "w-full flex-1 min-h-0",
    };
    let state = (rows.len(), maps.selected);
    if maps.list != Some(state) {
        let props = [
            val("count", rows.len().to_string()),
            val(
                "selected",
                maps.selected.map_or(String::new(), |i| i.to_string()),
            ),
            val("class", class),
        ];
        page.patch("list-view", "list", &props);
        if let Some(i) = maps.selected.filter(|_| maps.is_following) {
            page.message("reveal", "list", &[val("index", i.to_string())]);
        }
        maps.list = Some(state);
    }
    let range = maps.range.0.min(rows.len())..maps.range.1.min(rows.len());
    let items = range.map(|i| {
        let row = &rows[i];
        Part::new("list-item", format!("item-{i}"), |id, page| {
            let class = "w-full h-full flex-row items-center px-3 gap-2.5";
            let props = [val("index", i.to_string()), val("class", class)];
            page.put_with("list-item", id, &props, |page| {
                let icon = [
                    val("name", row.icon),
                    val("size", "18"),
                    val("class", "shrink-0 opacity-70"),
                ];
                page.put("icon", &format!("{id}-icon"), &icon);
                page.view(&format!("{id}-text"), "flex-1 min-w-0 flex-col", |page| {
                    let class = "text-sm text-fg truncate w-full";
                    page.text(&format!("{id}-title"), &row.title, class);
                    if !row.detail.is_empty() {
                        let class = "text-xs text-fg-muted truncate w-full";
                        page.text(&format!("{id}-detail"), &row.detail, class);
                    }
                });
            });
        })
    });
    let items = items.collect();
    maps.items.update_in("list-view", "list", items, page);
}

/// Something at a place on the map
pub struct Pin {
    pub id: String,
    pub at: (f64, f64),
    pub look: Look,
}

pub enum Look {
    /// What it is about
    Chosen,
    Favorite,
    /// One of what was found, with its number, or an end of a route
    Label(String),
    /// Where a step of the directions begins
    Step,
    /// Where the computer is, and how exact that is in pixels
    Here(f64),
}

pub fn pins(pins: &[Pin]) -> Vec<Part> {
    let place = |at: (f64, f64), side: f64| {
        [
            val("left", format!("{:.1}", at.0 - side / 2.0)),
            val("top", format!("{:.1}", at.1 - side / 2.0)),
            val("width", side.to_string()),
            val("height", side.to_string()),
        ]
    };
    let circle = |at, side: f64, look: &str| {
        let mut props = place(at, side).to_vec();
        props.push(val("class", format!("{ABSOLUTE} {look}")));
        props
    };
    let part = |pin: &Pin| {
        Part::new("view", format!("pin-{}", pin.id), |id, page| {
            let icon = |name: &str, size: &str, page: &mut Page| {
                let props = [val("name", name), val("size", size)];
                page.put("icon", &format!("{id}-icon"), &props);
            };
            let bordered = "bg-accent border-2 border-white shadow-md";
            let light = "bg-raised border-2 border-accent shadow-md";
            match &pin.look {
                Look::Chosen => {
                    let props = circle(pin.at, 32.0, light);
                    page.put_with("view", id, &props, |page| {
                        icon("sf:mappin fd:mark-location", "18", page);
                    });
                }
                Look::Favorite => {
                    let props = circle(pin.at, 24.0, light);
                    page.put_with("view", id, &props, |page| {
                        icon("sf:star.fill fd:starred", "14", page);
                    });
                }
                Look::Label(label) => {
                    let props = circle(pin.at, 24.0, bordered);
                    page.put_with("view", id, &props, |page| {
                        let class = "text-xs font-semibold text-on-accent";
                        page.text(&format!("{id}-label"), label, class);
                    });
                }
                Look::Step => {
                    let look = "bg-white border-4 border-accent shadow-md";
                    page.put("view", id, &circle(pin.at, 20.0, look));
                }
                Look::Here(radius) => {
                    let props = circle(pin.at, radius * 2.0, "bg-accent/20");
                    page.put_with("view", id, &props, |page| {
                        let class = "w-4 h-4 shrink-0 rounded-full bg-accent border-2 border-white";
                        page.view(&format!("{id}-dot"), class, |_| ());
                    });
                }
            }
        })
    };
    pins.iter().map(part).collect()
}

/// The scale, and who has made the map, which always has to be there
pub fn over(maps: &Maps) -> Vec<Part> {
    let meters = maps.view().0.meters();
    let (label, width) = geo::scale_bar(meters, 100.0, maps.is_imperial);
    let scale = Part::new("view", "scale", |id, page| {
        let class = "shrink-0 px-1.5 py-1 flex-col gap-0.5 rounded-md bg-raised/80";
        page.view(id, class, |page| {
            page.text("scale-text", &label, "text-xs text-fg");
            let props = [
                val("class", "h-1 rounded-full bg-fg-muted"),
                val("width", format!("{width:.0}")),
            ];
            page.put("view", "scale-line", &props);
        });
    });
    let credit = Part::new("view", "link-credit", |id, page| {
        // All of it has to be there, so it has several lines if there is little space.
        let class = match maps.is_narrow() {
            true => "min-w-0 px-1.5 py-0.5 flex-row rounded-md bg-raised/80",
            false => "shrink-0 px-1.5 py-0.5 flex-row rounded-md bg-raised/80",
        };
        page.press(id, class, |page| {
            page.text("credit-text", maps.credit(), "text-xs text-fg");
        });
    });
    let note = match maps.note.is_empty() {
        true => &maps.trouble,
        false => &maps.note,
    };
    // Usually it is in the panel.
    let note = Some(note).filter(|n| maps.is_side_hidden && !n.is_empty());
    let note = note.map(|note| {
        Part::new("view", "over-note", |id, page| {
            let class = "min-w-0 px-2 py-1 flex-row rounded-md bg-raised/90";
            page.view(id, class, |page| {
                page.text("over-note-text", note, "text-xs text-fg");
            });
        })
    });
    [Some(scale), note, Some(credit)]
        .into_iter()
        .flatten()
        .collect()
}

/// Where the north is, which also turns the map, and a button that tilts it. They are at the right, below the toolbar,
/// and only there if the map can do that.
pub fn compass(maps: &Maps) -> Vec<Part> {
    if !maps.mover.can_turn {
        return Vec::new();
    }
    let (camera, size) = maps.view();
    let left = val("left", format!("{:.0}", size.0 - COMPASS - SPACE));
    let top = |row: f64| {
        let top = maps.bar_height + SPACE + row * (COMPASS + SPACE);
        val("top", format!("{top:.0}"))
    };
    let props = [
        val(
            "class",
            "absolute flex-row items-center justify-center skin-bubble skin-bubble-solid",
        ),
        left.clone(),
        top(0.0),
        val("width", COMPASS.to_string()),
        val("height", COMPASS.to_string()),
        val("events", "pointerdown,pointermove,pointerup,pointercancel"),
        val("cursor", "pointer"),
        val("aria-label", tr!("Compass")),
    ];
    // Not the negative number, as that would make -0 of 0.
    let turn = val("rotate", format!("{:.1}", 0.0 - camera.bearing));
    let compass = Part::new("view", "do-compass", |id, page| {
        page.put_with("view", id, &props, |page| {
            let class = "flex-row items-center justify-center pointer-events-none";
            page.put_with(
                "view",
                "compass-needle",
                &[val("class", class), turn],
                |page| {
                    let icon = [
                        val("name", "sf:location.north.fill fd:compass"),
                        val("size", "20"),
                        flag("accent"),
                    ];
                    page.put("icon", "compass-icon", &icon);
                },
            );
        });
    });
    // It says what one gets, as the map shows what there is.
    let label = match maps.mover.goal().pitch > 0.0 {
        true => "2D",
        false => "3D",
    };
    let tilt = Part::new("view", "tilt-place", |id, page| {
        page.put_with(
            "view",
            id,
            &[val("class", "absolute"), left, top(1.0)],
            |page| {
                let props = [
                    val("label", label),
                    val("variant", "bubble"),
                    val("class", "w-8 px-0"),
                    flag("solid"),
                ];
                page.put("button", "do-tilt", &props);
            },
        );
    });
    vec![compass, tilt]
}

/// What can be done with a point of the map
pub fn popup(event: &[Prop], can_add: bool, page: &mut Page) {
    let get = |name| byo_kit::props::get(event, name);
    let mut at = vec![
        val("x", get("client-x").unwrap_or("0")),
        val("y", get("client-y").unwrap_or("0")),
    ];
    at.extend(get("seat").map(|s| val("seat", s)));
    page.put_with("popup", "popup", &at, |page| {
        let items = [
            ("what", tr!("What’s Here?")),
            ("from-point", tr!("Directions from Here")),
            ("via-point", tr!("Add Stop Here")),
            ("to-point", tr!("Directions to Here")),
            ("copy-point", tr!("Copy Coordinates")),
            ("share-point", tr!("Share…")),
        ];
        let shown = |(name, _): &(&str, &str)| *name != "via-point" || can_add;
        for (name, label) in items.into_iter().filter(shown) {
            page.put("menu-item", &format!("pop-{name}"), &[val("label", label)]);
        }
    });
}

fn menus(maps: &Maps) -> Vec<Part> {
    let is_possible = |name: &str| match name {
        "favorite" | "share" => maps.chosen.is_some(),
        "forget-recent" => !maps.saved.recent.is_empty(),
        "swap" => maps.is_routing && !maps.is_following,
        "add-stop" => maps.can_add_stop(),
        "follow" => maps.is_following || maps.route().is_some(),
        "next" | "previous" => maps.is_following,
        "here" => !maps.is_locating,
        // The classic map has all of that in its pictures.
        "points" | "buildings" | "labels" => !maps.is_classic(),
        "tilt-more" | "tilt-less" | "turn-left" | "turn-right" | "north" => maps.mover.can_turn,
        "buildings-3d" => !maps.is_classic() && maps.settings.is("buildings"),
        _ => true,
    };
    byo_kit::menus::draw(byo_kit::here!(), &MENUS, |item| {
        let name = item.name;
        item.label = match name {
            "favorite" if maps.is_favorite() => tr!("Remove from Favorites"),
            "follow" if maps.is_following => tr!("End Navigation"),
            "side" if maps.is_side_hidden || maps.is_low() => tr!("Show Sidebar"),
            _ => item.label,
        };
        if matches!(name, "buildings" | "buildings-3d" | "labels") {
            item.check(maps.settings.is(name));
        }
        item.disable(!is_possible(name));
        let key = if name == "dark" { "dark-map" } else { name };
        let choices = choices(name).iter().map(|(value, label)| {
            let mut props = vec![val("label", tr_now!(label)), val("type", "radio")];
            flag_if(&mut props, "checked", maps.settings.get(key) == *value);
            (format!("menu-{name}-{value}"), props)
        });
        item.inside = choices.collect();
    })
}
