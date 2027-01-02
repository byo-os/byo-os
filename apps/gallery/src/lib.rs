//! All controls on a few pages, to see what they look like in a theme or on a platform, and whether they work. It is an ordinary
//! app, and does nothing special to any of them.

mod draw;

use std::collections::HashMap;

use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::{Alert, Answer};
use byo_kit::dialog::Actions;
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::page::{Page, Parts, Sent, Sheet};
use byo_kit::props::{get, has};
use byo_kit::tr;
use byo_kit::{device, menus};

const APP: &str = "org.byo.ControlGallery";

/// A page of the sidebar
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Controls,
    Numbers,
    Buttons,
    Fields,
    Lists,
    Maps,
    Dialogs,
}

impl Place {
    const ALL: [Self; 7] = [
        Self::Controls,
        Self::Numbers,
        Self::Buttons,
        Self::Fields,
        Self::Lists,
        Self::Maps,
        Self::Dialogs,
    ];

    fn name(self) -> &'static str {
        match self {
            // Translators: Buttons, switches, sliders and so on in windows
            Self::Controls => tr!("Controls"),
            Self::Numbers => tr!("Numbers"),
            Self::Buttons => tr!("Buttons"),
            Self::Fields => tr!("Fields"),
            Self::Lists => tr!("Lists"),
            Self::Maps => tr!("Maps"),
            Self::Dialogs => tr!("Dialogs"),
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Controls => "sf:slider.horizontal.3 fd:preferences-system",
            Self::Numbers => "sf:number fd:accessories-calculator",
            Self::Buttons => "sf:hand.tap fd:input-mouse",
            Self::Fields => "sf:character.cursor.ibeam fd:insert-text",
            Self::Lists => "sf:list.bullet fd:view-list",
            Self::Maps => "sf:map fd:map",
            Self::Dialogs => "sf:bubble.left fd:dialog-information",
        }
    }

    fn route(self) -> String {
        let name = match self {
            Self::Controls => "controls",
            Self::Numbers => "numbers",
            Self::Buttons => "buttons",
            Self::Fields => "fields",
            Self::Lists => "lists",
            Self::Maps => "maps",
            Self::Dialogs => "dialogs",
        };
        format!("/{name}")
    }

    fn at(route: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|place| place.route() == route)
    }
}

/// What someone has chosen, by the ID of the control. What isn't in here is as at the start.
type Values = HashMap<String, String>;

struct App {
    out: SharedOut,
    place: Place,
    /// Only matters if there isn't enough space for the sidebar, too
    is_choosing: bool,
    values: Values,
    /// What was done last, at the end of each page
    last: String,
    /// The items of the list that it has asked for
    range: std::ops::Range<usize>,
    sent: Sent,
    bar: Parts,
    page: Parts,
    items: Parts,
    titles: Parts,
}

impl App {
    fn new(out: SharedOut, place: Place) -> Self {
        let mut app = Self {
            out,
            place,
            is_choosing: false,
            values: Values::new(),
            last: String::new(),
            range: 0..0,
            sent: Sent::default(),
            bar: Parts::default(),
            page: Parts::default(),
            items: Parts::default(),
            titles: Parts::default(),
        };
        byo_kit::formats::observe(&app.out);
        app.page(|page| {
            page.put("app", "main", &[val("app-id", APP)]);
            draw::window(page, place);
        });
        app.draw();
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        let mut page = Page::new(());
        f(&mut page);
        page.send(&self.out);
    }

    fn draw(&mut self) {
        let mut page = Page::new(());
        draw::all(self, &mut page);
        page.send(&self.out);
    }

    /// Everything in another language
    fn translate(&mut self) {
        let title = val("title", tr!("Control Gallery"));
        let side = val("sidebar-title", tr!("Control Gallery"));
        self.page(|page| {
            page.patch("app-window", "w", &[title]);
            page.patch("navigation-view", "nav", &[side]);
            for (i, place) in Place::ALL.into_iter().enumerate() {
                let label = [val("label", place.name())];
                page.patch("source-item", &format!("place-{i}"), &label);
            }
        });
        self.draw();
    }

