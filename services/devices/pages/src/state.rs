//! What the objects of `byo-devices` mean for what is shown.

use super::*;
use byo_kit::tr;

impl Pages {
    /// Who the grants on this page are for, as `devices.toml` writes it
    pub(crate) fn subject(&self) -> Option<String> {
        let model = &self.model;
        match &self.place {
            Place::Allowed(to) => Some(to.clone()),
            // Nothing is allowed for it before it was confirmed.
            Place::Device(id) => {
                let device = model.device(id)?;
                let has_some = !device.is_this && !device.is_unconfirmed && !device.is_guest;
                has_some.then(|| format!("device:{id}"))
            }
            Place::Person(id) => {
                let is_known = model.person(id).is_some_and(|p| p.state == "accepted");
                is_known.then(|| format!("person:{id}"))
            }
            _ => None,
        }
    }

    /// The same for the children of the group that is shown, if it can have any
    pub(crate) fn children(&self) -> Option<String> {
        let Place::Allowed(to) = &self.place else {
            return None;
        };
        let group = self.model.group(to.strip_prefix("group:")?)?;
        let is_one = group.is_shared && !group.is_invitation() && group.kind != "team";
        is_one.then(|| format!("{to}/child"))
    }

    /// Whose grants the menus change now
    pub(crate) fn changed(&self) -> Option<String> {
        match self.is_for_children {
            true => self.children(),
            false => self.subject(),
        }
    }

    /// The group that is shown, which can be the family
    pub(crate) fn shown_group(&self) -> Option<&model::Group> {
        match &self.place {
            Place::Group(id) => self.model.group(id),
            Place::Family => self.model.family(),
            _ => None,
        }
    }

    /// Whether what is shown is still there
    pub fn is_there(&self, place: &Place) -> bool {
        let model = &self.model;
        match place {
            Place::This
            | Place::Account
            | Place::Recovery
            | Place::Folders
            | Place::Family
            | Place::People
            | Place::Management => true,
            Place::Rules => model.is_child(),
            Place::Question(id) => model.question(id).is_some(),
            Place::Device(id) => model.device(id).is_some(),
            Place::Group(id) => model.group(id).is_some(),
            Place::Person(id) => model.person(id).is_some(),
            Place::Invite(id) => model.invite(id).is_some_and(|i| !i.is_for_guest),
            Place::Allowed(to) => match to.split_once(':') {
                Some(("group", model::OWN)) => true,
                Some(("group", id)) => model.group(id).is_some_and(|g| !g.is_invitation()),
                Some(("device", id)) => model.device(id).is_some_and(|d| !d.is_this),
                Some(("person", id)) => model.person(id).is_some_and(|p| p.state == "accepted"),
                _ => false,
            },
        }
    }

    pub(crate) fn learn(&mut self) {
        // What decides about the grants that are shown, apart from the grants themselves
        let groups = |app: &Self| {
            let subject = app.subject()?;
            let person = app
                .model
                .person(subject.strip_prefix("person:").unwrap_or_default());
            let lists = person.map(|p| p.groups.clone()).unwrap_or_default();
            let shared = person.map(|p| app.model.roles_of(&p.id));
            let shared = shared.into_iter().flatten();
            let shared: Vec<String> = shared
                .map(|(g, m)| format!("{}/{}", g.id, m.role))
                .collect();
            Some((subject, lists, shared, app.children()))
        };
        // Someone new can have done something.
        let managers = |app: &Self| match app.place {
            Place::Management => app.model.managers.iter().map(|m| m.to.clone()).collect(),
            _ => Vec::new(),
        };
        let old = (groups(self), managers(self), self.model.is_ready());
        let had_service = self.model.account.is_some();
        self.model = Model::read(&self.tree);
        if let Some(name) = &self.name {
            name.clone_into(&mut self.model.user);
        }
        if had_service && self.model.account.is_none() {
            self.lose_service();
        }
        self.take_window();
        let mut is_next = false;
        if let Some(Sheet::Pair(pair)) = &mut self.sheet {
            let invite = pair.invite.as_ref().and_then(|id| self.model.invite(id));
            if let Some(invite) = invite.filter(|i| pair.see(i)) {
                // It is about something else now.
                pair.is_busy = false;
                if pair.is_met() {
                    pair.error.clear();
                } else if invite.state == "failed" && invite.error != "expired" {
                    // There is a new code, but people should know why.
                    pair.error = sheets::why(&invite.error, pair);
                }
                is_next = pair.is_met();
                log_unknown(&invite.error);
            }
        }
        if matches!(&self.sheet, Some(Sheet::Pair(pair)) if pair.seen == "done") {
            self.finish_pair();
        }
        self.meet_expected();
        self.look_at_begin();
        self.look_at_approval();
        // Someone is helping now.
        let is_helped = self.model.help.iter().any(|h| h.is_active);
        if is_helped && matches!(&self.sheet, Some(Sheet::GetHelp(_))) {
            self.close_sheet();
        }
        let account = self.model.account.as_ref();
        if let (
            Some(Sheet::Digits {
                digits, is_busy, ..
            }),
            Some(new),
        ) = (&mut self.sheet, account.and_then(|a| a.digits.clone()))
        {
            *digits = new;
            *is_busy = false;
        }
        // Someone has entered them there. It only takes a while now.
        let until = account.filter(|a| a.has_piece).and_then(|a| a.wait);
        if let (Some(Sheet::Digits { digits, .. }), Some(until)) = (&self.sheet, until)
            && !digits.is_empty()
        {
            self.sheet = Some(Sheet::Wait { until });
        }
        // It has worked, which nobody else says if it takes days.
        let is_back = matches!(
            &self.sheet,
            Some(
                Sheet::Digits { .. }
                    | Sheet::BackIn { .. }
                    | Sheet::Kit { .. }
                    | Sheet::SignIn { .. }
                    | Sheet::Approve { .. }
                    | Sheet::Code { .. }
                    | Sheet::Wait { .. }
            )
        );
        if is_back && self.model.is_ready() {
            self.close_sheet();
        }
        let contacts = self.tree.objects_of_type("contacts").pop();
        self.contacts = contacts.map(|c| c.id.clone());
        if !self.is_there(&self.place) {
            // What it belongs to is still there.
            let place = match &self.place {
                Place::Person(_)
                | Place::Group(_)
                | Place::Invite(_)
                | Place::Question(_)
                | Place::Allowed(_)
                    if self.home == Home::Settings =>
                {
                    Place::People
                }
                _ => self.home.start(),
            };
            self.go(place.clone());
            self.moved = Some(place);
        } else if (groups(self), managers(self), self.model.is_ready()) != old {
            // Other groups mean other defaults.
            self.load_grants();
        }
        self.want_photos();
        // Something was wanted before it was there.
        if let Some((url, _)) = self.awaited.clone() {
            self.open_address(&url);
        }
        self.draw();
        if is_next {
            self.focus_step();
        }
        self.keep_codes();
    }

