//! What others may do here, in `devices.toml`, which people can also change by hand.

use byo::Prop;
use byo_kit::out::val;
use byo_kit::props::get;
use byo_link::grants::{Answer, Feature, Grant, Kind, OWN, Role, Subject, usual, usual_own};
use serde_json::{Value, json};

use super::Service;
use crate::clock;

impl Service {
    pub(super) fn time_of_grants(&self) -> Option<std::time::SystemTime> {
        std::fs::metadata(self.store.grants_path())
            .ok()?
            .modified()
            .ok()
    }

    /// Someone may have changed the file.
    pub(super) fn look_at_grants(&mut self) {
        let time = self.time_of_grants();
        if time == self.grants_time {
            return;
        }
        self.grants_time = time;
        self.grants = self.store.grants();
        for problem in self.grants.problems() {
            tracing::warn!("devices.toml: {problem}");
        }
        // One that can't be read says nothing, so others keep what they know.
        if self.grants.text() != byo_link::grants::Grants::locked().text() {
            self.share_grants();
        }
        self.grants_changed();
    }

    fn share_grants(&mut self) {
        if self.people.notes.take_grants(&self.grants, clock::wall()) {
            self.dirty.notes = true;
            self.send_notes();
        }
    }

    fn grants_changed(&mut self) {
        self.dirty.network = true;
        self.dirty.shown = true;
        self.review();
        self.greet_all();
    }

    pub(super) fn save_grants(&mut self) {
        if let Err(e) = self.store.set_grants(&self.grants) {
            tracing::error!("what others may do can't be saved: {e}");
        }
        self.grants_time = self.time_of_grants();
        self.grants_changed();
    }

    /// Whom a request is about
    fn subject(&self, props: &[Prop]) -> Option<Subject> {
        let to = get(props, "to")?;
        match to {
            OWN => Some(Subject::Group(OWN.into())),
            _ => to.parse().ok(),
        }
    }

    pub(super) fn grant(&mut self, props: &[Prop]) -> Result<(), &'static str> {
        let to = self.subject(props).ok_or("wrong")?;
        let feature = get(props, "feature")
            .and_then(Feature::parse)
            .ok_or("wrong")?;
        let answer = get(props, "answer").ok_or("wrong")?;
        // To allow this takes the password of this computer, see `?allow-management`.
        let is_less = matches!(answer, "never" | "default") && self.may_decide_about_managers();
        if feature == Feature::Manage && !is_less {
            return Err("not-allowed");
        }
        if answer == "default" {
            self.grants.clear(&to, feature);
        } else {
            let until = match get(props, "until").filter(|u| !u.is_empty()) {
                Some(until) => Some(until.parse().map_err(|_| "wrong")?),
                None => None,
            };
            let answer = Answer::parse(answer).ok_or("wrong")?;
            let mut grant = Grant::new(to, feature, answer);
            grant.until = until;
            self.grants.set(grant);
        }
        self.share_grants();
        self.save_grants();
        Ok(())
    }

    /// Everything about one group, person or device, and where it comes from
    pub(super) fn grants_for(&self, props: &[Prop]) -> Option<Prop> {
        let to = self.subject(props)?;
        let own_group = Subject::Group(OWN.into());
        // What is behind it, from the closest to the furthest. Of those with the same number, the strictest counts.
        let mut from: Vec<(u8, Subject, Option<(Kind, Role)>)> = Vec::new();
        let who = match &to {
            Subject::Device(id) => Some(self.who(&self.peer_by_id(id)?)?),
            Subject::Person(account) => {
                self.name_of_person(account)?;
                // Those that a group knows say the most.
                let member = self.devices_of_member(account).into_iter();
                let devices = self
                    .people
                    .log(account)
                    .into_iter()
                    .flat_map(|l| l.state().devices.values());
                let mut devices = member.chain(devices.map(|d| d.transport));
                devices.next().and_then(|d| self.who_is(&d))
            }
            Subject::Role(group, role) => {
                from.push((
                    1,
                    Subject::Group(group.clone()),
                    Some((self.kind_of(group), *role)),
                ));
                None
            }
            Subject::Group(_) => None,
        };
        if let Some(who) = &who {
            if who.own && !who.shared {
                from.push((3, own_group.clone(), None));
            } else if matches!(to, Subject::Device(_)) && !who.own {
                from.push((1, Subject::Person(who.person), None));
            }
            for one in &who.groups {
                from.push((2, Subject::Role(one.group.clone(), one.role), None));
                from.push((
                    3,
                    Subject::Group(one.group.clone()),
                    Some((one.kind, one.role)),
                ));
            }
        }
        let find = |to: &Subject, feature| {
            let all = self.grants.list().iter();
            all.filter(|g| g.to == *to && g.feature == feature).last()
        };
        let row = |feature: &Feature| {
            let mut row = json!({ "feature": feature.name() });
            if let Some(own) = find(&to, *feature) {
                row["answer"] = own.answer.name().into();
                if let Some(until) = &own.until {
                    row["until"] = until.to_string().into();
                }
                return row;
            }
            row["default"] = true.into();
            let set = from
                .iter()
                .filter_map(|(level, s, _)| Some((*level, s, find(s, *feature)?.answer)));
            let set = set.min_by_key(|(level, _, answer)| (*level, std::cmp::Reverse(*answer)));
            let usual_there = || {
                let all = from.iter().filter_map(|(_, s, about)| {
                    let answer = match about {
                        Some((kind, role)) => usual(*feature, *kind, *role),
                        None if *s == own_group => usual_own(*feature),
                        None => return None,
                    };
                    Some((s, answer))
                });
                all.max_by_key(|(_, answer)| *answer)
            };
            let answer = match set.map(|(_, s, answer)| (s, answer)).or_else(usual_there) {
                Some((subject, answer)) => {
                    row["from"] = subject.to_string().into();
                    answer
                }
                None => match &to {
                    Subject::Group(name) if name == OWN => usual_own(*feature),
                    Subject::Group(name) => usual(*feature, self.kind_of(name), Role::Member),
                    _ => Answer::Never,
                },
            };
            row["answer"] = answer.name().into();
            row
        };
        let rows: Vec<Value> = Feature::ALL.iter().map(row).collect();
        Some(val("grants", Value::from(rows).to_string()))
    }

    /// A shared group, or one of the lists that someone has for themselves
    fn kind_of(&self, group: &str) -> Kind {
        match group {
            "family" => Kind::Family,
            _ => self.kind_of_group(group).unwrap_or(Kind::List),
        }
    }
}
