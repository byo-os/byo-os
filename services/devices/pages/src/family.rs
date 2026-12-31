//! Families and other groups that all members see in the same way: their roles, and what adults decide for children. What
//! they mean is in `services/devices/CONNECTED.md`, under “Shared groups” and “Children”.

use crate::model::{Group, Member, Model, Person};

#[derive(Debug, PartialEq)]
pub struct Role {
    pub name: &'static str,
    pub label: &'static str,
    /// As in “invites you as an adult”
    pub article: &'static str,
    /// For whoever invites someone
    pub note: &'static str,
}

const ORGANIZER: Role = Role {
    name: "organizer",
    label: "Organizer",
    article: "an organizer",
    note: "Can also invite and remove people, and change roles.",
};

static FAMILY: [Role; 3] = [
    ORGANIZER,
    Role {
        name: "adult",
        label: "Adult",
        article: "an adult",
        note: "Has their own account, and helps to decide for the children.",
    },
    Role {
        name: "child",
        label: "Child",
        article: "a child",
        note: "Adults approve who they get to know, and who can send them files or see their screen. The child sees these rules.",
    },
];

static TEAM: [Role; 3] = [
    ORGANIZER,
    Role {
        name: "administrator",
        label: "Administrator",
        article: "an administrator",
        note: "Can also manage devices that allow it.",
    },
    Role {
        name: "member",
        label: "Member",
        article: "a member",
        note: "Uses what the team shares.",
    },
];

pub const KINDS: [(&str, &str); 3] = [
    ("family", "Family"),
    ("household", "Group"),
    ("team", "Team"),
];

pub fn roles(kind: &str) -> &'static [Role] {
    match kind {
        "team" => &TEAM,
        _ => &FAMILY,
    }
}

/// `None` for one that this version doesn't know
pub fn role(name: &str) -> Option<&'static Role> {
    FAMILY.iter().chain(&TEAM).find(|r| r.name == name)
}

/// As in “Leave Family…”
pub fn title(kind: &str) -> &'static str {
    KINDS.iter().find(|k| k.0 == kind).map_or("Group", |k| k.1)
}

/// As in “Invites you to the family”
pub fn word(kind: &str) -> &'static str {
    match kind {
        "family" => "family",
        "household" => "group",
        "team" => "team",
        _ => "group",
    }
}

/// What adults can allow a child: its name, what it is, and what it is in a question of this child
pub struct Limit {
    pub name: &'static str,
    pub label: &'static str,
    question: &'static str,
}

pub static LIMITS: [Limit; 6] = [
    Limit {
        name: "people",
        label: "Get to know people outside the family",
        question: "wants to add",
    },
    Limit {
        name: "groups",
        label: "Join other groups",
        question: "wants to join",
    },
    Limit {
        name: "leave",
        label: "Leave the family",
        question: "wants to leave",
    },
    Limit {
        name: "send",
        label: "Get files from people outside the family",
        question: "wants to get files from",
    },
    Limit {
        name: "screen",
        label: "Show their screen to people outside the family",
        question: "wants to show their screen to",
    },
    Limit {
        name: "control",
        label: "Let people outside the family control their devices",
        question: "wants to let their devices be controlled by",
    },
];

pub const ANSWERS: [(&str, &str); 3] = [
    ("ask", "Ask an adult"),
    ("always", "Allow"),
    ("never", "Don’t Allow"),
];

/// Such as “Ben wants to add Mia Chen”
pub fn question(child: &str, what: &str, about: &str) -> String {
    let limit = LIMITS.iter().find(|l| l.name == what);
    // Nobody should allow something that this app can't explain, see [`is_known`].
    let what = limit.map_or("wants something that this version doesn’t know:", |l| {
        l.question
    });
    format!("“{child}” {what} “{about}”")
}

/// What this is, for a list of decisions
pub fn label(what: &str) -> &'static str {
    let limit = LIMITS.iter().find(|l| l.name == what);
    limit.map_or("Something that this version doesn’t know", |l| l.label)
}

pub fn is_known(what: &str) -> bool {
    LIMITS.iter().any(|l| l.name == what)
}

impl Group {
    /// A family knows all devices of its members. In other groups, they choose.
    pub fn has_choice_of_devices(&self) -> bool {
        self.is_shared && self.kind != "family" && !self.is_invitation()
    }

    pub fn is_invitation(&self) -> bool {
        self.is_shared && self.state == "invited"
    }

    pub fn is_organizer(&self) -> bool {
        self.is_shared && !self.is_invitation() && self.role == "organizer"
    }

    /// A member can be asked to take another role, such as that of a child.
    pub fn has_question(&self) -> bool {
        self.is_invitation() || self.is_shared && !self.asked_role.is_empty()
    }

    pub fn can_invite(&self) -> bool {
        self.is_organizer() || self.is_adult() && self.adults_invite
    }

    /// Whether one is asked by children, and helps to decide for them
    pub fn is_adult(&self) -> bool {
        self.is_shared && !self.is_invitation() && matches!(&*self.role, "organizer" | "adult")
    }
}

