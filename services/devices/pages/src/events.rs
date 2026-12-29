//! What someone does on a page or in a sheet. IDs come without the `dp-` that all of ours have.

use super::*;

impl Pages {
    pub(crate) fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        let seat = get(props, "seat").unwrap_or_default();
        match (id, kind) {
            ("ask", "press") => self.answered(Answer::of(props)),
            ("sheet", "close") => self.close_sheet(),
            ("sheet", "configure") => {
                let mut drawn = std::mem::take(&mut self.drawn);
                self.page(|page| drawn.configure(props, page));
                self.drawn = drawn;
            }
            ("sheet-head" | "sheet-main", "resize") => {
                self.ask("dp-sheet-body", "measure", &[flag("fit")], Asked::Height);
            }
            ("sheet-body", "keydown") => match get(props, "key") {
                Some("Escape") => self.close_sheet(),
                // Nobody should agree to a new device by accident.
                Some("Enter") if self.sheet.is_some() => self.next_step(seat),
                _ => return false,
            },
            ("save", "select") => {
                let path = get(props, "paths").unwrap_or_default().to_owned();
                self.save_kit(path.lines().next().unwrap_or_default());
            }
            ("save", "close") | ("print", "print" | "close") => self.end_paper(),
            ("kit", "select" | "close") => {
                let paths = get(props, "paths").filter(|_| kind == "select");
                let path = paths.and_then(|p| p.lines().next()).unwrap_or_default();
                self.open_kit(path);
            }
            ("scan", "found") => self.scanned(get(props, "text").unwrap_or_default()),
            ("files", "select" | "close") => {
                self.page(|page| page.remove("file-dialog", "dp-files"));
                let paths = get(props, "paths").unwrap_or_default();
                let (Some(device), "select") = (self.sending.take(), kind) else {
                    return true;
                };
                let action = actions::find("send");
                if let Some(action) = action.filter(|_| !paths.is_empty()) {
                    return self.do_with(action, &device, paths);
                }
            }
            (_, "change" | "input") => return self.change(id, props),
            (_, "press" | "activate") => return self.press(id, seat),
            _ => return false,
        }
        true
    }

    pub(crate) fn change(&mut self, id: &str, props: &[Prop]) -> bool {
        let value = get(props, "value").unwrap_or_default();
        let is_on = get(props, "checked") == Some("true");
        match id {
            "pause" => self.pause(is_on),
            "passphrase-when" => {
                if !draw::WHEN.iter().any(|w| w.0 == value) {
                    return false;
                }
                let props = [val("ask", value)];
                let title = "Can’t change when the passphrase is asked for";
                self.ask(LINK, "remote-access", &props, Asked::Other(title));
            }
            "lasts" => {
                self.hours = value
                    .parse()
                    .ok()
                    .filter(|h| (0..=366 * 24).contains(h))
                    .unwrap_or(0);
                self.draw();
            }
            "who" => {
                self.is_for_children = value == "children" && self.children().is_some();
                self.draw();
            }
            "recovery-wait" => {
                let days = value.parse().ok().filter(|d| model::WAITS.contains(d));
                let Some(days) = days else {
                    return false;
                };
                self.choose_wait(days);
            }
            "level" => return self.choose_level(value),
            "member-role" => {
                if let Some(Sheet::Member(joining)) = &mut self.sheet {
                    let Some(role) = family::role(value).filter(|r| r.name != "organizer") else {
                        return false;
                    };
                    role.name.clone_into(&mut joining.role);
                }
                self.draw();
            }
            "member-who" => {
                if let Some(Sheet::Member(joining)) = &mut self.sheet {
                    let people = self.model.could_join(&joining.group);
                    let person = value.parse().ok().and_then(|at: usize| people.get(at));
                    joining.person = person.map(|p| p.id.clone()).unwrap_or_default();
                }
                self.draw();
            }
            "member-trusted" => {
                if let Some(Sheet::Member(joining)) = &mut self.sheet {
                    joining.is_trusted = is_on;
                }
                self.draw();
            }
            "guest-until" => {
                if let Some(Sheet::Guest { is_tomorrow, .. }) = &mut self.sheet {
                    *is_tomorrow = value == "tomorrow";
                }
                self.draw();
            }
            "child-manage" => {
                if let Some(Sheet::Pair(pair)) = &mut self.sheet {
                    pair.is_managed = is_on;
                }
                self.draw();
            }
            "server-kind" => {
                if let Some(Sheet::Server { has_one, error, .. }) = &mut self.sheet {
                    *has_one = value == "server";
                    error.clear();
                }
                self.draw();
            }
            _ => {
                if let Some(feature) = id.strip_prefix("grant-") {
                    return self.choose_grant(feature, value);
                }
                if let Some(feature) = id.strip_prefix("may-") {
                    return self.check(feature, is_on);
                }
                if let Some(feature) = id.strip_prefix("can-") {
                    return self.choose_may(feature, is_on);
                }
                if let Some(at) = index_of(id, "notices-") {
                    return self.choose_notices(at, is_on);
                }
                if let Some(what) = id.strip_prefix("limit-") {
                    return self.choose_limit(what, value);
                }
                if let Some(name) = id.strip_prefix("guest-") {
                    let feature = sheets::FOR_GUESTS.iter().find(|f| f.0 == name);
                    let (Some(feature), Some(Sheet::Guest { features, .. })) =
                        (feature, &mut self.sheet)
                    else {
                        return false;
                    };
                    features.retain(|f| *f != feature.0);
                    if is_on {
                        features.push(feature.0);
                    }
                    self.draw();
                    return true;
                }
                if let Some(at) = index_of(id, "known-") {
                    return self.make_known(at, is_on);
                }
                if let Some(at) = index_of(id, "managed-") {
                    return self.select(at, is_on);
                }
                if let Some(at) = index_of(id, "role-") {
                    return self.choose_role(at, value);
                }
                if let Some(at) = index_of(id, "in-group-") {
                    return self.put_into_group(at, is_on);
                }
                return match id.strip_prefix("in-") {
                    Some(field) => self.typed(field, value),
                    None => false,
                };
            }
        }
        true
    }

    /// A checkbox for what an own device may do from the beginning
    fn check(&mut self, feature: &str, is_on: bool) -> bool {
        let allow = match &mut self.sheet {
            Some(Sheet::Pair(pair)) => &mut pair.allow,
            Some(Sheet::Confirm { allow, .. }) => allow,
            _ => return false,
        };
        let Some((name, _)) = sheets::MAY.iter().find(|m| m.0 == feature) else {
            return false;
        };
        allow.retain(|a| a != name);
        if is_on {
            allow.push(*name);
        }
        self.draw();
        true
    }

    pub(crate) fn press(&mut self, id: &str, seat: &str) -> bool {
        if let Some(at) = index_of(id, "choose-") {
            return self.choose_contact(at);
        }
        if let Some(at) = index_of(id, "old-") {
            return self.replace(at);
        }
        if let Some(at) = index_of(id, "refused-") {
            return self.reconsider(at);
        }
        if let Some(at) = index_of(id, "refuse-change-") {
            return self.refuse_change(at);
        }
        if let Some(at) = index_of(id, "pass-") {
            return self.pass(at, false);
        }
        if let Some(at) = index_of(id, "end-pass-") {
            return self.pass(at, true);
        }
        if let Some(at) = index_of(id, "helper-") {
            return self.ask_helper(at);
        }
        if let Some(at) = index_of(id, "stop-help-") {
            let Some(help) = self.model.help.get(at).map(|h| h.id.clone()) else {
                return false;
            };
            let title = "Can’t stop the session";
            self.ask(
                LINK,
                "end-help",
                &[val("session", help)],
                Asked::Other(title),
            );
            return true;
        }
        if let Some(at) = index_of(id, "manager-") {
            return self.allow_management(at);
        }
        if let Some(at) = index_of(id, "forbid-") {
            return self.forbid_management(at);
        }
        if let Some(at) = index_of(id, "expel-") {
            return self.expel(at);
        }
        if let Some(at) = index_of(id, "yes-") {
            return self.answer_request(at, true);
        }
        if let Some(at) = index_of(id, "no-") {
            return self.answer_request(at, false);
        }
        if let Some(at) = index_of(id, "trust-") {
            return self.trust(at);
        }
        if let Some(at) = index_of(id, "distrust-") {
            return self.distrust(at);
        }
        if let Some(at) = index_of(id, "near-") {
            let device = self.model.nearby.get(at).map(|(id, ..)| id.clone());
            if let Some(device) = device {
                self.join("device", &device);
                return true;
            }
            return false;
        }
        if let Some(at) = index_of(id, "show-") {
            let Some(place) = draw::shown_there(self).into_iter().nth(at) else {
                return false;
            };
            self.turn_to(place);
            return true;
        }
        match id.split_once('-') {
            Some(("sheet", name)) => self.act_in_sheet(name, seat),
            Some(("go", name)) => self.act(name, seat),
            _ => false,
        }
    }
}
