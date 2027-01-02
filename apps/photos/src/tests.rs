use super::*;
use scan::tests::{Folder, photo};

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    inputs: Receiver<Input>,
    folder: Folder,
}

impl Test {
    /// Four pictures of two months, and a video
    fn new(name: &str) -> Self {
        let folder = Folder::new(name);
        let (out, take) = byo_kit::out::test_out();
        let (sender, inputs) = mpsc::channel();
        let library = Library::open(folder.0.join("data"));
        let mut app = App::new(out, "photos".into(), sender, library, None);
        app.open();
        let mut photos = vec![
            photo("/p/a.jpg", "2024-05-01T10:00:00"),
            photo("/p/b.jpg", "2024-06-01T10:00:00"),
            photo("/p/c.gif", "2024-06-01T11:00:00"),
            photo("/p/d.mp4", "2024-06-02T10:00:00"),
        ];
        photos[1].spot = Some((38.7, -9.1));
        photos[3].is_video = true;
        photos[3].length = Some(65);
        app.scans = 1;
        app.first = None;
        app.hear(Input::Scan(1, scan::News::Done(photos, Vec::new())));
        let take = Box::new(take);
        let test = Self {
            app,
            take,
            inputs,
            folder,
        };
        (test.take)();
        test
    }

    fn send(&mut self, commands: &str) -> String {
        let commands = byo::parser::parse(commands).unwrap();
        self.app.hear(Input::Commands(commands));
        (self.take)()
    }

    fn grid(&self) -> String {
        draw::grid_id(self.app.round)
    }

    fn select(&mut self, selected: &str) -> String {
        let grid = self.grid();
        self.send(&format!("!select 0 {grid} selected=\"{selected}\""))
    }

    fn names(&self) -> Vec<String> {
        let all = 0..self.app.count();
        all.filter_map(|i| self.app.photo_at(i))
            .map(Photo::name)
            .collect()
    }
}

#[test]
fn the_newest_first() {
    let mut t = Test::new("newest");
    assert_eq!(t.names(), ["d.mp4", "c.gif", "b.jpg", "a.jpg"]);
    assert_eq!(t.app.detail, "3 photos, 1 video");
    let grid = t.grid();
    let out = t.send(&format!("!range 0 {grid} first=2 last=3"));
    assert!(
        out.contains("path=\"/p/a.jpg\"") && out.contains("May 2024"),
        "{out}"
    );
    // Only what someone sees is made.
    let out = t.send(&format!("!range 1 {grid} first=0 last=1"));
    assert!(out.contains("1:05") && out.contains("June 2024"), "{out}");
    assert!(
        out.contains("-list-item") && !out.contains("a.jpg"),
        "{out}"
    );
}

#[test]
fn months_and_places() {
    let mut t = Test::new("months");
    t.send("!press 0 do-months");
    assert_eq!(t.app.count(), 2);
    let grid = t.grid();
    t.send(&format!("!open 0 {grid} index=0"));
    assert_eq!((t.app.title(), t.app.count()), ("June 2024".into(), 3));
    assert_ne!(t.grid(), grid);
    t.send("!press 1 do-back");
    assert_eq!((t.app.title(), t.app.count()), ("Library".into(), 2));

    t.app.go(Place::Places);
    assert_eq!(t.app.count(), 1);
    t.select("0");
    assert!(t.app.can("name-place") && !t.app.can("map"));
    t.send("+opener files:opener");
    assert!(t.app.can("map"));
    assert!(
        t.send("!activate 0 pop-map")
            .contains("geo:38.700000,-9.100000")
    );
    assert!(
        t.send("!activate 1 pop-name-place")
            .contains("+alert place-name")
    );
    t.send("!press 2 place-name button=rename text=Lisbon");
    let Entries::Groups(all) = &t.app.entries else {
        panic!("there are no places");
    };
    assert_eq!(all[0].name, "Lisbon");
}

#[test]
fn favorites_and_albums() {
    let mut t = Test::new("albums");
    t.select("1-2");
    assert!(t.app.can("favorite") && !t.app.can("edit"));
    t.send("!press 0 do-favorite");
    assert!(t.app.are_favorites());
    assert_eq!(t.app.label("undo", "Undo"), "Undo Favorite");
    let out = t.send("!activate 0 menu-into-new");
    assert!(out.contains("+text-field album-name"), "{out}");
    t.send("!change 0 album-name value=Lisbon");
    assert_eq!(t.app.library.albums[0].name, "Lisbon");
    let album = Place::Album(t.app.library.albums[0].id.clone());
    t.app.go(album.clone());
    assert_eq!(t.names(), ["c.gif", "b.jpg"]);
    // What is undone while it is shown, isn't shown any more.
    t.send("!activate 1 menu-undo");
    t.send("!activate 2 menu-undo");
    assert_eq!(t.app.place, Place::All);
    assert!(t.app.library.albums.is_empty());
    t.send("!activate 3 menu-redo");
    assert!(t.app.sides.contains(&Side::Place(album)));
}

