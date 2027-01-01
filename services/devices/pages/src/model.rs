//! What `byo-devices` says, as its objects have it. See `services/devices/CONNECTED.md`.
//!
//! Names are from other devices, so they are only text here, and never longer than what can be shown.

use byo::tree::ObjectTree;
use byo_kit::objects::{Object, is, text};
use byo_kit::tr;

/// What we look at of others
pub const TYPES: [&str; 17] = [
    "link-account",
    "linked-device",
    "linked-person",
    "linked-group",
    "group-member",
    "group-question",
    "child-limit",
    "child-decision",
    "link-invite",
    "link-manager",
    "link-change",
    "link-refusal",
    "help-session",
    "link-use",
    "nearby-device",
    "contacts",
    "user-account",
];

/// How many of each are shown. Nobody has that many.
const MOST: usize = 500;
/// How many uses are shown
const MOST_USES: usize = 20;
const LONGEST: usize = 80;

/// The list that is always there
const FRIENDS: &str = "friends";
pub const OWN: &str = "own";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum State {
    Online,
    Asleep,
    #[default]
    Offline,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub system: String,
    pub is_own: bool,
    pub is_this: bool,
    /// This device is a guest there, for `may` and until then.
    pub is_guest: bool,
    pub may: Vec<String>,
    pub until: Option<i64>,
    pub is_shared: bool,
    pub person: String,
    /// The team that has set it up, if it is nobody's own
    pub group: String,
    pub state: State,
    pub way: String,
    pub rtt: Option<u32>,
    pub seen: Option<i64>,
    pub services: Vec<String>,
    /// Someone has got back in to the account with it, and nobody has confirmed that at this device.
    pub is_unconfirmed: bool,
    /// Someone has got back in with this device, and nobody has confirmed that at the other one, so that gives us nothing.
    pub has_not_rejoined: bool,
    /// Which computer it is. Several people can use one, and each of them has a device of their own on it.
    pub computer: String,
    /// It was reported as lost: `waiting` until it is online, then `locked`
    pub lost: String,
    /// What this account may do there as an administrator
    pub tasks: Vec<String>,
    /// How it came in: `password`, `people` or `kit`
    pub joined: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Person {
    pub id: String,
    pub name: String,
    pub groups: Vec<String>,
    /// The ID of a contact, which someone has chosen here
    pub contact: String,
    pub is_verified: bool,
    /// They can help this account to get back in.
    pub is_trusted: bool,
    /// They have lost their devices, and a new one asks for help.
    pub is_recovering: bool,
    /// Someone has entered their digits here.
    pub is_confirmed: bool,
    /// They have chosen us to help them with that.
    pub trusts_me: bool,
    /// They got back in, so it could be somebody else until the numbers were compared again.
    pub was_recovered: bool,
    pub state: String,
    pub address: String,
}

/// A shared group such as a family, whose members all see the same, or a private list
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub id: String,
    pub name: String,
    /// `family`, `household`, `team` or `list`
    pub kind: String,
    pub is_shared: bool,
    /// One's own in it
    pub role: String,
    pub state: String,
    /// The person who has invited, if one is
    pub by: String,
    /// The role that one is asked to take, as a member
    pub asked_role: String,
    /// Organizers have allowed adults to invite others.
    pub adults_invite: bool,
    /// The devices of this account that the others know. A family knows all.
    pub known: Vec<String>,
}

impl Group {
    /// A list that someone made, so it can be renamed and removed.
    pub fn is_own_list(&self) -> bool {
        !self.is_shared && self.id != OWN && self.id != FRIENDS
    }
}

/// Somebody else in a shared group
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Member {
    pub group: String,
    pub person: String,
    /// For those that one doesn't know yet, as in an invitation
    pub name: String,
    pub role: String,
    pub state: String,
    /// Who has invited them, and so knows them
    pub by: String,
}

/// What a child wants to do, which an adult has to allow
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub id: String,
    pub child: String,
    pub what: String,
    pub about: String,
}

/// What adults have decided for a child. For that child itself, `child` is empty.
#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub child: String,
    pub what: String,
    pub answer: String,
}

