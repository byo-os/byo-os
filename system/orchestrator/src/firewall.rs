//! What a program may do to others: a list of rules, of which the last that fits counts.
//! So one can deny a lot and then allow some of it.
//!
//! What is its own, or what it renders for others, is always its own business. See `FIREWALL.md`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use crate::journal::Journal;
use crate::people::{self, Own};
use crate::permissions::{App, Kind, Permission};
use crate::sandbox;

/// The profile whose rules come before all others.
const BASE: &str = "app";

/// Without these, nobody could get to the app that changes the rules, use it, or agree to a change. So
/// rules of people don't take anything away from them. The compositor is another one.
const KEPT: [&str; 12] = [
    "apps",
    "compositor",
    "controls",
    "icons",
    "launcher",
    "menus",
    "panel",
    "permissions",
    "popups",
    "settings",
    "text",
    "windows",
];

/// What people have decided, and how they are asked
const DECISIONS: [&str; 5] = [
    "permission",
    "permission-choice",
    "permission-question",
    "rules-question",
    "app-sandbox",
];

/// What a rule is about
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// Have an object of a type.
    Make,
    /// `#claim`
    Claim,
    /// `#handle`, for `type?request`
    Handle,
    /// `#observe`
    Observe,
    /// `#tap`, for `type!event`
    Tap,
    /// Send an event to an object of someone else, for `type!event`.
    Event,
    /// Send it a request or message, for `type?request`.
    Ask,
    /// Start a program, by its name.
    Start,
    /// End a process.
    End,
    /// Give a variable to all programs.
    Set,
}

impl Action {
    const ALL: [(&str, Self); 10] = [
        ("make", Self::Make),
        ("claim", Self::Claim),
        ("handle", Self::Handle),
        ("observe", Self::Observe),
        ("tap", Self::Tap),
        ("event", Self::Event),
        ("ask", Self::Ask),
        ("start", Self::Start),
        ("end", Self::End),
        ("set", Self::Set),
    ];

    pub fn name(self) -> &'static str {
        let mut all = Self::ALL.iter();
        all.find(|(_, a)| *a == self).map_or("", |(name, _)| name)
    }

    pub fn named(name: &str) -> Option<Self> {
        let mut all = Self::ALL.iter();
        all.find(|(n, _)| *n == name).map(|(_, action)| *action)
    }

    /// What is between a type and what happens to it
    pub fn separator(self) -> Option<char> {
        match self {
            Self::Tap | Self::Event => Some('!'),
            Self::Handle | Self::Ask => Some('?'),
            _ => None,
        }
    }
}

/// Names with `*` for any part of them. One of them has to fit.
#[derive(Debug, Clone, PartialEq)]
struct Names(Vec<String>);

impl Names {
    fn parse(text: &str, sets: &BTreeMap<String, String>) -> Result<Self, String> {
        let mut all = Vec::new();
        for name in text.split(',').map(str::trim) {
            if let Some(set) = name.strip_prefix('@') {
                let set = sets.get(set).ok_or(format!("there is no set '{set}'"))?;
                if set.contains('@') {
                    return Err(format!("sets can't have others in them: '{set}'"));
                }
                all.extend(Self::parse(set, sets)?.0);
            } else if name.is_empty() {
                return Err(format!("a name is missing in '{text}'"));
            } else {
                all.push(name.to_owned());
            }
        }
        Ok(Self(all))
    }

    fn fit(&self, name: &str) -> bool {
        self.0.iter().any(|pattern| fits(pattern, name))
    }
}

pub fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else {
        return false;
    };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

/// Whether a rule of people can't allow this. Whoever could do it could agree to changes of the rules
/// themselves, or cover or read the question about them.
fn is_beyond_people(action: Action, what: &str, part: &str) -> bool {
    match action {
        Action::Make => matches!(what, "on-top" | "lock" | "all-keys") || DECISIONS.contains(&what),
        Action::Observe => DECISIONS.contains(&what),
        // Those who draw a button can press it.
        Action::Claim => !what.contains('.'),
        Action::Handle => what == "session" || DECISIONS.contains(&what),
        Action::Ask => {
            let own = ["decide", "rules", "change-rules", "try-rule", "refused"];
            what == "session" && own.contains(&part)
        }
        _ => false,
    }
}

