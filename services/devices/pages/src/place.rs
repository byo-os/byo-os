//! Which pages there are, in which app each of them is, and their addresses.

use super::*;

/// The app that shows our pages. Each page belongs to one of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Home {
    Devices,
    Settings,
}

impl Home {
    pub(crate) fn app_id(self) -> &'static str {
        match self {
            Self::Devices => "org.byo.Devices",
            Self::Settings => "org.byo.Preferences",
        }
    }

    pub(crate) fn start(self) -> Place {
        match self {
            Self::Devices => Place::This,
            Self::Settings => Place::Account,
        }
    }
}

/// What a page is about. IDs are those of `byo-devices`.
#[derive(Debug, Clone, PartialEq)]
pub enum Place {
    This,
    Account,
    Recovery,
    Folders,
    Family,
    People,
    Management,
    /// What adults have decided for this account
    Rules,
    Device(String),
    Group(String),
    Person(String),
    Invite(String),
    Question(String),
    /// All that someone may do, as `devices.toml` writes it, such as `person:ana`
    Allowed(String),
}

const KINDS: [(&str, fn(String) -> Place); 6] = [
    ("device:", Place::Device),
    ("group:", Place::Group),
    ("person:", Place::Person),
    ("invite:", Place::Invite),
    ("question:", Place::Question),
    ("allowed:", Place::Allowed),
];

static PAGES: [(&str, Place); 8] = [
    ("this", Place::This),
    ("account", Place::Account),
    ("recovery", Place::Recovery),
    ("shared-folders", Place::Folders),
    ("family", Place::Family),
    ("people", Place::People),
    ("management", Place::Management),
    ("rules", Place::Rules),
];

impl Place {
    /// How it is written in addresses, such as `person:ana`
    pub fn name(&self) -> String {
        let (kind, id) = match self {
            Self::Device(id) => ("device:", id),
            Self::Group(id) => ("group:", id),
            Self::Person(id) => ("person:", id),
            Self::Invite(id) => ("invite:", id),
            Self::Question(id) => ("question:", id),
            Self::Allowed(to) => ("allowed:", to),
            page => {
                let page = PAGES.iter().find(|p| p.1 == *page);
                return page.map_or("", |p| p.0).to_owned();
            }
        };
        format!("{kind}{id}")
    }

    pub fn read(name: &str) -> Option<Self> {
        if name.len() > LONGEST {
            return None;
        }
        if let Some((_, page)) = PAGES.iter().find(|p| p.0 == name) {
            return Some(page.clone());
        }
        KINDS.iter().find_map(|(kind, place)| {
            let id = name.strip_prefix(kind).filter(|id| !id.is_empty())?;
            Some(place(id.to_owned()))
        })
    }

    /// Which app has it. One uses devices in Devices, and changes what they may do in Settings, see `Pages::has_place`.
    pub fn home(&self) -> Home {
        match self {
            Self::This | Self::Device(_) => Home::Devices,
            _ => Home::Settings,
        }
    }

    fn address(&self) -> String {
        match self {
            Self::This => "byo-devices:this".to_owned(),
            Self::Device(id) => format!("byo-devices:{id}"),
            Self::Group(_)
            | Self::Person(_)
            | Self::Invite(_)
            | Self::Question(_)
            | Self::Allowed(_) => {
                let id = byo_kit::uri::encode_part(&self.name());
                format!("byo-settings:people?id={id}")
            }
            page => format!("byo-settings:{}", page.name()),
        }
    }
}

impl Pages {
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// The page went to another place by itself, such as to someone new. The app follows.
    pub fn take_move(&mut self) -> Option<Place> {
        self.moved.take()
    }

    /// The app shows this now.
    pub fn show(&mut self, place: Place) {
        self.moved = None;
        self.observe();
        self.is_open = true;
        self.go(place);
        self.draw();
    }

    /// Someone wants to see this. If the other app has it, that opens.
    pub fn turn_to(&mut self, place: Place) {
        if self.has_place(&place) {
            return self.move_to(place);
        }
        self.open_elsewhere(&place.address());
    }

    fn move_to(&mut self, place: Place) {
        self.go(place.clone());
        self.moved = Some(place);
        self.draw();
    }

    fn has_place(&self, place: &Place) -> bool {
        match place {
            // An invite is where someone is: both apps can go on with it.
            Place::Invite(_) | Place::This => true,
            Place::Device(id) if self.home == Home::Settings => {
                self.model.device(id).is_some_and(|d| d.is_own)
            }
            _ => place.home() == self.home,
        }
    }

    /// What Settings has about the device that is shown here
    pub(crate) fn open_settings(&mut self) {
        let id = byo_kit::uri::encode_part(&self.place.name());
        self.open_elsewhere(&format!("byo-settings:people?id={id}"));
    }

    pub(crate) fn open_elsewhere(&mut self, address: &str) {
        let opener = self.opener.clone();
        let opener = opener.as_deref().unwrap_or("apps:opener");
        self.ask(opener, "open", &[val("url", address)], Asked::Elsewhere);
    }

