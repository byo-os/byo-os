//! What views do with linked devices: they show them at the side, connect once someone opens one, say how that goes, and copy
//! what was dropped on one before.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use byo::Command;

use crate::devices::{Standing, device_in};
use crate::ops::Job;
use crate::page::Page;
use crate::view::{self, Status, View};
use crate::{Files, Object};

impl Object {
    fn view(&self) -> Option<&View> {
        match self {
            Self::View(view) => Some(view),
            Self::Dialog(dialog) => Some(&dialog.view),
            Self::Icon => None,
        }
    }
}

impl Files {
    /// Returns whether a command was about devices.
    pub fn hear_of_devices(&mut self, command: &Command) -> bool {
        let Some(back) = self.icons.devices.observe(command) else {
            return false;
        };
        if let Some(root) = back {
            // Views may still say that there is no connection.
            self.folders.refresh(&[root]);
        }
        self.renew_side();
        true
    }

    /// Show the places of sources and the devices as they are now.
    pub fn renew_side(&mut self) {
        let mut names = self.sources.names();
        names.extend(self.icons.devices.names());
        view::set_names(names);
        let mut page = Page::new(&mut self.icons);
        for object in self.objects.values_mut() {
            match object {
                Object::View(view) => view.update_places(&mut page),
                Object::Dialog(dialog) => dialog.view.update_places(&mut page),
                Object::Icon => {}
            }
        }
        page.send(&self.out);
    }

    /// Do what follows for devices that views show, or that files wait for.
    pub fn show_devices(&mut self) {
        let views = self.objects.values().filter_map(Object::view);
        let folders = views.flat_map(|v| v.panes.iter().map(|p| &p.folder));
        let shown = folders.filter_map(|p| Some((p.clone(), self.icons.devices.device_of(p)?)));
        let shown: HashSet<(PathBuf, String)> = shown.collect();
        let wanted = shown.iter().map(|(_, id)| id.clone()).collect();
        self.icons.devices.keep(&wanted);
        for id in self.icons.devices.awaited() {
            self.give_waiting(&id);
        }
        for (path, id) in shown {
            // Only this one is there because of the device. Others are left as they are until someone tries again.
            let is_own = device_in(&path).is_some();
            if is_own {
                self.connect_if_due(&id);
            }
            match self.icons.devices.standing(&id) {
                Standing::Home(home) => {
                    // If the connection ends later, that is another matter.
                    self.icons.devices.forget_try(&id);
                    if is_own {
                        self.arrive(&path, &home);
                    }
                }
                Standing::Waits(text) | Standing::Failed(text) => {
                    let is_said = is_own || self.icons.devices.is_tried(&id);
                    if is_said && self.folders.say(&path, &text) {
                        self.show_changes(&path);
                    }
                }
            }
        }
    }

    fn connect_if_due(&mut self, id: &str) {
        let is_there = matches!(self.icons.devices.standing(id), Standing::Home(_));
        if !is_there && self.icons.devices.is_due(id) {
            self.connect_to(id);
        }
    }

    /// Copy what was dropped on a device if that is connected by now.
    fn give_waiting(&mut self, id: &str) {
        self.connect_if_due(id);
        let standing = self.icons.devices.standing(id);
        let waiting = &mut self.icons.devices.waiting;
        if let Standing::Waits(text) = &standing {
            // If someone has to do something, that is in the last line.
            let text = text.lines().last().unwrap_or_default();
            let mut new = Vec::new();
            for one in waiting
                .iter_mut()
                .filter(|w| w.device == id && w.said != text)
            {
                one.said = text.to_owned();
                new.push(one.object.clone());
            }
            for object in new {
                self.say(&object, Some(Status::Busy(text.to_owned())));
            }
            return;
        }
        let all: Vec<_> = waiting.extract_if(.., |w| w.device == id).collect();
        for one in all {
            match &standing {
                Standing::Home(home) => self.run(&one.object, Job::Copy(one.paths, home.clone())),
                Standing::Failed(why) => self.complain(&one.object, why.clone()),
                Standing::Waits(_) => {}
            }
        }
    }

    /// A device is connected, so those that waited for that go on to its files.
    fn arrive(&mut self, from: &Path, to: &Path) {
        let mut all = Vec::new();
        for (id, object) in &mut self.objects {
            let mut page = Page::new(&mut self.icons);
            let folders = &mut self.folders;
            match object {
                Object::View(view) if view.lists(from) => {
                    // The list is a new one, and has the keyboard if the one before had it.
                    let seat = view.seats.last().map(|(seat, ..)| seat.clone());
                    let before = view.options();
                    let f = |v: &mut View| v.replace(from, to);
                    let seat = seat.unwrap_or_default();
                    let mut told = view.change(&seat, folders, &mut page, f);
                    view.finish(&before, &mut page, &mut told);
                    all.push((id.clone(), told));
                }
                Object::Dialog(dialog) if dialog.view.lists(from) => {
                    let f = |v: &mut View| v.replace(from, to);
                    let told = dialog.view.change("", folders, &mut page, f);
                    dialog.told(told, &mut page);
                }
                _ => {}
            }
            page.send(&self.out);
        }
        for (id, told) in all {
            self.tell(&id, told);
        }
    }

    /// Someone doesn't want to wait any longer.
    pub fn stop_trying(&mut self, object: &str, part: &str) -> bool {
        let view = self.objects.get(object).and_then(Object::view);
        let folder = view.and_then(|v| v.folder_with(part));
        let id = folder.and_then(|f| self.icons.devices.device_of(f));
        if let Some(id) = &id
            && let Some((kind, target)) = self.icons.devices.stop(id)
        {
            self.ask(kind, &target, &[]);
        }
        id.is_some()
    }

    /// Someone has pressed the button in a folder that couldn't be reached.
    pub fn try_again(&mut self, object: &str, part: &str) -> bool {
        let view = self.objects.get(object).and_then(Object::view);
        let folder = view.and_then(|v| v.folder_with(part));
        let devices = &self.icons.devices;
        let id = folder
            .filter(|f| devices.can_retry(f))
            .and_then(|f| devices.device_of(f));
        if let Some(id) = &id {
            self.connect_to(id);
        }
        id.is_some()
    }
}
