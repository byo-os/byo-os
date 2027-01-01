//! Choosing between apps, for as long as the keys for it are held, and the shortcuts for this and
//! for spaces.

use std::io;
use std::time::{Duration, Instant};

use byo::emitter::Emitter;
use byo::protocol::Prop;
use byo_kit::keys::KeyStyle;
use byo_kit::out::{flag, val};
use byo_kit::page::Page;

use crate::cards::{PHONE_SIGN, app_icon};
use crate::{Daemon, prop};

/// Whoever only wants the last one doesn't see anything.
const SHOWS: Duration = Duration::from_millis(130);

/// Names, and their keys on a Mac and elsewhere
const SHORTCUTS: [(&str, &str, &str); 8] = [
    ("switch-next", "Meta+Tab Alt+Tab", "Alt+Tab"),
    (
        "switch-previous",
        "Meta+Shift+Tab Alt+Shift+Tab",
        "Alt+Shift+Tab",
    ),
    (
        "switch-window",
        "Meta+Backquote Alt+Backquote",
        "Alt+Backquote",
    ),
    ("show-all", "Ctrl+ArrowUp LaunchA", "Meta+Tab LaunchA"),
    ("show-app", "Ctrl+ArrowDown", "Meta+Backquote"),
    ("show-desktop", "Meta+F3", "Meta+D"),
    ("space-previous", "Ctrl+ArrowLeft", "Ctrl+Meta+ArrowLeft"),
    ("space-next", "Ctrl+ArrowRight", "Ctrl+Meta+ArrowRight"),
];

/// Those that are only there while someone chooses
const WHILE_OPEN: [(&str, &str); 3] = [
    ("switch-cancel", "Meta+Escape Alt+Escape"),
    ("switch-left", "Meta+ArrowLeft Alt+ArrowLeft"),
    ("switch-right", "Meta+ArrowRight Alt+ArrowRight"),
];

#[derive(Debug)]
pub struct Switcher {
    /// The window of each app that was used last, the current one first
    windows: Vec<String>,
    at: usize,
    /// When it is shown, unless it is already
    shows_at: Option<Instant>,
}

impl Daemon {
    pub fn write_shortcuts(&mut self) -> io::Result<()> {
        if self.alone.is_some() {
            // There is nothing to choose from.
            return Ok(());
        }
        let is_mac = self.keys == KeyStyle::Mac;
        Emitter::new(&mut self.out).frame(|em| {
            for (name, mac, other) in SHORTCUTS {
                let keys = if is_mac { mac } else { other };
                let mut props = vec![val("keys", keys)];
                if matches!(name, "switch-next" | "switch-previous") {
                    props.extend([flag("hold"), flag("repeat")]);
                }
                em.upsert("shortcut", name, &props)?;
            }
            Ok(())
        })
    }