    /// Settings has the pages about the account and people.
    pub(crate) fn is_elsewhere(&self) -> bool {
        self.home == Home::Devices && self.model.is_ready()
    }

    /// Another app was asked to go on, and hasn't answered yet, or someone reads why that has failed.
    pub fn is_leaving(&self) -> bool {
        let mut all = self.asked.values();
        self.question == Some(Question::Note)
            || all.any(|(asked, _)| matches!(asked, Asked::Elsewhere))
    }

    /// Who is asking to be connected, and isn't in a sheet already. They never open one by themselves, so nobody agrees to
    /// something that has just come up below the pointer.
    pub fn waiting(&self, is_for_person: bool) -> Vec<&model::Invite> {
        let shown = match &self.sheet {
            Some(Sheet::Pair(pair)) => pair.invite.as_deref(),
            _ => None,
        };
        let all = self.model.invites.iter().filter(|i| {
            matches!(&*i.state, "compare" | "asks")
                && !i.is_for_guest
                && i.is_for_person == is_for_person
                && shown != Some(&*i.id)
        });
        all.collect()
    }

    /// What an ID belongs to. Other programs don't always say.
    fn find(&self, id: &str) -> Option<Place> {
        let places = [
            Place::Device(id.to_owned()),
            Place::Person(id.to_owned()),
            Place::Invite(id.to_owned()),
            Place::Group(id.to_owned()),
            Place::Question(id.to_owned()),
        ];
        places.into_iter().find(|p| self.is_there(p))
    }

    /// Try this address again when there is something new, but not forever.
    fn wait_for(&mut self, url: &str) {
        let since = match self.awaited.take() {
            Some((old, since)) if old == url => since,
            _ => self.now,
        };
        if since.saturating_add(SOON) > self.now && url.len() <= LONGEST {
            self.awaited = Some((url.to_owned(), since));
        }
    }

    /// An address such as `byo-devices:ana`, for a person or a device, or `byo-settings:people?id=ana`.
    /// Nothing here begins to pair anything, wherever the address is from. Returns whether it leads anywhere.
    pub fn open_address(&mut self, url: &str) -> bool {
        self.observe();
        self.catch_up();
        let rest = url
            .strip_prefix("byo-devices:")
            .or_else(|| url.strip_prefix("byo-settings:"))
            .unwrap_or(url);
        if sheets::is_pass(rest) {
            self.open_pass(rest);
            return true;
        }
        // It only opens the page. Someone still has to choose who gets the folder.
        let path = rest
            .strip_prefix("share-folder?path=")
            .or_else(|| rest.strip_prefix("shared-folders?path="));
        if let Some(path) = path {
            if self.home == Home::Devices {
                self.open_elsewhere(&format!("byo-settings:shared-folders?path={path}"));
                return true;
            }
            if !self.model.is_ready() {
                self.wait_for(url);
                return false;
            }
            self.awaited = None;
            self.turn_to(Place::Folders);
            let path = byo_kit::uri::decode(path);
            if let Some(folders) = &mut self.folders {
                folders.share(Path::new(&path));
            }
            return true;
        }
        let name = match rest.strip_prefix("people?id=") {
            Some(id) => byo_kit::uri::decode(id),
            None => rest.to_owned(),
        };
        // An ID can be the word for a page, but then it was never meant.
        let place = match &*name {
            model::OWN => Some(Place::Allowed("group:own".to_owned())),
            name => Place::read(name),
        };
        let place = place.filter(|p| self.is_there(p));
        let Some(place) = place.or_else(|| self.find(&name)) else {
            self.wait_for(url);
            return false;
        };
        self.awaited = None;
        // Someone wants to see the settings of the device, also if it is somebody else's.
        let is_ours = self.home == Home::Settings && url.starts_with("byo-settings:");
        match place {
            Place::Device(_) if is_ours => self.move_to(place),
            _ => self.turn_to(place),
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_places() {
        let ids = KINDS.iter().map(|(_, place)| place("a-1".to_owned()));
        for place in ids.chain(PAGES.iter().map(|p| p.1.clone())) {
            assert_eq!(Place::read(&place.name()), Some(place));
        }
        assert_eq!(
            Place::read("allowed:person:ana"),
            Some(Place::Allowed("person:ana".into()))
        );
        for wrong in ["", "person:", "nothing", "person"] {
            assert_eq!(Place::read(wrong), None);
        }
    }

    #[test]
    fn each_page_has_one_app() {
        assert_eq!(Place::Device("a".into()).home(), Home::Devices);
        assert_eq!(Place::Allowed("device:a".into()).home(), Home::Settings);
        assert_eq!(Place::Allowed("person:a".into()).home(), Home::Settings);
        let person = Place::Person("ana&b".into());
        assert_eq!(person.address(), "byo-settings:people?id=person%3Aana%26b");
        assert_eq!(Place::Family.address(), "byo-settings:family");
    }
}
