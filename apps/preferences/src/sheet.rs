//! The sheet with the details of a network or device, and those for joining a network, for the time zone and for the time.
//! What is typed stays here until it is applied. Passwords are nowhere else, and gone with the sheet.

use std::collections::BTreeMap;

use byo::Prop;
use byo_kit::alert::{Alert, Answer};
use byo_kit::dialog::{Actions, Dialog};
use byo_kit::formats;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{SharedOut, flag, options, val};
use byo_kit::page::{Page, Part, Parts, flag_if};
use byo_kit::props::{get, has};
use byo_kit::tokens::Tokens;
use byo_kit::{tr, trc};
use jiff::civil;

use crate::hardware::{Hardware, explain};
use crate::networks::HELP_ADDRESSES;
use crate::parts::{button, card, row, select, switch, wide_row};
use crate::zones;

const SHEET: &str = "device-sheet";

/// How many time zones are shown, as more would only be in the way
const MOST: usize = 30;

/// What `?settings` has, and `?configure` wants
const SETTINGS: [&str; 8] = [
    "method", "address", "mask", "router", "method6", "dns", "search", "proxy",
];

/// Those that can have several things in them
const SEVERAL: [&str; 2] = ["dns", "search"];

#[derive(Debug, Clone, PartialEq)]
enum About {
    Network(String),
    /// One that wants a name as well as a password, or one that is hidden
    Join(Option<String>),
    Device(String),
    Zone,
    Time,
}

#[derive(Default)]
pub struct Sheet {
    about: Option<About>,
    title: String,
    /// What is in the fields, by their names
    fields: BTreeMap<String, String>,
    /// The same for those with several things in them
    tokens: BTreeMap<String, Tokens>,
    /// What `?settings` said
    old: Option<BTreeMap<String, String>>,
    error: String,
    /// The field that it is about
    wrong: String,
    is_busy: bool,
    parts: Parts,
}

/// What a request was for
pub enum Ask {
    Settings(String),
    Configure(String),
    Join,
    Import,
}

fn fact(id: &str, label: &str, value: &str, page: &mut Page) {
    if value.is_empty() {
        return;
    }
    // Long ones go below the label.
    let is_long = value.chars().count() > 30;
    let draw = |page: &mut Page| {
        // Addresses are often needed elsewhere.
        let props = [
            val("content", value.replace('\n', ", ")),
            val("class", "text-sm text-fg-muted text-end"),
            flag("selectable"),
        ];
        page.put("text", &format!("fact-{id}-value"), &props);
    };
    match is_long {
        true => wide_row(&format!("fact-{id}"), label, "", page, draw),
        false => row(&format!("fact-{id}"), label, "", page, draw),
    }
}

fn describe_security(network: &Object) -> &str {
    match text(network, "security") {
        "none" => tr!("None"),
        "open" => tr!("Encrypted, no password"),
        "wep" => tr!("WEP (insecure)"),
        "wpa2" => "WPA2",
        "wpa3" => "WPA3",
        "wpa2-wpa3" => "WPA2/WPA3",
        "enterprise" => tr!("WPA Enterprise"),
        _ => "",
    }
}

fn describe_signal(network: &Object) -> String {
    let Ok(percent) = text(network, "strength").parse::<f64>() else {
        return String::new();
    };
    let word = match percent {
        // Translators: The Wi-Fi signal
        ..35.0 => tr!("Weak"),
        // Translators: How strong a Wi-Fi signal is
        ..65.0 => tr!("Fair"),
        ..85.0 => tr!("Good"),
        // Translators: How strong a Wi-Fi signal is
        _ => tr!("Excellent"),
    };
    format!("{word} ({})", formats::percent(percent / 100.0))
}

