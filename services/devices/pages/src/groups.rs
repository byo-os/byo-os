//! Families and other groups: members, roles, and what adults decide for children.

use super::*;
use byo_kit::tr;

impl Pages {
    /// `group` is empty for a family that isn't there yet.
    pub(crate) fn open_member(&mut self, group: String, seat: &str) {
        let role = sheets::roles_for(self, &group).first().map(|r| r.name);
        let joining = Joining {
            role: role.unwrap_or("adult").to_owned(),
            group,
            ..Joining::default()
        };
        self.open_sheet(Sheet::Member(joining), seat);
    }

    /// As what they should get into it is known already.
    pub(crate) fn choose_role_first(&mut self, role: &str) {
        let is_possible =
            |s: &Self, group: &str| sheets::roles_for(s, group).iter().any(|r| r.name == role);
        let group = match &self.sheet {
            Some(Sheet::Member(joining)) => joining.group.clone(),
            _ => return,
        };
        if is_possible(self, &group)
            && let Some(Sheet::Member(joining)) = &mut self.sheet
        {
            role.clone_into(&mut joining.role);
        }
        self.draw();
    }

    /// Someone was chosen for a group, or should be connected with first.
    pub(crate) fn choose_member(&mut self, seat: &str) {
        let Some(Sheet::Member(joining)) = &mut self.sheet else {
            return;
        };
        if joining.is_busy {
            return;
        }
        joining.error.clear();
        // The first member makes the family.
        if joining.group.is_empty() {
            joining.is_busy = true;
            let props = [val("kind", "family"), val("name", tr!("Family"))];
            let asked = Asked::Grouped {
                is_for_member: true,
            };
            self.ask(LINK, "create-group", &props, asked);
            return self.draw();
        }
        let group = joining.group.clone();
        let role = joining.role.clone();
        let is_trusted =
            joining.is_trusted && !matches!(&*role, "child" | "administrator" | "member");
        if joining.person.is_empty() {
            return match &*role {
                "child" => self.open_child(group, seat),
                _ => self.open_pair_for_member(group, role, is_trusted),
            };
        }
        let person = joining.person.clone();
        joining.is_busy = true;
        self.add_member(&group, &person, &role, is_trusted);
        self.draw();
    }

    pub(crate) fn add_member(&mut self, group: &str, person: &str, role: &str, is_trusted: bool) {
        let props = [
            val("group", group),
            val("person", person),
            val("role", role),
        ];
        let asked = Asked::Member(is_trusted.then(|| person.to_owned()));
        self.ask(LINK, "invite-member", &props, asked);
    }

    pub(crate) fn open_child(&mut self, group: String, seat: &str) {
        let naming = Naming {
            about: group,
            ..Naming::default()
        };
        self.open_sheet(Sheet::Child(naming), seat);
    }

    /// Someone in the group that is shown, or what the person that is shown is in a group. Only organizers change that.
    pub(crate) fn member_at(&self, at: usize) -> Option<(&model::Group, &model::Member)> {
        let (group, member) = match &self.place {
            Place::Person(id) => *self.model.memberships(id).get(at)?,
            _ => {
                let group = self.shown_group()?;
                (group, *self.model.members_of(&group.id).get(at)?)
            }
        };
        group.is_organizer().then_some((group, member))
    }

    pub(crate) fn choose_role(&mut self, at: usize, role: &str) -> bool {
        let (Some((group, member)), Some(role)) = (self.member_at(at), family::role(role)) else {
            return false;
        };
        if member.role == role.name {
            return true;
        }
        let name = self.model.name_of(member).to_owned();
        let kind = group.kind.clone();
        let (group, person) = (group.id.clone(), member.person.clone());
        let (title, text) = match role.name {
            "child" => (
                tr!(
                    "{kind, select, family {Make “{name}” a child in the family?} team {Make “{name}” a child in the team?} other {Make “{name}” a child in the group?}}",
                    kind,
                    name
                ),
                tr!(
                    "Adults then decide who “{name}” gets to know. “{name}” has to accept this first.",
                    name
                ),
            ),
            "administrator" => (
                tr!(
                    "{kind, select, family {Make “{name}” an administrator of the family?} team {Make “{name}” an administrator of the team?} other {Make “{name}” an administrator of the group?}}",
                    kind,
                    name
                ),
                tr!(
                    "“{name}” can then manage devices that allow it, and give out codes for new ones.",
                    name
                ),
            ),
            "organizer" => (
                tr!(
                    "{kind, select, family {Make “{name}” an organizer of the family?} team {Make “{name}” an organizer of the team?} other {Make “{name}” an organizer of the group?}}",
                    kind,
                    name
                ),
                tr!(
                    "“{name}” can then invite and remove people, and change roles, also yours.",
                    name
                ),
            ),
            _ => {
                self.set_role(&group, &person, role.name);
                return true;
            }
        };
        let alert = Alert::new(&title)
            .text(&text)
            .button("yes", tr!("Change Role"))
            .cancel();
        let alert = alert.with("only-people", "true");
        self.question(Question::Role(group, person, role.name), alert);
        true
    }