#[test]
fn what_is_selected_stays_selected() {
    let mut t = Test::new("selected");
    t.select("3");
    let mut photos = t.app.library.photos.clone();
    photos.push(photo("/p/new.jpg", "2024-07-01T00:00:00"));
    t.app
        .hear(Input::Scan(1, scan::News::Done(photos, Vec::new())));
    let out = (t.take)();
    assert_eq!(t.app.chosen()[0].name(), "a.jpg");
    assert!(
        out.contains(".select") && out.contains("selected=4"),
        "{out}"
    );
    // An older one says nothing any more.
    t.app
        .hear(Input::Scan(0, scan::News::Done(Vec::new(), Vec::new())));
    assert_eq!(t.app.count(), 5);
}

#[test]
fn one_picture() {
    let mut t = Test::new("one");
    let grid = t.grid();
    let out = t.send(&format!("!open 0 {grid} index=2"));
    assert!(
        out.contains("+file-preview one-preview path=\"/p/b.jpg\""),
        "{out}"
    );
    t.send("!load 0 one-preview type=image/jpeg pages=1 sizes=400x300");
    let out = t.send("!press 0 do-info");
    assert!(
        out.contains("400 × 300") && out.contains("38.700° N, 9.100° W"),
        "{out}"
    );
    let out = t.send("!keydown 0 body key=ArrowRight code=ArrowRight");
    assert!(
        out.contains("path=\"/p/a.jpg\"") && !t.app.can("next"),
        "{out}"
    );
    t.send("!keydown 1 body key=Escape code=Escape");
    assert!(t.app.one.is_none());
    assert_eq!(t.app.chosen()[0].name(), "a.jpg");
}

#[test]
fn turned_and_back() {
    let mut t = Test::new("turned");
    let picture = byo_kit::icons::Picture {
        width: 4,
        height: 2,
        rgba: [9, 9, 9, 255].repeat(8),
    };
    let path = t.folder.write("x.png", &picture.to_png().unwrap());
    let photos = vec![photo(path.to_str().unwrap(), "2024-05-01T10:00:00")];
    t.app
        .hear(Input::Scan(1, scan::News::Done(photos, Vec::new())));
    t.select("0");
    t.send("!press 0 do-right");
    let made = loop {
        match t.inputs.recv().unwrap() {
            Input::Made(made) => break made,
            _ => continue,
        }
    };
    assert_eq!(made.2, Ok(()));
    t.app.hear(Input::Made(made));
    let new = t.app.shown_paths().remove(0);
    assert!(new.ends_with("x.jpg") && new.is_file(), "{}", new.display());
    // Four times is nothing.
    (0..3).for_each(|_| t.app.turn_photos(true));
    assert!(t.app.library.edits.is_empty());
    assert_eq!(t.app.shown_paths(), [path]);
}

#[test]
fn a_slideshow() {
    let mut t = Test::new("show");
    t.select("1");
    let out = t.send("!activate 0 menu-slideshow");
    assert!(
        out.contains(".fullscreen w") && out.contains("+view show"),
        "{out}"
    );
    t.send("!configure 0 w mode=fullscreen width=1000 height=800");
    let show = t.app.show.as_ref().unwrap();
    assert_eq!((show.at(), show.slides().len()), (1, 3));
    t.send("!keydown 0 body key=ArrowRight code=ArrowRight");
    assert_eq!(t.app.show.as_ref().unwrap().at(), 2);
    let out = t.send("!keydown 1 body key=Escape code=Escape");
    assert!(
        out.contains(".unfullscreen w") && t.app.show.is_none(),
        "{out}"
    );
}

#[test]
fn from_a_card() {
    let mut t = Test::new("card");
    let place = t.folder.0.join("card");
    t.app.cards.push(Card {
        path: place.clone(),
        photos: vec![
            photo("/p/a.jpg", "2024-05-01T10:00:00"),
            photo("/card/z.jpg", "2024-08-01T10:00:00"),
        ],
        is_read: true,
        is_chosen: true,
    });
    t.app.go(Place::Card(place));
    let out = (t.take)();
    assert!(out.contains("Import 1 New Item"), "{out}");
    t.select("0");
    // Nothing on it can be changed.
    assert!(t.app.can("import-selected") && t.app.can("export"));
    for name in ["delete", "favorite", "edit", "right"] {
        assert!(!t.app.can(name), "{name}");
    }
    t.app.hear_cards(Vec::new());
    assert!(t.app.is_card());
    t.app.cards.clear();
    t.app.rebuild();
    assert_eq!((t.app.place.clone(), t.app.count()), (Place::All, 4));
}

