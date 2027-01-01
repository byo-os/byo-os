//! Help with this device, who may manage it, and managing others.

use super::*;
use byo_kit::{tr, tr_now, trn};

impl Pages {
    /// Ask this person, or have a code for whoever gets it.
    pub(crate) fn get_help(&mut self, person: Option<String>) {
        let Some(Sheet::GetHelp(help)) = &mut self.sheet else {
            return;
        };
        help.error.clear();
        match person {
            Some(_) if help.is_busy => return,
            Some(person) => {
                help.is_busy = true;
                let props = [val("person", person)];
                self.ask(LINK, "get-help", &props, Asked::Finished);
            }
            None => {
                help.code.clear();
                self.end_codes();
                self.ask(LINK, "get-help", &[val("way", "code")], Asked::HelpCode);
            }
        }
        self.draw();
    }

    /// A code that nobody has used is for nothing any more, once its sheet is gone.
    pub(crate) fn end_codes(&mut self) {
        if !matches!(&self.sheet, Some(Sheet::GetHelp(_))) {
            return;
        }
        let unused = self.model.help.iter();
        let unused = unused.filter(|h| !h.is_active && h.name.is_empty());
        let unused: Vec<String> = unused.map(|h| h.id.clone()).collect();
        for id in unused {
            // It may be gone already, which is as good.
            self.next += 1;
            let seq = self.next;
            let props = [val("session", id)];
            self.out
                .batch(|em| em.request("end-help", seq, LINK, &props));
        }
    }

    pub(crate) fn ask_helper(&mut self, at: usize) -> bool {
        let Some(person) = sheets::helpers(self).get(at).map(|p| p.id.clone()) else {
            return false;
        };
        self.get_help(Some(person));
        true
    }

    pub(crate) fn allow_management(&mut self, at: usize) -> bool {
        let to = sheets::managers(self)
            .into_iter()
            .nth(at)
            .map(|(to, ..)| to);
        let (
            Some(to),
            Some(Sheet::Allow {
                error,
                is_busy: is_busy @ false,
            }),
        ) = (to, &mut self.sheet)
        else {
            return false;
        };
        *is_busy = true;
        error.clear();
        // The service also asks for the password of this device.
        self.ask(LINK, "allow-management", &[val("to", to)], Asked::Finished);
        self.draw();
        true
    }

    pub(crate) fn forbid_management(&mut self, at: usize) -> bool {
        if self.place != Place::Management {
            return false;
        }
        let Some(manager) = self.model.managers.get(at) else {
            return false;
        };
        let title = tr!(
            "Don’t allow “{name}” to manage this device any more?",
            name = &*manager.name
        );
        let text = tr!("What was changed stays as it is.");
        self.ask_here(
            Question::Forbid(manager.to.clone()),
            &title,
            text,
            tr!("Remove"),
        );
        true
    }

    /// The devices that a task is for now
    pub(crate) fn managed(&self) -> Vec<String> {
        match &self.place {
            Place::Device(id) => vec![id.clone()],
            _ => {
                let group = self.shown_group().map(|g| self.model.managed_in(&g.id));
                let there = group.into_iter().flatten().map(|d| d.id.clone());
                there.filter(|d| self.selected.contains(d)).collect()
            }
        }
    }

    pub(crate) fn select(&mut self, at: usize, is_on: bool) -> bool {
        let devices = self.shown_group().map(|g| self.model.managed_in(&g.id));
        let device = devices.and_then(|all| all.get(at).map(|d| d.id.clone()));
        let Some(device) = device else {
            return false;
        };
        self.selected.retain(|d| *d != device);
        if is_on {
            self.selected.push(device);
        }
        self.draw();
        true
    }

    /// Do a task, or ask first if someone would notice it there.
    pub(crate) fn begin_task(&mut self, name: &str) -> bool {
        let Some(task) = tasks::find(name) else {
            return false;
        };
        let devices = self.managed();
        let count = devices.len();
        // Its name if it is only one
        let device = match &devices[..] {
            [] => return false,
            [one] => Some(self.model.device(one).map_or("", |d| &*d.name)),
            _ => None,
        };
        if task.name == "install" {
            let title = match device {
                Some(device) => tr!("Install an app on “{device}”", device),
                None => trn!(
                    "Install an app on {count} device",
                    "Install an app on {count} devices",
                    count
                ),
            };
            let alert = Alert::new(&title)
                .field("", tr!("Name of the app"))
                .button("yes", tr!("Install"));
            let alert = alert.cancel().with("only-people", "true");
            self.question(Question::Install(devices), alert);
            return true;
        }
        match task.warning {
            Some(text) => {
                let title = match (task.name, device) {
                    ("restart", Some(device)) => tr!("Restart “{device}”?", device),
                    ("restart", None) => {
                        trn!("Restart {count} device?", "Restart {count} devices?", count)
                    }
                    (_, Some(device)) => tr!("Install updates on “{device}”?", device),
                    (_, None) => trn!(
                        "Install updates on {count} device?",
                        "Install updates on {count} devices?",
                        count
                    ),
                };
                let question = Question::Run(task, devices);
                self.ask_first(question, &title, tr_now!(text), tr_now!(task.label));
            }
            None => self.run(task, devices, ""),
        }
        true
    }

    pub(crate) fn run(&mut self, task: &'static Task, devices: Vec<String>, app: &str) {
        let all = devices.iter().map(|id| Outcome {
            device: id.clone(),
            name: self
                .model
                .device(id)
                .map(|d| d.name.clone())
                .unwrap_or_default(),
            result: None,
        });
        let sheet = Sheet::Outcomes(task, all.collect());
        self.open_sheet(sheet, "");
        for device in devices {
            let mut props = vec![val("device", &*device), val("task", task.name)];
            props.extend((!app.is_empty()).then(|| val("app", app)));
            self.ask(LINK, "manage", &props, Asked::Managed(device));
        }
    }
}
