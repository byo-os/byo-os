//! “Components”: programs and data of others that our apps use. `byo-components` knows, installs and removes them.

use std::collections::BTreeSet;

use byo::{Command, Prop};
use byo_kit::component::list::{self, KINDS};
use byo_kit::form::remove;
use byo_kit::formats;
use byo_kit::localized::Domain;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::{tr, trn};

use crate::parts::{button, card, row, row_with_icon};

pub const NAME: &str = "components";
pub const OBSERVED: &str = "components";

/// If there are more that could be installed, only some words are there at first.
const MANY: usize = 6;

/// One in the list
struct Item {
    id: String,
    name: String,
    kind: String,
    /// `run containers`
    to: String,
    used_by: String,
    size: String,
    /// How large that is, if it is there
    bytes: u64,
    version: String,
    /// `missing`, `installed` or `old`
    state: String,
    /// Who has installed it
    by: String,
    is_removable: bool,
    /// `install`, `type` or `none`
    way: String,
    command: String,
}

/// What is on its way now
#[derive(Debug, Clone, Default, PartialEq)]
struct Busy {
    id: String,
    status: String,
    can_stop: bool,
}

#[derive(Default)]
pub struct Components {
    /// The object of `byo-components`, if it runs
    place: Option<String>,
    version: String,
    busy: Option<Busy>,
    /// `None` until it has answered
    items: Option<Vec<Item>>,
    next: u64,
    /// The last request. Older ones don't count.
    asked: u64,
    /// The kinds of which all are shown
    open: BTreeSet<String>,
    /// The last request was answered.
    is_answered: bool,
    /// What to show as soon as that is so: the ID of one, or a kind
    wanted: Option<String>,
}

/// What someone wants to see on this page, in an address such as `byo-settings:components/ffmpeg`
pub fn of_address(address: &str) -> Option<&str> {
    let (page, id) = address.strip_prefix("byo-settings:")?.split_once('/')?;
    (page == NAME && !id.is_empty()).then_some(id)
}

/// The button that leads here, at one of them or a kind
pub fn manage(id: &str, page: &mut Page) {
    button(
        &format!("manage-{id}"),
        tr!("Manage Components…"),
        "default",
        page,
    );
}

impl Item {
    fn is_installed(&self) -> bool {
        self.state != "missing"
    }

    /// Whether an app uses it, by the English name of the app
    fn is_for(&self, app: &str) -> bool {
        // What we got is for people, and may be translated.
        if let Some(known) = list::all().iter().find(|known| known.id == self.id) {
            return known.used_by.contains(&app);
        }
        let mut all = self.used_by.split(", ").flat_map(|n| n.split(" and "));
        all.any(|name| name == app)
    }
}

/// `3 installed · 45 MB`
fn total(items: &[&Item]) -> String {
    let bytes: u64 = items.iter().map(|i| i.bytes).sum();
    let size = match bytes {
        0 => String::new(),
        bytes => formats::bytes(bytes),
    };
    let count = trn!("{count} installed", "{count} installed", items.len());
    facts(&[&count, &size])
}

/// The heading above those that aren't installed
fn available(kind: &str) -> &'static str {
    match kind {
        "dictionary" => tr!("Available Dictionaries"),
        "voice" => tr!("Available Voices"),
        "model" => tr!("Available Speech Models"),
        "font" => tr!("Available Fonts"),
        _ => tr!("Available Programs"),
    }
}

fn icon(kind: &str) -> &'static str {
    match kind {
        "dictionary" => "sf:character.book.closed fd:accessories-dictionary",
        "voice" => "sf:waveform fd:audio-input-microphone",
        "font" => "sf:textformat fd:preferences-desktop-font",
        "model" => "sf:brain fd:package-x-generic",
        _ => "sf:shippingbox fd:package-x-generic",
    }
}

/// What people call who has installed something
fn by_label(by: &str) -> &str {
    match by {
        "brew" => "Homebrew",
        "apt" => "APT",
        "dnf" => "DNF",
        "zypper" => "Zypper",
        "pacman" | "apk" => by,
        _ => "",
    }
}