/// How a question was answered
#[derive(Debug, Clone, PartialEq)]
pub struct Decision {
    pub child: String,
    pub what: String,
    pub about: String,
    pub is_allowed: bool,
    pub by: String,
    pub time: i64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Account {
    pub state: String,
    pub name: String,
    /// Nothing if it is only the local network
    pub server: String,
    pub server_state: String,
    /// The ways to get back in: `devices`, `people`, `password` and `kit`
    pub recovery: Vec<String>,
    /// A new device wants to get in to it, without one of the others.
    pub is_recovering: bool,
    /// The server lets people get back in with a password.
    pub has_passwords: bool,
    /// The address for that, if one was set
    pub email: String,
    /// Our own such as `ana@example.org`
    pub address: String,
    /// What a trusted person has to be told
    pub digits: Option<String>,
    /// Someone who helps has confirmed it, or a password was right.
    pub has_piece: bool,
    /// Until when someone who has signed in has to wait
    pub wait: Option<i64>,
    /// There is a passphrase for remote access.
    pub has_passphrase: bool,
    /// For how many days one's other devices can refuse a recovery
    pub recovery_wait: u32,
    /// A shorter time that only counts later, and from when
    pub recovery_wait_next: Option<(u32, i64)>,
    /// The server is an older one that always uses this time.
    pub is_wait_fixed: bool,
    /// Until when someone who recovers it has to wait
    pub recovering_until: Option<i64>,
    /// When it is asked for: `once`, `month`, `always` or `here`
    pub passphrase_when: String,
    pub visible: Option<i64>,
    /// Until when anyone nearby can send something
    pub receiving: Option<i64>,
    pub is_paused: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Invite {
    pub id: String,
    pub is_for_person: bool,
    /// It is for the first device of a child, who gets an account with it.
    pub is_for_child: bool,
    /// It is a pass, which can be used until it ends, for `features`. On the device that uses one, it has no `text`.
    pub is_for_guest: bool,
    pub features: Vec<String>,
    /// This device has an account already, and would move to the one that is called `account`.
    pub is_move: bool,
    pub account: String,
    pub code: String,
    pub text: String,
    pub digits: String,
    pub name: String,
    pub state: String,
    /// Neither device has an account yet, and it is made here.
    pub is_found: bool,
    /// There is no server that knows the code, so the other device has to be in the same network.
    pub is_searching: bool,
    /// The service asks about it in a window of its own.
    pub is_asked: bool,
    /// Someone has agreed here, but not on the other side yet.
    pub is_confirmed: bool,
    pub error: String,
    pub until: Option<i64>,
}

/// Something that another device has used on this one
#[derive(Debug, Clone, PartialEq)]
pub struct Use {
    pub device: String,
    pub feature: String,
    pub time: i64,
}

/// Who may manage this device
#[derive(Debug, Clone, PartialEq)]
pub struct Manager {
    /// As for a grant, such as `person:sam` or `group:office/administrator`
    pub to: String,
    pub name: String,
}

/// Ways to get back in were changed, which only counts from `until`, and can be refused before.
#[derive(Debug, Clone, PartialEq)]
pub struct Change {
    pub id: String,
    /// `password`, `people` or `kit`
    pub what: String,
    /// The one with which it was done
    pub device: String,
    pub until: Option<i64>,
}

/// Someone wanted something, and nobody has allowed it.
#[derive(Debug, Clone, PartialEq)]
pub struct Refusal {
    pub id: String,
    pub device: String,
    pub feature: String,
    pub time: i64,
}

/// Somebody helps here, or was asked to
#[derive(Debug, Clone, PartialEq)]
pub struct Help {
    pub id: String,
    pub name: String,
    pub is_active: bool,
    pub can_control: bool,
    /// They can make changes for which one needs to be an administrator.
    pub is_elevated: bool,
}

#[derive(Debug, Default)]
pub struct Model {
    /// Nothing while the service isn't there
    pub account: Option<Account>,
    pub devices: Vec<Device>,
    pub people: Vec<Person>,
    pub groups: Vec<Group>,
    pub members: Vec<Member>,
    pub questions: Vec<Question>,
    pub limits: Vec<Limit>,
    pub decisions: Vec<Decision>,
    pub invites: Vec<Invite>,
    pub managers: Vec<Manager>,
    pub help: Vec<Help>,
    pub changes: Vec<Change>,
    pub refusals: Vec<Refusal>,
    pub uses: Vec<Use>,
    /// Devices in the same network that could be paired: IDs, names and kinds
    pub nearby: Vec<(String, String, String)>,
    /// What the user of this computer is called, for the name of a new account
    pub user: String,
}

/// One line, without anything that changes the direction of the text around it
pub fn clean(name: &str) -> String {
    let is_shown = |c: &char| {
        let turns = matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
        !c.is_control() && !turns
    };
    let name: String = name.chars().filter(is_shown).take(LONGEST).collect();
    name.trim().to_owned()
}

/// An ID without the name of the program
fn local(id: &str) -> String {
    id.rsplit(':').next().unwrap_or_default().to_owned()
}

fn named(object: &Object, name: &str, otherwise: &str) -> String {
    let name = clean(text(object, name));
    if name.is_empty() {
        return otherwise.to_owned();
    }
    name
}

/// A flag, which can also be written as `name=true`
fn is_on(object: &Object, name: &str) -> bool {
    is(object, name) && !matches!(text(object, name), "false" | "no" | "0")
}

fn time(object: &Object, name: &str) -> Option<i64> {
    text(object, name).parse().ok().filter(|t| *t > 0)
}

fn device(object: &Object) -> Device {
    Device {
        id: local(&object.id),
        name: named(object, "name", tr!("Unnamed Device")),
        kind: text(object, "kind").to_owned(),
        system: clean(text(object, "system")),
        is_own: is_on(object, "own"),
        is_this: is_on(object, "this"),
        is_guest: is_on(object, "guest"),
        may: words(text(object, "may")),
        until: time(object, "until"),
        is_shared: is_on(object, "shared"),
        person: local(text(object, "person")),
        group: local(text(object, "group")),
        state: match text(object, "state") {
            "online" => State::Online,
            "asleep" => State::Asleep,
            _ => State::Offline,
        },
        way: text(object, "way").to_owned(),
        rtt: text(object, "rtt").parse::<f64>().ok().map(|r| r as u32),
        seen: time(object, "seen"),
        services: words(text(object, "services")),
        is_unconfirmed: is_on(object, "unconfirmed"),
        has_not_rejoined: is_on(object, "not-rejoined"),
        computer: text(object, "computer").to_owned(),
        lost: text(object, "lost").to_owned(),
        tasks: words(text(object, "manage")),
        joined: text(object, "joined").to_owned(),
    }
}

/// Lists have spaces, commas or lines between what is in them.
fn words(list: &str) -> Vec<String> {
    let all = list.split(|c: char| c.is_whitespace() || c == ',');
    let all = all.filter(|w| !w.is_empty()).map(local);
    all.take(MOST).collect()
}

fn person(object: &Object) -> Person {
    Person {
        id: local(&object.id),
        name: named(object, "name", tr!("Unnamed Person")),
        groups: words(text(object, "groups")),
        contact: text(object, "contact").to_owned(),
        is_verified: is_on(object, "verified"),
        is_trusted: is_on(object, "trusted"),
        trusts_me: is_on(object, "trusts-me"),
        is_recovering: is_on(object, "recovering"),
        is_confirmed: is_on(object, "confirmed"),
        was_recovered: is_on(object, "recovered") && !is_on(object, "verified"),
        state: text(object, "state").to_owned(),
        address: clean(text(object, "address")),
    }
}

fn group(object: &Object) -> Group {
    Group {
        id: local(&object.id),
        name: named(object, "name", tr!("Unnamed Group")),
        kind: text(object, "kind").to_owned(),
        is_shared: is_on(object, "shared"),
        role: text(object, "role").to_owned(),
        state: text(object, "state").to_owned(),
        by: local(text(object, "by")),
        asked_role: text(object, "asked-role").to_owned(),
        adults_invite: is_on(object, "adults-invite"),
        known: words(text(object, "devices")),
    }
}

/// `None` for this account itself, whose role the group has
fn member(object: &Object) -> Option<Member> {
    let person = local(text(object, "person"));
    if person.is_empty() || is_on(object, "own") {
        return None;
    }
    Some(Member {
        group: local(text(object, "group")),
        person,
        name: named(object, "name", tr!("Unnamed Person")),
        role: text(object, "role").to_owned(),
        state: text(object, "state").to_owned(),
        by: local(text(object, "by")),
    })
}

fn question(object: &Object) -> Question {
    Question {
        id: local(&object.id),
        child: local(text(object, "child")),
        what: text(object, "what").to_owned(),
        about: named(object, "about", tr!("someone without a name")),
    }
}

fn decision(object: &Object) -> Option<Decision> {
    Some(Decision {
        child: local(text(object, "child")),
        what: text(object, "what").to_owned(),
        about: named(object, "about", tr!("someone without a name")),
        is_allowed: is_on(object, "allow"),
        by: local(text(object, "by")),
        time: time(object, "time")?,
    })
}

fn invite(object: &Object) -> Invite {
    Invite {
        id: local(&object.id),
        is_for_person: text(object, "purpose") == "person",
        is_for_child: text(object, "purpose") == "child",
        is_for_guest: text(object, "purpose") == "guest",
        features: words(text(object, "features")),
        is_move: is_on(object, "move"),
        account: clean(text(object, "account")),
        code: clean(text(object, "code")),
        text: text(object, "text").to_owned(),
        digits: text(object, "digits").to_owned(),
        name: clean(text(object, "name")),
        state: text(object, "state").to_owned(),
        is_found: is_on(object, "found"),
        is_searching: is_on(object, "searching"),
        is_asked: is_on(object, "asked"),
        is_confirmed: is_on(object, "confirmed"),
        error: text(object, "error").to_owned(),
        until: time(object, "until"),
    }
}

/// The choices for that. Nothing else is taken for one.
pub const WAITS: [u32; 5] = [0, 1, 3, 7, 14];

fn recovery_wait(days: &str) -> Option<u32> {
    days.parse().ok().filter(|d| WAITS.contains(d))
}

fn account(object: &Object) -> Account {
    Account {
        state: text(object, "state").to_owned(),
        name: clean(text(object, "name")),
        server: clean(text(object, "server")),
        server_state: text(object, "server-state").to_owned(),
        recovery: words(text(object, "recovery")),
        is_recovering: is_on(object, "recovering"),
        has_passwords: is_on(object, "passwords"),
        email: clean(text(object, "email")),
        address: clean(text(object, "address")),
        digits: text(object, "digits")
            .split(',')
            .next()
            .and_then(crate::sheets::six_digits),
        has_piece: !matches!(text(object, "pieces"), "" | "0"),
        wait: time(object, "wait"),
        has_passphrase: is_on(object, "passphrase"),
        recovery_wait: recovery_wait(text(object, "recovery-wait")).unwrap_or(3),
        recovery_wait_next: recovery_wait(text(object, "recovery-wait-next"))
            .zip(time(object, "recovery-wait-from")),
        is_wait_fixed: is_on(object, "recovery-wait-fixed"),
        recovering_until: time(object, "recovering-until"),
        passphrase_when: text(object, "passphrase-when").to_owned(),
        visible: time(object, "visible"),
        receiving: time(object, "receiving"),
        is_paused: is_on(object, "paused"),
    }
}

impl Model {
    pub fn read(tree: &ObjectTree) -> Self {
        let all = |kind: &str| tree.objects_of_type(kind).into_iter().take(MOST);
        let mut devices: Vec<_> = all("linked-device").map(device).collect();
        devices.sort_by_key(|d| (!d.is_this, d.name.to_lowercase(), d.id.clone()));
        let mut people: Vec<_> = all("linked-person").map(person).collect();
        people.sort_by_key(|p| (p.name.to_lowercase(), p.id.clone()));
        let mut groups: Vec<_> = all("linked-group").map(group).collect();
        groups.retain(|g| g.id != OWN);
        if groups.iter().all(|g| g.id != FRIENDS) {
            groups.push(Group {
                id: FRIENDS.to_owned(),
                name: tr!("Friends").to_owned(),
                kind: "list".to_owned(),
                ..Group::default()
            });
        }
        groups.sort_by_key(|g| {
            (
                !g.is_shared,
                g.id != FRIENDS,
                g.name.to_lowercase(),
                g.id.clone(),
            )
        });
        let mut members: Vec<_> = all("group-member").filter_map(member).collect();
        members.sort_by_key(|m| (m.name.to_lowercase(), m.person.clone()));
        let mut questions: Vec<_> = all("group-question").map(question).collect();
        questions.sort_by(|a, b| a.id.cmp(&b.id));
        let limits = all("child-limit").map(|l| Limit {
            child: local(text(l, "child")),
            what: text(l, "what").to_owned(),
            answer: text(l, "answer").to_owned(),
        });
        let mut decisions: Vec<_> = all("child-decision").filter_map(decision).collect();
        decisions.sort_by_key(|d| (-d.time, d.child.clone(), d.about.clone()));
        let mut invites: Vec<_> = all("link-invite").map(invite).collect();
        invites.sort_by(|a, b| a.id.cmp(&b.id));
        let mut managers: Vec<_> = all("link-manager")
            .map(|m| Manager {
                to: clean(text(m, "to")),
                name: named(m, "name", tr!("Unnamed Administrator")),
            })
            .collect();
        managers.sort_by(|a, b| a.to.cmp(&b.to));
        let mut help: Vec<_> = all("help-session")
            .map(|h| Help {
                id: local(&h.id),
                name: clean(text(h, "name")),
                is_active: text(h, "state") == "active",
                can_control: is_on(h, "control"),
                is_elevated: is_on(h, "elevated"),
            })
            .collect();
        help.sort_by(|a, b| a.id.cmp(&b.id));
        let mut changes: Vec<_> = all("link-change")
            .map(|c| Change {
                id: local(&c.id),
                what: text(c, "what").to_owned(),
                device: local(text(c, "device")),
                until: time(c, "until"),
            })
            .collect();
        changes.sort_by(|a, b| a.id.cmp(&b.id));
        let mut refusals: Vec<_> = all("link-refusal")
            .filter_map(|r| {
                Some(Refusal {
                    id: local(&r.id),
                    device: local(text(r, "device")),
                    feature: text(r, "feature").to_owned(),
                    time: time(r, "time")?,
                })
            })
            .collect();
        refusals.sort_by_key(|r| (-r.time, r.id.clone()));
        refusals.truncate(MOST_USES);
        let mut uses: Vec<_> = all("link-use")
            .filter_map(|u| {
                Some(Use {
                    device: local(text(u, "device")),
                    feature: text(u, "feature").to_owned(),
                    time: time(u, "time")?,
                })
            })
            .collect();
        uses.sort_by_key(|u| (-u.time, u.device.clone(), u.feature.clone()));
        uses.truncate(MOST_USES);
        let mut nearby: Vec<_> = all("nearby-device")
            .map(|d| {
                let name = named(d, "name", tr!("Unnamed Device"));
                (local(&d.id), name, text(d, "kind").to_owned())
            })
            .collect();
        nearby.sort_by_key(|(id, name, _)| (name.to_lowercase(), id.clone()));
        let user = all("user-account").find(|u| is_on(u, "own"));
        Self {
            user: user.map_or(String::new(), |u| clean(text(u, "name"))),
            account: all("link-account").next().map(account),
            devices,
            people,
            groups,
            members,
            questions,
            limits: limits.collect(),
            decisions,
            invites,
            managers,
            help,
            changes,
            refusals,
            uses,
            nearby,
        }
    }

    pub fn is_ready(&self) -> bool {
        self.account.as_ref().is_some_and(|a| a.state == "ready")
    }

    /// Whether someone can sign in with a password if all devices are lost
    pub fn has_password(&self) -> bool {
        let account = self.account.as_ref();
        account.is_some_and(|a| a.recovery.iter().any(|w| w == "password"))
    }

    /// Own devices that nobody has confirmed here
    pub fn unconfirmed(&self) -> impl Iterator<Item = &Device> {
        self.devices
            .iter()
            .filter(|d| d.is_own && !d.is_this && d.is_unconfirmed)
    }

    pub fn this(&self) -> Option<&Device> {
        self.devices.iter().find(|d| d.is_this)
    }

    pub fn device(&self, id: &str) -> Option<&Device> {
        self.devices.iter().find(|d| d.id == id)
    }

    pub fn person(&self, id: &str) -> Option<&Person> {
        self.people.iter().find(|p| p.id == id)
    }

    pub fn group(&self, id: &str) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    pub fn invite(&self, id: &str) -> Option<&Invite> {
        self.invites.iter().find(|i| i.id == id)
    }

    pub fn devices_of(&self, person: &str) -> Vec<&Device> {
        let is_theirs = |d: &&Device| !d.is_own && d.person == person;
        self.devices.iter().filter(is_theirs).collect()
    }

    /// Those of this account that belong to nobody else
    pub fn own_devices(&self) -> Vec<&Device> {
        self.devices
            .iter()
            .filter(|d| d.is_own && !d.is_shared)
            .collect()
    }

    /// Who else uses the same computer
    pub fn others_on(&self, device: &Device) -> Vec<&str> {
        let is_there = |d: &&Device| {
            !device.computer.is_empty() && d.computer == device.computer && d.id != device.id
        };
        let mut all: Vec<&str> = self
            .devices
            .iter()
            .filter(is_there)
            .filter_map(|d| match d.is_own {
                true => Some("you"),
                false => self.person(&d.person).map(|p| &*p.name),
            })
            .collect();
        all.sort_unstable();
        all.dedup();
        all
    }

    /// Devices of others that this one may use as a guest
    pub fn hosts(&self) -> impl Iterator<Item = &Device> {
        self.devices.iter().filter(|d| d.is_guest)
    }

    /// Codes for guests that can still be used
    pub fn passes(&self) -> Vec<&Invite> {
        self.invites
            .iter()
            .filter(|i| i.is_for_guest && !i.text.is_empty())
            .collect()
    }

    /// Devices of the members of a group that this account may manage
    pub fn managed_in(&self, group: &str) -> Vec<&Device> {
        let is_member = |d: &Device| {
            self.members
                .iter()
                .any(|m| m.group == group && m.person == d.person)
        };
        let is_managed =
            |d: &&Device| !d.is_this && !d.tasks.is_empty() && (d.group == group || is_member(d));
        self.devices.iter().filter(is_managed).collect()
    }

    /// Who can help to get back in
    pub fn trusted(&self) -> Vec<&Person> {
        let is_trusted = |p: &&Person| p.is_trusted && p.state == "accepted";
        self.people.iter().filter(is_trusted).collect()
    }

    /// Who could be asked to do that
    pub fn could_be_trusted(&self) -> Vec<&Person> {
        let is_free = |p: &&Person| !p.is_trusted && p.state == "accepted";
        self.people.iter().filter(is_free).collect()
    }

    /// Nothing would bring the account back if this device is lost.
    pub fn is_at_risk(&self) -> bool {
        // Without a server, there are no other ways at all, and the page says so.
        let is_way = |w: &String| matches!(&**w, "devices" | "people" | "password" | "kit");
        let account = self.account.as_ref();
        account.is_some_and(|a| {
            a.state == "ready" && !a.server.is_empty() && !a.recovery.iter().any(is_way)
        })
    }

    pub fn question(&self, id: &str) -> Option<&Question> {
        self.questions.iter().find(|q| q.id == id)
    }

    /// Private lists, of which there is always one
    pub fn lists(&self) -> Vec<&Group> {
        self.groups.iter().filter(|g| !g.is_shared).collect()
    }

    /// What adults have decided about something, for a child or, if that is empty, for this account
    pub fn limit(&self, child: &str, what: &str) -> &str {
        let is_it = |l: &&Limit| l.child == child && l.what == what;
        let answer = self.limits.iter().find(is_it).map_or("ask", |l| &*l.answer);
        // Adults are asked about whatever isn't clear.
        match answer {
            "always" | "never" => answer,
            _ => "ask",
        }
    }

    /// Who is in a private list
    pub fn in_list(&self, group: &str) -> Vec<&Person> {
        let is_in = |p: &&Person| p.state == "accepted" && p.groups.iter().any(|g| g == group);
        self.people.iter().filter(is_in).collect()
    }
}
