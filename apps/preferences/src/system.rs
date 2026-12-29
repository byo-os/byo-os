//! “Date and Time”, “Language and Region”, “Printers”, “Users”, “Storage” and “Accessibility”

use byo::Prop;
use byo_kit::formats::{self, Units, country_of, shown};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};

use crate::devices;
use crate::hardware::{Hardware, local};
use crate::parts::{
    button, card, icon, label, plain_row, row, row_with_icon, select, slider, switch,
};
use crate::settings::Settings;
use crate::sheet::Ask;
use crate::{looks, pointer, spelling, zones};

/// Locales for countries, as a country alone isn't one. `und` is for any language.
const ANY: &str = "und_";

const PICTURES: &str = "Images:*.png *.jpg *.jpeg";

fn setting(id: &str, label: &str, name: &str, options: &str, settings: &Settings, page: &mut Page) {
    row(id, label, "", page, |page| {
        select(&format!("opt-{name}"), options, settings.get(name), page);
    });
}

/// How everything looks with what is chosen
fn example(now: &jiff::Zoned) -> String {
    let formats = formats::now();
    let time = now.strftime(&shown("%A, %-d %B %Y at %H:%M")).to_string();
    let temperature = if formats.is_fahrenheit {
        "68 °F"
    } else {
        "20 °C"
    };
    let distance = match formats.units {
        Units::Metric => "5 km",
        Units::Us | Units::Uk => "3 mi",
    };
    format!("{time} · {temperature} · {distance}")
}

/// What to call a locale such as `de_DE.UTF-8`
fn name_of_locale(locale: &str) -> String {
    let code = locale.split(['.', '@']).next().unwrap_or(locale);
    spelling::name_of(code)
}

impl Hardware {
    pub fn draw_clock(&self, settings: &Settings, page: &mut Page) {
        if let Some(clock) = self.first("system-clock") {
            let can_change = is(clock, "changeable");
            let is_automatic = is(clock, "sync");
            card("clock", "", page, |page| {
                if can_change && is(clock, "can-sync") {
                    row(
                        "clock-sync-r",
                        "Set date and time automatically",
                        "",
                        page,
                        |page| {
                            switch("clock-sync", is_automatic, page);
                        },
                    );
                }
                let now = jiff::Timestamp::now();
                let now = now.to_zoned(self.zone().unwrap_or_else(jiff::tz::TimeZone::system));
                let time = now.strftime(&shown("%-d %B %Y at %H:%M")).to_string();
                row("clock-time-r", "Date and time", &time, page, |page| {
                    if can_change && !is_automatic {
                        button("clock-set", "Set…", "default", page);
                    }
                });
                let zone = zones::describe(text(clock, "zone"));
                row("clock-zone-r", "Time zone", &zone, page, |page| {
                    if can_change {
                        button("clock-zone", "Change…", "default", page);
                    }
                });
            });
        }
        // The status bar of a phone only has the time.
        if devices::on_desktop() {
            card("clock-bar", "Menu bar clock", page, |page| {
                for (name, label) in [
                    ("panel-clock-weekday", "Show day of the week"),
                    ("panel-clock-date", "Show date"),
                    ("panel-clock-seconds", "Show seconds"),
                ] {
                    row(&format!("{name}-r"), label, "", page, |page| {
                        switch(&format!("opt-{name}"), settings.is(name), page);
                    });
                }
            });
        }
        card("clock-formats", "Formats", page, |page| {
            let options = "auto=Based on region\n24=24-hour\n12=12-hour";
            setting(
                "region-clock-r",
                "Time format",
                "region-clock",
                options,
                settings,
                page,
            );
            let options = "auto=Based on region\nmonday=Monday\nsunday=Sunday\nsaturday=Saturday";
            let name = "calendar-week-starts-on";
            setting(
                "week-r",
                "First day of the week",
                name,
                options,
                settings,
                page,
            );
        });
        self.draw_host("clock", page);
    }