    /// Whether this was one of the shortcuts
    pub fn shortcut(&mut self, kind: &str, id: &str, props: &[Prop]) -> io::Result<bool> {
        let id = id.rsplit(':').next().unwrap_or(id);
        let seat = prop(props, "seat").unwrap_or_default().to_owned();
        match (kind, id) {
            ("activate", "switch-next" | "switch-right") => self.switch(1)?,
            ("activate", "switch-previous" | "switch-left") => self.switch(-1)?,
            ("activate", "switch-cancel") => drop(self.end_switcher()?),
            ("release", "switch-next" | "switch-previous") => match self.end_switcher()? {
                Some(window) if self.is_beside_desk(&window) => {
                    self.bring_over(&window, &seat)?;
                }
                Some(window) => self.activate(&window, &seat)?,
                None => {}
            },
            ("activate", "switch-window") => {
                let active = self.stack.iter().rev().find(|w| self.windows[*w].active);
                let mut others = active.map(|w| self.same_app(w)).unwrap_or_default();
                // None on another device
                let is_beside = active.is_some_and(|w| self.is_beside_desk(w));
                others.retain(|w| self.is_beside_desk(w) == is_beside);
                // The one that has been at the back for the longest, so that all have their turn
                let next = others.into_iter().find(|w| !self.windows[w].minimized);
                if let Some(next) = next {
                    self.activate(&next, &seat)?;
                }
            }
            ("activate", "show-all") => return self.act("show-windows", &seat),
            ("activate", "show-app") => return self.act("show-app-windows", &seat),
            ("activate", "show-desktop") => return self.act("show-desktop", &seat),
            ("activate", "space-next") => return self.act("next-space", &seat),
            ("activate", "space-previous") => return self.act("previous-space", &seat),
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Whether a window is on a phone that is connected to a desktop
    fn is_beside_desk(&self, id: &str) -> bool {
        let window = self.windows.get(id);
        window.is_some_and(|w| w.phone.is_some()) && self.has_desk()
    }

    /// The window that was used last of each app, that of the current app first. The one in front on a phone next to a
    /// desktop is the last.
    fn latest(&self) -> Vec<String> {
        let mut found: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for w in self.stack.iter().rev() {
            if seen.contains(w) || self.windows[w].is_unlisted || self.is_beside_desk(w) {
                continue;
            }
            let group = self.group(w);
            let mut all = self.same_app(&group);
            all.push(group.clone());
            all.retain(|w| !self.is_beside_desk(w));
            seen.extend(
                self.stack
                    .iter()
                    .filter(|o| all.contains(&self.group(o)))
                    .cloned(),
            );
            // One that is minimized only if there is no other
            let shown = all.iter().rev().find(|w| !self.windows[*w].minimized);
            found.push(match self.windows[w].minimized {
                true => shown.cloned().unwrap_or(group),
                false => w.clone(),
            });
        }
        // Whoever is in an empty space wants the one that was there last.
        if let Some(at) = found.iter().position(|w| self.windows[w].active) {
            found[..=at].rotate_right(1);
        }
        found.extend(self.other_front(false));
        found
    }

    fn switch(&mut self, by: isize) -> io::Result<()> {
        if self.switcher.is_none() {
            let windows = self.latest();
            if windows.is_empty() {
                return Ok(());
            }
            // Without an active one, the first is another one already.
            let has_active = self.windows[&windows[0]].active;
            self.switcher = Some(Switcher {
                at: if has_active || by < 0 {
                    0
                } else {
                    windows.len() - 1
                },
                windows,
                shows_at: Some(Instant::now() + SHOWS),
            });
            Emitter::new(&mut self.out).frame(|em| {
                WHILE_OPEN
                    .iter()
                    .try_for_each(|(name, keys)| em.upsert("shortcut", name, &[val("keys", *keys)]))
            })?;
        }
        let Some(switcher) = &mut self.switcher else {
            return Ok(());
        };
        let count = switcher.windows.len() as isize;
        switcher.at = (switcher.at as isize + by).rem_euclid(count) as usize;
        match switcher.shows_at {
            None => self.draw_switcher(),
            Some(_) => Ok(()),
        }
    }

    /// Returns the window that was chosen.
    fn end_switcher(&mut self) -> io::Result<Option<String>> {
        let Some(switcher) = self.switcher.take() else {
            return Ok(None);
        };
        Emitter::new(&mut self.out).frame(|em| {
            for (name, _) in WHILE_OPEN {
                em.destroy("shortcut", name)?;
            }
            match switcher.shows_at {
                Some(_) => Ok(()),
                None => em.destroy("view", "switcher"),
            }
        })?;
        let chosen = switcher.windows.into_iter().nth(switcher.at);
        // It may have been closed meanwhile.
        Ok(chosen.filter(|w| self.windows.contains_key(w)))
    }

    pub fn switcher_shows(&self) -> Option<Instant> {
        self.switcher.as_ref()?.shows_at
    }

    pub fn wake_switcher(&mut self, now: Instant) -> io::Result<()> {
        match &mut self.switcher {
            Some(s) if s.shows_at.is_some_and(|at| at <= now) => {
                s.shows_at = None;
                self.draw_switcher()
            }
            _ => Ok(()),
        }
    }

    fn draw_switcher(&mut self) -> io::Result<()> {
        let Some(switcher) = &self.switcher else {
            return Ok(());
        };
        let mut page = Page::new(());
        let class = "absolute left-0 top-0 w-full h-full flex-row items-center justify-center \
                     pointer-events-none";
        // In front of everything
        let mut around = vec![val("class", class), val("order", "1500000")];
        around.extend(self.desk_screen());
        page.put_with("view", "switcher", &around, |page| {
            let class = "dir-auto flex-row flex-wrap justify-center max-w-[90%] p-switcher gap-1 \
                         skin-switcher";
            page.view("switcher-all", class, |page| {
                for (i, w) in switcher.windows.iter().enumerate() {
                    if !self.windows.contains_key(w) {
                        continue;
                    }
                    let name = self.app_name(w);
                    let is_chosen = i == switcher.at;
                    let (back, strong) = match is_chosen {
                        true => ("skin-switcher-item-active", "skin-switcher-text-active"),
                        false => ("", ""),
                    };
                    let id = format!("switcher-{i}");
                    let class = format!(
                        "flex-col items-center gap-1.5 w-28 pt-switcher pb-switcher-item px-switcher-item skin-switcher-item {back}"
                    );
                    page.view(&id, &class, |page| {
                        let icon = self.icon_of(w);
                        let icon_id = format!("{id}-icon");
                        if self.is_beside_desk(w) {
                            app_icon(&icon_id, icon, 64, PHONE_SIGN, page);
                        } else {
                            match icon {
                                Some(icon) => page.any_icon(&icon_id, &icon, 64.0, ""),
                                None => {
                                    page.view(&icon_id, "w-16 h-16 rounded-2xl bg-control", |_| ());
                                }
                            }
                        }
                        let class = format!("whitespace-nowrap skin-switcher-text {strong}");
                        let clip = "max-w-full overflow-hidden";
                        page.view(&format!("{id}-clip"), clip, |page| {
                            page.text(&format!("{id}-name"), &name, &class);
                        });
                    });
                }
            });
        });
        Emitter::new(&mut self.out).frame(|em| em.raw(&page.commands))
    }
}
