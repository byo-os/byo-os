//! What is typed into a sheet, and what its buttons do.

use super::*;
use byo_kit::tr;

impl Pages {
    pub(crate) fn open_sheet(&mut self, mut sheet: Sheet, seat: &str) {
        self.end_paper();
        self.end_opening();
        self.end_codes();
        self.leave_pair();
        self.end_question();
        let devices = self.model.devices.iter().map(|d| &d.id);
        let people = self.model.people.iter().map(|p| &p.id);
        self.before = devices.chain(people).cloned().collect();
        if let Sheet::Pair(pair) = &mut sheet {
            pair.is_new = !self.model.is_ready();
        }
        if let Sheet::Pair(_) | Sheet::Kit { .. } = &sheet {
            self.look_for_camera();
        }
        let field = sheets::first_field(&sheet, byo_kit::device::is_phone(&self.window));
        if let Some(Sheet::Begin(begin)) = self.sheet.take() {
            self.begun = Some(begin);
        }
        self.sheet = Some(sheet);
        self.draw();
        self.page(|page| page.focus(field, seat));
    }

    pub(crate) fn close_sheet(&mut self) {
        self.end_paper();
        self.end_opening();
        self.end_codes();
        self.leave_pair();
        let Some(old) = self.sheet.take() else {
            return;
        };
        // That was only a part of setting it up.
        if let Some(begin) = self
            .begun
            .take()
            .filter(|_| !matches!(old, Sheet::Begin(_)))
        {
            self.go_on_with(begin);
        }
        self.draw();
    }

    /// Something was typed into a field of a sheet.
    pub(crate) fn typed(&mut self, field: &str, value: &str) -> bool {
        let value = value.to_owned();
        if let (Some(Sheet::BackIn { provider }), "provider") = (&mut self.sheet, field) {
            provider.typed = value;
            return true;
        }
        if let Some(Sheet::Begin(_)) = &self.sheet {
            return self.typed_begin(field, value);
        }
        match (&mut self.sheet, field) {
            (Some(Sheet::Name { name, .. }), "name") => *name = value,
            (Some(Sheet::Lost(lost)), "message") => lost.message = value,
            (Some(Sheet::Child(naming)), "name") => naming.name = value,
            (Some(Sheet::Kit { typed, .. }), "kit")
            | (Some(Sheet::Help { typed, .. }), "digits") => *typed = value,
            (Some(Sheet::SignIn { address, .. } | Sheet::Digits { address, .. }), "address") => {
                *address = value
            }
            (Some(Sheet::Server { invitation, .. }), "invitation") => *invitation = Some(value),
            (Some(Sheet::Digits { helper, .. }), "helper") => *helper = value,
            (Some(Sheet::Password { email, .. }), "email") => *email = value,
            (
                Some(Sheet::SignIn { password, .. } | Sheet::Password { password, .. }),
                "password",
            ) => password.0 = value,
            (Some(Sheet::Password { again, .. }), "again") => again.0 = value,
            (Some(Sheet::Code { typed, .. }), "mail-code") => *typed = value,
            (Some(Sheet::GiveHelp { typed, .. }), "help-code")
            | (Some(Sheet::Setup { typed, .. }), "setup-code") => *typed = value,
            (Some(Sheet::Server { address: at, .. } | Sheet::Kit { server: at, .. }), "server") => {
                *at = value
            }
            (Some(Sheet::Pair(pair)), "code") => pair.typed = value,
            (Some(Sheet::Pair(pair)), "name") => pair.name = value,
            (Some(Sheet::Contact { typed, found, .. }), "find") => {
                if *typed == value {
                    return true;
                }
                typed.clone_from(&value);
                found.clear();
                self.find_contacts();
            }
            _ => return false,
        }
        self.draw();
        true
    }