/// Those of them that aren't empty, next to each other
fn facts(all: &[&str]) -> String {
    let all: Vec<&str> = all.iter().copied().filter(|f| !f.is_empty()).collect();
    all.join(" · ")
}

/// The lines of each of these props belong together.
fn read(props: &[Prop]) -> Vec<Item> {
    let list = |name: &str| -> Vec<String> {
        let lines = get(props, name).unwrap_or_default().split('\n');
        lines.map(str::to_owned).collect()
    };
    let columns = [
        "names",
        "kinds",
        "to",
        "used-by",
        "sizes",
        "bytes",
        "versions",
        "states",
        "by",
        "removable",
        "ways",
        "commands",
    ];
    let columns = columns.map(list);
    let ids = list("ids").into_iter().enumerate();
    let items = ids.filter(|(_, id)| !id.is_empty()).map(|(i, id)| {
        let of = columns.each_ref().map(|c| c.get(i).cloned());
        let [
            name,
            kind,
            to,
            used_by,
            size,
            bytes,
            version,
            state,
            by,
            removable,
            way,
            command,
        ] = of.map(Option::unwrap_or_default);
        Item {
            id,
            name,
            kind,
            to,
            used_by,
            size,
            bytes: bytes.parse().unwrap_or(0),
            version,
            state,
            by,
            is_removable: removable == "yes",
            way,
            command,
        }
    });
    items.collect()
}

impl Components {
    pub fn is_there(&self) -> bool {
        self.place.is_some()
    }

    /// The page is shown, so it has to know what there is.
    pub fn enter(&mut self, out: &SharedOut) {
        if let Some(place) = &self.place {
            self.next += 1;
            self.asked = self.next;
            self.is_answered = false;
            out.batch(|em| em.request("components", self.next, place, &[] as &[Prop]));
        }
    }

