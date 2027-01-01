//! What others may do on this device. `byo-devices` keeps it.

use super::*;
use byo_kit::{tr, tr_now};

/// What the level for shared folders and printers is about
const SHARED: [&str; 3] = ["shares", "sync", "print"];

impl Pages {
    /// Someone has chosen something in a menu.
    pub(crate) fn choose_grant(&mut self, feature: &str, answer: &str) -> bool {
        let (Some(to), Some(feature)) = (self.changed(), features::find(feature)) else {
            return false;
        };
        if answer != "default" && Allow::read(answer).is_none() {
            return false;
        }
        let is_own = match to.split_once(':') {
            Some(("group", id)) => id == model::OWN,
            Some(("device", id)) => self.model.device(id).is_some_and(|d| d.is_own),
            _ => false,
        };
        if feature.is_strong && answer == "always" && !is_own {
            let name = self.name_of_place();
            let title = match self.is_for_children {
                true => tr!("Always allow children in “{name}” to do this?", name),
                false => tr!("Always allow “{name}” to do this?", name),
            };
            // Translators: {feature} is such as “Use my agents”.
            let text = tr!(
                "“{feature}” is allowed without asking you, also while you aren’t at this device.",
                feature = tr_now!(feature.label)
            );
            self.ask_first(
                Question::Allow(to, feature.name),
                &title,
                &text,
                tr!("Always Allow"),
            );
            return true;
        }
        self.grant(&to, feature.name, answer);
        true
    }

    pub(crate) fn grant(&mut self, to: &str, feature: &str, answer: &str) {
        let mut props = vec![
            val("to", to),
            val("feature", feature),
            val("answer", answer),
        ];
        if self.hours > 0 && answer != "default" {
            let end = self.now.saturating_add(self.hours * 3600);
            // Better not at all than for longer than someone wanted.
            let Ok(end) = Timestamp::from_second(end) else {
                return;
            };
            props.push(val("until", end.to_string()));
        }
        self.ask(LINK, "grant", &props, Asked::Granted(to.to_owned()));
    }

    /// A switch on the page of a device. Off means that it is asked, as it is without a choice.
    pub(crate) fn choose_may(&mut self, feature: &str, is_on: bool) -> bool {
        let Place::Device(id) = &self.place else {
            return false;
        };
        let Some((name, _)) = sheets::MAY.iter().find(|m| m.0 == feature) else {
            return false;
        };
        if !self.model.device(id).is_some_and(|d| d.is_own) {
            return false;
        }
        let to = format!("device:{id}");
        self.grant(&to, name, if is_on { "always" } else { "default" });
        true
    }

    /// What someone may do, in one word: one of `LEVELS`. `None` before that is known.
    pub(crate) fn level(&self) -> Option<&'static str> {
        let Place::Person(id) = &self.place else {
            return None;
        };
        let grants = self.grants.as_ref();
        let grants = grants.filter(|g| g.to.strip_prefix("person:") == Some(&**id))?;
        let of = |feature: &Feature| grants.of(feature, &self.model);
        let is_other = |f: &&'static Feature| !SHARED.contains(&f.name) && of(f).is_chosen;
        if features::all().any(|f| is_other(&f)) {
            return Some("custom");
        }
        let shared = features::all().filter(|f| SHARED.contains(&f.name));
        let shared: Vec<_> = shared.map(of).collect();
        // Someone who has let them end some day wants to see that.
        if shared.iter().any(|g| g.until.is_some()) {
            return Some("custom");
        }
        Some(match () {
            () if shared.iter().all(|g| !g.is_chosen) => "shared",
            () if shared.iter().all(|g| g.answer == Allow::Never) => "basic",
            () => "custom",
        })
    }

    /// Nothing gets possible with this that isn't without a choice.
    pub(crate) fn choose_level(&mut self, level: &str) -> bool {
        let Place::Person(id) = &self.place else {
            return false;
        };
        let to = format!("person:{id}");
        let answer = match level {
            "basic" => "never",
            "shared" => "default",
            "custom" => {
                self.turn_to(Place::Allowed(to));
                return true;
            }
            _ => return false,
        };
        let Some(grants) = self.grants.as_ref().filter(|g| g.to == to) else {
            return false;
        };
        let changes = features::all().filter_map(|feature| {
            let answer = if SHARED.contains(&feature.name) {
                answer
            } else {
                "default"
            };
            let now = grants.of(feature, &self.model);
            (now.value() != answer || now.until.is_some()).then_some((feature.name, answer))
        });
        let changes: Vec<_> = changes.collect();
        for (feature, answer) in changes {
            self.grant(&to, feature, answer);
        }
        true
    }

    /// Ask which own devices may show notifications of this one, for the page about what is shared.
    pub fn load_notices(&mut self) {
        let own = self.model.own_devices().into_iter().filter(|d| !d.is_this);
        let own: Vec<String> = own.map(|d| d.id.clone()).collect();
        for id in own {
            let to = [val("to", format!("device:{id}"))];
            self.ask(LINK, "grants", &to, Asked::Notices(id));
        }
    }

    pub(crate) fn choose_notices(&mut self, at: usize, is_on: bool) -> bool {
        let Some(id) = self.model.own_devices().get(at).map(|d| d.id.clone()) else {
            return false;
        };
        let answer = if is_on { "always" } else { "never" };
        self.grant(&format!("device:{id}"), "notifications", answer);
        true
    }

    /// What the page is called
    pub fn title(&self, place: &Place) -> String {
        let model = &self.model;
        let name = match place {
            Place::This => model.this().map(|d| &d.name),
            Place::Account => return tr!("Account").to_owned(),
            Place::Recovery => return tr!("Sign-In and Recovery").to_owned(),
            Place::Folders => return tr!("Shared Folders").to_owned(),
            Place::Family => return tr!("Family").to_owned(),
            Place::People => return tr!("People and Groups").to_owned(),
            Place::Management => return tr!("Help and Management").to_owned(),
            Place::Rules => return tr!("What Adults Decide").to_owned(),
            Place::Allowed(_) => return tr!("Permissions").to_owned(),
            Place::Device(id) => model.device(id).map(|d| &d.name),
            Place::Person(id) => model.person(id).map(|p| &p.name),
            Place::Group(id) => model.group(id).map(|g| &g.name),
            Place::Invite(id) => model.invite(id).map(|i| &i.name),
            Place::Question(id) => {
                let question = model.question(id);
                question
                    .and_then(|q| model.person(&q.child))
                    .map(|c| &c.name)
            }
        };
        match (name, place) {
            (None, Place::This) => tr!("This Device").to_owned(),
            (name, _) => name.cloned().unwrap_or_default(),
        }
    }

    pub(crate) fn name_of_place(&self) -> String {
        match (&self.place, self.model.family()) {
            (Place::Family, Some(family)) => family.name.clone(),
            // In questions, it is about whom the choice is for.
            (Place::Allowed(to), _) => self.name_of_subject(to),
            (place, _) => self.title(place),
        }
    }

    pub(crate) fn name_of_subject(&self, to: &str) -> String {
        let name = match to.split_once(':') {
            Some(("group", model::OWN)) => return "all my devices".to_owned(),
            Some(("device", id)) => self.model.device(id).map(|d| &d.name),
            Some(("person", id)) => self.model.person(id).map(|p| &p.name),
            Some(("group", id)) => self.model.group(id).map(|g| &g.name),
            _ => None,
        };
        name.cloned().unwrap_or_default()
    }
}