    fn go(&mut self, place: Place) {
        self.place = place;
        self.is_choosing = false;
    }

    /// Returns whether it goes on.
    fn update(&mut self, command: Command) -> bool {
        let Command::Event {
            kind,
            seq,
            id,
            props,
        } = command
        else {
            return true;
        };
        let is_handled = self.event(kind.as_str(), &id, &props);
        let handled = [val("handled", is_handled.to_string())];
        self.out.batch(|em| em.ack(kind.as_str(), seq, &handled));
        !matches!(
            (kind.as_str(), id.as_ref()),
            ("quit", "main") | ("close", "w")
        )
    }

    /// Returns whether it was handled.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        match (id, kind) {
            ("main", "quit") | ("w", "close") => return true,
            ("main", _) => return false,
            ("w", "activate") => {
                self.page(|page| page.focus("body", get(props, "seat").unwrap_or_default()));
                return true;
            }
            ("sheet", "activate") => {
                let seat = get(props, "seat").unwrap_or_default();
                self.page(|page| page.focus("sheet-name", seat));
                return true;
            }
            ("w", "configure") => {
                let is_new = device::configured("w", props);
                self.page(|page| page.resize("w", props));
                if !is_new {
                    return true;
                }
            }
            ("places", "select") => {
                let index = get(props, "current").and_then(|i| i.parse::<usize>().ok());
                if let Some(place) = index.and_then(|i| Place::ALL.get(i)) {
                    self.go(*place);
                }
            }
            ("nav", "back") => self.is_choosing = true,
            ("nav", "navigate") => match get(props, "route").and_then(Place::at) {
                Some(place) => self.go(place),
                None => return false,
            },
            ("items", "range") => {
                let at = |name| get(props, name).and_then(|n| n.parse().ok()).unwrap_or(0);
                self.range = at("first")..at("last") + 1;
            }
            ("sheet-body", "keydown") if get(props, "key") != Some("Escape") => return false,
            ("sheet", "close") | ("sheet-body", "keydown") => {
                self.page(|page| page.remove("app-window", "sheet"))
            }
            ("ask", "press") => {
                let answer = Answer::of(props);
                self.last = match answer.text {
                    "" => answer.button.to_owned(),
                    // Passwords aren't shown, not even here.
                    _ if answer.button == "connect" => "connect, with a password".to_owned(),
                    text => format!("{}: “{text}”", answer.button),
                };
                if answer.is_checked {
                    self.last.push_str(", checked");
                }
                self.page(|page| page.remove("alert", "ask"));
            }
            ("where", "select" | "close") => {
                self.page(|page| page.remove("location-dialog", "where"));
                self.last = place(id, kind, props);
            }
            ("location" | "pin", "change") => {
                self.last = place(id, kind, props);
                for name in draw::SPOT {
                    let value = get(props, name).unwrap_or_default();
                    self.values.insert(format!("{id}-{name}"), value.to_owned());
                }
            }
            ("map" | "pin", "click" | "select") => self.last = place(id, kind, props),
            (_, "press" | "activate") => self.press(id),
            ("font", "change") => {
                let (family, size) = (get(props, "family"), get(props, "size"));
                for (name, value) in [("font", family), ("font-size", size)] {
                    let value = value.unwrap_or_default();
                    self.values.insert(name.to_owned(), value.to_owned());
                }
                let all = [family, size].map(Option::unwrap_or_default);
                self.last = format!("{id}: {}", all.join(" "));
            }
            (_, "change" | "select") => {
                let names = ["value", "values", "checked", "selected"];
                let Some(value) = names.into_iter().find_map(|name| get(props, name)) else {
                    return false;
                };
                // Tokens have a line for each, with what is behind it and what one sees.
                let all: Vec<&str> = value.lines().filter_map(|l| l.split('\t').next()).collect();
                self.last = format!("{id}: {}", all.join(", "));
                self.values.insert(id.to_owned(), value.to_owned());
            }
            ("body", "keydown") => match menus::pressed(&draw::MENUS, props) {
                Some(name) if !has(props, "repeat") => self.press(&format!("menu-{name}")),
                _ => return false,
            },
            _ => return false,
        }
        self.draw();
        true
    }

    fn press(&mut self, id: &str) {
        self.last = id.to_owned();
        match id {
            "menu-close" => byo::pipes::exit(0),
            "menu-last" => {
                let is_on = self.values.get(id).is_none_or(|v| v == "true");
                self.values.insert(id.to_owned(), (!is_on).to_string());
            }
            "open-where" => self.page(|page| {
                let props = [val("parent", "w"), flag("modal")];
                page.put("location-dialog", "where", &props);
            }),
            "open-sheet" => self.page(sheet),
            "sheet-cancel" | "sheet-ok" | "sheet-delete" => {
                self.page(|page| page.remove("app-window", "sheet"));
            }
            _ => {
                if let Some(alert) = alert(id) {
                    self.page(|page| alert.parent("w").put("ask", page));
                }
            }
        }
    }
}