    /// Something about the object. `is_shown` is whether someone looks at the page.
    pub fn update(&mut self, command: Command, is_shown: bool, out: &SharedOut) {
        match command {
            Command::Upsert { id, props, .. } => {
                let version = get(&props, "version").unwrap_or_default().to_owned();
                let is_new = self.place.is_none() || version != self.version;
                self.place = Some(id.to_string());
                self.version = version;
                self.busy = get(&props, "busy").map(|busy| Busy {
                    id: busy.to_owned(),
                    status: get(&props, "status").unwrap_or_default().to_owned(),
                    can_stop: get(&props, "doing") == Some("install"),
                });
                if is_new && is_shown {
                    self.enter(out);
                }
            }
            Command::Destroy { .. } => *self = Self::default(),
            _ => {}
        }
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop]) {
        if seq == self.asked && get(props, "error").is_none() {
            self.items = Some(read(props));
            self.is_answered = true;
        }
    }

    /// Show one of them, or all of a kind, once it is known what there is.
    pub fn want(&mut self, id: &str) {
        self.wanted = Some(id.to_owned());
    }

    /// The row or group for that, as soon as it is there
    pub fn take_wanted(&mut self) -> Option<String> {
        if !self.is_answered {
            return None;
        }
        let wanted = self.wanted.take()?;
        let items = self.items.as_ref()?;
        if let Some(item) = items.iter().find(|i| i.id == wanted) {
            if !item.is_installed() {
                self.open.insert(item.kind.clone());
            }
            return Some(format!("component-{wanted}"));
        }
        let is_there = items.iter().any(|i| i.kind == wanted && i.is_installed());
        Some(match is_there {
            true => format!("components-own-{wanted}"),
            false => format!("components-{wanted}"),
        })
    }

    /// What is installed for something, on its own page. `app` is its name in the list.
    pub fn draw_used(&self, app: &str, page: &mut Page) {
        let items = self.items.as_deref().unwrap_or_default();
        let used: Vec<&Item> = items.iter().filter(|i| i.is_for(app)).collect();
        let Some(first) = used.first() else {
            return;
        };
        let installed: Vec<&Item> = used.iter().copied().filter(|i| i.is_installed()).collect();
        // One of them, or the kind if there are several
        let at = match used.len() {
            1 => &first.id,
            _ => &first.kind,
        };
        card("used", tr!("Components"), page, |page| {
            for item in installed.iter().take(MANY) {
                let note = facts(&[&item.version, &item.size]);
                let id = format!("used-{}", item.id);
                row_with_icon(&id, icon(&item.kind), &item.name, &note, page, |_| ());
            }
            let label = match installed.is_empty() {
                true => tr!("None installed").to_owned(),
                false => total(&installed),
            };
            row("used-all", &label, "", page, |page| manage(at, page));
        });
    }

    /// Returns whether it was about this.
    pub fn event(&mut self, kind: &str, id: &str, out: &SharedOut) -> bool {
        let (Some(place), Some(what), "press") = (&self.place, id.strip_prefix("component-"), kind)
        else {
            return false;
        };
        let Some((what, id)) = what.split_once('-') else {
            return false;
        };
        let mut props = vec![val("id", id)];
        match what {
            "show" => {
                if !self.open.remove(id) {
                    self.open.insert(id.to_owned());
                }
                return true;
            }
            "install" | "stop" => {}
            "remove" => {
                // The question hangs in our window. Whoever asks it is someone else, so it needs the whole ID.
                let client = std::env::var("BYO_CLIENT").ok();
                props.extend(client.map(|c| val("parent", format!("{c}:settings"))));
            }
            _ => return false,
        }
        out.batch(|em| em.message(what, place, &props));
        true
    }

    pub fn draw(&self, page: &mut Page) {
        let Some(items) = &self.items else {
            let props = [val("label", tr!("Checking for components…"))];
            return page.put("progress-bar", "components-wait", &props);
        };
        for (kind, title) in KINDS {
            let installed = items.iter().filter(|i| i.is_installed() && i.kind == kind);
            let installed: Vec<&Item> = installed.collect();
            if installed.is_empty() {
                continue;
            }
            let id = format!("components-own-{kind}");
            let footer = total(&installed);
            // The headings are those of the kit.
            card(&id, Domain("byo-kit").of(title), page, |page| {
                for item in installed {
                    self.draw_installed(item, page);
                }
            });
            page.patch("form-group", &id, &[val("footer", footer)]);
        }
        card("components-fonts", "", page, |page| {
            let note = tr!("Shows, adds and removes your fonts");
            row("components-fonts-r", tr!("Fonts"), note, page, |page| {
                button("launch-font-book", tr!("Open Font Book"), "default", page);
            });
        });
        for (kind, _) in KINDS {
            // Nobody can do anything about those that there is no version of for this computer.
            let missing = items
                .iter()
                .filter(|i| !i.is_installed() && i.kind == kind && i.way != "none");
            let missing: Vec<&Item> = missing.collect();
            if missing.is_empty() {
                continue;
            }
            let id = format!("components-{kind}");
            card(&id, available(kind), page, |page| {
                self.draw_missing(kind, &missing, page);
            });
        }
    }

    /// The row that leads here from pages about something larger
    pub fn draw_link(&self, page: &mut Page) {
        if !self.is_there() {
            return;
        }
        card("components-link", "", page, |page| {
            let note = tr!("Programs, dictionaries and voices that apps use");
            row("components-link-r", tr!("Components"), note, page, |page| {
                manage("all", page);
            });
        });
    }

    fn busy_with(&self, item: &Item) -> Option<&Busy> {
        self.busy.as_ref().filter(|b| b.id == item.id)
    }

    fn draw_installed(&self, item: &Item, page: &mut Page) {
        let Item { id, name, .. } = item;
        let busy = self.busy_with(item);
        let old = if item.state == "old" {
            tr!("Older version")
        } else {
            ""
        };
        let note = match busy {
            Some(busy) => busy.status.clone(),
            None => facts(&[
                old,
                &item.used_by,
                &item.version,
                &item.size,
                by_label(&item.by),
            ]),
        };
        let row_id = format!("component-{id}");
        row_with_icon(&row_id, icon(&item.kind), name, &note, page, |page| {
            if let Some(busy) = busy {
                return self.draw_stop(busy, page);
            }
            if item.state == "old" && item.way == "install" {
                let id = format!("component-install-{id}");
                // Translators: A button that installs a newer version
                button(&id, tr!("Update"), "default", page);
            }
            if item.is_removable {
                let id = format!("component-remove-{id}");
                remove(&id, name, self.busy.is_some(), page);
            }
        });
    }

    fn draw_missing(&self, kind: &str, items: &[&Item], page: &mut Page) {
        let is_open = items.len() <= MANY || self.open.contains(kind);
        let shown = items
            .iter()
            .filter(|i| is_open || self.busy_with(i).is_some());
        for item in shown {
            let Item { id, name, .. } = item;
            let busy = self.busy_with(item);
            let what = formats::capital(&item.to);
            let note = match busy {
                Some(busy) => busy.status.clone(),
                None if item.way == "type" => {
                    // Translators: {what} is what the program is for, such as “Run containers”.
                    tr!(
                        "{what}. To install it, run this command in a terminal: {command}",
                        what,
                        command = item.command
                    )
                }
                None => facts(&[&what, &item.used_by, &item.size]),
            };
            let row_id = format!("component-{id}");
            row_with_icon(&row_id, icon(kind), name, &note, page, |page| {
                if let Some(busy) = busy {
                    self.draw_stop(busy, page);
                } else if item.way == "install" {
                    let id = format!("component-install-{id}");
                    button(&id, tr!("Install"), "default", page);
                }
            });
        }
        if items.len() > MANY {
            let label = if is_open {
                tr!("Show Fewer")
            } else {
                tr!("Show All")
            };
            let count = trn!("{count} available", "{count} available", items.len());
            row(
                &format!("components-{kind}-more"),
                &count,
                "",
                page,
                |page| {
                    button(&format!("component-show-{kind}"), label, "ghost", page);
                },
            );
        }
    }

    fn draw_stop(&self, busy: &Busy, page: &mut Page) {
        if busy.can_stop {
            button(
                &format!("component-stop-{}", busy.id),
                tr!("Stop"),
                "default",
                page,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use byo_kit::out::test_out;

    use super::*;

    fn send(components: &mut Components, text: &str, out: &SharedOut) {
        for command in byo::parser::parse(text).unwrap() {
            match command {
                Command::Response { seq, props, .. } => components.answer(seq, &props),
                command => components.update(command, true, out),
            }
        }
    }

    fn drawn(components: &Components) -> String {
        let mut page = Page::new(());
        components.draw(&mut page);
        String::from_utf8(page.commands).unwrap()
    }

    #[track_caller]
    fn has(out: &str, part: &str) {
        assert!(out.contains(part), "no {part} in {out}");
    }

    const ANSWER: &str = r#".components 1 ids="ffmpeg\nudisks\npodman\nqemu\nother" names="ffmpeg\nUDisks\nPodman\nQEMU\nOther"
        kinds="program\nprogram\nprogram\nprogram\nprogram" to="read videos\nmanage disks\nrun containers\nrun machines\nx"
        used-by="Video Editor\nDisk Utility\nContainers\nVirtual Machines\nX" sizes="2.5 MB\n1.0 MB\n\n\n" versions="7.1\n2.10\n\n\n"
        states="installed\ninstalled\nmissing\nmissing\nmissing" by="apt\napt\n\n\n" removable="yes\nno\nno\nno\nno"
        ways="\n\ninstall\ntype\nnone" commands="\n\nsudo apt install podman\nsudo apt install qemu\n""#;

    #[test]
    fn a_list() {
        let (out, take) = test_out();
        let mut it = Components::default();
        assert!(!it.is_there() && !it.event("press", "component-remove-ffmpeg", &out));
        send(&mut it, "+components c:components version=1", &out);
        has(&take(), "?components 1 c:components");
        has(&drawn(&it), "Checking for components");
        send(&mut it, ANSWER, &out);
        let page = drawn(&it);
        has(&page, "note=\"Video Editor · 7.1 · 2.5 MB · APT\"");
        has(&page, "+button component-remove-ffmpeg");
        assert!(!page.contains("component-remove-udisks"), "{page}");
        has(&page, "note=\"Run containers · Containers\"");
        has(&page, "+button component-install-podman");
        has(&page, "terminal: sudo apt install qemu");
        assert!(!page.contains("component-install-qemu") && !page.contains("component-other"));

        assert!(it.event("press", "component-install-podman", &out));
        has(&take(), ".install c:components id=podman");
        assert!(it.event("press", "component-remove-ffmpeg", &out));
        has(&take(), ".remove c:components id=ffmpeg");
        assert!(!it.event("change", "component-remove-ffmpeg", &out));
    }

    #[test]
    fn at_one_of_them() {
        let (out, _) = test_out();
        let mut it = Components::default();
        send(&mut it, "+components c:components version=1", &out);
        it.want("podman");
        assert_eq!(it.take_wanted(), None);
        send(&mut it, ANSWER, &out);
        assert_eq!(it.take_wanted().as_deref(), Some("component-podman"));
        assert_eq!(it.take_wanted(), None);
        it.want("program");
        assert_eq!(it.take_wanted().as_deref(), Some("components-own-program"));
        it.want("voice");
        assert_eq!(it.take_wanted().as_deref(), Some("components-voice"));

        let at = |address| of_address(address);
        assert_eq!(at("byo-settings:components/ffmpeg"), Some("ffmpeg"));
        assert!(at("byo-settings:components").is_none() && at("byo-settings:dock/x").is_none());
    }

    #[test]
    fn on_other_pages() {
        let (out, _) = test_out();
        let mut it = Components::default();
        send(&mut it, "+components c:components version=1", &out);
        send(
            &mut it,
            ".components 1 ids=\"a\\nb\\nc\" names=\"A\\nB\\nC\" kinds=\"voice\\nvoice\\nvoice\"
             used-by=\"Speech\\nBooks, Speech and Mail\\nSpeech\" states=\"installed\\ninstalled\\nmissing\"
             sizes=\"1.0 MB\\n2.0 MB\\n3 MB\" bytes=\"1000000\\n2000000\\n\"",
            &out,
        );
        let used = |app| {
            let mut page = Page::new(());
            it.draw_used(app, &mut page);
            String::from_utf8(page.commands).unwrap()
        };
        let shown = used("Speech");
        has(&shown, "label=\"2 installed · 3.0 MB\"");
        has(&shown, "+button manage-voice");
        assert!(!shown.contains("used-c"), "{shown}");
        has(&used("Mail"), "+button manage-b");
        assert!(used("Notes").is_empty());
        has(&drawn(&it), "footer=\"2 installed · 3.0 MB\"");
    }

    #[test]
    fn what_goes_on() {
        let (out, take) = test_out();
        let mut it = Components::default();
        send(&mut it, "+components c:components version=1", &out);
        send(&mut it, ANSWER, &out);
        take();
        let busy =
            "+components c:components version=1 busy=podman doing=install status='Installing…'";
        send(&mut it, busy, &out);
        assert!(take().is_empty(), "nothing else is there yet");
        let page = drawn(&it);
        has(&page, "note=Installing…");
        has(&page, "+button component-stop-podman");
        send(&mut it, "+components c:components version=2", &out);
        has(&take(), "?components 2 c:components");
        // An old answer doesn't count any more.
        send(&mut it, ".components 1 ids=nothing states=installed", &out);
        assert!(!drawn(&it).contains("nothing"));
    }

    #[test]
    fn many_dictionaries() {
        let (out, _) = test_out();
        let mut it = Components::default();
        send(&mut it, "+components c:components version=1", &out);
        let lines = |text: &str| [text; 8].join("\\n");
        let ids: Vec<String> = (0..8).map(|i| format!("spelling-{i}")).collect();
        let answer = format!(
            ".components 1 ids=\"{}\" names=\"{}\" kinds=\"{}\" states=\"{}\" ways=\"{}\"",
            ids.join("\\n"),
            lines("Some dictionary"),
            lines("dictionary"),
            lines("missing"),
            lines("install"),
        );
        send(&mut it, &answer, &out);
        let page = drawn(&it);
        has(&page, "title=\"Available Dictionaries\"");
        has(&page, "label=\"8 available\"");
        assert!(!page.contains("component-install-spelling-3"));
        assert!(it.event("press", "component-show-dictionary", &out));
        has(&drawn(&it), "+button component-install-spelling-3");
    }
}