/// Where a rule is from
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Place {
    /// It is only for this process, in `system.toml`.
    #[default]
    Process,
    Profile(String),
    /// Someone has added it, see `people.rs`.
    People,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Rule {
    allows: bool,
    /// Whatever those for everyone say, as if there were no others
    is_usual: bool,
    /// `None` is for everything.
    about: Option<About>,
    /// As it was written
    pub text: String,
    pub place: Place,
}

#[derive(Debug, Clone, PartialEq)]
struct About {
    action: Action,
    what: Names,
    part: Option<Names>,
    /// Whose objects
    of: Option<Names>,
}

impl Rule {
    /// Something that a permission is about, such as `observe calendar`
    pub fn covering(text: &str, sets: &BTreeMap<String, String>) -> Result<Self, String> {
        Self::parse(&format!("allow {text}"), sets)
    }

    /// `allow event view!click,scroll to notes`
    pub fn parse(text: &str, sets: &BTreeMap<String, String>) -> Result<Self, String> {
        let wrong = |why: &str| format!("rule '{text}': {why}");
        let words: Vec<&str> = text.split_whitespace().collect();
        let is_usual = words.first() == Some(&"usual");
        let allows = match words.first() {
            Some(&"allow") => true,
            Some(&"deny" | &"usual") => false,
            _ => return Err(wrong("it has to begin with 'allow' or 'deny'")),
        };
        let place = Place::default();
        if words[1..] == ["all"] {
            if is_usual {
                return Err(wrong("'usual' has to say for what"));
            }
            return Ok(Self {
                allows,
                is_usual,
                about: None,
                text: words.join(" "),
                place,
            });
        }
        let (action, what, of) = match words[1..] {
            [action, what] => (action, what, None),
            [action, what, "to", of] => (action, what, Some(of)),
            _ => return Err(wrong("it should be like 'allow event view!click to notes'")),
        };
        let action = Action::named(action);
        let action = action.ok_or_else(|| wrong("there is no such action"))?;
        let (what, part) = match action.separator() {
            Some(separator) => {
                let parts = what.split_once(separator);
                let missing = || wrong(&format!("it needs a type and a name with a '{separator}'"));
                let (what, part) = parts.ok_or_else(missing)?;
                (what, Some(part))
            }
            None if what.contains(['!', '?']) => return Err(wrong("it only needs a name")),
            None => (what, None),
        };
        if of.is_some() && !matches!(action, Action::Event | Action::Ask | Action::Observe) {
            return Err(wrong("only 'event', 'ask' and 'observe' can say to whom"));
        }
        let names = |text| Names::parse(text, sets).map_err(|e| wrong(&e));
        Ok(Self {
            allows,
            is_usual,
            about: Some(About {
                action,
                what: names(what)?,
                part: part.map(names).transpose()?,
                of: of.map(names).transpose()?,
            }),
            text: words.join(" "),
            place,
        })
    }

    pub fn allows(&self) -> bool {
        self.allows
    }

    /// Whether it is `all`
    pub fn is_for_all(&self) -> bool {
        self.about.is_none()
    }

    pub fn is_about(&self, action: Action) -> bool {
        self.about.as_ref().is_some_and(|a| a.action == action)
    }

    /// Whether it is about one of these types, and one of these parts. An empty list is for any.
    pub fn mentions(&self, action: Action, what: &[&str], parts: &[&str]) -> bool {
        let has = |names: &Names, all: &[&str]| all.is_empty() || all.iter().any(|n| names.fit(n));
        let about = self.about.as_ref().filter(|a| a.action == action);
        about.is_some_and(|about| {
            has(&about.what, what) && about.part.as_ref().is_none_or(|p| has(p, parts))
        })
    }

    /// Whether it is about these types, by their names, and no others
    pub fn is_only_about(&self, what: &[&str]) -> bool {
        let is_one = |name: &String| what.contains(&&**name);
        let about = self.about.as_ref();
        about.is_some_and(|a| a.what.0.iter().all(is_one))
    }

    /// Something in it that a rule of people can't allow, if it says that by its name
    fn beyond_people(&self) -> Option<&str> {
        let about = self.about.as_ref().filter(|_| self.allows)?;
        let any = Names(vec![String::new()]);
        let parts = about.part.as_ref().unwrap_or(&any);
        let mut whats = about.what.0.iter();
        let is_beyond = |what: &&String| {
            let mut parts = parts.0.iter();
            parts.any(|part| is_beyond_people(about.action, what, part))
        };
        whats.find(is_beyond).map(String::as_str)
    }

    pub fn fits(&self, action: Action, what: &str, part: &str, of: &str) -> bool {
        // One such as `allow ask *?*` is for everything else.
        if self.allows && self.place == Place::People && is_beyond_people(action, what, part) {
            return false;
        }
        self.about.as_ref().is_none_or(|about| {
            about.action == action
                && about.what.fit(what)
                && about.part.as_ref().is_none_or(|p| p.fit(part))
                && about.of.as_ref().is_none_or(|o| o.fit(of))
        })
    }
}

/// What one program may do
#[derive(Debug, Clone)]
pub struct Access {
    rules: Arc<Vec<Rule>>,
    /// How many of them are there for everyone
    common: usize,
    /// If it is an app that people decide about, see `permissions.rs`
    pub app: Option<Arc<App>>,
    /// If not, it is only in the log.
    is_enforced: bool,
    /// What people can look at, see `journal.rs`
    journal: Option<Arc<Journal>>,
}

/// What the rules say
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Says {
    /// Those for everyone, or none
    Common(bool),
    /// One that is only for some
    Own(bool),
}

impl Says {
    pub fn allows(self) -> bool {
        let (Self::Common(allows) | Self::Own(allows)) = self;
        allows
    }
}

impl Access {
    /// For the orchestrator itself
    pub fn all() -> Self {
        let rule = Rule {
            allows: true,
            is_usual: false,
            about: None,
            text: "allow all".into(),
            place: Place::Process,
        };
        Self {
            rules: Arc::new(vec![rule]),
            common: 0,
            app: None,
            is_enforced: true,
            journal: None,
        }
    }

    /// For something that nobody knows anything about
    pub fn none() -> Self {
        Self {
            rules: Arc::default(),
            common: 0,
            app: None,
            is_enforced: true,
            journal: None,
        }
    }

    /// The rule that counts for something
    pub fn deciding(&self, action: Action, what: &str, part: &str, of: &str) -> Option<&Rule> {
        let at = self.position(action, what, part, of)?;
        self.rules.get(at)
    }

    fn position(&self, action: Action, what: &str, part: &str, of: &str) -> Option<usize> {
        let last = |rules: &[Rule]| rules.iter().rposition(|r| r.fits(action, what, part, of));
        let at = last(&self.rules)?;
        match self.rules[at].is_usual {
            true => last(&self.rules[..self.common.min(at)]),
            false => Some(at),
        }
    }

    /// Whether there are rules about whose objects it doesn't see, although it observes their type
    pub fn has_hidden(&self) -> bool {
        let is_it = |r: &Rule| {
            let about = r.about.as_ref();
            !r.allows && about.is_some_and(|a| a.action == Action::Observe && a.of.is_some())
        };
        self.is_enforced && self.rules.iter().any(is_it)
    }

    /// Whether an object of a type, with all that is in it, isn't there for it because of whose it is
    pub fn hides(&self, kind: &str, owner: &str) -> bool {
        let rule = self.deciding(Action::Observe, kind, "", owner);
        rule.is_some_and(|r| !r.allows && r.about.as_ref().is_some_and(|a| a.of.is_some()))
    }

    /// Whether the same holds as with another one
    pub fn is_same(&self, other: &Self) -> bool {
        self.common == other.common
            && self.is_enforced == other.is_enforced
            && self.rules == other.rules
    }

    pub fn says(&self, action: Action, what: &str, part: &str, of: &str) -> Says {
        match self.position(action, what, part, of) {
            Some(i) if i >= self.common => Says::Own(self.rules[i].allows),
            Some(i) => Says::Common(self.rules[i].allows),
            None => Says::Common(false),
        }
    }

    /// Whether it may do everything, as the compositor. What people do comes from there.
    pub fn has_all(&self) -> bool {
        // Nobody becomes a compositor because of a rule that someone has added.
        let counts = |r: &&Rule| r.about.is_none() && !(r.allows && r.place == Place::People);
        let mut rules = self.rules.iter().rev();
        rules.find(counts).is_some_and(|r| r.allows)
    }

    /// If not, what it may not do is only in the log.
    pub fn is_enforced(&self) -> bool {
        self.is_enforced
    }

    /// Whether `client` may do something with a type, or with a `part` of it, such as an event.
    /// `of` is whose object it is.
    pub fn may(&self, client: &str, action: Action, what: &str, part: &str, of: &str) -> bool {
        if self.says(action, what, part, of).allows() {
            self.was_allowed(client, action, what, part, of);
            return true;
        }
        !self.refuse(client, action, what, part, of)
    }

    /// Something was allowed, which only matters while someone looks at that.
    pub fn was_allowed(&self, client: &str, action: Action, what: &str, part: &str, of: &str) {
        let journal = self.journal.as_ref().filter(|j| j.wants_allowed());
        // Whoever shows it would have more to show each time.
        if let Some(journal) = journal.filter(|_| !client.starts_with(people::APP)) {
            journal.note(client, action, what, part, of, true, false);
        }
    }

    /// Write to the log that it may not. Returns whether that counts.
    pub fn refuse(&self, client: &str, action: Action, what: &str, part: &str, of: &str) -> bool {
        let separator = action.separator().map(String::from).unwrap_or_default();
        let to = if of.is_empty() { "" } else { " to " };
        tracing::warn!(
            "'{client}' may not: {} {what}{separator}{part}{to}{of}",
            action.name()
        );
        if let Some(journal) = &self.journal {
            journal.note(client, action, what, part, of, false, !self.is_enforced);
        }
        self.is_enforced
    }
}

/// One or several
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(untagged)]
pub enum Profiles {
    #[default]
    None,
    One(String),
    Several(Vec<String>),
}