/// What an `error` of the requests here means
fn describe_error(props: &[Prop]) -> &'static str {
    match (get(props, "error").unwrap_or_default(), get(props, "field")) {
        ("invalid", Some("address")) => tr!("The IP address isn’t valid"),
        ("invalid", Some("mask")) => tr!("The subnet mask isn’t valid"),
        ("invalid", Some("router")) => tr!("The router address isn’t valid"),
        ("invalid", Some("dns")) => tr!("DNS servers must be IP addresses"),
        ("invalid", Some("search")) => tr!("A search domain isn’t valid"),
        ("invalid", Some("proxy")) => {
            tr!("The proxy configuration must start with http:// or https://")
        }
        ("name", _) => tr!("The network name must have 1 to 32 characters"),
        ("login", _) => tr!("Enter your user name"),
        ("password", _) => tr!("Check the user name and password"),
        ("domain", _) => tr!("Enter the server’s domain, or turn off “Verify server”"),
        ("not-allowed", _) => tr!("You don’t have permission to change this network"),
        ("reverted", _) => {
            tr!("Couldn’t connect with these settings. The previous ones were restored.")
        }
        ("busy", _) => tr!("Confirm the previous change first"),
        (error @ ("timeout" | "not-supported"), _) => explain(error),
        _ => tr!("Couldn’t apply the changes"),
    }
}

impl Sheet {
    fn of(&self, name: &str) -> &str {
        self.fields.get(name).map_or("", String::as_str)
    }

    /// What someone has entered into a field that can have several things in it
    fn take(&mut self, name: &str, props: &[Prop]) {
        let tokens = self.tokens.entry(name.to_owned()).or_default();
        tokens.take(props);
        let all = tokens.join(", ");
        self.put(name, &all);
    }

    fn put(&mut self, name: &str, value: &str) {
        if self.wrong == name {
            self.wrong.clear();
        }
        self.fields.insert(name.to_owned(), value.to_owned());
    }

    fn is_changed(&self) -> bool {
        let old = self.old.as_ref();
        old.is_some_and(|old| SETTINGS.iter().any(|n| old.get(*n) != self.fields.get(*n)))
    }

    /// A row with a field in it
    fn field(&self, name: &str, label: &str, placeholder: &str, page: &mut Page) {
        // Two of them should be next to each other.
        let class = match SEVERAL.contains(&name) {
            true => "w-[280px] max-w-full",
            false => "w-[190px]",
        };
        wide_row(&format!("sheet-{name}-r"), label, "", page, |page| {
            let mut props = vec![
                val("placeholder", placeholder),
                val("aria-label", label),
                val("class", class),
                val("events", "input,change"),
                val("spelling", "off"),
            ];
            match name {
                "password" => props.push(val("purpose", "password")),
                name if SEVERAL.contains(&name) => {
                    let tokens = self.tokens.get(name);
                    props.push(val(
                        "values",
                        tokens.map_or_else(String::new, Tokens::values),
                    ));
                    props.push(val("separators", ",; "));
                }
                name => props.push(val("value", self.of(name))),
            }
            let format = match name {
                "address" | "router" => "ipv4",
                "mask" => "ipv4-mask",
                "dns" => "ipv4 ipv6",
                "search" | "domain" => "hostname",
                "proxy" => "url",
                _ => "",
            };
            props.extend((!format.is_empty()).then(|| val("format", format)));
            flag_if(&mut props, "invalid", self.wrong == name);
            let kind = match SEVERAL.contains(&name) {
                true => "token-field",
                false => "text-field",
            };
            page.put(kind, &format!("field-{name}"), &props);
        });
    }

    fn choice(&self, name: &str, label: &str, options: &str, page: &mut Page) {
        row(&format!("sheet-{name}-r"), label, "", page, |page| {
            select(&format!("field-{name}"), options, self.of(name), page);
        });
    }

    fn draw_settings(&self, page: &mut Page) {
        if self.old.is_none() {
            return;
        }
        card("sheet-ip", "TCP/IP", page, |page| {
            let ways = &options(&[
                ("auto", tr!("Automatic (DHCP)")),
                // Translators: Network addresses are entered by hand, instead of Automatic (DHCP)
                ("manual", tr!("Manual")),
                ("off", tr!("Off")),
            ]);
            self.choice("method", tr!("Configure IPv4"), ways, page);
            if self.of("method") == "manual" {
                self.field("address", tr!("IP address"), "192.168.1.20", page);
                self.field("mask", tr!("Subnet mask"), "255.255.255.0", page);
                self.field("router", tr!("Router"), "192.168.1.1", page);
            }
            // Another way than these two stays as it is.
            let options = match self.of("method6") {
                "other" => options(&[
                    ("auto", tr!("Automatic")),
                    ("off", tr!("Off")),
                    ("other", tr!("Other")),
                ]),
                _ => options(&[("auto", tr!("Automatic")), ("off", tr!("Off"))]),
            };
            self.choice("method6", tr!("Configure IPv6"), &options, page);
        });
        card("sheet-dns", tr!("DNS and proxy"), page, |page| {
            self.field("dns", tr!("DNS servers"), tr!("Automatic"), page);
            self.field("search", tr!("Search domains"), tr!("Automatic"), page);
            self.field("proxy", tr!("Proxy configuration URL"), tr!("None"), page);
        });
    }

