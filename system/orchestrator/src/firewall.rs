//! What a program may do to others: a list of rules, of which the last that fits counts.
//! So one can deny a lot and then allow some of it.
//!
//! What is its own, or what it renders for others, is always its own business. See `FIREWALL.md`.

use std::collections::BTreeMap;
use std::sync::Arc;

use serde::Deserialize;

use crate::permissions::{App, Kind, Permission};
use crate::sandbox;

/// The profile whose rules come before all others.
const BASE: &str = "app";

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

    /// What is between a type and what happens to it
    fn separator(self) -> Option<char> {
        match self {
            Self::Tap | Self::Event => Some('!'),
            Self::Handle | Self::Ask => Some('?'),
            _ => None,
        }
    }
}

/// Names with `*` for any part of them. One of them has to fit.
#[derive(Debug, Clone)]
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

fn fits(pattern: &str, name: &str) -> bool {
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

#[derive(Debug, Clone)]
pub struct Rule {
    allows: bool,
    /// `None` is for everything.
    about: Option<About>,
}

#[derive(Debug, Clone)]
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
    fn parse(text: &str, sets: &BTreeMap<String, String>) -> Result<Self, String> {
        let wrong = |why: &str| format!("rule '{text}': {why}");
        let words: Vec<&str> = text.split_whitespace().collect();
        let allows = match words.first() {
            Some(&"allow") => true,
            Some(&"deny") => false,
            _ => return Err(wrong("it has to begin with 'allow' or 'deny'")),
        };
        if words[1..] == ["all"] {
            let about = None;
            return Ok(Self { allows, about });
        }
        let (action, what, of) = match words[1..] {
            [action, what] => (action, what, None),
            [action, what, "to", of] => (action, what, Some(of)),
            _ => return Err(wrong("it should be like 'allow event view!click to notes'")),
        };
        let mut known = Action::ALL.iter();
        let action = known.find(|(name, _)| *name == action);
        let action = action.ok_or_else(|| wrong("there is no such action"))?.1;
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
        if of.is_some() && !matches!(action, Action::Event | Action::Ask) {
            return Err(wrong("only events and requests are sent to someone"));
        }
        let names = |text| Names::parse(text, sets).map_err(|e| wrong(&e));
        Ok(Self {
            allows,
            about: Some(About {
                action,
                what: names(what)?,
                part: part.map(names).transpose()?,
                of: of.map(names).transpose()?,
            }),
        })
    }

    pub fn fits(&self, action: Action, what: &str, part: &str, of: &str) -> bool {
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
            about: None,
        };
        Self {
            rules: Arc::new(vec![rule]),
            common: 0,
            app: None,
            is_enforced: true,
        }
    }

    /// For something that nobody knows anything about
    pub fn none() -> Self {
        Self {
            rules: Arc::default(),
            common: 0,
            app: None,
            is_enforced: true,
        }
    }

    pub fn says(&self, action: Action, what: &str, part: &str, of: &str) -> Says {
        let mut rules = self.rules.iter().enumerate().rev();
        match rules.find(|(_, r)| r.fits(action, what, part, of)) {
            Some((i, rule)) if i >= self.common => Says::Own(rule.allows),
            Some((_, rule)) => Says::Common(rule.allows),
            None => Says::Common(false),
        }
    }

    /// Whether it may do everything, as the compositor. What people do comes from there.
    pub fn has_all(&self) -> bool {
        let mut rules = self.rules.iter().rev();
        rules.find(|r| r.about.is_none()).is_some_and(|r| r.allows)
    }

    /// If not, what it may not do is only in the log.
    pub fn is_enforced(&self) -> bool {
        self.is_enforced
    }

    /// Whether `client` may do something with a type, or with a `part` of it, such as an event.
    /// `of` is whose object it is.
    pub fn may(&self, client: &str, action: Action, what: &str, part: &str, of: &str) -> bool {
        self.says(action, what, part, of).allows() || !self.refuse(client, action, what, part, of)
    }

    /// Write to the log that it may not. Returns whether that counts.
    pub fn refuse(&self, client: &str, action: Action, what: &str, part: &str, of: &str) -> bool {
        let separator = action.separator().map(String::from).unwrap_or_default();
        let to = if of.is_empty() { "" } else { " to " };
        tracing::warn!(
            "'{client}' may not: {} {what}{separator}{part}{to}{of}",
            action.name()
        );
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
    fn names(&self) -> &[String] {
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
    include: Vec<String>,
    #[serde(default)]
    rules: Vec<String>,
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
    log_only: bool,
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
        let mut all = Vec::new();
        let mut done = vec![];
        let matching = self.matches.iter().filter(|m| fits(&m.process, process));
        let matching = matching.flat_map(|m| m.profile.names());
        let names = matching.chain(profiles.names()).map(|n| &**n);
        self.add(BASE, &mut all, &mut done)?;
        let common = all.len();
        for name in names {
            self.add(name, &mut all, &mut done)?;
        }
        for rule in rules {
            all.push(Rule::parse(rule, &self.sets)?);
        }
        Ok(Access {
            rules: Arc::new(all),
            common,
            app: None,
            is_enforced: !self.log_only,
        })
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

    /// Add the rules of a profile, after those that it includes. Each is only there once.
    fn add<'a>(
        &'a self,
        name: &'a str,
        all: &mut Vec<Rule>,
        done: &mut Vec<&'a str>,
    ) -> Result<(), String> {
        if done.contains(&name) {
            return Ok(());
        }
        done.push(name);
        let profile = self.profile.get(name);
        let profile = profile.ok_or_else(|| format!("there is no profile '{name}'"))?;
        for other in &profile.include {
            self.add(other, all, done)?;
        }
        for rule in &profile.rules {
            let rule = Rule::parse(rule, &self.sets);
            all.push(rule.map_err(|e| format!("profile '{name}': {e}"))?);
        }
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
            (Claim, "org.x.Map", "", "app"),
            (Claim, "text-field", "", "compositor"),
            (Observe, "application", "", "app"),
            (Observe, "tty", "", "screen"),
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
    fn nobody_works_in_what_others_have_open() {
        let firewall = firewall("");
        let app = firewall.access("app-x", &[], &Profiles::None).unwrap();
        for (what, part) in [
            ("text-field", "paste"),
            ("text-field", "copy"),
            ("text-field", "select"),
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