    pub fn draw_region(&self, settings: &Settings, page: &mut Page) {
        if let Some(language) = self.first("system-language") {
            let now = text(language, "language");
            card("language", "Language", page, |page| {
                let note = match is(language, "changeable") {
                    true => "Changes take effect the next time you log in",
                    false => "",
                };
                row("language-r", "Language of apps", note, page, |page| {
                    let all = text(language, "available").lines();
                    let mut all: Vec<_> = all.map(|l| (name_of_locale(l), l)).collect();
                    if !all.iter().any(|(_, l)| *l == now) {
                        all.push((name_of_locale(now), now));
                    }
                    all.sort();
                    if !is(language, "changeable") || all.len() < 2 {
                        let class = "text-sm text-fg-muted";
                        return page.text("language-now", &name_of_locale(now), class);
                    }
                    let options = all.iter().map(|(name, l)| format!("{l}={name}"));
                    let options = options.collect::<Vec<_>>().join("\n");
                    select("language-choice", &options, now, page);
                });
            });
        }
        card("region", "Region", page, |page| {
            let mut options = "auto=Based on language".to_owned();
            for (code, name) in zones::countries() {
                options += &format!("\n{ANY}{code}={name}");
            }
            let now = match settings.get("region-locale") {
                "auto" | "" => "auto".to_owned(),
                locale => format!("{ANY}{}", country_of(locale)),
            };
            let note = example(&jiff::Zoned::now());
            row("region-locale-r", "Region", &note, page, |page| {
                select("opt-region-locale", &options, &now, page);
            });
            let options = "auto=Based on region\nday-first=Day first\nmonth-first=Month first";
            setting(
                "region-date-r",
                "Date format",
                "region-date",
                options,
                settings,
                page,
            );
            let options = "auto=Based on region\nc=Celsius\nf=Fahrenheit";
            let name = "region-temperature";
            setting(
                "region-temperature-r",
                "Temperature",
                name,
                options,
                settings,
                page,
            );
            let options = "auto=Based on region\nmetric=Metric\nus=US\nuk=UK";
            setting(
                "region-units-r",
                "Measurement units",
                "region-units",
                options,
                settings,
                page,
            );
        });
        self.draw_host("region", page);
    }

    pub fn draw_printers(&self, page: &mut Page) {
        let printers = self.all("printer");
        let jobs = self.all("print-job");
        if printers.is_empty() {
            card("printers", "", page, |page| {
                let note = "Printers on your network appear automatically";
                row("printers-none", "No printers found", note, page, |_| ());
            });
        }
        for printer in printers {
            let id = local(printer);
            let own = jobs.iter();
            let own: Vec<_> = own
                .filter(|j| text(j, "printer") == text(printer, "printer"))
                .collect();
            let is_default = is(printer, "default");
            let state = match text(printer, "state") {
                "printing" => "Printing",
                "paused" => "Paused",
                _ => "Ready",
            };
            let place = text(printer, "place");
            let notes = [if is_default { "Default" } else { "" }, state, place];
            let notes: Vec<_> = notes.into_iter().filter(|n| !n.is_empty()).collect();
            let names = "sf:printer.fill fd:printer";
            card(&format!("{id}-all"), "", page, |page| {
                let (label, note) = (text(printer, "name"), notes.join(" · "));
                row_with_icon(id, names, label, &note, page, |page| {
                    if !is_default {
                        button(&format!("default-{id}"), "Set as Default", "default", page);
                    }
                });
                for job in own {
                    let id = local(job);
                    let label = format!("Document from {}", text(job, "user"));
                    let bytes: u64 = text(job, "size").parse().unwrap_or(0);
                    let note = formats::bytes(bytes);
                    row(id, &label, &note, page, |page| {
                        button(&format!("cancel-{id}"), "Cancel Printing", "ghost", page);
                    });
                }
            });
        }
    }