    fn draw_join(&self, network: Option<&Object>, page: &mut Page) {
        card("sheet-join", "", page, |page| {
            if network.is_none() {
                self.field("name", tr!("Network name"), "", page);
                let options = &options(&[
                    ("none", tr!("None")),
                    ("wpa2", tr!("WPA2 Personal")),
                    ("wpa3", tr!("WPA3 Personal")),
                    ("enterprise", tr!("WPA2/WPA3 Enterprise")),
                ]);
                self.choice("security", tr!("Security"), options, page);
            }
            let is_enterprise = self.of("security") == "enterprise";
            if is_enterprise {
                self.choice(
                    "method",
                    tr!("Authentication"),
                    &options(&[("peap", "PEAP"), ("ttls", "TTLS")]),
                    page,
                );
                self.field("user", tr!("User name"), "", page);
            }
            if self.of("security") != "none" {
                self.field("password", tr!("Password"), "", page);
            }
            if is_enterprise {
                self.field(
                    "anonymous",
                    tr!("Anonymous identity"),
                    tr!("Optional"),
                    page,
                );
                let is_verified = self.of("verify") != "false";
                let note = match is_verified {
                    true => "",
                    false => tr!("Others could pretend to be this network and get your password"),
                };
                row("sheet-verify-r", tr!("Verify server"), note, page, |page| {
                    switch("field-verify", is_verified, page);
                });
                if is_verified {
                    self.field("domain", tr!("Server domain"), "example.com", page);
                }
            }
        });
    }

    fn draw_zones(&self, page: &mut Page) {
        card("sheet-zones", "", page, |page| {
            self.field("find", tr!("Closest city"), tr!("Search"), page);
            let query = self.of("find");
            if query.trim().is_empty() {
                return;
            }
            let found = zones::search(query, MOST);
            if found.is_empty() {
                return row("zones-none", tr!("No results"), "", page, |_| ());
            }
            for (i, zone) in found {
                row(
                    &format!("zone-{i}"),
                    &zone.city,
                    &zone.shown_country(),
                    page,
                    |page| {
                        button(&format!("zone-{i}"), tr!("Choose"), "default", page);
                    },
                );
            }
        });
    }
}

impl Hardware {
    fn sheet_object(&self) -> Option<&Object> {
        match self.sheet.about.as_ref()? {
            About::Network(id) | About::Device(id) | About::Join(Some(id)) => {
                let kinds = ["network", "bluetooth-device"];
                let mut all = kinds.iter().flat_map(|k| self.tree.objects_of_type(k));
                all.find(|o| o.id == *id)
            }
            _ => None,
        }
    }

    fn draw_sheet(&self, page: &mut Page) {
        let sheet = &self.sheet;
        let object = self.sheet_object();
        if !sheet.error.is_empty() {
            page.text("sheet-error", &sheet.error, "text-sm text-danger pb-3");
        }
        match (&sheet.about, object) {
            (Some(About::Network(_)), Some(network)) => self.draw_details(network, page),
            (Some(About::Device(_)), Some(device)) => {
                card("sheet-device", "", page, |page| {
                    sheet.field("name", tr!("Name"), "", page);
                    row(
                        "sheet-auto-r",
                        tr!("Connect automatically"),
                        "",
                        page,
                        |page| {
                            switch("field-auto", is(device, "auto"), page);
                        },
                    );
                });
                card("sheet-facts", "", page, |page| {
                    let battery = text(device, "battery");
                    let battery = match battery {
                        "" => String::new(),
                        battery => formats::percent(battery.parse().unwrap_or(0.0) / 100.0),
                    };
                    fact(
                        "type",
                        // Translators: The kind of device; not the verb
                        tr!("Type"),
                        kind_of_device(text(device, "looks")),
                        page,
                    );
                    fact("battery", tr!("Battery"), &battery, page);
                    fact("address", tr!("Address"), text(device, "address"), page);
                });
            }
            (Some(About::Join(_)), network) => sheet.draw_join(network, page),
            (Some(About::Zone), _) => sheet.draw_zones(page),
            (Some(About::Time), _) => {
                card("sheet-time", "", page, |page| {
                    sheet.field("date", tr!("Date"), "2026-01-31", page);
                    sheet.field("time", tr!("Time"), "14:30", page);
                });
            }
            _ => {}
        }
    }