impl Profiles {
    pub fn names(&self) -> &[String] {
        match self {
            Self::None => &[],
            Self::One(name) => std::slice::from_ref(name),
            Self::Several(names) => names,
        }
    }

    pub fn has(&self, name: &str) -> bool {
        self.names().iter().any(|n| n == name)
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    /// The rules of others, before its own
    #[serde(default)]
    pub include: Vec<String>,
    #[serde(default)]
    pub rules: Vec<String>,
}

/// Which profiles programs have that others start, and that don't say it themselves
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Match {
    /// The name of the process, such as `app-org_kana_*`
    process: String,
    #[serde(default)]
    profile: Profiles,
    /// The name of a sandbox for them, see `SANDBOX.md`
    sandbox: Option<String>,
}

/// All of it, as in the configuration
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
pub struct Firewall {
    /// Names for lists of names, as `@name`
    sets: BTreeMap<String, String>,
    profile: BTreeMap<String, Profile>,
    #[serde(rename = "match")]
    matches: Vec<Match>,
    permission: BTreeMap<String, Permission>,
    sandbox: BTreeMap<String, sandbox::Profile>,
    /// Use sandboxes on macOS, too, with a tool that Apple doesn't want others to use any more
    pub mac_sandbox: bool,
    /// Only write to the log what wouldn't be allowed.
    pub log_only: bool,
    /// The rules that people have added, without those that are off or have mistakes in them
    #[serde(skip)]
    people: Vec<(Own, Rule)>,
    #[serde(skip)]
    pub journal: Arc<Journal>,
}

/// Whether rules of people don't take anything away from a process
pub fn is_kept(process: &str, app: Option<&App>, profiles: &Profiles) -> bool {
    match app {
        Some(app) => app.is_ours && app.id == people::APP,
        None => profiles.has("compositor") || KEPT.contains(&process),
    }
}

impl Firewall {
    /// What is there without a configuration
    pub fn built_in() -> Self {
        toml::from_str(include_str!("firewall.toml")).expect("a test reads it")
    }

    /// With what is in the configuration, too
    pub fn with(mut self, other: Self) -> Self {
        self.sets.extend(other.sets);
        self.profile.extend(other.profile);
        self.matches.extend(other.matches);
        self.permission.extend(other.permission);
        self.sandbox.extend(other.sandbox);
        self.mac_sandbox |= other.mac_sandbox;
        self.log_only |= other.log_only;
        self
    }

    /// The rules for a process: those for everyone, those of profiles that are for its name, those
    /// of its own profiles, and then its own.
    pub fn access(
        &self,
        process: &str,
        rules: &[String],
        profiles: &Profiles,
    ) -> Result<Access, String> {
        self.access_for(process, None, rules, profiles)
    }

    /// The same for a process of an app. After the rules of each profile come those that people have
    /// added to it, and at the end those that they have for this process or app.
    pub fn access_for(
        &self,
        process: &str,
        app: Option<&App>,
        rules: &[String],
        profiles: &Profiles,
    ) -> Result<Access, String> {
        let is_kept = is_kept(process, app, profiles);
        let of_people = |is_for: &dyn Fn(&Own) -> bool| {
            let all = self.people.iter();
            let all = all.filter(|(own, rule)| is_for(own) && (rule.allows || !is_kept));
            all.map(|(_, rule)| rule.clone()).collect::<Vec<_>>()
        };
        let (names, count) = self.order(process, profiles)?;
        let mut all = Vec::new();
        let mut common = 0;
        for (i, name) in names.into_iter().enumerate() {
            let profile = &self.profile[name];
            for rule in &profile.rules {
                let rule = Rule::parse(rule, &self.sets);
                let mut rule = rule.map_err(|e| format!("profile '{name}': {e}"))?;
                rule.place = Place::Profile(name.to_owned());
                all.push(rule);
            }
            all.extend(of_people(&|own| own.profile == name));
            if i + 1 == count {
                common = all.len();
            }
        }
        for rule in rules {
            all.push(Rule::parse(rule, &self.sets)?);
        }
        all.extend(of_people(&|own| {
            let is_it = |name: &str| !own.process.is_empty() && fits(&own.process, name);
            // Another program by the same name may not have what this one may.
            let is_same = own.program.is_empty() || app.is_some_and(|a| a.program == own.program);
            let is_denied = own.rule.starts_with("deny");
            (is_it(process) || app.is_some_and(|a| is_it(&a.id))) && (is_same || is_denied)
        }));
        Ok(Access {
            rules: Arc::new(all),
            common,
            app: None,
            is_enforced: !self.log_only,
            journal: Some(Arc::clone(&self.journal)),
        })
    }

    /// The profiles of a process, in the order in which their rules come, and how many of them are
    /// for everyone
    pub fn order<'a>(
        &'a self,
        process: &str,
        profiles: &'a Profiles,
    ) -> Result<(Vec<&'a str>, usize), String> {
        let mut order = Vec::new();
        let mut done = Vec::new();
        self.unfold(BASE, &mut order, &mut done)?;
        let common = order.len();
        for name in self.matching(process).chain(profiles.names()) {
            self.unfold(name, &mut order, &mut done)?;
        }
        Ok((order, common))
    }

    /// The profiles that a process has because of its name
    pub fn matching(&self, process: &str) -> impl Iterator<Item = &String> {
        let all = self.matches.iter();
        let matching = all.filter(move |m| fits(&m.process, process));
        matching.flat_map(|m| m.profile.names())
    }

    /// Have other rules of people. Returns what is wrong with each, or nothing. Those with mistakes
    /// aren't used.
    pub fn set_people(&mut self, owns: &[Own]) -> Vec<String> {
        self.people.clear();
        let mut mistakes = Vec::new();
        for own in owns {
            let checked = self.check_own(own);
            mistakes.push(checked.as_ref().err().cloned().unwrap_or_default());
            if let Ok(rule) = checked
                && !own.off
            {
                self.people.push((own.clone(), rule));
            }
        }
        mistakes
    }

    /// What a rule of people means, or what is wrong with it
    pub fn check_own(&self, own: &Own) -> Result<Rule, String> {
        own.check()?;
        if !own.profile.is_empty() && !self.profile.contains_key(&own.profile) {
            return Err(format!("there is no profile '{}'", own.profile));
        }
        let mut rule = Rule::parse(&own.rule, &self.sets)?;
        if rule.is_usual {
            return Err("only profiles can have 'usual'".into());
        }
        if let Some(what) = rule.beyond_people() {
            return Err(format!("only system.toml can allow this for '{what}'"));
        }
        rule.place = Place::People;
        Ok(rule)
    }