impl Model {
    /// The one that this account is in
    pub fn family(&self) -> Option<&Group> {
        let is_one = |g: &&Group| g.is_shared && g.kind == "family" && !g.is_invitation();
        self.groups.iter().find(is_one)
    }

    /// A child of a group in which this account is an adult
    pub fn is_child_of_mine(&self, person: &str) -> bool {
        self.roles_of(person).any(|(group, member)| {
            member.role == "child" && member.state != "invited" && group.is_adult()
        })
    }

    /// This account is that of a child.
    pub fn is_child(&self) -> bool {
        let is_child = |g: &Group| g.is_shared && !g.is_invitation() && g.role == "child";
        self.groups.iter().any(is_child)
    }

    /// In which shared groups someone is, and as what
    pub fn roles_of(&self, person: &str) -> impl Iterator<Item = (&Group, &Member)> {
        let all = self.members.iter().filter(move |m| m.person == person);
        all.filter_map(move |m| Some((self.group(&m.group).filter(|g| g.is_shared)?, m)))
    }

    /// The other members of a shared group, in the same order for as long as nobody comes or goes
    /// The shared groups that someone is in, not those that they or this account are only invited to
    pub fn memberships(&self, person: &str) -> Vec<(&Group, &Member)> {
        let all = self.roles_of(person);
        all.filter(|(group, _)| !group.is_invitation()).collect()
    }

    pub fn members_of(&self, group: &str) -> Vec<&Member> {
        self.members.iter().filter(|m| m.group == group).collect()
    }

    pub fn name_of<'a>(&'a self, member: &'a Member) -> &'a str {
        match self.person(&member.person) {
            Some(person) => &person.name,
            None => &member.name,
        }
    }

    /// Only one can change anything, and nobody could if they lost their account.
    pub fn needs_organizer(&self, group: &Group) -> bool {
        let members = self.members_of(&group.id);
        let has = |role: &str| {
            members
                .iter()
                .any(|m| m.role == role && m.state != "invited")
        };
        group.is_organizer() && !has("organizer") && has("adult")
    }

    /// The last organizer has to name another one first.
    pub fn can_leave(&self, group: &Group) -> bool {
        let members = self.members_of(&group.id);
        let mut others = members.iter().filter(|m| m.state != "invited").peekable();
        group.is_shared
            && !group.is_invitation()
            && (!group.is_organizer()
                || others.peek().is_none()
                || others.any(|m| m.role == "organizer"))
    }

    /// Who could be invited to a group: those that one knows, and who aren't in it
    pub fn could_join(&self, group: &str) -> Vec<&Person> {
        let members = self.members_of(group);
        let is_new =
            |p: &&Person| p.state == "accepted" && members.iter().all(|m| m.person != p.id);
        self.people.iter().filter(is_new).collect()
    }

    /// The family in which someone is an adult, if they are in one
    pub fn adult_in(&self, person: &str) -> Option<&Group> {
        let is_adult = |(group, member): &(&Group, &Member)| {
            group.kind == "family" && matches!(&*member.role, "organizer" | "adult")
        };
        self.roles_of(person).find(is_adult).map(|(group, _)| group)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model(members: &[(&str, &str, &str)]) -> Model {
        let member = |(person, role, state): &(&str, &str, &str)| Member {
            group: "lee".into(),
            person: (*person).into(),
            role: (*role).into(),
            state: (*state).into(),
            ..Member::default()
        };
        Model {
            groups: vec![Group {
                id: "lee".into(),
                kind: "family".into(),
                is_shared: true,
                role: "organizer".into(),
                state: "member".into(),
                ..Group::default()
            }],
            members: members.iter().map(member).collect(),
            ..Model::default()
        }
    }

    #[test]
    fn the_last_organizer_stays() {
        let can = |members: &[(&str, &str, &str)]| {
            let model = model(members);
            model.can_leave(&model.groups[0])
        };
        assert!(can(&[]));
        assert!(can(&[("bo", "adult", "invited")]));
        assert!(!can(&[("bo", "adult", "member")]));
        assert!(!can(&[
            ("bo", "organizer", "invited"),
            ("eve", "child", "member")
        ]));
        assert!(can(&[
            ("bo", "adult", "member"),
            ("eve", "organizer", "member")
        ]));
    }

    #[test]
    fn who_decides_for_whom() {
        let mut model = model(&[("ben", "child", "member"), ("bo", "adult", "member")]);
        assert!(model.is_child_of_mine("ben") && !model.is_child_of_mine("bo"));
        assert!(model.needs_organizer(&model.groups[0]) && !model.is_child());
        assert!(model.adult_in("bo").is_some() && model.adult_in("ben").is_none());
        model.groups[0].role = "child".into();
        assert!(!model.is_child_of_mine("ben") && model.is_child());
        // It isn't one before that was accepted.
        model.groups[0].state = "invited".into();
        assert!(!model.is_child());
    }

    #[test]
    fn questions() {
        assert_eq!(question("Ben", "people", "Mia"), "“Ben” wants to add “Mia”");
        assert!(!is_known("fly"));
    }
}