    fn draw_details(&self, network: &Object, page: &mut Page) {
        let of = |name: &str| text(network, name);
        let is_wifi = of("kind") == "wifi";
        if is(network, "configurable") {
            card("sheet-options", "", page, |page| {
                row(
                    "sheet-auto-r",
                    tr!("Connect automatically"),
                    "",
                    page,
                    |page| {
                        switch("field-auto", is(network, "auto"), page);
                    },
                );
                if of("kind") != "vpn" {
                    let note = tr!("Apps can use less data on metered networks");
                    row(
                        "sheet-metered-r",
                        tr!("Metered network"),
                        note,
                        page,
                        |page| {
                            let options = &options(&[
                                ("auto", tr!("Automatic")),
                                ("yes", tr!("Yes")),
                                ("no", tr!("No")),
                            ]);
                            select("field-metered", options, of("metered-setting"), page);
                        },
                    );
                }
            });
        }
        card("sheet-facts", tr!("Connection"), page, |page| {
            let state = match of("state") {
                "connected" => tr!("Connected"),
                "connecting" => tr!("Connecting…"),
                "away" => tr!("Not in range"),
                "unplugged" => tr!("Cable unplugged"),
                _ => tr!("Not connected"),
            };
            fact("state", tr!("Status"), state, page);
            if is_wifi {
                // Translators: How strong the Wi-Fi signal is
                fact("signal", tr!("Signal"), &describe_signal(network), page);
                fact(
                    "security",
                    tr!("Security"),
                    describe_security(network),
                    page,
                );
            }
            let channel = match (of("channel"), of("band")) {
                ("", _) => String::new(),
                // Translators: The channel of a wireless network, and its frequency
                (channel, band) => tr!("{channel} ({band} GHz)", channel, band),
            };
            // Translators: The channel of a Wi-Fi network
            fact("channel", tr!("Channel"), &channel, page);
            let speed = match of("speed").parse::<f64>() {
                Ok(speed) if speed >= 1000.0 => {
                    tr!("{speed} Gbit/s", speed = formats::number(speed / 1000.0, 2))
                }
                Ok(speed) => tr!("{speed} Mbit/s", speed = formats::number(speed, 2)),
                Err(_) => String::new(),
            };
            fact("speed", tr!("Speed"), &speed, page);
            fact("address", tr!("IP address"), of("address"), page);
            fact("address6", tr!("IPv6 address"), of("address6"), page);
            fact("router", tr!("Router"), of("router"), page);
            fact("dns", tr!("DNS servers"), of("dns"), page);
            fact("search", tr!("Search domains"), of("search"), page);
            fact(
                "hardware",
                tr!("Hardware address"),
                of("hardware-address"),
                page,
            );
            // Translators: A network interface, such as eth0
            fact("interface", tr!("Interface"), of("interface"), page);
        });
        self.sheet.draw_settings(page);
    }

