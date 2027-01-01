//! Connecting with a device or a person. One sheet shows the code of this device, and has a field for that of the other
//! one, so it doesn't matter who does what. Devices nearby find it for as long as the sheet is there.

use byo_codes::Meaning;

use super::*;
use byo_kit::tr;

impl Pages {
    /// The other device shouldn't wait for something that nobody wants any more.
    pub(crate) fn leave_pair(&mut self) {
        // An answer that is still on its way is for nobody then.
        self.turn += 1;
        if let Some(Sheet::Approve { invite, .. }) = &mut self.sheet {
            // If this device is in the account now, there is nothing to cancel.
            if let Some(id) = invite.take().filter(|_| !self.model.is_ready()) {
                self.cancel_invite(&id);
            }
            return;
        }
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let is_over = matches!(&*std::mem::take(&mut pair.seen), "done" | "failed");
        let all = [pair.window.take(), pair.invite.take().filter(|_| !is_over)];
        for id in all.into_iter().flatten() {
            self.cancel_invite(&id);
        }
    }

    pub(crate) fn cancel_invite(&mut self, id: &str) {
        let props = [val("invite", id)];
        // It may be gone already, which is as good.
        self.next += 1;
        let seq = self.next;
        self.out.batch(|em| em.request("cancel", seq, LINK, &props));
    }

    pub(crate) fn open_pair(&mut self, is_for_person: bool, seat: &str) {
        let mut pair = Pair::new(is_for_person);
        // The device that is in the account shows the code, so that both don't do the same.
        pair.is_entering = !is_for_person && !self.model.is_ready();
        self.open_sheet(Sheet::Pair(pair), seat);
        self.invite();
    }

    /// Someone who should get into this group, and maybe help with recovery
    pub(crate) fn open_pair_for_member(&mut self, group: String, role: String, is_trusted: bool) {
        let mut pair = Pair::new(true);
        pair.member = Some(Joining {
            group,
            role,
            is_trusted,
            ..Joining::default()
        });
        self.open_sheet(Sheet::Pair(pair), "");
        self.invite();
    }

    /// The first device of a child: on that of an adult with the group and the name, and on the new one without
    pub(crate) fn open_pair_for_child(&mut self, group: String, name: String, seat: &str) {
        let mut pair = Pair::new(false);
        pair.is_entering = group.is_empty();
        pair.child = Some((group, name));
        self.open_sheet(Sheet::Pair(pair), seat);
        self.invite();
    }

    /// Get new codes.
    pub(crate) fn invite(&mut self) {
        self.leave_pair();
        let turn = self.turn;
        let now = self.now;
        let is_ready = self.model.is_ready();
        let user = self.model.user.clone();
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        pair.turn = turn;
        pair.name.clone_from(&user);
        pair.first_name = user;
        pair.is_new = match &pair.child {
            // Its new device may have an account from the last try, which goes away again.
            Some((group, _)) => group.is_empty(),
            None => !is_ready,
        };
        pair.is_joining = false;
        pair.is_scanning = false;
        pair.is_found = false;
        pair.was_met = false;
        pair.is_busy = false;
        pair.since = now;
        pair.error.clear();
        pair.allow.clear();
        pair.is_making = false;
        pair.is_opening = false;
        if pair.is_link {
            return self.draw();
        }
        pair.is_pass = false;
        if pair.has_code() {
            let way = if pair.is_long { "text" } else { "code" };
            let props = wanted(pair, way);
            pair.is_making = true;
            self.ask(LINK, "invite", &props, Asked::Invited(turn));
        }
        self.open_window();
        self.draw();
    }

