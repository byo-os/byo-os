//! “Date and Time”, “Language and Region”, “Printers”, “Users”, “Storage” and “Accessibility”

use byo::Prop;
use byo_kit::formats::{self, Units, country_of};
use byo_kit::language;
use byo_kit::localized::numbers::Digits;
use byo_kit::localized::second::{self, Kind};
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, options, val};
use byo_kit::page::Page;
use byo_kit::props::{get, has};
use byo_kit::{tr, trc};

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

fn setting(id: &str, label: &str, name: &str, options: &str, settings: &Settings, page: &mut Page) {
    row(id, label, "", page, |page| {
        select(&format!("opt-{name}"), options, settings.get(name), page);
    });
}

/// How everything looks with what is chosen
fn example(now: &jiff::Zoned) -> String {
    let formats = formats::now();
    let time = formats::time(now, "%A, %-d %B %Y at %H:%M");
    let temperature = if formats.is_fahrenheit {
        "68 °F"
    } else {
        "20 °C"
    };
    let distance = match formats.units {
        Units::Metric => "5 km",
        Units::Us | Units::Uk => "3 mi",
    };
    let number = formats::number(1234.5, 1);
    let money = formats::money(1234.5, formats.currency);
    format!("{time} · {number} · {money} · {temperature} · {distance}")
}

/// What to call a locale such as `de_DE.UTF-8`
fn name_of_locale(locale: &str) -> String {
    let code = locale.split(['.', '@']).next().unwrap_or(locale);
    spelling::name_of(code)
}

/// The languages that our programs are translated to, each by its own name, and the chosen one if it isn't among them
fn languages(now: &str, auto: String) -> String {
    let mut all = byo_kit::localized::languages();
    // Text in the source
    all.push("en-US".to_owned());
    // Also before there is anything to read, as people can see how they are laid out
    all.extend(language::BETA.map(str::to_owned));
    if !matches!(now, "" | "auto") {
        all.push(now.to_owned());
    }
    let name = |code: &String| {
        let each = code.split(' ').map(|code| match code {
            code if language::is_beta(code) => {
                tr!("{language} (Beta)", language = language::own_name(code))
            }
            _ => language::own_name(code),
        });
        (each.collect::<Vec<_>>().join(", "), code.clone())
    };
    let mut all: Vec<_> = all.iter().map(name).collect();
    all.sort();
    all.dedup();
    let all = all.iter().map(|(name, code)| format!("\n{code}={name}"));
    format!("auto={auto}{}", all.collect::<String>())
}

fn or_auto(now: &str) -> &str {
    if now.is_empty() { "auto" } else { now }
}

/// What labels can also be in, next to the language that one has chosen
fn seconds(now: &str) -> String {
    let mut all = byo_kit::localized::languages();
    all.push("en".to_owned());
    all.extend(Some(now.to_owned()).filter(|l| !matches!(&**l, "" | "none")));
    let mut all: Vec<_> = all.iter().map(|l| (language::own_name(l), l)).collect();
    all.sort();
    all.dedup();
    let all = all.iter().map(|(name, code)| format!("\n{code}={name}"));
    options(&[("auto", tr!("Based on theme")), ("none", tr!("None"))]) + &all.collect::<String>()
}

/// How large the labels in the second language are, for each kind of control
fn draw_sizes(now: &str, page: &mut Page) {
    card("second", tr!("Second Language"), page, |page| {
        for kind in Kind::ALL {
            let label = match kind {
                Kind::Title => tr!("Window titles"),
                Kind::Group => tr!("Group titles"),
                Kind::Label => tr!("Labels of settings"),
                Kind::Sidebar => tr!("Sidebars"),
                Kind::Button => tr!("Buttons"),
                Kind::LargeButton => tr!("Large buttons"),
                Kind::Menu => tr!("Menus"),
            };
            let choices = options(&[
                ("none", tr!("Off")),
                ("xs", tr!("Small")),
                ("sm", tr!("Medium")),
                ("base", tr!("Large")),
                ("lg", tr!("Larger")),
                ("xl", tr!("Largest")),
            ]);
            let id = format!("second-size-{}", kind.name());
            row(&format!("{id}-r"), label, "", page, |page| {
                select(&id, &choices, second::size_in(now, kind), page);
            });
        }
    });
}