#[test]
fn the_same_keys_only_once() {
    let mut keys = HashSet::new();
    for (name, _, key) in draw::MENUS.iter().flat_map(|(_, items)| items.iter()) {
        assert!(key.is_empty() || keys.insert(key), "{name}");
    }
}

#[test]
fn folders_in_the_settings() {
    let mut t = Test::new("folders");
    assert_eq!(t.app.library_folders(), [default_folder()]);
    let all = ["/no/one", "/no/two"].map(PathBuf::from);
    t.app.set_folders(&all);
    assert_eq!(t.app.library_folders(), all);
    let out = t.send("!action 0 main name=settings");
    assert!(out.contains("+form-group folders"), "{out}");
    let out = t.send("!press 0 folder-no-0");
    assert!(out.contains(".set") && out.contains("/no/two"), "{out}");
    assert_eq!(t.app.library_folders(), all[1..]);
    // The last one stays.
    t.send("!press 1 folder-no-0");
    assert_eq!(t.app.library_folders(), all[1..]);
}

#[test]
fn a_monitor_next_to_a_phone() {
    let mut t = Test::new("handed-over");
    t.send("+appearance settings:look device=phone");
    assert!(t.app.is_phone);
    t.send("!configure 0 w width=1000 height=800");
    assert!(!t.app.is_phone);
    t.send("!configure 1 w width=390 height=800 device=phone");
    assert!(t.app.is_phone);
}

#[test]
fn on_a_phone() {
    let mut t = Test::new("phone");
    t.send("+appearance settings:look device=phone");
    let out = t.send("!resize 0 body width=390 height=800");
    assert!(out.contains("item-width=129 item-height=130"), "{out}");
    let grid = t.grid();
    t.send(&format!("!open 0 {grid} index=1"));
    let out = t.send("!load 0 shot-1-picture type=image/gif pages=1 sizes=40x30");
    assert!(!out.contains("+toolbar bar-all"), "{out}");
    // To the next one
    let at = |x: i32, y: i32| format!("one-stage pointer-id=7 client-x={x} client-y={y}");
    t.send(&format!("!pointerdown 0 {} button=0", at(300, 300)));
    let out = t.send(&format!("!pointermove 0 {}", at(200, 310)));
    assert!(
        out.contains(".capture one-stage pointer-id=7") && out.contains("translate-x=-100"),
        "{out}"
    );
    t.send(&format!("!pointerup 0 {}", at(200, 310)));
    assert_eq!(t.app.one.as_ref().map(|o| o.at), Some(2));
    // A tap shows only the picture.
    t.send(&format!("!pointerdown 1 {} button=0", at(300, 300)));
    let out = t.send(&format!("!pointerup 1 {}", at(300, 300)));
    assert!(out.contains("@view top class=hidden"), "{out}");
    // Pulled down, it is closed.
    t.send(&format!("!pointerdown 2 {} button=0", at(300, 300)));
    t.send(&format!("!pointermove 1 {}", at(310, 450)));
    let out = t.send(&format!("!pointerup 2 {}", at(310, 450)));
    assert!(t.app.one.is_none() && out.contains("-view one"), "{out}");
}

#[test]
fn photos_of_a_phone() {
    let mut t = Test::new("phone-photos");
    t.app
        .hear(Input::Scan(1, scan::News::Done(Vec::new(), Vec::new())));
    let out = t.send("+native-widgets c:w types=\"file-dialog no-folder photo-picker\"");
    assert!(
        !out.contains("do-add-folder") || out.contains("-button do-add-folder"),
        "{out}"
    );
    assert!(!t.app.can("add-folder") && !t.app.can("export"));
    let out = t.send("!press 0 do-import");
    assert!(
        out.contains("+file-dialog ask") && out.contains(" photos") && out.contains("mode=open"),
        "{out}"
    );
    let (one, other) = (t.folder.0.join("new.jpg"), t.folder.0.join("new.txt"));
    std::fs::write(&one, "pixels").unwrap();
    std::fs::write(&other, "words").unwrap();
    let found = scan::of_files(&[one, other, "/not/there.jpg".into()]);
    assert_eq!(found.len(), 1);
    assert!(!found[0].is_video && found[0].size == 6);
}
