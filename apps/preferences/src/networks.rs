//! “Wi-Fi” and “Network”: lists of them. What there is to say about one is in a sheet, see `sheet.rs`.

use byo_kit::find::simplify;
use byo_kit::objects::{Object, is, text};
use byo_kit::out::{flag, val};
use byo_kit::page::Page;
use byo_kit::tr;

use crate::hardware::{Hardware, local};
use crate::parts::{button, card, icon, label, plain_row, row, row_with_icon, switch};

/// With more than this many, there is a field to search in.
const FEW: usize = 8;

/// The page about networks
const HELP: &str = "help:preferences#connect-to-a-network";
/// The one about addresses and so on, for the sheet
pub const HELP_ADDRESSES: &str = "help:preferences#set-a-network-address-yourself";

impl Hardware {
    fn of_kind(&self, kind: &str) -> Vec<&Object> {
        let mut all = self.all("network");
        all.retain(|n| text(n, "kind") == kind);
        all
    }

    /// Whether NetworkManager can do something, such as `join`
    pub fn can(&self, what: &str) -> bool {
        self.first("network-system").is_some_and(|s| is(s, what))
    }

    pub fn draw_wifi(&self, page: &mut Page) {
        let Some(wifi) = self.radio("wifi") else {
            return;
        };
        let is_on = is(wifi, "on");
        let mut all = self.of_kind("wifi");
        all.sort_by_key(|n| -text(n, "strength").parse::<i32>().unwrap_or(0));
        let is_used = |n: &&Object| matches!(text(n, "state"), "connected" | "connecting");
        let (used, others): (Vec<_>, Vec<_>) = all.into_iter().partition(is_used);
        let has_many = others.len() > FEW;
        let query = simplify(self.query.trim());
        let is_found = |n: &&Object| simplify(text(n, "name")).contains(&query);
        let others = others.into_iter().filter(is_found);
        let (away, near): (Vec<_>, Vec<_>) = others.partition(|n| text(n, "state") == "away");
        let (known, new): (Vec<_>, Vec<_>) = near.into_iter().partition(|n| is(n, "saved"));

        card("wifi", "", page, |page| {
            let names = "sf:wifi fd:network-wireless";
            let note = match (is_on, used.is_empty()) {
                (true, true) => tr!("Not connected"),
                _ => "",
            };
            row_with_icon("wifi-main", names, "Wi-Fi", note, page, |page| {
                switch("radio-wifi", is_on, page);
            });
            for network in &used {
                self.draw_network(network, page);
            }
        });
        if !is_on {
            return;
        }
        if has_many {
            let props = [
                val("placeholder", tr!("Search networks")),
                val("purpose", "search"),
                val("aria-label", tr!("Search networks")),
                val("spelling", "off"),
                val("events", "input"),
                val("class", "w-full mb-3"),
            ];
            page.put("text-field", "wifi-find", &props);
        }
        if !(known.is_empty() && away.is_empty()) {
            card("known", tr!("Known networks"), page, |page| {
                for network in &known {
                    self.draw_network(network, page);
                }
                // Who travels has a lot of them.
                if self.has_all || !query.is_empty() {
                    for network in &away {
                        self.draw_network(network, page);
                    }
                } else if !away.is_empty() {
                    let label = tr!("Networks out of range");
                    let count = away.len().to_string();
                    row("wifi-away", label, &count, page, |page| {
                        button("wifi-all", tr!("Show"), "default", page);
                    });
                }
            });
        }
        let can_join = self.can("join");
        if new.is_empty() && !can_join {
            return;
        }
        card("others", tr!("Other networks"), page, |page| {
            for network in &new {
                self.draw_network(network, page);
            }
            if can_join {
                row("wifi-other", tr!("Hidden network"), "", page, |page| {
                    button("join-hidden", tr!("Join Other Network…"), "default", page);
                });
            }
        });
        self.draw_help(page);
    }

    fn draw_help(&self, page: &mut Page) {
        if self.has_help {
            byo_kit::help::line("network-help", HELP, page);
        }
    }

    pub fn draw_networks(&self, page: &mut Page) {
        let wired = self.of_kind("wired");
        if !wired.is_empty() {
            card("wired", tr!("Ethernet"), page, |page| {
                for network in wired {
                    self.draw_network(network, page);
                }
            });
        }
        let vpns = self.of_kind("vpn");
        let can_import = self.can("import");
        if !vpns.is_empty() || can_import {
            card("vpn", "VPN", page, |page| {
                for network in vpns {
                    self.draw_network(network, page);
                }
                if can_import {
                    let error = self.errors.get("vpn").map_or("", |e| explain_import(e));
                    let note = match error {
                        "" => tr!("WireGuard or OpenVPN"),
                        error => error,
                    };
                    row("vpn-import-r", tr!("Add from file"), note, page, |page| {
                        button("vpn-import", tr!("Import…"), "default", page);
                    });
                }
            });
        }
        self.draw_help(page);
    }

