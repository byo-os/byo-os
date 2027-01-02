//! What the pages about the network look like.

use byo_kit::component::Installer;
use byo_kit::empty::{Empty, MIDDLE};
use byo_kit::form::{self, plain_row, row, select_as_wide};
use byo_kit::out::val;
use byo_kit::page::{Page, Part, cut, flag_if, shorten};
use byo_kit::{formats, help, tr};
use byo_network_firewall::{Connection, Incoming, Kind, Rule, Status, Zone, file_name};

use super::{App, Place};
use crate::draw::{SMALL, empty, loading, note, scrolling, verdict, when};
use crate::network::Add;

pub fn notice(app: &App) -> Vec<Part> {
    let mut all = Vec::new();
    // Translators: The verb: hide a message
    let button = Some(("dismiss", tr!("Dismiss")));
    if let Some(why) = &app.network.trouble {
        all.push(note(
            "net-trouble",
            tr!("The change couldn’t be made"),
            why,
            button,
        ));
    }
    all
}

/// Something that isn't installed
fn install(app: &App, installer: &Installer) -> Part {
    Part::new("view", "empty", |id, page| {
        page.view(id, MIDDLE, |page| {
            if let Some(name) = &app.network.state.installs {
                let title = tr!("Installing {name}…", name);
                let class = "text-lg font-semibold text-fg text-center";
                page.text("empty-title", &title, class);
                let props = [val("class", "w-full max-w-xs")];
                return page.put("progress-bar", "empty-bar", &props);
            }
            let trouble = &app.network.state.trouble;
            if !trouble.is_empty() {
                let class = "text-sm text-danger text-center max-w-md break-words";
                page.text("empty-trouble", trouble, class);
            }
            installer.shown().draw("", page);
        });
    })
}

pub fn middle(app: &mut App, page: &mut Page) {
    let instead = match app.place {
        _ if !app.network.is_there() => Some(empty(
            tr!("Firewall Unavailable"),
            tr!("The network firewall service isn’t running."),
        )),
        Place::Incoming => instead_of_incoming(app),
        _ => instead_of_apps(app),
    };
    if let Some(part) = instead {
        app.parts.items.clear();
        app.network.range = (0, 0);
        return app.parts.middle.update("middle", vec![part], page);
    }
    match app.place {
        Place::Incoming => {
            let parts = app.network.incoming().map(|i| incoming(app, i));
            let parts = with_help(app, parts.unwrap_or_default(), ALLOWING);
            scrolling(app, parts, page);
        }
        Place::Connections => connections(app, page),
        _ => {
            let parts = app_rules(app);
            let parts = with_help(app, parts, "help:rules#control-what-apps-connect-to");
            scrolling(app, parts, page);
        }
    }
}

/// The page about services and ports
pub const ALLOWING: &str = "help:rules#allow-a-connection-to-this-computer";

fn with_help(app: &App, mut parts: Vec<Part>, address: &str) -> Vec<Part> {
    parts.extend(app.opener.as_ref().map(|_| help::part("net-help", address)));
    parts
}

// What others may connect to

fn instead_of_incoming(app: &App) -> Option<Part> {
    let Some(incoming) = app.network.incoming() else {
        return Some(loading());
    };
    if incoming.kind == Kind::None {
        return Some(install(app, &app.network.firewalld));
    }
    if !incoming.trouble.is_empty() {
        let empty = Empty::new(tr!("The firewall’s rules couldn’t be loaded"))
            .note(&*incoming.trouble)
            .button("net-again", tr!("Try Again"), "primary");
        return Some(empty.part("empty"));
    }
    None
}

fn on_or_off(id: &str, is_on: bool, page: &mut Page) {
    let label = if is_on { tr!("On") } else { tr!("Off") };
    page.text(id, label, "text-sm text-fg-muted");
}

fn incoming(app: &App, of: &Incoming) -> Vec<Part> {
    let mut all = vec![Part::new("form-group", "net-main", |id, page| {
        form::card(id, "", page, |page| {
            if of.kind == Kind::Mac {
                return mac(of, page);
            }
            let by = if of.kind == Kind::Ufw {
                "ufw"
            } else {
                "firewalld"
            };
            let note = tr!("Managed by {by}", by);
            row("net-power", tr!("Firewall"), &note, page, |page| {
                let mut props = vec![
                    val("checked", of.is_on.to_string()),
                    val("events", "change"),
                ];
                flag_if(&mut props, "disabled", app.is_changing());
                page.put("switch", "net-power", &props);
            });
            if of.kind == Kind::Ufw {
                let label = tr!("Other incoming connections");
                row("net-otherwise", label, "", page, |page| {
                    let what = match of.otherwise.as_str() {
                        "allow" => tr!("Allowed"),
                        _ => tr!("Blocked"),
                    };
                    page.text("net-otherwise", what, "text-sm text-fg-muted");
                });
            }
            if !of.zone_names.is_empty() {
                let note = tr!("For networks that aren’t assigned to another zone");
                row("net-zone", tr!("Default zone"), note, page, |page| {
                    let names = of.zone_names.iter();
                    let options: Vec<_> = names.map(|n| format!("{n}={}", title(n))).collect();
                    let options = options.join("\n");
                    select_as_wide("net-zone", &options, &of.default_zone, "w-48", page);
                });
            }
        });
    })];
    // Those of ufw also count once it is on, but firewalld has none then.
    if of.kind == Kind::Firewalld && !of.is_on {
        return all;
    }
    for (i, zone) in of.zones.iter().enumerate() {
        all.push(zone_card(app, of, i, zone));
    }
    all
}