    /// Others nearby only see this device while there is an invite for them.
    fn open_window(&mut self) {
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.is_opening = true;
            let (props, turn) = (wanted(pair, "near"), pair.turn);
            self.ask(LINK, "invite", &props, Asked::Window(turn));
        }
    }

    /// Codes end after some minutes, or if someone has tried them in vain. Then there are new ones.
    pub(crate) fn keep_codes(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let is_idle = !(pair.is_met()
            || pair.is_joining
            || pair.is_scanning
            || pair.is_check
            || pair.is_link);
        // Not over and over again at once, if each of them fails
        let is_soon = self.now < pair.since.saturating_add(AGAIN);
        if !is_idle || pair.is_busy || is_soon || self.model.account.is_none() {
            return;
        }
        let is_gone = |id: &Option<String>| {
            let invite = id.as_ref().and_then(|id| self.model.invite(id));
            invite.is_none_or(|i| i.state == "failed")
        };
        if pair.has_code() && !pair.is_making && is_gone(&pair.invite) {
            // People should still be able to read what went wrong.
            let error = std::mem::take(&mut pair.error);
            self.invite();
            if let Some(Sheet::Pair(pair)) = &mut self.sheet {
                pair.error = error;
            }
            self.draw();
        } else if !pair.is_opening && is_gone(&pair.window) {
            pair.since = self.now;
            pair.window = None;
            self.open_window();
        }
    }

    /// Someone nearby has chosen this device, so it goes on with that, and nobody needs the code any more.
    pub(crate) fn take_window(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let near = pair.window.as_ref().and_then(|id| self.model.invite(id));
        let is_met = near.is_some_and(|i| !matches!(&*i.state, "" | "waiting" | "failed"));
        let unused = match is_met {
            true => {
                pair.seen.clear();
                std::mem::replace(&mut pair.invite, pair.window.take())
            }
            false => {
                let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
                let is_used =
                    invite.is_some_and(|i| !matches!(&*i.state, "" | "waiting" | "failed"));
                pair.window.take_if(|_| is_used)
            }
        };
        if let Some(id) = unused {
            self.cancel_invite(&id);
        }
    }

    /// Use the code of another device, or one that is nearby.
    pub(crate) fn join(&mut self, key: &str, value: &str) {
        self.join_from(key, value, "typed");
    }

    /// `origin` says how the code got here. One from a link never adds a device, whatever is in it.
    fn join_from(&mut self, key: &str, value: &str, origin: &str) {
        if !matches!(&self.sheet, Some(Sheet::Pair(p)) if !p.is_busy && !p.is_joining && !p.is_met())
        {
            return;
        }
        // Those of this device aren't needed any more.
        self.leave_pair();
        let turn = self.turn;
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        pair.turn = turn;
        pair.is_joining = true;
        pair.is_scanning = false;
        pair.is_busy = true;
        pair.was_met = false;
        pair.error.clear();
        // For a child, that is something else than what is wanted.
        pair.is_pass = pair.child.is_none() && key == "text" && sheets::is_pass(value);
        // The service refuses codes for something else, so that nobody adds a device who wanted to add a friend.
        let mut props = vec![purpose(pair), val(key, value), val("origin", origin)];
        // A device without an account doesn't know where to look for the code.
        let has_server = key == "code" && !pair.server.is_empty();
        props.extend(has_server.then(|| val("server", &*pair.server)));
        self.ask(LINK, "join", &props, Asked::Invited(turn));
        self.draw();
    }

    pub(crate) fn take_invite(
        &mut self,
        turn: u64,
        invite: Option<String>,
        failed: Option<String>,
    ) {
        match &mut self.sheet {
            Some(Sheet::Pair(pair)) if pair.turn == turn => {
                let is_joining = pair.is_joining;
                pair.is_busy = false;
                pair.is_making = false;
                pair.since = self.now;
                pair.invite = None;
                // It can have been there before the answer.
                pair.seen.clear();
                let failed = match (&invite, failed) {
                    (_, Some(why)) => Some(why),
                    (None, None) => Some(words::error("")),
                    _ => None,
                };
                if let Some(why) = failed {
                    // Without a server or a network, there is no short code, but there can be a long one.
                    if !is_joining && !pair.is_long && !pair.is_check {
                        pair.is_long = true;
                        return self.invite();
                    }
                    pair.is_joining = false;
                    pair.error = why;
                    // The codes of this device come back in a moment.
                    return;
                }
                pair.invite = invite;
                if let Some(there) = pair.invite.as_ref().and_then(|id| self.model.invite(id)) {
                    pair.see(there);
                }
                if pair.seen == "done" {
                    self.finish_pair();
                } else if pair.is_met() {
                    self.draw();
                    self.focus_step();
                }
            }
            _ => {
                if let Some(id) = invite {
                    self.cancel_invite(&id);
                }
            }
        }
    }

    pub(crate) fn took_window(&mut self, turn: u64, invite: Option<String>) {
        if let Some(Sheet::Pair(pair)) = &mut self.sheet
            && pair.turn == turn
        {
            pair.is_opening = false;
            pair.since = self.now;
        }
        // Without one, nobody nearby finds it, and there is still the code.
        let Some(id) = invite else {
            return;
        };
        match &mut self.sheet {
            Some(Sheet::Pair(pair)) if pair.turn == turn && !pair.is_met() => {
                pair.window = Some(id);
                self.is_stale = true;
            }
            _ => self.cancel_invite(&id),
        }
    }

    /// The first account of two new devices. The invite goes on after that, without another code.
    pub(crate) fn name_account(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let name = model::clean(&pair.name);
        if name.is_empty() || pair.is_busy || !pair.is_found {
            return;
        }
        pair.is_busy = true;
        pair.error.clear();
        let turn = pair.turn;
        let props = [val("name", name)];
        self.ask(LINK, "create-account", &props, Asked::Named(turn));
        self.draw();
    }

    pub(crate) fn typed_code(&mut self) {
        let Some(Sheet::Pair(pair)) = &self.sheet else {
            return;
        };
        let typed = pair.typed.trim().to_owned();
        if typed.is_empty() || typed.len() > LONGEST {
            return;
        }
        let key = match () {
            () if typed.starts_with("byo1:") || sheets::is_pass(&typed) => "text",
            () if pair.is_for_person && typed.contains('@') => "address",
            () => "code",
        };
        // Short ones are often written with spaces, or with a capital letter by the keyboard of a phone.
        let value = match key {
            "code" => short_code(&typed),
            _ => typed,
        };
        let origin = if pair.is_link { "link" } else { "typed" };
        self.join_from(key, &value, origin);
    }

    /// Whether there is a camera is only known after a while, and nobody has to wait for that.
    pub(crate) fn look_for_camera(&self) {
        if cfg!(test) {
            return;
        }
        let has_camera = self.has_camera.clone();
        std::thread::spawn(move || {
            let (cameras, _) = byo_cameras::source::list(&byo_cameras::source::all());
            has_camera.store(!cameras.is_empty(), Ordering::Relaxed);
        });
    }

    /// The camera has seen a code, which anyone may have printed. Both sides are still asked about a device or a person.
    pub(crate) fn scanned(&mut self, text: &str) {
        if let Some(Sheet::Kit {
            is_scanning: true, ..
        }) = &self.sheet
        {
            return self.scanned_kit(text.trim());
        }
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        if !pair.is_scanning || text.len() > LONGEST {
            return;
        }
        let text = text.trim();
        match byo_codes::meaning(text) {
            Meaning::Device => self.join_from("text", text, "scanned"),
            // It has no other question, so that comes first.
            Meaning::Pass(pass) if !pair.is_for_person && pair.child.is_none() => {
                self.close_sheet();
                self.open_pass(&pass);
            }
            Meaning::Text(text) if is_short_code(&text) => {
                self.join_from("code", &text, "scanned");
            }
            _ => {
                pair.error = tr!("This code is for something else.").to_owned();
                self.draw();
            }
        }
    }

    /// Someone says that it is right.
    pub(crate) fn confirm(&mut self) {
        let Some(Sheet::Pair(pair)) = &mut self.sheet else {
            return;
        };
        let Some(id) = pair.invite.clone().filter(|_| !pair.is_busy) else {
            return;
        };
        let invite = self.model.invite(&id);
        pair.is_busy = true;
        pair.error.clear();
        let turn = pair.turn;
        let mut props = vec![val("invite", id)];
        // The adult who sets it up chooses that. On the device of the child, one only agrees.
        if pair
            .child
            .as_ref()
            .is_some_and(|(group, _)| !group.is_empty())
        {
            props.push(val("manage", pair.is_managed.to_string()));
        }
        let allow = match invite.is_some_and(|i| pair.has_choice(i)) {
            true => pair.allow.join(","),
            false => String::new(),
        };
        let has_allowed = !allow.is_empty();
        props.extend(has_allowed.then(|| val("allow", allow)));
        self.ask(LINK, "confirm", &props, Asked::Confirmed(turn, has_allowed));
        self.draw();
    }

    /// Both sides have agreed. The sheet closes, and who is new is shown instead.
    pub(crate) fn finish_pair(&mut self) {
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            let member = pair.member.take();
            // A guest has no account that anything else could be set up for.
            if pair.is_pass {
                self.begun = None;
            }
            let is_new = !pair.is_check;
            self.expected = is_new.then_some(Expected {
                member,
                is_late: false,
            });
        }
        self.close_sheet();
        self.meet_expected();
    }

    /// The new device or person can come later than the news that pairing is done.
    pub(crate) fn meet_expected(&mut self) {
        let is_new = |id: &String| !self.before.contains(id);
        if self.expected.is_none() || !self.model.is_ready() {
            return;
        }
        let mut devices = self.model.devices.iter();
        let device = devices.find(|d| (d.is_own || d.is_guest) && !d.is_this && is_new(&d.id));
        let person = self.model.people.iter().find(|p| is_new(&p.id));
        let place = match (person, device) {
            (Some(person), _) => Place::Person(person.id.clone()),
            (None, Some(device)) => Place::Device(device.id.clone()),
            _ => return,
        };
        let Some(expected) = self.expected.take() else {
            return;
        };
        if let (Place::Person(id), Some(new)) = (&place, expected.member) {
            return self.add_member(&new.group, id, &new.role, new.is_trusted);
        }
        // The other app isn't opened for that.
        if !expected.is_late && place.home() == self.home {
            self.turn_to(place);
        }
    }

    /// Someone who is known already, but was never compared with
    pub(crate) fn compare(&mut self, person: &str, seat: &str) {
        self.open_sheet(Sheet::Pair(Pair::new(true)), seat);
        let turn = self.turn;
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.turn = turn;
            pair.is_check = true;
            pair.is_busy = true;
        }
        let props = [
            val("purpose", "person"),
            val("way", "compare"),
            val("person", person),
        ];
        self.ask(LINK, "invite", &props, Asked::Invited(turn));
        self.draw();
    }

    /// Go on with pairing that someone else has begun.
    pub(crate) fn open_invite(&mut self, id: String, seat: &str) {
        let Some(invite) = self.model.invite(&id) else {
            return;
        };
        let mut pair = Pair::new(invite.is_for_person);
        if invite.is_for_child {
            pair.child = Some((String::new(), String::new()));
        }
        // That is the number it has once the sheet is there.
        pair.turn = self.turn + 1;
        pair.see(invite);
        pair.invite = Some(id);
        self.open_sheet(Sheet::Pair(pair), seat);
    }

    /// A guest pass that someone has scanned or opened. Nothing is done with it before they agree here.
    pub(crate) fn open_pass(&mut self, text: &str) {
        let is_fine = text.len() <= LONGEST && text.bytes().all(|b| b.is_ascii_graphic());
        // What someone is doing isn't closed because of an address.
        if !is_fine || self.sheet.is_some() || self.model.account.is_none() {
            return;
        }
        let mut pair = Pair::new(false);
        pair.is_pass = true;
        pair.is_link = true;
        pair.typed = text.to_owned();
        self.open_sheet(Sheet::Pair(pair), "");
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            pair.turn = self.turn;
        }
    }
}

/// What to ask for to have a code, or to be found
fn wanted(pair: &Pair, way: &str) -> Vec<Prop> {
    let mut props = vec![purpose(pair), val("way", way)];
    if let Some((group, name)) = &pair.child {
        props.extend([val("group", &**group), val("name", &**name)]);
    }
    props
}

/// Such as `7421-guitar-orbit`
fn is_short_code(text: &str) -> bool {
    let mut parts = text.split('-');
    let is_number = |p: &str| (1..=9).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    let is_word =
        |p: &str| (1..=16).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_lowercase());
    parts.next().is_some_and(is_number)
        && parts.next().is_some_and(is_word)
        && parts.next().is_some_and(is_word)
        && parts.next().is_none()
}

/// A short code, however it was typed
pub(crate) fn short_code(typed: &str) -> String {
    typed
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join("-")
}

fn purpose(pair: &Pair) -> Prop {
    let purpose = match pair.is_for_person {
        _ if pair.is_pass => "guest",
        _ if pair.child.is_some() => "child",
        true => "person",
        false => "device",
    };
    val("purpose", purpose)
}