/// What has been said about a place
fn place(id: &str, kind: &str, props: &[Prop]) -> String {
    let all = draw::SPOT.iter().filter_map(|name| get(props, name));
    let all: Vec<&str> = all.filter(|v| !v.is_empty()).collect();
    format!("{id}: {kind} {}", all.join(" "))
        .trim_end()
        .to_owned()
}

fn alert(id: &str) -> Option<Alert> {
    Some(match id.trim_start_matches("menu-") {
        "open-message" => Alert::new(tr!("The file couldn’t be opened."))
            .text(tr!("You don’t have permission to read it.")),
        "open-question" => Alert::new(tr!("Delete “Plan”?"))
            .text(tr!("You can’t undo this action."))
            .danger("delete", tr!("Delete"))
            .cancel(),
        "open-save" => Alert::new(tr!("Save the changes to “Plan”?"))
            .text(tr!("They are lost otherwise."))
            .button("save", tr!("Save"))
            .danger("discard", tr!("Don’t Save"))
            .cancel(),
        "open-name" => Alert::new(tr!("Name of the new folder"))
            .field(tr!("Folder"), "")
            .button("create", tr!("Create"))
            .cancel(),
        "open-password" => Alert::new(tr!("Password for “Office”"))
            .text(tr!("It is needed to connect to this network."))
            .field("", tr!("Password"))
            .with("purpose", "password")
            .check(tr!("Remember password"))
            .button("connect", tr!("Connect"))
            .cancel(),
        _ => return None,
    })
}

fn sheet(page: &mut Page) {
    let actions = Actions::new()
        .danger("sheet-delete", tr!("Delete"))
        .cancel("sheet-cancel", tr!("Cancel"))
        .confirm("sheet-ok", tr!("Add"))
        .with(flag("default"));
    Sheet::new(APP, tr!("New Event"), 420).draw(page, draw::sheet, actions);
}

/// Until its window is closed. The first argument can be the page to begin with.
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let route = args.iter().find(|arg| arg.starts_with('/'));
    let place = route.and_then(|route| Place::at(route));
    let mut app = App::new(SharedOut::new(io.output), place.unwrap_or(Place::Controls));
    byo_kit::input::read_while(io.input, |commands| {
        if byo_kit::formats::is_new(&commands) {
            app.translate();
        }
        commands.into_iter().all(|command| app.update(command))
    });
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_have_routes() {
        for place in Place::ALL {
            assert_eq!(Place::at(&place.route()), Some(place));
        }
        assert_eq!(Place::at("/"), None);
    }
}