    pub fn profiles(&self) -> &BTreeMap<String, Profile> {
        &self.profile
    }

    /// One with these names, to check rules somewhere else than in the orchestrator
    pub fn with_names(
        mut self,
        sets: BTreeMap<String, String>,
        profiles: BTreeMap<String, Profile>,
    ) -> Self {
        self.sets = sets;
        self.profile = profiles;
        self
    }

    pub fn sets(&self) -> &BTreeMap<String, String> {
        &self.sets
    }

    /// What people decide about
    pub fn permissions(&self) -> Result<Vec<Kind>, String> {
        let kinds = self.permission.iter();
        kinds
            .map(|(name, p)| Kind::new(name, p, &self.sets))
            .collect()
    }

    /// The sandbox that is for a process by its name
    pub fn sandbox_for(&self, process: &str) -> Option<&str> {
        let mut matching = self.matches.iter().rev();
        matching.find_map(|m| {
            let name = m.sandbox.as_deref()?;
            fits(&m.process, process).then_some(name)
        })
    }

    pub fn sandbox(&self, name: &str) -> Option<&sandbox::Profile> {
        self.sandbox.get(name)
    }

    /// Put a profile after those that it includes. Each is only there once.
    fn unfold<'a>(
        &'a self,
        name: &'a str,
        order: &mut Vec<&'a str>,
        done: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        if done.contains(&name) {
            return Ok(());
        }
        done.push(name);
        let profile = self.profile.get(name);
        let profile = profile.ok_or_else(|| format!("there is no profile '{name}'"))?;
        for other in &profile.include {
            self.unfold(other, order, done)?;
        }
        order.push(name);
        Ok(())
    }

    /// Find mistakes before anything starts.
    pub fn check(&self) -> Result<(), String> {
        for name in self.profile.keys() {
            self.access("", &[], &Profiles::One(name.clone()))?;
        }
        for one in &self.matches {
            self.access("", &[], &one.profile)?;
            if let Some(name) = &one.sandbox
                && !self.sandbox.contains_key(name)
            {
                return Err(format!("there is no sandbox '{name}'"));
            }
        }
        self.permissions()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn firewall(more: &str) -> Firewall {
        Firewall::built_in().with(toml::from_str(more).unwrap())
    }

    #[test]
    fn names_fit() {
        for (pattern, name, does) in [
            ("*", "", true),
            ("*", "a", true),
            ("a", "ab", false),
            ("a*", "ab", true),
            ("*.*", "org.x", true),
            ("*.*", "view", false),
            ("a*c*e", "abcde", true),
            ("a*c*e", "ace", true),
            ("a*c*e", "aec", false),
            ("*ab", "aab", true),
        ] {
            assert_eq!(fits(pattern, name), does, "{pattern} {name}");
        }
    }

    #[test]
    fn built_in_profiles() {
        use Action::*;
        let firewall = firewall("");
        firewall.check().unwrap();
        let access = |name: &str| {
            let profile = Profiles::One(name.into());
            firewall.access("p", &[], &profile).unwrap()
        };
        // What everyone may, or who may it at all
        for (action, what, part, who) in [
            (Make, "view", "", "app"),
            (Make, "ime", "", "input"),
            (Make, "skin", "", "compositor"),
            (Make, "palette", "", "compositor"),
            (Make, "native-widgets", "", "compositor"),
            (Claim, "org.x.Map", "", "app"),
            (Claim, "text-field", "", "compositor"),
            (Claim, "token-field", "", "compositor"),
            (Observe, "application", "", "app"),
            (Observe, "tty", "", "screen"),
            (Observe, "native", "", "screen"),
            (Event, "native", "press", "compositor"),
            (Observe, "native-window", "", "screen"),
            (Event, "native-window", "resize", "compositor"),
            (Observe, "text-edit", "", "screen"),
            (Event, "text-edit", "input", "compositor"),
            (Event, "view", "navigate", "compositor"),
            (Event, "navigation-view", "navigate", "compositor"),
            (Tap, "view", "scroll", "screen"),
            (Tap, "view", "keydown", "compositor"),
            (Event, "tray-item", "activate", "app"),
            (Event, "app", "open", "launcher"),
            (Event, "view", "keydown", "input"),
            (Event, "view", "gotpointercapture", "input"),
            (Ask, "clipboard", "paste", "app"),
            (Ask, "org.x.Map", "text", "input"),
            (Ask, "tty", "selection", "screen"),
            (Ask, "view", "screenshot", "screen"),
            (Ask, "org.x.Map", "screenshot", "screen"),
            (Ask, "capture-tool", "pixels", "screen"),
            (Ask, "view", "picture", "previews"),
            (Ask, "tty", "write", "input"),
            (Start, "foot", "", "launcher"),
        ] {
            for name in ["app", "input", "screen", "launcher", "compositor"] {
                let expected = name == who || who == "app" || name == "compositor";
                let may = access(name).may("p", action, what, part, "x")
                    || (name == "input" && (action, part) == (Ask, "selection"));
                let expected = expected || (name == "input" && part == "selection");
                assert_eq!(may, expected, "{name}: {action:?} {what} {part}");
            }
        }
    }

    #[test]
    fn only_menus_paste_for_someone() {
        let ours = include_str!("../config/system.toml");
        let boot = include_str!("../../boot/system.toml");
        let firewall = firewall("");
        let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
        let chooses = |a: &Access| {
            let mut owners = ["menus", "text", "files", "webview", "app-y"].into_iter();
            owners.all(|of| a.may("p", Action::Event, "menu-item", "activate", of))
        };
        let does = |a: &Access| a.may("p", Action::Event, "app-actions", "activate-action", "text");
        for of in ["menus", "text", "files", "webview", "app-y"] {
            assert!(
                !app.may("p", Action::Event, "menu-item", "activate", of),
                "{of}"
            );
        }
        assert!(!does(&app));
        assert!(!app.may("p", Action::Event, "shortcut", "activate", "lock"));
        // Tray icons and so on are open to everyone.
        assert!(app.may("p", Action::Event, "tray-item", "activate", "dbus"));
        for config in [ours, boot] {
            let config: toml::Table = toml::from_str(config).unwrap();
            let access = |name: &str| {
                let mut all = config["process"].as_array().unwrap().iter();
                let process = all.find(|p| p["name"].as_str() == Some(name)).unwrap();
                let rules = process["rules"].as_array().unwrap().iter();
                let rules: Vec<String> = rules.map(|r| r.as_str().unwrap().into()).collect();
                firewall.access(name, &rules, &Profiles::None).unwrap()
            };
            assert!(does(&access("menus")) && chooses(&access("menus")));
            for name in ["popups", "commands"] {
                assert!(chooses(&access(name)) && !does(&access(name)), "{name}");
            }
        }
    }

    #[test]
    fn agents_never_see_passwords() {
        use Action::*;
        let firewall = firewall("");
        let ours = include_str!("../config/system.toml");
        let boot = include_str!("../../boot/system.toml");
        for config in [ours, boot] {
            let config: toml::Table = toml::from_str(config).unwrap();
            let mut all = config["process"].as_array().unwrap().iter();
            let process = all.find(|p| p["name"].as_str() == Some("assistant"));
            let process = process.unwrap();
            let rules = process["rules"].as_array().unwrap().iter();
            let rules: Vec<String> = rules.map(|r| r.as_str().unwrap().into()).collect();
            let profile = Profiles::One(process["profile"].as_str().unwrap().into());
            let access = firewall.access("assistant", &rules, &profile).unwrap();
            for (action, what, part, of) in [
                (Observe, "view", "", ""),
                (Observe, "text", "", "app-notes"),
                (Observe, "layer", "", "windows"),
                (Observe, "window-info", "", "windows"),
                (Observe, "space", "", "windows"),
                (Observe, "screen", "", "compositor"),
                (Observe, "application", "", "apps"),
                (Observe, "settings-domain", "", "settings"),
                (Observe, "app", "", "app-byo-agents"),
                (Make, "seat", "", ""),
                (Make, "keyboard", "", ""),
                (Make, "pointer", "", ""),
                (Ask, "app-window", "screenshot", "app-notes"),
                (Ask, "screen", "screenshot", "compositor"),
                (Ask, "view", "measure", "app-notes"),
                (Ask, "view", "reveal", "app-notes"),
                (Ask, "window-info", "maximize", "windows"),
                (Ask, "app-window", "maximize", "app-notes"),
                (Ask, "application", "launch", "apps"),
                (Ask, "settings", "read", "settings"),
                (Ask, "settings", "edit", "settings"),
            ] {
                let may = access.may("assistant", action, what, part, of);
                assert!(may, "{action:?} {what} {part} {of}");
            }
            let hidden = [
                "app-byo-keyring",
                "app-byo-agents-2",
                "app-byo-rules",
                "app-byo-config-editor",
                "app-byo-accessibility-inspector",
                "passwords",
                "permissions",
                "lock",
                "network-firewall",
            ];
            for of in hidden {
                assert!(access.hides("view", of) && access.hides("text", of), "{of}");
            }
            assert!(access.has_hidden() && !access.hides("view", "app-notes"));
        }
    }

    #[test]
    fn few_say_where_windows_come_from() {
        let firewall = firewall("");
        let may = |access: &Access| access.may("p", Action::Ask, "window-manager", "opens", "w");
        let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
        assert!(!may(&app));
        // They say it to whoever starts the app.
        assert!(app.may("p", Action::Ask, "application", "launch", "apps"));
        let launcher = Profiles::One("launcher".into());
        assert!(may(&firewall.access("apps", &[], &launcher).unwrap()));
        let ours = include_str!("../config/system.toml");
        let boot = include_str!("../../boot/system.toml");
        for config in [ours, boot] {
            let config: toml::Table = toml::from_str(config).unwrap();
            for name in ["controls", "panel"] {
                let mut all = config["process"].as_array().unwrap().iter();
                let process = all.find(|p| p["name"].as_str() == Some(name)).unwrap();
                let rules = process["rules"].as_array().unwrap().iter();
                let rules: Vec<String> = rules.map(|r| r.as_str().unwrap().into()).collect();
                let access = firewall.access(name, &rules, &Profiles::None).unwrap();
                assert!(may(&access), "{name}");
            }
        }
    }

    #[test]
    fn windows_can_be_those_of_the_platform() {
        let firewall = firewall("");
        let ours = include_str!("../config/system.toml");
        let boot = include_str!("../../boot/system.toml");
        for config in [ours, boot] {
            let config: toml::Table = toml::from_str(config).unwrap();
            let mut all = config["process"].as_array().unwrap().iter();
            let windows = all.find(|p| p["name"].as_str() == Some("windows"));
            let rules = windows.unwrap()["rules"].as_array().unwrap().iter();
            let rules: Vec<String> = rules.map(|r| r.as_str().unwrap().into()).collect();
            let access = firewall.access("windows", &rules, &Profiles::None).unwrap();
            for (action, what, part) in [
                // What it asks of them isn’t checked, as they are its own.
                (Action::Make, "native-window", ""),
                (Action::Observe, "native-widgets", ""),
                (Action::Observe, "screen", ""),
            ] {
                let may = access.may("windows", action, what, part, "windows");
                assert!(may, "{action:?} {what} {part}");
            }
        }
    }

    #[test]
    fn icons_of_apps_are_only_from_one_place() {
        let firewall = firewall("");
        let may = |a: &Access, action| a.may("p", action, "app-icon", "", "apps");
        let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
        assert!(!may(&app, Action::Observe) && !may(&app, Action::Make));
        let ours = include_str!("../config/system.toml");
        let boot = include_str!("../../boot/system.toml");
        for config in [ours, boot] {
            let config: toml::Table = toml::from_str(config).unwrap();
            for process in config["process"].as_array().unwrap() {
                let name = process["name"].as_str().unwrap();
                let rules = process.get("rules").and_then(|r| r.as_array());
                let rules = rules.into_iter().flatten();
                let rules: Vec<String> = rules.map(|r| r.as_str().unwrap().into()).collect();
                let access = firewall.access(name, &rules, &Profiles::None).unwrap();
                assert_eq!(may(&access, Action::Observe), name == "icons", "{name}");
                assert_eq!(may(&access, Action::Make), name == "apps", "{name}");
                // They know how much is new in an app that isn't their own.
                let knows = ["mail", "messages", "calendar", "widgets", "dbus"].contains(&name);
                let may = access.may("p", Action::Make, "app-badge", "", "");
                assert_eq!(may, knows, "{name}");
                // An app can't have others do something, or itself.
                let may = access.may("p", Action::Ask, "application", "wake", "apps:x");
                assert!(may || name != "background");
                let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
                assert!(!app.may("p", Action::Ask, "application", "wake", "apps:x"));
            }
        }
    }

    #[test]
    fn nobody_works_in_what_others_have_open() {
        let firewall = firewall("");
        let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
        for (what, part) in [
            ("text-field", "paste"),
            ("text-field", "copy"),
            ("text-field", "select"),
            ("combo-box", "paste"),
            ("token-field", "copy"),
            ("web-view", "load"),
            ("file-view", "do"),
            ("file-browser", "drop"),
            ("annotation-view", "save"),
        ] {
            assert!(
                !app.may("p", Action::Ask, what, part, "app-y"),
                "{what} {part}"
            );
        }
        // Menus are next to things, and docks have windows come to the front.
        assert!(app.may("p", Action::Ask, "web-view", "measure", "app-y"));
        assert!(app.may("p", Action::Ask, "app-window", "activate", "app-y"));
    }

    #[test]
    fn the_last_rule_counts() {
        let firewall = firewall(
            "[sets]\nnotes = 'notes,journal'
            [profile.typist]\ninclude = ['screen']
            rules = ['allow event view!keydown to @notes', 'deny observe tty']
            [[match]]\nprocess = 'app-typist*'\nprofile = 'typist'",
        );
        firewall.check().unwrap();
        let access = |process: &str, rules: &[&str]| {
            let rules: Vec<String> = rules.iter().map(|r| (*r).to_owned()).collect();
            firewall.access(process, &rules, &Profiles::None).unwrap()
        };
        let typist = access("app-typist-2", &[]);
        let types = |a: &Access, to| a.may("p", Action::Event, "view", "keydown", to);
        assert!(types(&typist, "journal") && !types(&typist, "terminal"));
        assert!(typist.may("p", Action::Observe, "view", "", ""));
        assert!(!typist.may("p", Action::Observe, "tty", "", ""));
        assert!(!types(&access("app-other", &[]), "journal"));
        // Block all of something, and then allow some of it.
        let some = [
            "deny event *!*",
            "allow event tray-*!*",
            "deny event *!scroll",
        ];
        let some = access("p", &some);
        let sends = |kind, event| some.may("p", Action::Event, kind, event, "x");
        assert!(sends("tray-item", "activate") && !sends("menu-item", "activate"));
        assert!(!sends("tray-item", "scroll"));
        // Its own come after all others.
        let own = access("app-typist", &["deny all"]);
        assert!(!own.may("p", Action::Make, "view", "", ""));
        let mut log_only = firewall.clone();
        log_only.log_only = true;
        let all = log_only.access("p", &[], &Profiles::None).unwrap();
        assert!(types(&all, "terminal"));
    }

    #[test]
    fn what_other_devices_may_do() {
        use Action::*;
        let firewall = firewall("");
        let access = |name: &str| firewall.access(name, &[], &Profiles::None).unwrap();
        let all = [
            (Make, "view", ""),
            (Make, "app-window", ""),
            (Make, "keyboard", ""),
            (Make, "notification", ""),
            (Claim, "org.x.Map", ""),
            (Observe, "view", ""),
            (Observe, "clipboard", ""),
            (Observe, "linked-device", ""),
            (Observe, "conversation", ""),
            (Tap, "view", "keydown"),
            (Event, "view", "click"),
            (Event, "menu-item", "activate"),
            (Ask, "clipboard", "paste"),
            (Ask, "view", "screenshot"),
            (Ask, "application", "launch"),
            (Ask, "opener", "open"),
            (Ask, "vaults", "entries"),
            (Ask, "link", "grant"),
            (Ask, "link", "pass"),
            (Ask, "locker", "note"),
            (Ask, "locker", "set-up"),
            (Ask, "locker", "forget"),
            (Start, "foot", ""),
            (End, "app-x", ""),
            (Set, "PATH", ""),
        ];
        // Each is only for one thing. One that nobody has thought of can do nothing.
        for name in [
            "clipboard",
            "notifications",
            "media",
            "continue",
            "settings",
            "print",
            "new",
        ] {
            let peer = access(&format!("app-peer-{name}_d1"));
            for (action, what, part) in all {
                assert!(
                    !peer.may("p", action, what, part, "x"),
                    "{name}: {action:?} {what} {part}"
                );
            }
        }
        let clipboard = access("app-peer-clipboard_d1");
        assert!(clipboard.may("p", Ask, "shared-clipboard", "paste", "together"));
        assert!(!clipboard.may("p", Observe, "notification", "", "x"));
        let notes = access("app-peer-notifications_d1");
        assert!(notes.may("p", Observe, "notification", "", "x"));
        assert!(!notes.may("p", Ask, "shared-clipboard", "paste", "together"));
    }

    #[test]
    fn few_know_about_other_devices() {
        use Action::*;
        let firewall = firewall("");
        let access = |name: &str| firewall.access(name, &[], &Profiles::None).unwrap();
        let app = access("app-x");
        for what in [
            "link-account",
            "linked-device",
            "linked-person",
            "link-invite",
            "link-manager",
            "help-session",
            "elevation",
            "screen-host",
            "incoming-screen",
            "conversation",
            "transfer",
        ] {
            assert!(!app.may("p", Observe, what, "", "x"), "{what}");
            assert!(!app.may("p", Make, what, "", ""), "{what}");
        }
        for (what, part) in [
            ("link", "invite"),
            ("link", "grant"),
            ("link", "pass"),
            ("link", "seal"),
            ("messages", "send"),
            ("transfers", "send"),
            ("folders", "share"),
            ("backup", "restore"),
            ("locker", "note"),
            ("locker", "set-up"),
            ("locker", "forget"),
        ] {
            assert!(!app.may("p", Ask, what, part, "x"), "{what}?{part}");
        }
        // Chat gets messages, but can't let anyone in.
        let chat = access("app-byo-chat");
        assert!(chat.may("p", Observe, "conversation", "", "messages"));
        assert!(chat.may("p", Ask, "messages", "send", "messages"));
        assert!(!chat.may("p", Ask, "link", "grant", "devices"));
        // Only it can ask in the name of a device, and only `byo-permissions` answers.
        let links = firewall.access("devices", &[], &Profiles::One("device-links".into()));
        let links = links.unwrap();
        let asker = firewall.access("permissions", &[], &Profiles::One("permissions".into()));
        let asker = asker.unwrap();
        assert!(links.may("p", Make, "permission-question", "", ""));
        assert!(!app.may("p", Make, "permission-question", "", ""));
        assert!(asker.may("p", Ask, "permission-question", "decide", "devices"));
        for other in [&app, &chat, &links] {
            assert!(!other.may("p", Ask, "permission-question", "decide", "devices"));
        }
        // Whoever helps gets the screen of the other device in Remote Desktop.
        let links = Profiles::One("device-links".into());
        let links = firewall.access("devices", &[], &links).unwrap();
        assert!(links.may("p", Ask, "application", "launch", "apps"));
        assert!(links.may("p", Ask, "lock", "lock", "compositor"));
        assert!(links.may("p", Ask, "locker", "note", "lock"));
        assert!(links.may("p", Make, "task", "", ""));
        // Nobody else can say that someone from elsewhere may do what only people here may.
        assert!(links.may("p", Make, "elevation", "", ""));
        let host = ["screens", "input", "peers"].map(str::to_owned);
        let own = ["allow observe elevation".to_owned()];
        let host = firewall
            .access("remote-host", &own, &Profiles::Several(host.into()))
            .unwrap();
        assert!(host.may("p", Observe, "elevation", "", "devices"));
        assert!(!host.may("p", Make, "elevation", "", ""));
        let center = access("app-byo-device-center");
        assert!(!center.may("p", Make, "elevation", "", ""));
        assert!(center.may("p", Ask, "link", "grant", "devices"));
        assert!(!center.may("p", Observe, "conversation", "", "messages"));
        let settings = access("app-byo-preferences");
        assert!(settings.may("p", Ask, "link", "grant", "devices"));
        assert!(!settings.may("p", Make, "elevation", "", ""));
        assert!(settings.may("p", Ask, "locker", "set-up", "lock"));
        assert!(!settings.may("p", Ask, "locker", "note", "lock"));
        assert!(!center.may("p", Ask, "locker", "set-up", "lock"));
    }

    #[test]
    fn apps_of_other_computers() {
        use Action::*;
        let firewall = firewall("");
        let access = |name: &str| firewall.access(name, &[], &Profiles::None).unwrap();
        let remote = access("app-remote_office_notes-2");
        // The rule is its own, so nobody is even asked.
        for (action, what, part) in [
            (Start, "foot", ""),
            (End, "app-x", ""),
            (Set, "PATH", ""),
            (Claim, "org.x.Map", ""),
            (Handle, "org.x.Map", "text"),
            (Tap, "view", "scroll"),
            (Make, "font", ""),
            (Make, "web-view", ""),
            (Make, "media-view", ""),
            (Make, "share", ""),
            (Make, "environment", ""),
            (Make, "on-top", ""),
            (Make, "lock", ""),
            (Make, "seat", ""),
            (Make, "file-source", ""),
            (Make, "remote-app", ""),
            (Make, "permission-choice", ""),
            (Observe, "view", ""),
            (Observe, "tty", ""),
            (Observe, "app-window", ""),
            (Observe, "application", ""),
            (Observe, "notification", ""),
            (Observe, "network", ""),
            (Observe, "calendar", ""),
            (Observe, "clipboard-history", ""),
            (Observe, "remote-computer", ""),
            (Ask, "opener", "open"),
            (Ask, "application", "launch"),
            (Ask, "remote-computer", "launch"),
            (Ask, "file-source", "read"),
            (Ask, "search", "search"),
            (Ask, "vaults", "entries"),
            (Ask, "calendars", "events"),
            (Ask, "contacts", "contacts"),
            (Ask, "view", "screenshot"),
            (Ask, "capture-tool", "pixels"),
            (Ask, "text-field", "copy"),
            (Ask, "capture", "show"),
            (Event, "view", "keydown"),
            (Event, "app", "quit"),
            (Event, "tray-item", "activate"),
            (Event, "menu-item", "activate"),
        ] {
            let says = remote.says(action, what, part, "x");
            assert_eq!(says, Says::Own(false), "{action:?} {what} {part}");
        }
        for (action, what, part) in [
            (Make, "view", ""),
            (Make, "app-window", ""),
            (Make, "button", ""),
            (Make, "text-field", ""),
            (Make, "combo-box", ""),
            (Make, "hyperlink", ""),
            (Make, "dial", ""),
            (Make, "menu-item", ""),
            (Make, "file-view", ""),
            (Make, "buffer", ""),
            (Make, "org.x.Map", ""),
            (Make, "catalog", ""),
            (Observe, "appearance", ""),
            (Observe, "region", ""),
        ] {
            let says = remote.says(action, what, part, "x");
            assert_eq!(says, Says::Own(true), "{action:?} {what} {part}");
        }
        // As for other apps, so people are asked.
        for (action, what, part) in [
            (Make, "notification", ""),
            (Make, "shortcut", ""),
            (Ask, "clipboard", "paste"),
            (Ask, "drag", "paste"),
            (Ask, "view", "measure"),
        ] {
            let says = remote.says(action, what, part, "x");
            assert_eq!(says, Says::Common(true), "{action:?} {what} {part}");
        }
        // Other apps don't see which computers someone uses, and can't open something there.
        let other = access("app-x");
        assert!(!other.may("p", Observe, "remote-computer", "", "remote"));
        assert!(!other.may("p", Ask, "remote-computer", "launch", "remote"));
        assert!(!other.may("p", Make, "remote-app", "", ""));
        let ours = access("app-byo-remote-apps");
        assert!(ours.may("p", Observe, "remote-computer", "", "remote"));
        assert!(ours.may("p", Ask, "remote-computer", "launch", "remote"));
    }

    #[test]
    fn as_usual() {
        let firewall = firewall(
            "[profile.few]\nrules = ['deny make *', 'usual make notification,lock', 'deny observe tty']",
        );
        let few = Profiles::One("few".into());
        let access = firewall.access("p", &[], &few).unwrap();
        let says = |what| access.says(Action::Make, what, "", "");
        assert_eq!(says("view"), Says::Own(false));
        assert_eq!(says("notification"), Says::Common(true));
        // It never allows more than others may.
        assert_eq!(says("lock"), Says::Common(false));
        let rule = access.deciding(Action::Make, "notification", "", "");
        assert_eq!(rule.map(|r| &*r.text), Some("allow make *"));
        assert!(Rule::parse("usual all", &BTreeMap::new()).is_err());
        assert!(firewall.check_own(&person("p", "usual make lock")).is_err());
    }

    fn person(process: &str, rule: &str) -> Own {
        Own {
            process: process.into(),
            rule: rule.into(),
            ..Own::default()
        }
    }

    #[test]
    fn people_have_the_last_word() {
        let mut firewall = firewall("[profile.quiet]\nrules = ['deny make notification']");
        let mut for_all = person("", "deny tap *!*");
        for_all.profile = "app".into();
        let off = Own {
            off: true,
            ..person("notes", "deny all")
        };
        let owns = [
            for_all,
            person("app-x", "allow make ime"),
            person("app-x", "dance"),
            person("notes", "allow tap view!scroll"),
            person("notes", "deny make notification"),
            off,
        ];
        let mistakes = firewall.set_people(&owns);
        let are_wrong: Vec<_> = mistakes.iter().map(|m| !m.is_empty()).collect();
        assert_eq!(are_wrong, [false, false, true, false, false, false]);
        let rules = ["allow make notification".to_owned()];
        let notes = firewall.access("notes", &rules, &Profiles::None).unwrap();
        // After what `system.toml` says about it
        let decided = notes
            .deciding(Action::Make, "notification", "", "")
            .unwrap();
        assert_eq!(decided.place, Place::People);
        assert!(!decided.allows());
        assert_eq!(
            notes.says(Action::Tap, "view", "scroll", ""),
            Says::Own(true)
        );
        // What is for the profile of everyone still counts less than what is only for one.
        assert_eq!(
            notes.says(Action::Tap, "view", "keydown", ""),
            Says::Common(false)
        );
        assert!(notes.may("notes", Action::Make, "view", "", ""));
        // It is for all processes of the app, and for nothing else.
        let app = App {
            id: "app-x".into(),
            program: "/usr/bin/x".into(),
            is_ours: false,
        };
        let access = |process: &str, app: Option<&App>| {
            let access = firewall.access_for(process, app, &[], &Profiles::None);
            access.unwrap().may("p", Action::Make, "ime", "", "")
        };
        assert!(access("app-x-2", Some(&app)) && access("attached-1", Some(&app)));
        assert!(!access("app-x-2", None) && !access("app-xy", None));
    }

    #[test]
    fn another_program_by_the_same_name_gets_no_rules() {
        let mut firewall = firewall("");
        let bound = |rule: &str| Own {
            program: "/usr/bin/x".into(),
            ..person("app-x", rule)
        };
        firewall.set_people(&[bound("allow make ime"), bound("deny make notification")]);
        let may = |program: &str, what: &str| {
            let app = App {
                id: "app-x".into(),
                program: program.into(),
                is_ours: false,
            };
            let access = firewall.access_for("app-x", Some(&app), &[], &Profiles::None);
            access.unwrap().may("app-x", Action::Make, what, "", "")
        };
        assert!(may("/usr/bin/x", "ime") && !may("/tmp/x", "ime"));
        // A no stays a no.
        assert!(!may("/usr/bin/x", "notification") && !may("/tmp/x", "notification"));
    }

    #[test]
    fn people_cant_lock_themselves_out() {
        let mut firewall = firewall("");
        let mut for_all = person("", "deny all");
        for_all.profile = "app".into();
        let owns = [
            for_all,
            person("*", "deny all"),
            person("controls", "deny claim *"),
            person("controls", "allow ask vaults?*"),
        ];
        firewall.set_people(&owns);
        let rules = ["allow claim button".to_owned()];
        let controls = firewall.access("controls", &rules, &Profiles::None);
        let controls = controls.unwrap();
        assert!(controls.may("p", Action::Claim, "button", "", ""));
        assert!(controls.may("p", Action::Make, "view", "", ""));
        assert!(controls.may("p", Action::Ask, "vaults", "list", "passwords"));
        let compositor = Profiles::One("compositor".into());
        let compositor = firewall.access("second", &[], &compositor).unwrap();
        assert!(compositor.has_all() && compositor.may("p", Action::Event, "view", "click", "a"));
        let app = |is_ours| App {
            id: people::APP.into(),
            program: "/usr/bin/byo-rules".into(),
            is_ours,
        };
        let name = "app-byo-rules-2";
        let own = firewall.access_for(name, Some(&app(true)), &[], &Profiles::None);
        let own = own.unwrap();
        assert!(own.may("p", Action::Ask, "session", "change-rules", "orchestrator"));
        // Everything else is denied, also to whoever only has this name.
        let evil = firewall.access_for("app-byo-rules", Some(&app(false)), &[], &Profiles::None);
        assert!(!evil.unwrap().may("p", Action::Make, "view", "", ""));
        let files = firewall.access("files", &[], &Profiles::None).unwrap();
        assert!(!files.may("p", Action::Make, "view", "", ""));
    }

    #[test]
    fn people_cant_give_away_what_they_decide_with() {
        let mut firewall = firewall("");
        let wide = [
            "allow all",
            "allow ask *?*",
            "allow make *",
            "allow observe *",
            "allow handle *?*",
        ];
        let owns = wide.map(|rule| person("app-x", rule));
        assert_eq!(firewall.set_people(&owns), [""; 5]);
        let access = firewall.access("app-x", &[], &Profiles::None).unwrap();
        // It gets a lot, but nobody becomes a compositor with it.
        assert!(access.may("p", Action::Ask, "vaults", "secret", "passwords"));
        assert!(!access.has_all());
        for (action, what, part) in [
            (Action::Ask, "session", "decide"),
            (Action::Ask, "session", "change-rules"),
            (Action::Ask, "session", "rules"),
            (Action::Ask, "session", "refused"),
            (Action::Make, "on-top", ""),
            (Action::Make, "permission-question", ""),
            (Action::Make, "rules-question", ""),
            (Action::Observe, "rules-question", ""),
            (Action::Claim, "button", ""),
            (Action::Claim, "alert", ""),
            (Action::Handle, "session", "change-rules"),
        ] {
            let may = access.may("p", action, what, part, "orchestrator");
            assert!(!may, "{action:?} {what} {part}");
        }
        for rule in [
            "allow ask session?decide",
            "allow ask x,session?a,change-rules",
            "allow claim button",
            "allow observe @decisions",
            "allow make on-top",
            "allow handle session?x",
        ] {
            assert!(
                firewall.check_own(&person("app-x", rule)).is_err(),
                "{rule}"
            );
        }
        // It is always fine to deny it.
        let rule = person("app-x", "deny ask session?*");
        assert!(firewall.check_own(&rule).is_ok());
    }

    #[test]
    fn only_the_app_for_rules_can_ask_for_changes() {
        let firewall = firewall("");
        let ask = |name: &str, profile: &str, part: &str| {
            let profile = match profile {
                "" => Profiles::None,
                name => Profiles::One(name.into()),
            };
            let access = firewall.access(name, &[], &profile).unwrap();
            access.may("p", Action::Ask, "session", part, "orchestrator")
        };
        for part in ["rules", "change-rules", "try-rule", "refused"] {
            assert!(ask("app-byo-rules", "", part), "{part}");
            assert!(!ask("app-notes", "", part), "{part}");
            let profiles = firewall.profiles().keys();
            for profile in profiles.filter(|p| !matches!(p.as_str(), "rules" | "compositor")) {
                assert!(!ask("other", profile, part), "{profile} {part}");
            }
        }
        // It can't agree to them itself.
        assert!(!ask("app-byo-rules", "", "decide"));
    }

    #[test]
    fn what_was_refused_is_written_down() {
        let firewall = firewall("");
        let access = firewall.access("notes", &[], &Profiles::None).unwrap();
        access.may("notes", Action::Make, "ime", "", "");
        access.may("notes", Action::Make, "view", "", "");
        firewall.journal.want_allowed(true);
        access.may("notes", Action::Make, "view", "", "");
        access.may("app-byo-rules", Action::Make, "view", "", "");
        let (all, _) = firewall.journal.after(0, true);
        let all: Vec<_> = all.iter().map(|e| (&*e.what, e.allowed)).collect();
        assert_eq!(all, [("ime", false), ("view", true)]);
    }

    #[test]
    fn mistakes() {
        for rule in [
            "",
            "allow",
            "permit all",
            "allow dance *",
            "allow event view",
            "allow claim a?b",
            "allow claim a to b",
            "allow claim @none",
            "allow claim a,",
            "allow event a!b from c",
        ] {
            let rules = [rule.to_owned()];
            let access = firewall("").access("p", &rules, &Profiles::None);
            assert!(access.is_err(), "{rule}");
        }
        assert!(firewall("[profile.a]\ninclude = ['b']").check().is_err());
        assert!(
            firewall("[[match]]\nprocess = 'a'\nprofile = 'b'")
                .check()
                .is_err()
        );
        // Going around in circles does no harm.
        let circle = "[profile.a]\ninclude = ['b']\n[profile.b]\ninclude = ['a']";
        firewall(circle).check().unwrap();
    }
}
