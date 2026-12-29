//! Shells on linked devices. `byo-remote` connects to them, and says how `ssh` gets there. Whether someone may, and who has
//! to be asked for that, is up to `byo-devices`.

use std::path::Path;

use byo::Prop;
use byo_kit::linked::{self, COMPUTERS, Device, Linked, SHELL};
use byo_kit::props::get;

/// A device to have a shell on
#[derive(Debug, Clone, PartialEq)]
pub struct There {
    pub id: String,
    pub name: String,
    /// The names of its symbol
    pub icon: &'static str,
}

/// How far the connection for a terminal is
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Stage {
    /// Nothing has been asked yet, or it is over.
    #[default]
    Off,
    /// `byo-remote` first has to know the device. That is the number of the request.
    Adding(u64),
    /// It does, but the computer may still be on its way here.
    Added,
    /// It is asked how to get there. `has_said`: that someone has to agree
    Reaching { seq: u64, has_said: bool },
    /// `ssh` runs.
    Open,
}

/// What `byo-remote` has to be asked: a kind of request, its target, and props
pub type Wish = (&'static str, String, Vec<Prop>);

/// Those that one can have a shell on now
pub fn all(linked: &Linked) -> Vec<Device> {
    let mut all = linked.with(SHELL);
    all.retain(Device::is_online);
    all
}

impl There {
    /// It may not be known yet, just after the start.
    pub fn new(id: &str, linked: &Linked) -> Self {
        let mut there = Self {
            id: id.to_owned(),
            name: "Device".to_owned(),
            icon: linked::icon_of(""),
        };
        there.learn(linked);
        there
    }

    /// Returns whether its name or its symbol is another one now.
    pub fn learn(&mut self, linked: &Linked) -> bool {
        let Some(device) = linked.get(&self.id) else {
            return false;
        };
        let new = (device.icon(), device.name);
        let is_new = (self.icon, &self.name) != (new.0, &new.1);
        (self.icon, self.name) = new;
        is_new
    }

    /// The title of its tab. `title` is what the program there wants.
    pub fn title(&self, title: &str) -> String {
        match title {
            "" => self.name.clone(),
            title => format!("{} – {title}", self.name),
        }
    }

    /// The first step, or the next one after `?add`
    pub fn wish(&self, linked: &Linked) -> Wish {
        match linked.computer_of(&self.id) {
            Some(computer) => ("reach", computer.object, Vec::new()),
            None => ("add", COMPUTERS.to_owned(), linked::add(&self.id).into()),
        }
    }

    /// The command that opens a shell there, from the answer to `?reach`, or why there is none
    pub fn command(&self, answer: &[Prop]) -> Result<Vec<String>, String> {
        if let Some(why) = linked::failure(answer, &self.name) {
            return Err(why);
        }
        let of = |name| get(answer, name).unwrap_or_default();
        let (config, host) = (of("config"), of("host"));
        let is_right = Path::new(config).is_absolute()
            && !config.contains(char::is_control)
            && linked::is_id(&self.id)
            && host == format!("byo-{}", self.id);
        match is_right {
            // Its key came over the connection of the two devices, so there is nothing to ask. Any other one is wrong.
            true => Ok([
                "ssh",
                "-F",
                config,
                "-o",
                "StrictHostKeyChecking=yes",
                "--",
                host,
            ]
            .map(str::to_owned)
            .to_vec()),
            false => Err(format!("Couldn’t connect to “{}”.", self.name)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::out::val;

    #[test]
    fn commands() {
        let mut there = There::new("lap", &Linked::default());
        let answer = |config, host| [val("config", config), val("host", host)];
        let right = there.command(&answer("/run/x/config", "byo-lap"));
        assert_eq!(
            right.unwrap(),
            [
                "ssh",
                "-F",
                "/run/x/config",
                "-o",
                "StrictHostKeyChecking=yes",
                "--",
                "byo-lap"
            ]
        );
        for (config, host) in [
            ("config", "byo-lap"),
            ("/config", "byo-other"),
            ("/config", "-oProxyCommand=x"),
            ("", ""),
        ] {
            assert!(there.command(&answer(config, host)).is_err());
        }
        there.id = "-x".into();
        assert!(there.command(&answer("/config", "byo--x")).is_err());
        let gone = there.command(&[val("error", "gone")]).unwrap_err();
        assert!(gone.contains("no longer linked"), "{gone}");
    }
}