    /// Nothing that a sheet is about goes on without the service, and it has nothing any more that could be canceled.
    pub(crate) fn lose_service(&mut self) {
        match &mut self.sheet {
            Some(Sheet::Pair(pair)) => {
                pair.invite = None;
                pair.window = None;
            }
            Some(Sheet::Approve { invite, .. }) => *invite = None,
            _ => {}
        }
        self.begun = None;
        self.close_sheet();
    }

    /// What had the focus may be gone after the step before.
    pub(crate) fn focus_step(&mut self) {
        if let Some(sheet) = &self.sheet {
            let field = sheets::first_field(sheet, byo_kit::device::is_phone(&self.window));
            self.page(|page| page.focus(field, ""));
        }
    }

    /// After signing in on a new device, the invite says which numbers there are, and whether another device has refused.
    pub(crate) fn look_at_approval(&mut self) {
        let Some(Sheet::Approve {
            digits,
            invite: Some(id),
            is_confirmed,
            error,
            ..
        }) = &mut self.sheet
        else {
            return;
        };
        let Some(invite) = self.model.invite(id) else {
            return;
        };
        match &*invite.state {
            "compare" => {
                if let Some(new) = sheets::six_digits(&invite.digits).filter(|new| *new != *digits)
                {
                    *digits = new;
                    *is_confirmed = false;
                }
                *is_confirmed |= invite.is_confirmed;
            }
            "failed" => {
                digits.clear();
                *is_confirmed = false;
                *error = match &*invite.error {
                    "expired" => tr!("Nobody has approved this in time. Sign in again.").to_owned(),
                    why => words::error(why),
                };
            }
            _ => {}
        }
    }

    pub(crate) fn go(&mut self, place: Place) {
        if self.place != place {
            self.place = place;
            self.grants = None;
            self.child_grants = None;
            self.is_for_children = false;
            self.has_no_grants = false;
            self.log = None;
            self.selected.clear();
            self.hours = 0;
        }
        self.load_grants();
    }

    pub(crate) fn load_grants(&mut self) {
        if !self.model.is_ready() {
            return;
        }
        if let Some(to) = self.subject() {
            let about = [val("to", &*to)];
            self.ask(LINK, "grants", &about, Asked::Grants(to));
        }
        if self.place == Place::Management && self.is_open {
            self.ask(LINK, "management-log", &[], Asked::Log);
        }
        if let Some(to) = self.children() {
            let about = [val("to", &*to)];
            self.ask(LINK, "grants", &about, Asked::Grants(to));
        }
    }

    pub(crate) fn want_photos(&mut self) {
        let Some(contacts) = self.contacts.clone() else {
            return;
        };
        let people = self.model.people.iter().map(|p| &p.contact);
        let is_new = |id: &&String| !id.is_empty() && !self.photos.contains_key(*id);
        let new: Vec<String> = people.filter(is_new).cloned().collect();
        for id in new {
            if self.photos.insert(id.clone(), None).is_none() {
                let props = [val("id", &*id), val("size", PHOTO.to_string())];
                self.ask(&contacts, "photo", &props, Asked::Photo(id));
            }
        }
    }
}