    fn actions(&self) -> Actions {
        let sheet = &self.sheet;
        let object = self.sheet_object();
        let forget = match (&sheet.about, object) {
            (Some(About::Network(_)), Some(n)) if is(n, "saved") && is(n, "configurable") => {
                match text(n, "kind") {
                    "vpn" => tr!("Remove VPN…"),
                    _ => tr!("Forget This Network…"),
                }
            }
            (Some(About::Device(_)), Some(_)) => tr!("Unpair…"),
            _ => "",
        };
        // Another question comes after it, so it looks like the others.
        let actions = Actions::new().when(!forget.is_empty(), |all| {
            all.danger("sheet-forget", forget).variant("default")
        });
        let has_addresses = matches!(sheet.about, Some(About::Network(_))) && sheet.old.is_some();
        let actions = actions.when(self.has_help && has_addresses, |all| {
            all.help("sheet-help", HELP_ADDRESSES)
        });
        let apply = match sheet.about {
            Some(About::Join(_)) => trc!("network", "Join"),
            Some(About::Device(_)) => tr!("Save"),
            Some(About::Time) => trc!("button", "Set"),
            Some(About::Network(_)) if sheet.old.is_some() => tr!("Apply"),
            _ => "",
        };
        let actions = match apply {
            "" => actions.confirm("sheet-cancel", tr!("Done")),
            _ => {
                let label = if sheet.is_busy {
                    tr!("Connecting…")
                } else {
                    apply
                };
                actions
                    .cancel("sheet-cancel", tr!("Cancel"))
                    .confirm("sheet-apply", label)
                    .disabled_if(sheet.is_busy)
            }
        };
        actions.all_with(&val("size", "sm"))
    }

    /// Draw what is new in it, if there is one.
    pub fn update_sheet(&mut self, page: &mut Page) {
        let Some(about) = &self.sheet.about else {
            return;
        };
        let is_gone = !matches!(about, About::Zone | About::Time | About::Join(None));
        if is_gone && self.sheet_object().is_none() {
            return self.close_sheet(page);
        }
        let part = |id: &str, class: &str, draw: &dyn Fn(&mut Page)| {
            Part::new("view", id, |id, page| page.view(id, class, draw))
        };
        let rows = part("sheet-all", "w-full shrink-0 flex flex-col", &|page| {
            self.draw_sheet(page);
        });
        // Both at once, as the window is as high as what is in it.
        let rows = Part::new("scroll-view", "sheet-rows-scroll", |_, page| {
            let class = "w-full flex-1 min-h-0";
            page.scroll_fit("sheet-rows", class, "flex-col", |page| rows.draw(page));
        });
        let dialog = Dialog::new("sheet-dialog", &self.sheet.title, self.actions());
        let dialog = dialog.fills().part(vec![rows]);
        self.sheet.parts.update("sheet-body", vec![dialog], page);
    }

    pub fn close_sheet(&mut self, page: &mut Page) {
        if std::mem::take(&mut self.sheet).about.is_some() {
            page.remove("app-window", SHEET);
        }
    }