    /// The button that Enter means
    pub(crate) fn next_step(&mut self, seat: &str) {
        match &mut self.sheet {
            Some(Sheet::Begin(_)) => return self.next_begin(),
            Some(Sheet::Name {
                name,
                error,
                is_busy,
                ..
            }) => {
                let name = model::clean(name);
                if name.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                // Pairing two devices has made one without a name.
                let kind = match self.model.is_ready() {
                    true => "rename-account",
                    false => "create-account",
                };
                self.ask(LINK, kind, &[val("name", name)], Asked::Created);
            }
            Some(Sheet::Kit {
                typed,
                server,
                error,
                is_busy,
                ..
            }) => {
                let server = server.trim();
                let words = paper::read(typed).filter(|_| !*is_busy && !server.is_empty());
                let Some(words) = words else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let props = [val("words", words.join(" ")), val("server", server)];
                self.ask(LINK, "recover", &props, Asked::Finished);
            }
            Some(Sheet::Digits {
                address,
                helper,
                digits,
                error,
                is_busy,
            }) => {
                let (address, helper) = (address.trim(), helper.trim());
                if *is_busy || !digits.is_empty() || address.is_empty() || helper.is_empty() {
                    return;
                }
                *is_busy = true;
                error.clear();
                let props = [val("address", address), val("person", helper)];
                self.ask(LINK, "recover", &props, Asked::Digits);
            }
            Some(Sheet::Help {
                person,
                typed,
                error,
                is_busy,
            }) => {
                let Some(digits) = sheets::six_digits(typed).filter(|_| !*is_busy) else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let name = self.model.person(person).map(|p| p.name.clone());
                let props = [val("person", &**person), val("digits", digits)];
                let asked = Asked::Helped(name.unwrap_or_default());
                self.ask(LINK, "help-recover", &props, asked);
            }
            Some(Sheet::SignIn {
                host,
                address,
                password,
                error,
                is_busy,
            }) => {
                let typed = address.trim();
                if typed.is_empty() || typed.len() > 254 || password.0.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                let address = match typed.contains('@') || host.is_empty() {
                    true => typed.to_owned(),
                    false => format!("{typed}@{host}"),
                };
                let props = [val("address", address), val("password", &*password.0)];
                self.ask(LINK, "sign-in", &props, Asked::SignedIn);
            }
            Some(Sheet::Code {
                typed,
                error,
                is_busy,
            }) => {
                let code: String = typed.split_whitespace().collect();
                if code.is_empty() || code.len() > 64 || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(LINK, "sign-in-code", &[val("code", code)], Asked::SignedIn);
            }
            Some(Sheet::Password {
                email,
                password,
                again,
                error,
                is_busy,
            }) => {
                let is_right = email.contains('@') && email.len() <= 254 && password == again;
                if !is_right || password.0.is_empty() || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                let props = [val("email", email.trim()), val("password", &*password.0)];
                self.ask(LINK, "set-password", &props, Asked::Finished);
            }
            Some(Sheet::GiveHelp {
                typed,
                error,
                is_busy,
            }) => {
                let code = short_code(typed);
                if code.is_empty() || code.len() > LONGEST || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(LINK, "give-help", &[val("code", code)], Asked::Finished);
            }
            Some(Sheet::Setup {
                typed,
                error,
                is_busy,
            }) => {
                let code = short_code(typed);
                if code.is_empty() || code.len() > LONGEST || *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                self.ask(
                    LINK,
                    "allow-management",
                    &[val("code", code)],
                    Asked::Finished,
                );
            }
            Some(Sheet::Guest {
                features,
                is_tomorrow,
                error,
                is_busy,
            }) => {
                if features.is_empty() || *is_busy {
                    return;
                }
                let Some(until) = end_of_day(self.now, *is_tomorrow) else {
                    return;
                };
                *is_busy = true;
                error.clear();
                let props = [
                    val("purpose", "guest"),
                    val("features", features.join(" ")),
                    val("until", until.to_string()),
                ];
                self.ask(LINK, "invite", &props, Asked::Passed);
            }
            Some(Sheet::Member(_)) => return self.choose_member(seat),
            Some(Sheet::Confirm {
                device,
                allow,
                error,
                is_busy,
            }) => {
                if *is_busy {
                    return;
                }
                *is_busy = true;
                error.clear();
                let mut props = vec![val("device", &**device)];
                let has_allowed = !allow.is_empty();
                props.extend(has_allowed.then(|| val("allow", allow.join(","))));
                self.ask(LINK, "confirm-device", &props, Asked::Finished);
            }
            Some(Sheet::Lost(lost)) => {
                let device = lost.device.clone();
                return self.lose(&device, "lock");
            }
            Some(Sheet::Child(naming)) => {
                let name = model::clean(&naming.name);
                if name.is_empty() {
                    return;
                }
                let group = naming.about.clone();
                return self.open_pair_for_child(group, name, seat);
            }
            Some(Sheet::Pair(pair)) => {
                return match &*pair.seen {
                    "name" => self.name_account(),
                    // Enter isn't enough for what someone has only opened, or has to agree to.
                    _ if pair.is_link || pair.is_met() => (),
                    _ => self.typed_code(),
                };
            }
            Some(Sheet::Server {
                address,
                invitation,
                error,
                is_busy,
            }) => {
                let address = address.trim();
                if !is_server(address) {
                    *error = tr!("Enter an address such as devices.example.org.").to_owned();
                } else if !*is_busy {
                    *is_busy = true;
                    error.clear();
                    let mut props = vec![val("address", address)];
                    props.extend(invitation.as_ref().map(|i| val("invitation", i.trim())));
                    self.ask(LINK, "server", &props, Asked::Server);
                }
            }
            Some(
                Sheet::Contact { .. }
                | Sheet::BackIn { .. }
                | Sheet::Approve { .. }
                | Sheet::Wait { .. }
                | Sheet::GetHelp(_)
                | Sheet::TeamCode(_)
                | Sheet::Allow { .. }
                | Sheet::Outcomes(..)
                | Sheet::Replace { .. }
                | Sheet::Pass { .. }
                | Sheet::Trust,
            )
            | None => return,
        }
        self.draw();
    }