    fn draw_network(&self, network: &Object, page: &mut Page) {
        let id = local(network);
        let state = text(network, "state");
        let is_wifi = text(network, "kind") == "wifi";
        let note = match state {
            "connected" => tr!("Connected"),
            "connecting" => tr!("Connecting…"),
            "away" => tr!("Not in range"),
            "unplugged" => tr!("Cable unplugged"),
            _ if !is_wifi || is(network, "secure") => "",
            _ if text(network, "security") == "open" => "",
            _ => tr!("Unsecured: others can see unencrypted data"),
        };
        let strength: f64 = text(network, "strength").parse().unwrap_or(100.0);
        let names = match text(network, "kind") {
            "wired" => "sf:cable.connector fd:network-wired",
            "vpn" => "sf:network.badge.shield.half.filled sf:lock.fill fd:network-vpn",
            _ if is(network, "secure") => "sf:wifi fd:network-wireless-encrypted",
            _ => "sf:wifi fd:network-wireless",
        };
        let note = self.note(network, note.to_owned());
        // Weak ones are fainter.
        let class = match strength {
            _ if state == "away" => "opacity-40",
            ..35.0 => "opacity-40",
            ..65.0 => "opacity-70",
            _ => "",
        };
        // On macOS, only VPNs can be connected from here.
        let can_connect = (!is_wifi && is(network, "saved")) || self.can("configure");
        let has_details = is(network, "configurable") || !text(network, "interface").is_empty();
        plain_row(&format!("{id}-row"), page, |page| {
            page.view(&format!("{id}-look"), "w-full flex flex-col", |page| {
                let class_of_row = "w-full flex flex-row items-center gap-3";
                page.view(&format!("{id}-thing"), class_of_row, |page| {
                    let class = format!("flex-none {class}");
                    page.view(&format!("{id}-faint"), &class, |page| {
                        icon(&format!("{id}-icon"), names, page);
                    });
                    label(id, text(network, "name"), &note, page);
                    if is_wifi && is(network, "secure") {
                        let props = [
                            val("name", "sf:lock.fill fd:network-wireless-encrypted"),
                            val("size", "16"),
                            val("class", "flex-none opacity-70"),
                        ];
                        page.put("icon", &format!("{id}-lock"), &props);
                    }
                    if state == "connecting" || self.waits_for(network) {
                        // There is no space for it on a phone, and the note says it, too.
                        let small = [val("size", "sm"), val("class", "flex-none phone:hidden")];
                        page.put("spinner", &format!("{id}-wait"), &small);
                    }
                    if has_details {
                        button(&format!("details-{id}"), tr!("Details…"), "default", page);
                    }
                    match state {
                        _ if !can_connect => {}
                        "available" => {
                            button(&format!("connect-{id}"), tr!("Connect"), "default", page)
                        }
                        "connected" | "connecting" => {
                            button(
                                &format!("disconnect-{id}"),
                                tr!("Disconnect"),
                                "default",
                                page,
                            );
                        }
                        _ => {}
                    }
                });
                let is_asked = self.asking.as_ref().is_some_and(|(a, _)| *a == network.id);
                if is_asked {
                    let class = "w-full flex flex-row items-center gap-2 pt-3";
                    page.view(&format!("{id}-ask"), class, |page| {
                        let props = [
                            val("placeholder", tr!("Password")),
                            val("purpose", "password"),
                            val("class", "flex-1"),
                            val("events", "input,change"),
                            flag("autofocus"),
                        ];
                        page.put("text-field", &format!("password-{id}"), &props);
                        button(&format!("cancel-{id}"), tr!("Cancel"), "default", page);
                        button(&format!("join-{id}"), tr!("Connect"), "primary", page);
                    });
                }
            });
        });
    }
}

/// Why a file for a VPN can't be used
fn explain_import(error: &str) -> &'static str {
    match error {
        "file" => tr!("This isn’t a WireGuard or OpenVPN file"),
        "file-name" => {
            tr!("Rename the file first: up to 15 letters, digits and dashes, followed by .conf")
        }
        "plugin" => tr!("Support for this type of VPN isn’t installed"),
        "not-supported" => tr!("VPN files can’t be imported on this computer"),
        _ => tr!("Couldn’t import the file"),
    }
}