    /// Without a height, it is as high as what is in it.
    fn open_sheet(
        &mut self,
        about: About,
        title: &str,
        (width, height): (&str, Option<&str>),
        out: &SharedOut,
    ) {
        let mut page = Page::new(());
        if self.sheet.about.is_some() {
            self.close_sheet(&mut page);
        }
        let window = [
            val("title", title),
            val("app-id", crate::APP),
            val("parent", "settings"),
            flag("sheet"),
            flag("modal"),
            val("width", width),
            height.map_or(flag("fit-height"), |height| val("height", height)),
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
            page.put("view", "sheet-body", &body);
        });
        page.send(out);
        self.sheet.about = Some(about);
        self.sheet.title = title.to_owned();
    }

    /// What is known about a network or a device
    pub fn open_details(&mut self, target: String, out: &SharedOut) {
        let Some(object) = self.find(target.rsplit(':').next().unwrap_or(&target)) else {
            return;
        };
        let name = text(object, "name").to_owned();
        if object.kind.as_type() == Some("bluetooth-device") {
            self.open_sheet(About::Device(target), &name, ("420", None), out);
            return self.sheet.put("name", &name);
        }
        let can = is(object, "configurable") && self.can("configure");
        let has_settings = can && text(object, "kind") != "vpn";
        self.open_sheet(About::Network(target.clone()), &name, ("440", None), out);
        if has_settings {
            let number = self.number();
            out.batch(|em| em.request("settings", number, &target, &[] as &[Prop]));
            self.asks.insert(number, Ask::Settings(target));
        }
    }

    /// For a network that is hidden, or `target`, which wants to know who one is
    pub fn open_join(&mut self, target: Option<String>, out: &SharedOut) {
        let network = target.as_ref().and_then(|t| {
            let network = self.find(t.rsplit(':').next().unwrap_or(t))?;
            Some(text(network, "name").to_owned())
        });
        let title = match &network {
            Some(name) => tr!("Join “{name}”", name),
            None => tr!("Join Other Network").to_owned(),
        };
        let security = if network.is_some() {
            "enterprise"
        } else {
            "wpa2"
        };
        self.open_sheet(About::Join(target), &title, ("440", None), out);
        self.sheet.put("security", security);
        self.sheet.put("method", "peap");
        self.sheet.put("verify", "true");
    }

    pub fn open_zones(&mut self, out: &SharedOut) {
        self.open_sheet(About::Zone, tr!("Time Zone"), ("420", Some("460")), out);
    }

    pub fn open_time(&mut self, out: &SharedOut) {
        self.open_sheet(About::Time, tr!("Set Date and Time"), ("380", None), out);
        let now = self
            .zone()
            .map(|zone| jiff::Timestamp::now().to_zoned(zone));
        let now = now.unwrap_or_else(jiff::Zoned::now);
        self.sheet
            .put("date", &now.strftime("%Y-%m-%d").to_string());
        self.sheet.put("time", &now.strftime("%H:%M").to_string());
    }

    /// The time zone of the computer. This program may have started with another one.
    pub fn zone(&self) -> Option<jiff::tz::TimeZone> {
        let clock = self.first("system-clock")?;
        jiff::tz::TimeZone::get(text(clock, "zone")).ok()
    }

    /// Answers to what a sheet has asked for
    pub fn answer_sheet(&mut self, ask: &Ask, props: &[Prop], out: &SharedOut) {
        let has_failed = get(props, "error").is_some();
        let mut page = Page::new(());
        match ask {
            Ask::Settings(target) => {
                let about = About::Network(target.clone());
                if self.sheet.about != Some(about) || has_failed {
                    return;
                }
                for name in SEVERAL {
                    let lines = get(props, name).unwrap_or_default().lines();
                    let tokens = Tokens::plain(lines.filter(|l| !l.is_empty()));
                    self.sheet.tokens.insert(name.to_owned(), tokens);
                }
                let all = SETTINGS.map(|name| {
                    let value = get(props, name).unwrap_or_default().replace('\n', ", ");
                    (name.to_owned(), value)
                });
                self.sheet.fields.extend(all);
                self.sheet.old = Some(self.sheet.fields.clone());
            }
            Ask::Configure(_) | Ask::Join if has_failed => {
                self.sheet.is_busy = false;
                self.sheet.error = describe_error(props).to_owned();
                get(props, "field")
                    .unwrap_or_default()
                    .clone_into(&mut self.sheet.wrong);
            }
            Ask::Join => self.close_sheet(&mut page),
            Ask::Configure(target) => {
                self.close_sheet(&mut page);
                if let Some(seconds) = get(props, "trial").and_then(|t| t.parse::<u32>().ok()) {
                    let name = target.rsplit(':').next().unwrap_or(target);
                    let text = tr!(
                        "The previous settings will be restored in {seconds} seconds unless you keep the new ones.",
                        seconds
                    );
                    Alert::new(tr!("Keep New Network Settings?"))
                        .text(&text)
                        // Translators: The button that keeps the new settings, instead of restoring the old ones
                        .button("keep", tr!("Keep"))
                        .button("cancel", trc!("settings", "Restore"))
                        .parent("settings")
                        .put(&format!("trial-{name}"), &mut page);
                    let delay = [val("delay", (seconds * 1000).to_string())];
                    page.put("timer", &format!("tried-{name}"), &delay);
                }
            }
            Ask::Import => {
                match get(props, "error") {
                    Some(error) => self.errors.insert("vpn".to_owned(), error.to_owned()),
                    None => self.errors.remove("vpn"),
                };
            }
        }
        page.send(out);
    }

    /// The error is what to say to people.
    fn apply(&mut self, out: &SharedOut) -> Result<(), &'static str> {
        let Some(about) = self.sheet.about.clone() else {
            return Ok(());
        };
        let mut page = Page::new(());
        match about {
            About::Network(target) => {
                if self.sheet.is_changed() {
                    let props = SETTINGS.map(|name| val(name, self.sheet.of(name)));
                    let number = self.number();
                    out.batch(|em| em.request("configure", number, &target, &props));
                    self.asks.insert(number, Ask::Configure(target));
                    self.sheet.is_busy = true;
                    return Ok(());
                }
                self.close_sheet(&mut page);
            }
            About::Join(target) => {
                let is_verified = self.sheet.of("verify") != "false";
                let names = [
                    "name",
                    "security",
                    "method",
                    "user",
                    "password",
                    "anonymous",
                    "domain",
                ];
                let names = names.into_iter().filter(|n| *n != "domain" || is_verified);
                let props = names.map(|name| val(name, self.sheet.of(name)));
                let mut props: Vec<Prop> = props.collect();
                props.extend((!is_verified).then(|| val("unverified", "true")));
                let (kind, target) = match (target, self.first("network-system")) {
                    (Some(target), _) => ("connect", target),
                    (None, Some(system)) => ("join", system.id.clone()),
                    (None, None) => return Err(tr!("Couldn’t join the network")),
                };
                let number = self.number();
                out.batch(|em| em.request(kind, number, &target, &props));
                self.asks.insert(number, Ask::Join);
                self.sheet.is_busy = true;
                return Ok(());
            }
            About::Device(target) => {
                let name = self.sheet.of("name").trim();
                let old = self.sheet_object().map_or("", |d| text(d, "name"));
                if name != old {
                    out.batch(|em| em.message("set", &target, &[val("name", name)]));
                }
                self.close_sheet(&mut page);
            }
            About::Time => {
                let time = read_time(self.sheet.of("date"), self.sheet.of("time"), self.zone());
                let time = time.ok_or(tr!("The date or time isn’t valid"))?;
                if let Some(clock) = self.first("system-clock") {
                    let props = [val("time", time.to_string())];
                    out.batch(|em| em.message("set", &clock.id, &props));
                }
                self.close_sheet(&mut page);
            }
            About::Zone => {}
        }
        page.send(out);
        Ok(())
    }

    /// Ask whether something should really be forgotten.
    fn ask_to_forget(&self, out: &SharedOut) {
        let Some(object) = self.sheet_object() else {
            return;
        };
        let name = text(object, "name");
        let is_device = object.kind.as_type() == Some("bluetooth-device");
        let (title, text, button) = match text(object, "kind") {
            _ if is_device => (
                tr!("Unpair"),
                tr!("To use it again, you’ll need to pair it again."),
                tr!("Unpair"),
            ),
            "vpn" => (
                tr!("Remove"),
                tr!("Its settings will be deleted."),
                tr!("Remove"),
            ),
            _ => (
                // Translators: Removes a saved Wi-Fi network
                tr!("Forget"),
                tr!("You’ll need the password to join this network again."),
                // Translators: Removes a saved Wi-Fi network
                tr!("Forget"),
            ),
        };
        let mut page = Page::new(());
        Alert::new(&format!("{title} “{name}”?"))
            .text(text)
            .danger("forget", button)
            .cancel()
            .parent(SHEET)
            .put("sheet-ask", &mut page);
        page.send(out);
    }

    /// Everything about a sheet. Returns whether it was that.
    pub fn sheet_event(&mut self, kind: &str, id: &str, props: &[Prop], out: &SharedOut) -> bool {
        let mut page = Page::new(());
        match (kind, id) {
            ("press", "join-hidden") => self.open_join(None, out),
            // The alert is answered, or nobody has said anything in time.
            ("press", id) if id.starts_with("trial-") => {
                let name = &id["trial-".len()..];
                page.remove("alert", id);
                page.remove("timer", &format!("tried-{name}"));
                let is_kept = Answer::of(props).button == "keep";
                if let Some(network) = self.find(name) {
                    page.message(if is_kept { "keep" } else { "revert" }, &network.id, &[]);
                }
            }
            ("fire", id) if id.starts_with("tried-") => {
                page.remove("timer", id);
                page.remove("alert", &format!("trial-{}", &id["tried-".len()..]));
            }
            _ if self.sheet.about.is_none() => return false,
            ("press", "sheet-cancel") | ("close", SHEET) => self.close_sheet(&mut page),
            ("keydown", "sheet-body") => match get(props, "key") {
                Some("Escape") => self.close_sheet(&mut page),
                _ => return false,
            },
            ("activate", SHEET) => {
                page.focus("sheet-body", get(props, "seat").unwrap_or_default());
            }
            ("configure", SHEET) => {
                let size = ["width", "height"].map(|name| Some(val(name, get(props, name)?)));
                let size: Vec<Prop> = size.into_iter().flatten().collect();
                page.patch("app-window", SHEET, &size);
            }
            ("press", "sheet-forget") => self.ask_to_forget(out),
            ("press", "sheet-ask") => {
                page.remove("alert", "sheet-ask");
                if Answer::of(props).button == "forget"
                    && let Some(id) = self.sheet_object().map(|o| o.id.clone())
                {
                    page.message("forget", &id, &[]);
                    self.close_sheet(&mut page);
                }
            }
            ("press", "sheet-apply") => self.try_to_apply(out),
            ("press", id) if id.starts_with("zone-") => {
                let zone = id["zone-".len()..].parse().ok().and_then(zones::get);
                if let (Some(zone), Some(clock)) = (zone, self.first("system-clock")) {
                    page.message("set", &clock.id, &[val("zone", &*zone.name)]);
                }
                self.close_sheet(&mut page);
            }
            // These are changed at once.
            ("change", "field-auto" | "field-metered") => {
                let value = get(props, "checked")
                    .or(get(props, "value"))
                    .unwrap_or_default();
                if let Some(object) = self.sheet_object() {
                    let name = &id["field-".len()..];
                    page.message("set", &object.id, &[val(name, value)]);
                }
            }
            ("input" | "change", "field-dns" | "field-search") => {
                self.sheet.take(&id["field-".len()..], props);
            }
            ("input" | "change", id) if id.starts_with("field-") => {
                let value = get(props, "checked").or(get(props, "value"));
                self.sheet
                    .put(&id["field-".len()..], value.unwrap_or_default());
                if has(props, "entered") && self.sheet.about != Some(About::Zone) {
                    self.try_to_apply(out);
                }
            }
            _ => return false,
        }
        page.send(out);
        true
    }

    fn try_to_apply(&mut self, out: &SharedOut) {
        if self.sheet.is_busy {
            return;
        }
        self.sheet.error.clear();
        self.sheet.wrong.clear();
        if let Err(error) = self.apply(out) {
            error.clone_into(&mut self.sheet.error);
        }
    }
}