    pub fn draw_users(&self, page: &mut Page) {
        let users = self.all("user-account");
        let (own, others): (Vec<_>, Vec<_>) = users.into_iter().partition(|u| is(u, "own"));
        for user in own {
            let can_change = is(user, "changeable");
            card("user", "My account", page, |page| {
                draw_person(user, page, |page| {
                    if can_change {
                        button("user-picture", "Change Picture…", "default", page);
                    }
                });
                if can_change {
                    row("user-name-r", "Full name", "", page, |page| {
                        let props = [
                            val("value", text(user, "name")),
                            val("aria-label", "Full name"),
                            val("class", "w-[190px]"),
                            val("events", "change"),
                        ];
                        page.put("text-field", "user-name", &props);
                    });
                }
            });
        }
        if !others.is_empty() {
            card("users", "Other users", page, |page| {
                for user in others {
                    draw_person(user, page, |_| ());
                }
            });
        }
    }

    pub fn draw_storage(&self, page: &mut Page) {
        let mut disks: Vec<_> = self.all("storage").into_iter().collect();
        disks.sort_by_key(|disk| !is(disk, "system"));
        for disk in disks {
            let id = local(disk);
            let of = |name: &str| text(disk, name).parse::<f64>().unwrap_or(0.0);
            let (all, free) = (of("size").max(1.0), of("free"));
            card(&format!("{id}-all"), "", page, |page| {
                plain_row(&format!("{id}-row"), page, |page| {
                    let props = [
                        val("label", text(disk, "name")),
                        val(
                            "detail",
                            format!(
                                "{} available of {}",
                                formats::bytes(free as u64),
                                formats::bytes(all as u64)
                            ),
                        ),
                        val(
                            "value",
                            format!("{:.3}", (1.0 - free / all).clamp(0.0, 1.0)),
                        ),
                        val("class", "w-full"),
                    ];
                    page.put("progress-bar", &format!("{id}-full"), &props);
                });
            });
        }
        card("storage", "", page, |page| {
            row(
                "storage-usage",
                "See what takes up space",
                "",
                page,
                |page| {
                    button("launch-disk-usage", "Open Disk Usage", "default", page);
                },
            );
            row(
                "storage-disks",
                "Manage disks and volumes",
                "",
                page,
                |page| {
                    button("launch-disk-utility", "Open Disk Utility", "default", page);
                },
            );
        });
    }

    /// What the row that leads to a page says about it
    pub fn summary(&self, page: &str) -> String {
        let found = match page {
            "users" => self.own_account().map(|u| text(u, "name").to_owned()),
            "storage" => {
                let disks = self.all("storage");
                let disk = disks.iter().find(|d| is(d, "system")).or(disks.first());
                let free = disk.and_then(|d| text(d, "free").parse().ok());
                free.map(|free| format!("{} available", formats::bytes(free)))
            }
            "clock" => self.first("system-clock").map(|clock| {
                let zone = text(clock, "zone").rsplit('/').next();
                zone.unwrap_or_default().replace('_', " ")
            }),
            _ => None,
        };
        found.unwrap_or_default()
    }

    /// On macOS, the rest is up to its own settings.
    pub fn draw_host(&self, name: &str, page: &mut Page) {
        if self.first("host-settings").is_some() {
            card("host", "", page, |page| {
                row("host-r", "More options", "", page, |page| {
                    let label = "Open System Settings";
                    button(&format!("host-{name}"), label, "default", page);
                });
            });
        }
    }