fn mac(of: &Incoming, page: &mut Page) {
    for (id, label, is_on) in [
        ("net-power", tr!("Firewall"), of.is_on),
        (
            "net-block",
            tr!("Block all incoming connections"),
            of.blocks_all,
        ),
        ("net-stealth", tr!("Stealth mode"), of.is_stealthy),
    ] {
        row(id, label, "", page, |page| on_or_off(id, is_on, page));
    }
    plain_row("net-settings-row", page, |page| {
        page.view("net-settings-box", "flex-1 flex-row justify-end", |page| {
            let props = [val("label", tr!("Open System Settings…"))];
            page.put("button", "net-settings", &props);
        });
    });
}

/// The names of zones are only in small letters, but some have several words.
fn title(zone: &str) -> String {
    let mut chars = zone.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn zone_card(app: &App, of: &Incoming, at: usize, zone: &Zone) -> Part {
    let heading = match (of.kind, zone.name.as_str()) {
        (Kind::Mac, _) => tr!("Apps").to_owned(),
        (_, "") => tr!("Rules").to_owned(),
        (_, name) => tr!("Allowed in the zone “{zone}”", zone = title(name)),
    };
    let networks = formats::list(&zone.interfaces);
    Part::new("form-group", format!("net-zone-{at}"), |id, page| {
        form::card_with_note(id, &heading, &cut(&networks, 200), page, |page| {
            if of.is_locked {
                let note = tr!("An administrator password is required.");
                return row("net-unlock", tr!("Your rules"), note, page, |page| {
                    let mut props = vec![val("label", tr!("Show Rules"))];
                    flag_if(&mut props, "disabled", app.is_changing());
                    page.put("button", "net-unlock", &props);
                });
            }
            for rule in &zone.rules {
                let key = app.network.key(&zone.name, &rule.what);
                rule_row(app, of.kind, key, rule, page);
            }
            if of.kind == Kind::Mac {
                if zone.rules.is_empty() {
                    let class = "text-sm text-fg-muted";
                    plain_row("net-none", page, |page| {
                        page.text("net-none-text", tr!("No Apps"), class)
                    });
                }
                return;
            }
            plain_row(&format!("net-add-row-{at}"), page, |page| {
                let mut props = vec![val("label", tr!("Allow Service or Port…"))];
                flag_if(&mut props, "disabled", !app.can_add());
                page.put("button", &format!("net-add-{at}"), &props);
            });
        });
    })
}

fn rule_row(app: &App, kind: Kind, key: usize, rule: &Rule, page: &mut Page) {
    let id = format!("net-allowed-{key}");
    // The label often says all of it.
    let note = match kind {
        Kind::Ufw => "",
        _ if rule.what.eq_ignore_ascii_case(&rule.label) => "",
        _ => &rule.what,
    };
    plain_row(&id, page, |page| {
        // All that firewalld has in its lists is allowed.
        if kind != Kind::Firewalld {
            verdict(&format!("{id}-verdict"), rule.allows, page);
        }
        form::label(&id, &cut(&rule.label, 200), &shorten(note, 100), page);
        if kind != Kind::Mac {
            let name = format!("“{}”", cut(&rule.label, 40));
            form::remove(&format!("net-remove-{key}"), &name, app.is_changing(), page);
        }
    });
}

/// What is in the sheet for something that should be allowed
pub fn form(app: &App, add: &Add) -> Vec<Part> {
    let of = match add.zone.as_str() {
        "" => tr!("For all networks").to_owned(),
        zone => tr!("In the zone “{zone}”", zone = title(zone)),
    };
    let mut all = vec![Part::new("text", "sheet-subject", |id, page| {
        page.text(id, &of, "text-base font-semibold text-fg");
    })];
    all.push(crate::fields::line(
        "net",
        "what",
        tr!("Service or port"),
        |_, page| {
            let id = add.input.id("net", "what");
            add.input.draw(&id, tr!("ssh or 8080/tcp"), "", page);
        },
    ));
    let suggested = app.network.suggestions();
    if !suggested.is_empty() {
        all.push(Part::new("view", "net-suggested", |id, page| {
            let class = "w-full shrink-0 flex-row flex-wrap gap-1.5 ps-[108px]";
            page.view(id, class, |page| {
                for (i, name) in suggested.iter().enumerate() {
                    let props = [val("label", *name), val("size", "sm")];
                    page.put("button", &format!("net-pick-{i}"), &props);
                }
            });
        }));
    }
    if let Some(mistake) = &add.mistake {
        all.push(Part::new("text", "sheet-mistake", |id, page| {
            let class = "w-full ps-[108px] text-xs break-words text-danger";
            page.text(id, mistake, class);
        }));
    }
    all
}

// What programs connect to

fn instead_of_apps(app: &App) -> Option<Part> {
    let apps = app.network.apps()?;
    match apps.status {
        Status::Missing => return Some(install(app, &app.network.opensnitch)),
        Status::Waits => {
            let mut empty = Empty::new(tr!("OpenSnitch Is Off"))
                .note(tr!("Turn it on to control what apps connect to."));
            if !app.is_changing() {
                empty = empty.button("net-start-apps", tr!("Turn On"), "primary");
            }
            return Some(empty.part("empty"));
        }
        Status::Taken => {
            let more = tr!("Quit the OpenSnitch app to see its connections and rules here.");
            return Some(empty(tr!("OpenSnitch Is Open"), more));
        }
        Status::Elsewhere => {
            let more = tr!("Its configuration has the address of another computer.");
            return Some(empty(tr!("OpenSnitch Is Managed Remotely"), more));
        }
        Status::Connected => {}
    }
    let (is_empty, title, more) = match app.place {
        Place::Connections => (
            app.network.connections(&app.query).is_empty(),
            tr!("No Connections"),
            tr!("Connections that apps make appear here."),
        ),
        _ => (
            app.network.app_rules(&app.query).is_empty(),
            tr!("No Rules"),
            tr!("Your answers to questions about connections appear here."),
        ),
    };
    is_empty.then(|| match app.query.trim() {
        "" => empty(title, more),
        query => empty(&tr!("No results for “{query}”", query = cut(query, 60)), ""),
    })
}

/// What a program is called in a list
fn program(path: &str) -> &str {
    match file_name(path) {
        // Translators: Stands in for the name of a program
        "" => tr!("Unknown"),
        name => name,
    }
}

fn result(of: &Connection) -> (&'static str, &'static str) {
    match of.is_allowed {
        true => (tr!("Allowed"), "text-success"),
        false => (tr!("Blocked"), "text-danger"),
    }
}

fn connections(app: &mut App, page: &mut Page) {
    let list = format!("net-list-{}", app.page);
    let is_narrow = app.is_narrow();
    let (program, server, result) = (tr!("App"), tr!("Server"), tr!("Result"));
    let columns = match is_narrow {
        true => format!("program={program} 100\nto={server}\nresult={result} 80"),
        false => format!(
            "program={program} 150\nto={server}\nresult={result} 90\ncount={} 60 right\ntime={} 80",
            // Translators: Column: how often something has happened
            tr!("Count"),
            tr!("Time")
        ),
    };
    let table = Part::new("list-view", list.clone(), |id, page| {
        let props = [
            val("columns", columns),
            val("item-height", crate::draw::row_height()),
            val("class", "w-full flex-1 min-h-0"),
        ];
        page.put("list-view", id, &props);
    });
    if !app.parts.middle.has(&list) {
        app.parts.items.clear();
    }
    app.parts.middle.update("middle", vec![table], page);
    let shown = app.network.connections(&app.query);
    let count = shown.len();
    let at = shown
        .iter()
        .position(|c| Some(c.number) == app.network.selected);
    let props = [
        val("count", count.to_string()),
        val("selected", at.map_or(String::new(), |i| i.to_string())),
    ];
    page.patch("list-view", &list, &props);
    let range = app.network.range;
    let range = range.0.min(count)..range.1.min(count);
    let items: Vec<Part> = range.map(|i| connection(i, shown[i], is_narrow)).collect();
    app.parts.items.update_in("list-view", &list, items, page);
}

fn connection(at: usize, of: &Connection, is_narrow: bool) -> Part {
    Part::new("list-item", format!("c-{at}"), |id, page| {
        page.put_with("list-item", id, &[val("index", at.to_string())], |page| {
            let mut cell = |slot: &str, text: &str, color: &str| {
                page.slot(slot, |page| {
                    let class = format!("text-sm truncate {color}");
                    page.text(&format!("{id}-{slot}"), text, &class);
                });
            };
            cell("program", program(&of.program), "text-fg");
            cell("to", &server(of), "text-fg");
            let (label, color) = result(of);
            cell("result", label, color);
            if !is_narrow {
                cell("count", &of.count.to_string(), "text-fg-muted");
                cell("time", &when(of.at), "text-fg-muted");
            }
        });
    })
}

/// Such as `example.com:443`, or without a port for protocols that have none
fn server(of: &Connection) -> String {
    let to = shorten(&of.to, 100);
    match (of.port, to.contains(':')) {
        (0, _) => to,
        // An address of IPv6
        (port, true) => format!("[{to}]:{port}"),
        (port, false) => format!("{to}:{port}"),
    }
}

/// What can be done about the connection that is selected
pub fn bottom(app: &App) -> Vec<Part> {
    let Some(of) = app.network.connection() else {
        return Vec::new();
    };
    // A rule that blocks something counts more than one that allows it, so that has to be changed instead.
    let button = match (of.is_allowed, of.rule.is_empty()) {
        (true, _) => Some(("net-decide", tr!("Always Deny"))),
        (false, true) => Some(("net-decide", tr!("Always Allow"))),
        (false, false) => None,
    };
    let what = format!("{} · {}", server(of), of.protocol.to_uppercase());
    let rule = match of.rule.as_str() {
        "" => tr!("No rule").to_owned(),
        name => tr!("Rule: {rule}", rule = cut(name, 120)),
    };
    vec![Part::new("view", "net-details", |id, page| {
        let class = "w-full flex-row items-center gap-3 px-4 pt-2.5 pb-safe-or-2 border-t border-line-faint \
                     bg-raised rounded-ee-concentric";
        page.view(id, class, |page| {
            let class = "flex-1 min-w-0 flex-col gap-0.5";
            page.view("net-details-text", class, |page| {
                let class = "w-full text-sm font-semibold text-fg truncate";
                page.text("net-details-program", program(&of.program), class);
                let small = format!("{SMALL} w-full break-words");
                if !of.program.is_empty() {
                    page.text("net-details-path", &shorten(&of.program, 200), &small);
                }
                page.text("net-details-what", &what, &small);
                page.text("net-details-rule", &rule, &small);
            });
            let mut put = |id: &str, label: &str, is_off: bool| {
                let mut props = vec![val("label", label), val("size", "sm")];
                flag_if(&mut props, "disabled", is_off);
                page.put("button", id, &props);
            };
            if !of.rule.is_empty() {
                put("net-show-rules", tr!("Show Rules"), false);
            }
            if let Some((id, label)) = button {
                put(id, label, app.is_changing());
            }
        });
    })]
}

fn app_rules(app: &App) -> Vec<Part> {
    let rules = app.network.app_rules(&app.query);
    vec![Part::new("form-group", "net-app-rules", |id, page| {
        form::card(id, "", page, |page| {
            for rule in rules {
                let key = app.network.key("", &rule.name);
                let id = format!("net-app-{key}");
                plain_row(&id, page, |page| {
                    verdict(&format!("{id}-verdict"), rule.allows, page);
                    let who = match rule.program.as_str() {
                        "" => tr!("Any app"),
                        path => program(path),
                    };
                    // Translators: {app} is the name of an app, and {details} such as “to example.org, on port 443”
                    let label = match rule.more.as_str() {
                        "" => who.to_owned(),
                        more => tr!("{app} {details}", app = who, details = cut(more, 200)),
                    };
                    let mut notes = Vec::new();
                    if !rule.program.is_empty() {
                        notes.push(shorten(&rule.program, 200));
                    }
                    if rule.is_temporary {
                        notes.push(tr!("Until restart").to_owned());
                    }
                    form::label(&id, &label, &notes.join(" · "), page);
                    let mut props = vec![
                        val("checked", rule.is_on.to_string()),
                        val("events", "change"),
                    ];
                    flag_if(&mut props, "disabled", app.is_changing());
                    page.put("switch", &format!("net-rule-{key}"), &props);
                    let name = tr!("Remove the rule for “{app}”", app = who);
                    form::remove_as(&format!("net-delete-{key}"), &name, app.is_changing(), page);
                });
            }
        });
    })]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn servers() {
        let of = |to: &str, port| {
            server(&Connection {
                to: to.into(),
                port,
                ..Connection::default()
            })
        };
        assert_eq!(of("example.com", 443), "example.com:443");
        assert_eq!(of("2001:db8::1", 53), "[2001:db8::1]:53");
        assert_eq!(of("192.0.2.1", 0), "192.0.2.1");
    }

    #[test]
    fn names_of_zones() {
        assert_eq!(title("public"), "Public");
        assert_eq!(title("FedoraWorkstation"), "FedoraWorkstation");
        assert_eq!(title(""), "");
    }
}
