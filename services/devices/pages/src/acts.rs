//! What buttons and menu items do. [`Pages::can`] says when.

use super::*;
use byo_kit::{tr, tr_now};

impl Pages {
    /// Whether something can be done now
    pub fn can(&self, name: &str) -> bool {
        let model = &self.model;
        let is_ready = model.is_ready();
        let person = match &self.place {
            Place::Person(id) => model.person(id).filter(|_| is_ready),
            _ => None,
        };
        let device = match &self.place {
            Place::Device(id) => model.device(id).filter(|d| is_ready && !d.is_this),
            _ => None,
        };
        let group = self.shown_group().filter(|_| is_ready);
        let is_person = |states: &[&str]| person.is_some_and(|p| states.contains(&&*p.state));
        match name {
            "add-device" | "add-person" => model.account.is_some(),
            "cloud-account" | "local-account" | "sign-in" | "for-child" => {
                model.account.is_some() && !is_ready
            }
            "recover" => model.account.is_some() && !is_ready,
            "digits" => !is_ready && model.account.as_ref().is_some_and(|a| a.digits.is_some()),
            "account" | "invited" => true,
            // A file in a system that someone only tries is lost when it ends.
            "save-kit" if byo_kit::live::is_live() => false,
            "trust" | "print-kit" | "save-kit" => {
                let account = model.account.as_ref();
                is_ready && account.is_some_and(|a| !a.server.is_empty())
            }
            "children" => self.children().is_some(),
            "review" => model.unconfirmed().next().is_some(),
            "this" | "new-list" | "change-server" | "pause" | "recovery" | "people" | "family"
            | "passphrase" | "help-someone" | "allow-management" | "setup-code"
            | "rename-account" | "sign-out" | "allowed-own" => is_ready,
            // One at a time
            "get-help" => is_ready && !model.help.iter().any(|h| h.is_active),
            // Whom a child lets in is up to the adults, and they need one to leave their family.
            "receive" | "guest" | "delete-account" | "new-group" | "new-team" => {
                is_ready && !model.is_child()
            }
            "family-member" => match model.family() {
                Some(family) => is_ready && family.can_invite(),
                None => is_ready && !model.is_child(),
            },
            "rules" => is_ready && model.is_child(),
            "allowed" => is_ready && (self.subject().is_some() || group.is_some()),
            "replace" => is_ready && !sheets::old_devices(self).is_empty(),
            "lost" => device.is_some_and(|d| d.is_own && !d.is_unconfirmed),
            "device-settings" => {
                let is_shown = self.place == Place::This || device.is_some_and(|d| !d.is_guest);
                is_ready && is_shown && self.home == Home::Devices
            }
            "found" => device.is_some_and(|d| d.is_own && !d.lost.is_empty()),
            "team-code" => group
                .is_some_and(|g| g.is_shared && g.role == "administrator" && !g.is_invitation()),
            _ if name.starts_with("task-") => {
                let devices = self.managed();
                let can = |d: &model::Device| {
                    d.state == model::State::Online
                        && !d.is_unconfirmed
                        && d.tasks.iter().any(|t| *t == name["task-".len()..])
                };
                let is_possible = |id: &String| model.device(id).is_some_and(can);
                is_ready && !devices.is_empty() && devices.iter().all(is_possible)
            }
            "keep-wait" => {
                let account = model.account.as_ref();
                is_ready && account.is_some_and(|a| a.recovery_wait_next.is_some())
            }
            "remove-server" => {
                is_ready && model.account.as_ref().is_some_and(|a| !a.server.is_empty())
            }
            "password" => {
                let is_offered = model.account.as_ref().is_some_and(|a| a.has_passwords);
                is_ready && (is_offered || model.has_password())
            }
            "forget-password" => is_ready && model.has_password(),
            "forget-passphrase" => {
                is_ready && model.account.as_ref().is_some_and(|a| a.has_passphrase)
            }
            "confirm-device" => device.is_some_and(|d| d.is_own && d.is_unconfirmed),
            "add-member" => group.is_some_and(model::Group::can_invite),
            "join-group" => group.is_some_and(model::Group::has_question),
            "decline-group" => group.is_some_and(model::Group::is_invitation),
            "refuse-role" => group.is_some_and(|g| g.has_question() && !g.is_invitation()),
            "leave-group" => group.is_some_and(|g| model.can_leave(g)),
            "allow" | "deny" => match &self.place {
                // Nobody should allow what this version can't explain.
                Place::Question(id) => {
                    let question = model.question(id);
                    question.is_some_and(|q| name == "deny" || family::is_known(&q.what))
                }
                _ => false,
            },
            "refuse" => is_ready && model.account.as_ref().is_some_and(|a| a.is_recovering),
            "rename" | "remove" => match &self.place {
                _ if !is_ready => false,
                Place::This => model.this().is_some(),
                Place::Device(_) => device.is_some_and(|d| d.is_own),
                Place::Group(_) | Place::Family => {
                    group.is_some_and(|g| g.is_own_list() || name == "rename" && g.is_organizer())
                }
                // The name is that of the contact, or what they call themselves.
                Place::Person(_) => name == "remove" && person.is_some(),
                _ => false,
            },
            "block" => is_person(&["accepted", "asks"]),
            "unblock" => is_person(&["blocked"]),
            "accept" | "decline" => is_person(&["asks"]),
            "compare" => person.is_some_and(sheets::can_compare),
            "help" => is_person(&["accepted"]),
            "contact" => is_person(&["accepted"]) && self.contacts.is_some(),
            "open-invite" | "refuse-invite" => matches!(self.place, Place::Invite(_)),
            _ => {
                let action = actions::find(name).zip(device);
                action.is_some_and(|(action, device)| {
                    let has_opener = action.how != actions::How::Folder || self.opener.is_some();
                    action.is_possible(device)
                        && has_opener
                        && !device.is_unconfirmed
                        && !device.has_not_rejoined
                })
            }
        }
    }