fn kind_of_device(looks: &str) -> &'static str {
    match looks {
        l if l.contains("headset") => tr!("Headset"),
        l if l.contains("headphone") => tr!("Headphones"),
        // Translators: A loudspeaker, not a person
        "audio-card" | "audio-speakers" => tr!("Speaker"),
        "input-mouse" => tr!("Mouse"),
        "input-keyboard" => tr!("Keyboard"),
        "input-gaming" => tr!("Game controller"),
        // Translators: A graphics tablet with a pen, not a computer
        "input-tablet" => trc!("drawing", "Tablet"),
        "phone" => tr!("Phone"),
        "computer" => tr!("Computer"),
        "printer" => tr!("Printer"),
        "camera-photo" | "camera-video" => tr!("Camera"),
        _ => "",
    }
}

/// Seconds since 1970, for a date such as `2026-01-31` and a time such as `14:30`
fn read_time(date: &str, time: &str, zone: Option<jiff::tz::TimeZone>) -> Option<i64> {
    let date: civil::Date = date.trim().parse().ok()?;
    let time: civil::Time = time.trim().parse().ok()?;
    let zone = zone.unwrap_or_else(jiff::tz::TimeZone::system);
    let zoned = date.to_datetime(time).to_zoned(zone).ok()?;
    let seconds = zoned.timestamp().as_second();
    // The clock of a computer can't be before that.
    (seconds > 946_684_800).then_some(seconds)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times() {
        let utc = || Some(jiff::tz::TimeZone::UTC);
        assert_eq!(read_time("2026-01-31", "14:30", utc()), Some(1_769_869_800));
        assert_eq!(read_time("2026-02-31", "14:30", utc()), None);
        assert_eq!(read_time("2026-01-31", "25:00", utc()), None);
        assert_eq!(read_time("1980-01-31", "14:30", utc()), None);
    }
}