/// What can be instead of texts that the language doesn't have yet. Each of these is the whole setting, as that is a list.
fn instead(beta: &str, locale: &str) -> String {
    let country = match locale {
        "" | "auto" => country_of(&language::system()),
        chosen => country_of(chosen),
    };
    let usual = language::instead(beta, &country).unwrap_or("en");
    let auto = tr!(
        "Automatic ({language})",
        language = language::own_name(usual)
    );
    let mut all = byo_kit::localized::languages();
    all.push("en-US".to_owned());
    all.retain(|code| !language::is_beta(code));
    let mut all: Vec<_> = all
        .iter()
        .map(|code| (language::own_name(code), code))
        .collect();
    all.sort();
    let all = all
        .iter()
        .map(|(name, code)| format!("\n{beta} {code}={name}"));
    format!("{beta}={auto}{}", all.collect::<String>())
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
                        tr!("Set date and time automatically"),
                        "",
                        page,
                        |page| {
                            switch("clock-sync", is_automatic, page);
                        },
                    );
                }
                let now = jiff::Timestamp::now();
                let now = now.to_zoned(self.zone().unwrap_or_else(jiff::tz::TimeZone::system));
                let time = formats::time(&now, "%-d %B %Y at %H:%M");
                row("clock-time-r", tr!("Date and time"), &time, page, |page| {
                    if can_change && !is_automatic {
                        // Translators: A button to change the date and time
                        button("clock-set", tr!("Set…"), "default", page);
                    }
                });
                let zone = zones::describe(text(clock, "zone"));
                row("clock-zone-r", tr!("Time zone"), &zone, page, |page| {
                    if can_change {
                        button("clock-zone", tr!("Change…"), "default", page);
                    }
                });
            });
        }
        // The status bar of a phone only has the time.
        if devices::on_desktop() {
            card("clock-bar", tr!("Menu bar clock"), page, |page| {
                for (name, label) in [
                    ("panel-clock-weekday", tr!("Show day of the week")),
                    ("panel-clock-date", tr!("Show date")),
                    ("panel-clock-seconds", tr!("Show seconds")),
                ] {
                    row(&format!("{name}-r"), label, "", page, |page| {
                        switch(&format!("opt-{name}"), settings.is(name), page);
                    });
                }
            });
        }
        card("clock-formats", tr!("Formats"), page, |page| {
            let choices = &options(&[
                ("auto", tr!("Based on region")),
                ("24", tr!("24-hour")),
                ("12", tr!("12-hour")),
            ]);
            setting(
                "region-clock-r",
                tr!("Time format"),
                "region-clock",
                choices,
                settings,
                page,
            );
            let choices = &options(&[
                ("auto", tr!("Based on region")),
                ("monday", tr!("Monday")),
                ("sunday", tr!("Sunday")),
                ("saturday", tr!("Saturday")),
            ]);
            let name = "calendar-week-starts-on";
            setting(
                "week-r",
                tr!("First day of the week"),
                name,
                choices,
                settings,
                page,
            );
        });
        self.draw_host("clock", page);
    }

    pub fn draw_region(&self, settings: &Settings, page: &mut Page) {
        card("translations", tr!("Language"), page, |page| {
            let note = tr!("For BYO/OS and apps that follow it. They change right away");
            let now = settings.get("region-language");
            let first = now.split([' ', ',']).next();
            let beta = first.filter(|l| language::is_beta(l));
            let locale = settings.get("region-locale");
            row("region-language-r", tr!("Language"), note, page, |page| {
                let of_system = language::own_name(&language::system());
                let auto = tr!("Same as system ({language})", language = of_system);
                let now = beta.unwrap_or(now);
                select("opt-region-language", &languages(now, auto), now, page);
            });
            if let Some(beta) = beta {
                let note = tr!(
                    "The translation isn’t complete, and wasn’t checked by people who read it. Everything else is in this language"
                );
                row(
                    "missing-texts-r",
                    tr!("Missing texts"),
                    note,
                    page,
                    |page| {
                        select("missing-texts", &instead(beta, locale), now, page);
                    },
                );
            }
            let now = settings.get("appearance-second-language");
            let note =
                tr!("Shows labels in another language, too, such as one that you are learning");
            row(
                "second-language-r",
                tr!("Second language"),
                note,
                page,
                |page| {
                    select("second-language", &seconds(now), or_auto(now), page);
                },
            );
            let note = tr!(
                "For languages that are written from top to bottom, such as Mongolian. Some apps aren’t ready for it"
            );
            let label = tr!("Vertical layout (Beta)");
            row("region-vertical-r", label, note, page, |page| {
                let choices = options(&[
                    ("auto", tr!("Based on language")),
                    ("always", tr!("On")),
                    ("never", tr!("Off")),
                ]);
                let now = settings.get("region-vertical");
                select("opt-region-vertical", &choices, now, page);
            });
        });
        if !matches!(settings.get("appearance-second-language"), "" | "none") {
            draw_sizes(settings.get("appearance-second-language-for"), page);
        }
        if let Some(language) = self.first("system-language") {
            let now = text(language, "language");
            card("language", tr!("System"), page, |page| {
                let note = match is(language, "changeable") {
                    true => tr!("Changes take effect the next time you log in"),
                    false => "",
                };
                row(
                    "language-r",
                    tr!("Language of the system"),
                    note,
                    page,
                    |page| {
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
                    },
                );
            });
        }
        card("region", tr!("Region"), page, |page| {
            let mut choices = options(&[("auto", tr!("Based on language"))]);
            for (code, name) in zones::shown_countries() {
                choices += &format!("\n{ANY}{code}={name}");
            }
            let now = match settings.get("region-locale") {
                "auto" | "" => "auto".to_owned(),
                locale => format!("{ANY}{}", country_of(locale)),
            };
            let note = example(&jiff::Zoned::now());
            row("region-locale-r", tr!("Region"), &note, page, |page| {
                select("opt-region-locale", &choices, &now, page);
            });
            let choices = &options(&[
                ("auto", tr!("Based on region")),
                ("day-first", tr!("Day first")),
                ("month-first", tr!("Month first")),
            ]);
            setting(
                "region-date-r",
                tr!("Date format"),
                "region-date",
                choices,
                settings,
                page,
            );
            let mut all = vec![("auto", tr!("Based on language"))];
            all.extend(formats::SHORT_DATES.map(|(look, _)| (look, look)));
            let (id, label) = ("region-short-date-r", tr!("Short dates"));
            setting(
                id,
                label,
                "region-short-date",
                &options(&all),
                settings,
                page,
            );
            let mut all = vec![("auto", tr!("Based on language"))];
            all.extend(formats::NUMBERS.map(|look| (look, look)));
            let (id, label) = ("region-numbers-r", tr!("Numbers"));
            setting(id, label, "region-numbers", &options(&all), settings, page);
            let code = byo_kit::localized::code();
            let own = formats::now().numbers.digits(Digits::Native, &code);
            if own.zero != '0' {
                let own = own.shape("123");
                let all = [
                    ("auto", tr!("Based on language")),
                    ("latin", "123"),
                    ("native", &*own),
                ];
                let (id, label) = ("region-digits-r", tr!("Digits"));
                setting(id, label, "region-digits", &options(&all), settings, page);
            }
            let mut all: Vec<_> = formats::currencies()
                .map(|c| (language::currency(c), c))
                .collect();
            all.sort();
            let all = all
                .iter()
                .map(|(name, code)| format!("\n{code}={name} ({code})"));
            let all = options(&[("auto", tr!("Based on region"))]) + &all.collect::<String>();
            let (id, label) = ("region-currency-r", tr!("Currency"));
            setting(id, label, "region-currency", &all, settings, page);
            let choices = &options(&[
                ("auto", tr!("Based on region")),
                ("c", tr!("Celsius")),
                ("f", tr!("Fahrenheit")),
            ]);
            let name = "region-temperature";
            setting(
                "region-temperature-r",
                tr!("Temperature"),
                name,
                choices,
                settings,
                page,
            );
            let choices = &options(&[
                ("auto", tr!("Based on region")),
                // Translators: Units such as kilometers
                ("metric", tr!("Metric")),
                ("us", tr!("US")),
                ("uk", tr!("UK")),
            ]);
            setting(
                "region-units-r",
                tr!("Measurement units"),
                "region-units",
                choices,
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
                let note = tr!("Printers on your network appear automatically");
                row(
                    "printers-none",
                    tr!("No printers found"),
                    note,
                    page,
                    |_| (),
                );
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
                "printing" => tr!("Printing"),
                "paused" => tr!("Paused"),
                // Translators: The state of a printer
                _ => tr!("Ready"),
            };
            let place = text(printer, "place");
            let notes = [if is_default { tr!("Default") } else { "" }, state, place];
            let notes: Vec<_> = notes.into_iter().filter(|n| !n.is_empty()).collect();
            let names = "sf:printer.fill fd:printer";
            card(&format!("{id}-all"), "", page, |page| {
                let (label, note) = (text(printer, "name"), notes.join(" · "));
                row_with_icon(id, names, label, &note, page, |page| {
                    if !is_default {
                        button(
                            &format!("default-{id}"),
                            tr!("Set as Default"),
                            "default",
                            page,
                        );
                    }
                });
                for job in own {
                    let id = local(job);
                    let label = tr!("Document from {name}", name = text(job, "user"));
                    let bytes: u64 = text(job, "size").parse().unwrap_or(0);
                    let note = formats::bytes(bytes);
                    row(id, &label, &note, page, |page| {
                        button(
                            &format!("cancel-{id}"),
                            tr!("Cancel Printing"),
                            "ghost",
                            page,
                        );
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
            card("user", tr!("My account"), page, |page| {
                draw_person(user, page, |page| {
                    if can_change {
                        button("user-picture", tr!("Change Picture…"), "default", page);
                    }
                });
                if can_change {
                    row("user-name-r", tr!("Full name"), "", page, |page| {
                        let props = [
                            val("value", text(user, "name")),
                            val("aria-label", tr!("Full name")),
                            val("class", "w-[190px]"),
                            val("events", "change"),
                        ];
                        page.put("text-field", "user-name", &props);
                    });
                }
            });
        }
        if !others.is_empty() {
            card("users", tr!("Other users"), page, |page| {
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
                tr!("See what takes up space"),
                "",
                page,
                |page| {
                    button("launch-disk-usage", tr!("Open Disk Usage"), "default", page);
                },
            );
            row(
                "storage-disks",
                tr!("Manage disks and volumes"),
                "",
                page,
                |page| {
                    button(
                        "launch-disk-utility",
                        tr!("Open Disk Utility"),
                        "default",
                        page,
                    );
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
                row("host-r", tr!("More options"), "", page, |page| {
                    let label = tr!("Open System Settings");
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
                let filter = format!("{}:*.conf *.ovpn", tr!("VPN files"));
                choose("file-vpn", &filter, out);
            }
            ("press", "user-picture") => {
                let filter = format!("{}:*.png *.jpg *.jpeg", tr!("Images"));
                choose("file-user", &filter, out);
            }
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
    card(
        "access-input",
        trc!("keyboard and mouse", "Input"),
        page,
        |page| {
            if devices::on_desktop() && get(look, "pointer-theme") != Some("system") {
                let now = get(look, "pointer-size").and_then(|s| s.parse().ok());
                let now = now.unwrap_or(1.0);
                row(
                    "pointer-size",
                    tr!("Pointer size"),
                    &looks::percent(now),
                    page,
                    |page| {
                        slider("pointer-size", pointer::SIZES, now, page);
                    },
                );
            }
            row(
                "key-navigation-r",
                tr!("Keyboard navigation"),
                "",
                page,
                |page| {
                    switch("key-navigation", has(keys, "keyboard-navigation"), page);
                },
            );
        },
    );
}
