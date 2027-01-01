//! Batteries, of this computer and of what is connected to it.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, text};
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::plain;
use byo_kit::tr;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline, drawings};

use crate::look;

pub struct Batteries;

#[derive(Debug, Clone, PartialEq)]
struct Battery {
    name: String,
    icon: String,
    /// From 0 to 100
    level: f64,
    is_charging: bool,
}

fn colors(battery: &Battery) -> (&'static str, &'static str) {
    match battery.level {
        _ if battery.is_charging => ("#5ee08a", "#1faa59"),
        level if level <= 10.0 => ("#ff7a6e", "#e0342c"),
        level if level <= 20.0 => ("#ffc14d", "#f08c00"),
        _ => ("#5ee08a", "#1faa59"),
    }
}

fn number(object: &Object, name: &str) -> Option<f64> {
    text(object, name).parse().ok()
}

fn of_computer(battery: &Object) -> Option<Battery> {
    Some(Battery {
        name: tr!("Computer").into(),
        icon: "sf:laptopcomputer fd:computer-laptop".into(),
        level: number(battery, "level")?,
        is_charging: matches!(text(battery, "state"), "charging" | "full" | "holding"),
    })
}

fn all(tree: &ObjectTree) -> Vec<Battery> {
    let own = tree
        .objects_of_type("battery")
        .into_iter()
        .filter_map(of_computer);
    let others = tree.objects_of_type("bluetooth-device").into_iter();
    let others = others.filter(|d| text(d, "state") == "connected");
    let others = others.filter_map(|d| {
        let icon = match text(d, "looks") {
            looks if looks.contains("headset") || looks.contains("headphone") => {
                "sf:headphones fd:audio-headphones"
            }
            looks if looks.contains("keyboard") => "sf:keyboard fd:input-keyboard",
            looks if looks.contains("mouse") => "sf:computermouse fd:input-mouse",
            looks if looks.contains("gaming") => "sf:gamecontroller fd:input-gaming",
            looks if looks.contains("phone") => "sf:iphone fd:phone",
            _ => "sf:dot.radiowaves.left.and.right fd:bluetooth",
        };
        Some(Battery {
            name: plain::line(text(d, "name"), 60),
            icon: icon.into(),
            level: number(d, "battery")?,
            is_charging: false,
        })
    });
    own.chain(others).collect()
}

/// A ring with what it is about in the middle
fn ring(page: &mut Page, id: &str, battery: &Battery, side: f64) {
    page.view(
        id,
        &format!("relative shrink-0 w-[{side}px] h-[{side}px]"),
        |page| {
            let (from, to) = colors(battery);
            let svg = drawings::rings(&[(battery.level / 100.0, from, to)], side, side * 0.11);
            page.picture(
                &format!("{id}-ring"),
                &svg,
                (side, side),
                "absolute inset-0",
            );
            let middle = "absolute inset-0 flex-col items-center justify-center";
            page.view(&format!("{id}-middle"), middle, |page| {
                let size = (side * 0.34) as u32;
                page.symbol(&format!("{id}-icon"), &battery.icon, size, "text-fg");
            });
            if battery.is_charging {
                let top = "absolute left-0 right-0 -top-1 flex-row items-center justify-center";
                page.view(&format!("{id}-top"), top, |page| {
                    page.symbol(
                        &format!("{id}-bolt"),
                        "sf:bolt.fill fd:battery-charging",
                        14,
                        "text-success",
                    );
                });
            }
        },
    );
}

fn left(battery: &Object) -> String {
    let time = number(battery, "left").filter(|l| *l > 0.0);
    let time = time.map(|l| {
        let minutes = (l / 60.0).round() as u64;
        // As on a Mac. More words have no space on a small one.
        format!("{}:{:02}", minutes / 60, minutes % 60)
    });
    match (text(battery, "state"), time) {
        ("full", _) => tr!("Fully charged").into(),
        ("holding", _) => tr!("Plugged in, not charging").into(),
        ("charging", Some(time)) => tr!("{time} until full", time),
        ("charging", None) => tr!("Charging").into(),
        (_, Some(time)) => tr!("{time} remaining", time),
        _ => tr!("On battery").into(),
    }
}

impl Batteries {
    fn one(ask: &Ask, tree: &ObjectTree) -> Timeline {
        let object = tree.objects_of_type("battery").into_iter().next();
        let Some((object, battery)) = object.and_then(|o| Some((o, of_computer(o)?))) else {
            let icon = "sf:powerplug.fill fd:ac-adapter";
            return look::nothing(ask.now, icon, tr!("This computer has no battery"), "");
        };
        let level = format!("{:.0}%", battery.level);
        Timeline::new().at(ask.now, "", |page| match ask.size {
            Size::Mini => page.view(
                "row",
                "w-full h-full flex-row items-center gap-2.5",
                |page| {
                    ring(page, "battery", &battery, 42.0);
                    page.view("words", "flex-1 min-w-0 flex-col", |page| {
                        page.text(
                            "level",
                            &level,
                            "text-lg font-semibold leading-none text-fg",
                        );
                        page.text(
                            "left",
                            &left(object),
                            "w-full truncate text-[10px] text-fg-muted",
                        );
                    });
                },
            ),
            _ => page.view("all", "w-full h-full flex-col justify-between", |page| {
                ring(page, "battery", &battery, 62.0);
                page.view("words", "w-full flex-col", |page| {
                    page.text(
                        "level",
                        &level,
                        "text-2xl font-semibold leading-none text-fg",
                    );
                    page.text(
                        "left",
                        &left(object),
                        "w-full mt-1 truncate text-xs text-fg-muted",
                    );
                });
            }),
        })
    }

    fn several(ask: &Ask, tree: &ObjectTree) -> Timeline {
        let all = all(tree);
        if all.is_empty() {
            let icon = "sf:battery.100 fd:battery-good";
            return look::nothing(ask.now, icon, tr!("No batteries found"), "");
        }
        let count = if ask.is(Size::Medium) { 4 } else { 2 };
        Timeline::new().at(ask.now, "", |page| {
            page.view(
                "all",
                "w-full h-full flex-row items-center justify-around",
                |page| {
                    for (i, battery) in all.iter().take(count).enumerate() {
                        page.view(
                            &format!("one-{i}"),
                            "flex-1 min-w-0 flex-col items-center gap-2",
                            |page| {
                                ring(page, &format!("battery-{i}"), battery, 52.0);
                                let level = format!("{:.0}%", battery.level);
                                page.text(
                                    &format!("level-{i}"),
                                    &level,
                                    "text-sm font-semibold leading-none text-fg",
                                );
                                let class =
                                    "max-w-full truncate text-center text-[9px] text-fg-muted";
                                page.text(&format!("name-{i}"), &battery.name, class);
                            },
                        );
                    }
                },
            );
        })
    }
}

impl Provider for Batteries {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["battery", "bluetooth-device"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        match &*ask.kind {
            "devices" => Self::several(ask, tree),
            _ => Self::one(ask, tree),
        }
    }
}