    pub(crate) fn set_role(&mut self, group: &str, person: &str, role: &str) {
        let props = [
            val("group", group),
            val("person", person),
            val("role", role),
        ];
        self.ask(
            LINK,
            "role",
            &props,
            Asked::Other(tr!("Can’t change the role")),
        );
    }

    pub(crate) fn expel(&mut self, at: usize) -> bool {
        let Some((group, member)) = self.member_at(at) else {
            return false;
        };
        let name = self.model.name_of(member);
        let title = tr!(
            "{kind, select, family {Remove “{name}” from the family?} team {Remove “{name}” from the team?} other {Remove “{name}” from the group?}}",
            kind = &*group.kind,
            name
        );
        let text = tr!(
            "This counts for everyone in it. “{name}” can no longer open what it shares, but stays one of your contacts.",
            name
        );
        let question = Question::Expel(group.id.clone(), member.person.clone());
        self.ask_first(question, &title, &text, tr!("Remove"));
        true
    }

    pub(crate) fn act_on_group(&mut self, name: &str, seat: &str) -> bool {
        let Some(group) = self.shown_group() else {
            return false;
        };
        let id = group.id.clone();
        let props = [val("group", &*id)];
        match name {
            "add-member" => self.open_member(id, seat),
            "join-group" => self.ask(
                LINK,
                "join-group",
                &props,
                Asked::Other(tr!("Can’t join this group")),
            ),
            "decline-group" => {
                self.ask(
                    LINK,
                    "leave-group",
                    &props,
                    Asked::Other(tr!("Can’t decline the invitation")),
                );
            }
            "refuse-role" => {
                self.ask(
                    LINK,
                    "refuse-role",
                    &props,
                    Asked::Other(tr!("Can’t refuse this role")),
                );
            }
            _ => {
                let title = tr!(
                    "{kind, select, family {Leave the family “{name}”?} team {Leave the team “{name}”?} other {Leave the group “{name}”?}}",
                    kind = &*group.kind,
                    name = &*group.name
                );
                let text = match &*group.role {
                    "child" => tr!("An adult has to allow this first."),
                    _ => {
                        tr!(
                            "You can no longer open what it shares. The others stay your contacts. To come back, someone has to invite you."
                        )
                    }
                };
                // Translators: The button to leave a group of people
                self.ask_first(Question::Leave(id), &title, text, tr!("Leave"));
            }
        }
        true
    }

    pub(crate) fn answer_child(&mut self, question: &str, is_allowed: bool) {
        let props = [
            val("question", question),
            val("allow", is_allowed.to_string()),
        ];
        let title = tr!("Can’t answer this");
        self.ask(LINK, "answer-child", &props, Asked::Other(title));
    }

    /// The same for one in the list of requests
    pub(crate) fn answer_request(&mut self, at: usize, is_allowed: bool) -> bool {
        let question = self.model.questions.get(at);
        // Nobody should allow what this version can't explain.
        let question = question.filter(|q| !is_allowed || family::is_known(&q.what));
        let Some(id) = question.map(|q| q.id.clone()) else {
            return false;
        };
        self.answer_child(&id, is_allowed);
        true
    }

    pub(crate) fn choose_limit(&mut self, what: &str, answer: &str) -> bool {
        let Place::Person(child) = &self.place else {
            return false;
        };
        let is_answer = family::ANSWERS.iter().any(|a| a.0 == answer);
        if !self.model.is_child_of_mine(child) || !family::is_known(what) || !is_answer {
            return false;
        }
        let props = [
            val("child", &**child),
            val("what", what),
            val("answer", answer),
        ];
        self.ask(
            LINK,
            "limit",
            &props,
            Asked::Other(tr!("Can’t change what this child can do")),
        );
        true
    }

    pub(crate) fn put_into_group(&mut self, at: usize, is_in: bool) -> bool {
        let Place::Person(id) = &self.place else {
            return false;
        };
        let (Some(person), Some(group)) =
            (self.model.person(id), self.model.lists().get(at).copied())
        else {
            return false;
        };
        let mut groups: Vec<&str> = person.groups.iter().map(|g| &**g).collect();
        groups.retain(|g| *g != group.id);
        if is_in {
            groups.push(&group.id);
        }
        let props = [val("person", &**id), val("groups", groups.join(" "))];
        self.ask(
            LINK,
            "put",
            &props,
            Asked::Other(tr!("Can’t change the lists")),
        );
        true
    }
}