    /// Something that has a name, such as in a menu of the app. Returns whether that was possible.
    pub fn act(&mut self, name: &str, seat: &str) -> bool {
        if !self.can(name) {
            return false;
        }
        let title = self.name_of_place();
        match name {
            // Everything about people is in the other app, except for adding one, as others open Devices just for that.
            "guest" if self.is_elsewhere() => self.turn_to(Place::People),
            "get-help" if self.is_elsewhere() => self.turn_to(Place::Management),
            "local-account" => self.open_begin(false, seat),
            "cloud-account" | "add-device" | "add-person" if !self.model.is_ready() => {
                self.open_begin(true, seat);
            }
            "sign-in" => self.open_sign_in(seat),
            "for-child" => {
                self.begun = None;
                self.open_pair_for_child(String::new(), String::new(), seat);
            }
            "add-device" => self.open_pair(false, seat),
            "add-person" => {
                let account = self.model.account.as_ref();
                let is_named = account.is_some_and(|a| a.state == "ready" && !a.name.is_empty());
                if is_named {
                    self.open_pair(true, seat);
                    return true;
                }
                let first = self.model.user.clone();
                let sheet = Sheet::Name {
                    name: first.clone(),
                    first,
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "replace" => {
                let sheet = Sheet::Replace {
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "lost" => {
                if let Place::Device(device) = self.place.clone() {
                    let lost = Lost {
                        device,
                        ..Lost::default()
                    };
                    self.open_sheet(Sheet::Lost(lost), seat);
                }
            }
            "this" => self.turn_to(Place::This),
            "device-settings" => self.open_settings(),
            "found" => {
                if let Place::Device(device) = &self.place {
                    let props = [val("device", &**device), val("do", "found")];
                    self.ask(
                        LINK,
                        "lost",
                        &props,
                        Asked::Other(tr!("Can’t unlock this device")),
                    );
                }
            }
            "receive" => {
                let until = self.model.account.as_ref().and_then(|a| a.receiving);
                let is_on = until.is_some_and(|u| u > self.now);
                let seconds = if is_on { 0 } else { VISIBLE };
                let props = [val("seconds", seconds.to_string())];
                self.ask(
                    LINK,
                    "receive-nearby",
                    &props,
                    Asked::Other(tr!("Can’t change who can send you files")),
                );
            }
            "guest" => {
                let sheet = Sheet::Guest {
                    features: Vec::new(),
                    is_tomorrow: false,
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "rename-account" => {
                let old = self.model.account.as_ref().map(|a| a.name.clone());
                let old = old.unwrap_or_default();
                self.ask_name(
                    Question::RenameAccount,
                    tr!("Your Name"),
                    &old,
                    tr!("Rename"),
                );
            }
            "sign-out" => {
                let account = self.model.account.as_ref();
                let has_ways = account.is_some_and(|a| {
                    let mut ways = a.recovery.iter();
                    !a.server.is_empty() && ways.any(|w| w != "none" && w != "devices")
                });
                let is_last = self.model.own_devices().iter().all(|d| d.is_this);
                let text = match (is_last, has_ways) {
                    (false, _) => {
                        tr!(
                            "Files stay on it. To sign in again, you need another device or a way to recover your account."
                        )
                    }
                    (true, true) => {
                        tr!(
                            "Files stay on it. This is your only device, so you can only sign in again by recovering your account."
                        )
                    }
                    (true, false) => {
                        tr!(
                            "This is your only device, and recovery isn’t set up. Your account is lost if you sign out. Files stay on this device."
                        )
                    }
                };
                self.ask_first(
                    Question::SignOut,
                    tr!("Sign out on this device?"),
                    text,
                    tr!("Sign Out"),
                );
            }
            "delete-account" => {
                let title = tr!("Delete your account?");
                let text = tr!(
                    "Your devices are no longer connected with each other, or with the people that you know. A server forgets everything about you. Files on your devices stay. You can’t undo this."
                );
                self.ask_first(Question::DeleteAccount, title, text, tr!("Delete Account"));
            }
            "recover" => self.open_sign_in(seat),
            "digits" => {
                let digits = self.model.account.as_ref().and_then(|a| a.digits.clone());
                self.open_sheet(Sheet::digits(digits.unwrap_or_default()), seat);
            }
            "people" => self.turn_to(Place::People),
            "family" => self.turn_to(Place::Family),
            "account" => self.turn_to(Place::Account),
            "recovery" => self.turn_to(Place::Recovery),
            "rules" => self.turn_to(Place::Rules),
            "allowed-own" => self.turn_to(Place::Allowed("group:own".to_owned())),
            "allowed" => {
                let to = match self.shown_group() {
                    Some(group) => Some(format!("group:{}", group.id)),
                    None => self.subject(),
                };
                if let Some(to) = to {
                    self.turn_to(Place::Allowed(to));
                }
            }
            "get-help" => {
                self.open_sheet(Sheet::GetHelp(Helping::default()), seat);
                self.get_help(None);
            }
            "help-someone" => {
                let sheet = Sheet::GiveHelp {
                    typed: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "allow-management" => {
                let sheet = Sheet::Allow {
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "setup-code" => {
                let sheet = Sheet::Setup {
                    typed: String::new(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "team-code" => {
                if let Some(group) = self.shown_group() {
                    let props = [val("group", &*group.id)];
                    self.ask(LINK, "setup-code", &props, Asked::TeamCode);
                }
            }
            _ if name.starts_with("task-") => return self.begin_task(&name["task-".len()..]),
            "review" => {
                let device = self.model.unconfirmed().next().map(|d| d.id.clone());
                if let Some(device) = device {
                    self.turn_to(Place::Device(device));
                }
            }
            "password" => {
                let account = self.model.account.as_ref();
                let sheet = Sheet::Password {
                    email: account.map(|a| a.email.clone()).unwrap_or_default(),
                    password: Secret::default(),
                    again: Secret::default(),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "forget-password" => {
                let title = tr!("Remove the email address and password?");
                let text = tr!(
                    "You can’t recover your account with them any more. The server forgets both."
                );
                self.ask_first(Question::ForgetPassword, title, text, tr!("Remove"));
            }
            // The service asks for it itself, so that no app ever has it.
            "passphrase" => {
                let title = tr!("Can’t set the passphrase");
                self.ask(LINK, "set-passphrase", &[], Asked::Other(title));
            }
            "forget-passphrase" => {
                let title = tr!("Remove the passphrase for remote access?");
                let text = tr!(
                    "You can then only allow a device to control another one at that one itself."
                );
                self.ask_here(Question::ForgetPassphrase, title, text, tr!("Remove"));
            }
            // The service asks for the password of this device, so that nobody can do it from afar.
            "confirm-device" => {
                if let Place::Device(id) = self.place.clone() {
                    let sheet = Sheet::Confirm {
                        device: id,
                        allow: Vec::new(),
                        error: String::new(),
                        is_busy: false,
                    };
                    self.open_sheet(sheet, seat);
                }
            }
            // The time from now on is the one that counts already.
            "keep-wait" => {
                if let Some(days) = self.model.account.as_ref().map(|a| a.recovery_wait) {
                    self.choose_wait(days);
                }
            }
            "remove-server" => {
                let title = tr!("Stop using this server?");
                let text = tr!(
                    "Your devices only find each other in the same network then. Trusted people alone may not be enough to recover your account."
                );
                self.ask_first(Question::NoServer, title, text, tr!("Remove"));
            }
            "trust" => self.open_sheet(Sheet::Trust, seat),
            "print-kit" | "save-kit" => {
                let is_printed = name == "print-kit";
                self.ask(LINK, "recovery-kit", &[], Asked::Kit { is_printed });
            }
            "refuse" => {
                let title = tr!("Refuse the new device?");
                let text = tr!(
                    "It can’t use your account then. Do this if you haven’t lost a device, or don’t know who this is."
                );
                self.ask_first(Question::RefuseRecovery, title, text, tr!("Refuse"));
            }
            "help" => {
                if let Place::Person(person) = self.place.clone() {
                    let sheet = Sheet::Help {
                        person,
                        typed: String::new(),
                        error: String::new(),
                        is_busy: false,
                    };
                    self.open_sheet(sheet, seat);
                }
            }
            "new-list" => self.ask_name(Question::NewList, tr!("New List"), "", tr!("Create")),
            "new-group" => {
                let question = Question::NewGroup("household");
                self.ask_name(question, tr!("New Group"), "", tr!("Create"));
            }
            "new-team" => {
                self.ask_name(
                    Question::NewGroup("team"),
                    tr!("New Team"),
                    "",
                    tr!("Create"),
                );
            }
            // The first member makes the family.
            "family-member" => {
                let family = self.model.family().map(|f| f.id.clone());
                self.open_member(family.unwrap_or_default(), seat);
            }
            "add-member" | "join-group" | "decline-group" | "refuse-role" | "leave-group" => {
                return self.act_on_group(name, seat);
            }
            "allow" | "deny" => {
                if let Place::Question(id) = self.place.clone() {
                    self.answer_child(&id, name == "allow");
                }
            }
            "children" => {
                self.is_for_children = true;
                self.draw();
            }
            "invited" => {
                let family = self.model.groups.iter();
                let family = family.filter(|g| g.kind == "family" && g.is_invitation());
                if let Some(id) = family.map(|g| g.id.clone()).next() {
                    self.turn_to(Place::Group(id));
                }
            }
            "change-server" => {
                let account = self.model.account.as_ref();
                let is_uninvited = account.is_some_and(|a| a.server_state == "uninvited");
                let sheet = Sheet::Server {
                    address: String::new(),
                    invitation: is_uninvited.then(String::new),
                    error: String::new(),
                    is_busy: false,
                };
                self.open_sheet(sheet, seat);
            }
            "pause" => {
                let is_paused = self.model.account.as_ref().is_some_and(|a| a.is_paused);
                self.pause(!is_paused);
            }
            "rename" => {
                let (question, what) = match (&self.place, self.shown_group()) {
                    (_, Some(group)) => {
                        (Question::RenameGroup(group.id.clone()), tr!("Rename Group"))
                    }
                    (Place::Device(id), _) => {
                        (Question::RenameDevice(id.clone()), tr!("Rename Device"))
                    }
                    (Place::This, _) => {
                        let id = self.model.this().map(|d| d.id.clone()).unwrap_or_default();
                        (Question::RenameDevice(id), tr!("Rename This Device"))
                    }
                    _ => return false,
                };
                self.ask_name(question, what, &title, tr!("Rename"));
            }
            "remove" => self.ask_to_remove(&title),
            "block" => {
                if let Place::Person(id) = self.place.clone() {
                    let text = tr!(
                        "This person can’t connect to your devices or see when you’re online, and isn’t told. \
                                What they have already received stays with them."
                    );
                    let title = tr!("Block “{title}”?", title);
                    // Translators: The verb, on a button: block a person
                    self.ask_first(Question::Block(id), &title, text, tr!("Block"));
                }
            }
            "unblock" | "accept" | "decline" => return self.act_on_person(name),
            "compare" => {
                if let Place::Person(id) = self.place.clone() {
                    self.compare(&id, seat);
                }
            }
            "contact" => {
                if let Place::Person(person) = self.place.clone() {
                    let sheet = Sheet::Contact {
                        person,
                        typed: String::new(),
                        found: Vec::new(),
                    };
                    self.open_sheet(sheet, seat);
                    self.find_contacts();
                }
            }
            "open-invite" => {
                if let Place::Invite(id) = self.place.clone() {
                    self.open_invite(id, seat);
                }
            }
            "refuse-invite" => {
                if let Place::Invite(id) = self.place.clone() {
                    self.cancel_invite(&id);
                }
            }
            _ => return self.act_on_device(name),
        }
        true
    }

    pub(crate) fn pause(&mut self, is_on: bool) {
        let props = [val("on", is_on.to_string())];
        self.ask(
            LINK,
            "pause",
            &props,
            Asked::Other(tr!("Can’t change sharing")),
        );
    }

    pub(crate) fn ask_to_remove(&mut self, name: &str) {
        let (question, title, text) = match self.place.clone() {
            Place::This => {
                let Some(id) = self.model.this().map(|d| d.id.clone()) else {
                    return;
                };
                let text = tr!(
                    "It can no longer connect to your other devices, or to the people that you know. Files aren’t \
                            changed."
                );
                (
                    Question::RemoveDevice(id),
                    tr!("Remove this device from your account?").to_owned(),
                    text,
                )
            }
            Place::Device(id) if self.model.device(&id).is_some_and(|d| d.is_unconfirmed) => {
                let text = tr!(
                    "It gets nothing from this device then. Your other devices decide by themselves, so do the \
                            same on them."
                );
                (
                    Question::RemoveDevice(id),
                    tr!("Remove “{name}” from your devices?", name),
                    text,
                )
            }
            Place::Device(id) => {
                let text = tr!(
                    "It can no longer connect to your devices, or use your account. Files that are already on it \
                            stay there. To add it again, you have to pair it."
                );
                (
                    Question::RemoveDevice(id),
                    tr!("Remove “{name}” from your devices?", name),
                    text,
                )
            }
            Place::Person(id) => {
                let text = tr!(
                    "Your devices can no longer connect to those of this person. Shared folders are no longer \
                            shared, but copies stay with both of you."
                );
                (
                    Question::RemovePerson(id),
                    tr!("Remove “{name}”?", name),
                    text,
                )
            }
            Place::Group(id) => {
                let text = tr!(
                    "The people in it stay connected, but can no longer do what only this list allowed."
                );
                (
                    Question::RemoveGroup(id),
                    tr!("Remove the list “{name}”?", name),
                    text,
                )
            }
            _ => return,
        };
        self.ask_first(question, &title, text, tr!("Remove"));
    }

    /// Files were dropped onto a device.
    pub fn send(&mut self, device: &str, paths: &str) -> bool {
        let action = actions::find("send").filter(|a| {
            let device = self.model.device(device);
            device.is_some_and(|d| a.is_possible(d)) && !paths.is_empty()
        });
        action.is_some_and(|action| self.do_with(action, device, paths))
    }

    /// The device that is shown, for what other programs do with it
    pub(crate) fn act_on_device(&mut self, name: &str) -> bool {
        let Place::Device(id) = self.place.clone() else {
            return false;
        };
        let Some(action) = actions::find(name) else {
            return false;
        };
        if let actions::How::Files { .. } = action.how {
            let title = tr!("Send to “{name}”", name = self.name_of_place());
            let parent = self.parent();
            self.sending = Some(id);
            let props = [
                val("mode", "open"),
                val("title", title),
                val("accept", tr!("Send")),
                val("parent", parent),
                flag("multiple"),
            ];
            self.page(|page| page.put("file-dialog", "dp-files", &props));
            return true;
        }
        self.do_with(action, &id, "")
    }

    pub(crate) fn do_with(&mut self, action: &actions::Action, device: &str, paths: &str) -> bool {
        let request = action.request(device, paths, self.opener.as_deref());
        let Some((target, kind, props)) = request else {
            return false;
        };
        self.ask(&target, kind, &props, Asked::Other(tr_now!(action.failed)));
        true
    }
}