    /// What happens on these pages. Returns whether it was something of them.
    pub fn system_event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let tell = |of: Option<&Object>, kind: &str, prop: Option<Prop>| {
            if let Some(object) = of {
                out.batch(|em| em.message(kind, &object.id, prop.as_slice()));
            }
        };
        match (kind, id) {
            ("change", "clock-sync") => {
                let sync = val("sync", get(props, "checked").unwrap_or("false"));
                tell(self.first("system-clock"), "set", Some(sync));
            }
            ("press", "clock-set") => self.open_time(out),
            ("press", "clock-zone") => self.open_zones(out),
            ("change", "language-choice") => {
                tell(
                    self.first("system-language"),
                    "set",
                    Some(val("language", value)),
                );
            }
            ("press", "vpn-import") => {
                self.errors.remove("vpn");
                choose("file-vpn", "VPN files:*.conf *.ovpn", out);
            }
            ("press", "user-picture") => choose("file-user", PICTURES, out),
            ("select" | "close", "file-vpn" | "file-user") => {
                out.batch(|em| em.destroy("file-dialog", id));
                let path = get(props, "paths").and_then(|p| p.lines().next());
                let Some(path) = path.filter(|_| kind == "select") else {
                    return true;
                };
                match id {
                    "file-vpn" => self.import(path, out),
                    _ => tell(self.own_account(), "set", Some(val("picture", path))),
                }
            }
            ("change", "user-name") => {
                let user = self.own_account();
                let old = user.map_or("", |u| text(u, "name"));
                if !value.trim().is_empty() && value != old {
                    tell(user, "set", Some(val("name", value)));
                }
            }
            ("press", id) if id.starts_with("default-") => {
                let printer = self.find(&id["default-".len()..]);
                tell(printer, "set", Some(val("default", "true")));
            }
            ("press", id) if id.starts_with("cancel-job") => {
                tell(self.find(&id["cancel-".len()..]), "cancel", None);
            }
            _ => return false,
        }
        true
    }

    /// Have NetworkManager take a file for a VPN.
    fn import(&mut self, path: &str, out: &SharedOut) {
        let Some(system) = self.first("network-system").map(|s| s.id.clone()) else {
            return;
        };
        let number = self.number();
        out.batch(|em| em.request("import", number, &system, &[val("path", path)]));
        self.asks.insert(number, Ask::Import);
    }

    /// The path of the picture of whoever uses this
    pub fn picture(&self) -> Option<&str> {
        let picture = text(self.own_account()?, "picture");
        (!picture.is_empty()).then_some(picture)
    }

    fn own_account(&self) -> Option<&Object> {
        self.all("user-account").into_iter().find(|u| is(u, "own"))
    }
}

fn draw_person(user: &Object, page: &mut Page, control: impl FnOnce(&mut Page)) {
    let id = local(user);
    plain_row(&format!("{id}-row"), page, |page| {
        let class = "w-full flex flex-row items-center gap-3";
        page.view(&format!("{id}-look"), class, |page| {
            match text(user, "picture") {
                "" => {
                    let names = "sf:person.crop.circle.fill fd:avatar-default";
                    icon(&format!("{id}-icon"), names, page);
                }
                path => {
                    let class = "flex-none rounded-full overflow-clip";
                    page.view(&format!("{id}-round"), class, |page| {
                        let props = [val("path", path), val("size", "40")];
                        page.put("thumbnail", &format!("{id}-picture"), &props);
                    });
                }
            }
            let (name, login) = (text(user, "name"), text(user, "login"));
            label(id, name, if name == login { "" } else { login }, page);
            control(page);
        });
    });
}

fn choose(id: &str, filters: &str, out: &SharedOut) {
    let props = [
        val("mode", "open"),
        val("parent", "settings"),
        val("filters", filters),
    ];
    out.batch(|em| em.upsert("file-dialog", id, &props));
}

/// What helps people to see and hear, and is also on other pages
pub fn draw_accessibility(look: &[Prop], keys: &[Prop], page: &mut Page) {
    looks::reading(look, page);
    card("access-input", "Input", page, |page| {
        if devices::on_desktop() && get(look, "pointer-theme") != Some("system") {
            let now = get(look, "pointer-size").and_then(|s| s.parse().ok());
            let now = now.unwrap_or(1.0);
            row(
                "pointer-size",
                "Pointer size",
                &looks::percent(now),
                page,
                |page| {
                    slider("pointer-size", pointer::SIZES, now, page);
                },
            );
        }
        row(
            "key-navigation-r",
            "Keyboard navigation",
            "",
            page,
            |page| {
                switch("key-navigation", has(keys, "keyboard-navigation"), page);
            },
        );
    });
}