    /// A button of a sheet, without `sheet-`
    pub(crate) fn act_in_sheet(&mut self, name: &str, seat: &str) -> bool {
        match (name, &mut self.sheet) {
            (_, None) => return false,
            ("cancel", _) => self.close_sheet(),
            ("next", _) => self.next_step(seat),
            (_, Some(Sheet::Begin(_))) => {
                let name = name.strip_prefix("begin-");
                return name.is_some_and(|name| self.act_in_begin(name, seat));
            }
            ("enter" | "show", Some(Sheet::Pair(pair))) => {
                pair.is_entering = name == "enter";
                pair.is_joining = false;
                self.invite();
                self.focus_step();
            }
            ("back-device", Some(Sheet::BackIn { provider })) => {
                let host = provider.host().unwrap_or_default().to_owned();
                self.open_pair(false, seat);
                if let Some(Sheet::Pair(pair)) = &mut self.sheet {
                    pair.server = host;
                }
                self.draw();
            }
            ("back-password", Some(Sheet::BackIn { provider })) => {
                let sheet = Sheet::SignIn {
                    host: provider.host().unwrap_or_default().to_owned(),
                    address: String::new(),
                    password: Secret::default(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            ("no-devices", Some(Sheet::Approve { error, is_busy, .. })) => {
                *is_busy = true;
                error.clear();
                self.ask(LINK, "recover", &[val("way", "password")], Asked::SignedIn);
                self.draw();
            }
            ("back-person", Some(Sheet::BackIn { .. })) => {
                self.open_sheet(Sheet::digits(String::new()), seat);
            }
            ("back-kit", Some(Sheet::BackIn { provider })) => {
                let server = provider.host().unwrap_or_default().to_owned();
                let sheet = Sheet::Kit {
                    typed: String::new(),
                    server,
                    is_scanning: false,
                    error: String::new(),
                    is_busy: false,
                    is_opening: false,
                };
                self.open_sheet(sheet, seat);
            }
            ("open", Some(Sheet::Kit { is_opening, .. })) => {
                *is_opening = true;
                let props = [
                    val("mode", "open"),
                    val("title", tr!("Open Recovery Kit")),
                    val("parent", "dp-sheet"),
                ];
                self.page(|page| page.put("file-dialog", "dp-kit", &props));
            }
            ("person", Some(Sheet::Trust)) => self.open_pair(true, seat),
            ("lost-remove", Some(Sheet::Lost(lost))) => {
                let device = lost.device.clone();
                let title = tr!(
                    "Remove “{device}” from your account?",
                    device = self.model.device(&device).map_or("", |d| &*d.name)
                );
                let text = tr!(
                    "It can’t connect to your devices any more, and loses everything that is synchronized. You can’t ring or lock this device afterwards."
                );
                self.ask_first(
                    Question::Lose(device, "sign-out"),
                    &title,
                    text,
                    tr!("Remove"),
                );
            }
            ("scan" | "type", Some(Sheet::Pair(pair))) => {
                pair.is_scanning = name == "scan" && !pair.is_joining;
                pair.error.clear();
                self.draw();
                self.focus_step();
            }
            (
                "scan" | "type",
                Some(Sheet::Kit {
                    is_scanning,
                    error,
                    is_busy,
                    ..
                }),
            ) => {
                *is_scanning = name == "scan" && !*is_busy;
                error.clear();
                self.draw();
                self.focus_step();
            }
            ("again", Some(Sheet::Pair(pair))) => {
                pair.typed.clear();
                self.invite();
            }
            ("copy", Some(sheet @ (Sheet::Pair(_) | Sheet::Pass { .. }))) => {
                let id = match sheet {
                    Sheet::Pair(pair) => pair.invite.as_ref(),
                    Sheet::Pass { invite } => Some(&*invite),
                    _ => None,
                };
                let invite = id.and_then(|id| self.model.invite(id));
                let Some(text) = invite.map(|i| i.text.clone()) else {
                    return false;
                };
                let mut page = Page::new(());
                self.copied.put(&mut page, text, seat);
                // Whoever has it can ask to be connected, so the history of the clipboard shouldn't keep it.
                if let Some(id) = self.copied.id() {
                    page.patch("clipboard", id, &[flag("secret")]);
                }
                page.send(&self.out);
            }
            ("yes", Some(Sheet::Pair(pair))) if pair.is_link && pair.invite.is_none() => {
                self.typed_code()
            }
            ("yes", Some(Sheet::Pair(_))) => self.confirm(),
            (
                "yes",
                Some(Sheet::Approve {
                    invite: Some(id),
                    is_confirmed,
                    error,
                    ..
                }),
            ) => {
                if *is_confirmed {
                    return true;
                }
                *is_confirmed = true;
                error.clear();
                let props = [val("invite", &**id)];
                self.ask(LINK, "confirm", &props, Asked::Approved);
                self.draw();
            }
            ("no", Some(Sheet::Pair(_))) => self.close_sheet(),
            _ => return false,
        }
        true
    }
}

/// The last second of today or tomorrow, which is as long as a guest can have a pass
pub(crate) fn end_of_day(now: i64, is_tomorrow: bool) -> Option<i64> {
    let zone = TimeZone::system();
    let today = Timestamp::from_second(now)
        .ok()?
        .to_zoned(zone.clone())
        .date();
    let mut next = today.tomorrow().ok()?;
    if is_tomorrow {
        next = next.tomorrow().ok()?;
    }
    Some(next.to_zoned(zone).ok()?.timestamp().as_second() - 1)
}

/// Whether it can be the address of a server. If there is one, the service says so.
pub(crate) fn is_server(address: &str) -> bool {
    let name = address.strip_prefix("https://").unwrap_or(address);
    let is_fine = |c: char| c.is_alphanumeric() || matches!(c, '.' | '-' | ':' | '/' | '[' | ']');
    !name.is_empty() && name.len() < 254 && name.chars().all(is_fine)
}
