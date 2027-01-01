use std::fs;

use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;

struct Test {
    notes: Notes,
    take: Box<dyn Fn() -> String>,
    root: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Test {
    /// With files that are there at the start
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let id = std::process::id();
        let root = std::env::temp_dir().join(format!("byo-notes-app-{id}-{name}"));
        let _ = fs::remove_dir_all(&root);
        let store = Store::new(root);
        let root = store.root().to_owned();
        for (name, text) in files {
            let path = root.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        let (out, take) = test_out();
        let now = "2026-12-24T10:20:00+00:00[UTC]".parse().unwrap();
        let mut notes = Notes::new(out, "app".into(), store, now);
        // In an order that doesn't depend on how fast the files were written
        notes.sorts_by_title = true;
        notes.show();
        let mut test = Self {
            notes,
            take: Box::new(take),
            root,
        };
        test.send("!range 0 folders first=0 last=20 !range 1 notes first=0 last=20");
        test
    }

    fn send(&mut self, text: &str) -> String {
        assert!(self.notes.commands(parse(text).unwrap()));
        (self.take)()
    }

    /// Type something into the note that is open.
    fn write(&mut self, text: &str) -> String {
        let number = self.notes.open.as_ref().unwrap().number;
        self.send(&format!("!input 0 text-{number} value=\"{text}\""))
    }

    /// Wait until it is saved.
    fn wait(&mut self) {
        self.notes.tick(Instant::now() + PAUSE);
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.root.join(name)).unwrap_or_else(|e| format!("{name}: {e}"))
    }

    fn has(&self, name: &str) -> bool {
        self.root.join(name).exists()
    }

    fn titles(&self) -> Vec<&str> {
        let notes = self.notes.shown.iter().map(|i| &self.notes.store.notes[*i]);
        notes.map(|n| &*n.title).collect()
    }

    fn open(&self) -> String {
        let open = self.notes.open.as_ref();
        open.map_or(String::new(), |o| note::title(&o.content.rich))
    }
}

const FILES: [(&str, &str); 4] = [
    ("Apples.md", "Apples\n\nRed ones\n"),
    ("Bread.md", "Bread\n\nWith crème fraîche\n"),
    (
        "Work/Plan.md",
        "---\npinned: true\n---\n# Plan\n\nMore bread\n",
    ),
    ("Recently deleted/Old.md", "Old\n"),
];

#[test]
fn seeing() {
    let mut t = Test::new("seeing", &FILES);
    assert_eq!(t.titles(), ["Plan", "Apples", "Bread"]);
    assert_eq!(t.open(), "Plan");
    let labels: Vec<_> = t
        .notes
        .rows()
        .into_iter()
        .map(|r| (r.label, r.count))
        .collect();
    let labels: Vec<_> = labels.iter().map(|(l, c)| (l.as_str(), *c)).collect();
    let wanted = [
        ("All Notes", 3),
        ("Notes", 2),
        ("Work", 1),
        ("Recently Deleted", 1),
    ];
    assert_eq!(labels, wanted);

    let out = t.send("!select 0 folders selected=1");
    assert!(out.contains("content=\"2 notes\""), "{out}");
    assert_eq!(
        (t.titles(), t.open()),
        (vec!["Apples", "Bread"], "Apples".into())
    );
    let out = t.send("!select 1 notes selected=1");
    assert!(out.contains("With crème fraîche"), "{out}");
    assert!(out.contains("!ack select 1 handled=true"), "{out}");

    // What is deleted can only be looked at.
    let out = t.send("!select 2 folders selected=3");
    assert!(
        out.contains("Put Back") && out.contains("disabled"),
        "{out}"
    );
    t.write("Something");
    t.wait();
    assert_eq!(t.read("Recently deleted/Old.md"), "Old\n");
    // It is nothing that we know.
    let out = t.send("?measure 4 app:w");
    assert!(out.contains(".measure 4 error=unhandled"), "{out}");
}

#[test]
fn searching() {
    let mut t = Test::new("searching", &FILES);
    t.send("!select 0 folders selected=2");
    let out = t.send("!input 0 find-0 value=BREAD");
    assert_eq!(t.titles(), ["Plan", "Bread"]);
    assert!(out.contains("5-10 font-semibold"), "{out}");
    t.send("!input 1 find-0 value=creme");
    assert_eq!(t.titles(), ["Bread"]);
    let out = t.send("!keydown 0 body key=Escape target=find-0");
    assert_eq!(t.titles(), ["Plan"]);
    assert!(out.contains("+text-field find-1"), "{out}");
}

#[test]
fn writing() {
    let mut t = Test::new("writing", &FILES);
    let out = t.send("!keydown 0 body key=n mod-ctrl seat=c:s target=notes");
    assert!(
        out.contains(".focus text-") && out.contains("handled=true"),
        "{out}"
    );
    let out = t.write("Cake\\nWith apples");
    // What someone types doesn't come back, but is kept for a crash.
    assert!(
        out.contains("+state draft") && !out.contains("+text-field"),
        "{out}"
    );
    assert_eq!(t.read("New Note.md"), "");
    t.wait();
    assert!((t.take)().contains("-state draft"));
    assert!(t.read("New Note.md").contains("With apples"));
    // The file gets its name once someone does something else.
    t.send("!select 0 notes selected=0");
    assert!(t.has("Cake.md") && !t.has("New Note.md"));

    // Nobody has written anything.
    t.send("!press 0 do-new");
    assert!(t.has("New Note.md"));
    t.send("!select 1 notes selected=0");
    assert!(!t.has("New Note.md"));
}

#[test]
fn changed_by_others() {
    let mut t = Test::new("others", &FILES);
    t.send("!select 0 notes selected=1");
    fs::write(t.root.join("Apples.md"), "Apples\n\nGreen ones\n").unwrap();
    t.notes.changed();
    assert!((t.take)().contains("Green ones"));

    let number = t.notes.open.as_ref().unwrap().number;
    t.write("Apples\\nMine");
    fs::write(t.root.join("Apples.md"), "Apples\n\nTheir own ones\n").unwrap();
    t.notes.changed();
    assert_eq!(t.notes.open.as_ref().unwrap().number, number);
    (t.take)();
    t.wait();
    assert!((t.take)().contains("+notification trouble"));
    assert_eq!(t.read("Apples.md"), "Apples\n\nTheir own ones\n");
    assert!(t.read("Apples 2.md").contains("Mine"));

    fs::remove_file(t.root.join("Apples 2.md")).unwrap();
    t.notes.changed();
    assert!(t.notes.open.is_none());
}

#[test]
fn after_a_crash() {
    let mut t = Test::new("crash", &FILES);
    let path = t.root.join("Bread.md");
    let base = store::hash(FILES[1].1);
    let state = format!(
        "+state draft path=\"{}\" base={base} text=\"Bread\\n\\nWarm\\n\"",
        path.display()
    );
    let out = t.send(&state);
    assert!(
        out.contains("-state draft") && !out.contains("notification"),
        "{out}"
    );
    assert_eq!(t.read("Bread.md"), "Bread\n\nWarm\n");
    assert_eq!(t.open(), "Bread");
    t.send("+state draft path=\"/etc/x.md\" base=0 text=x");
    assert_eq!(t.open(), "Bread");

    // It can't be saved at first, as something is in the way.
    let old = t.read("Bread.md");
    let path = t.root.join("Bread.md");
    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    let state = format!(
        "+state draft path=\"{}\" base={} text=\"Bread\\n\\nHot\\n\"",
        path.display(),
        store::hash(&old)
    );
    let out = t.send(&state);
    assert!(out.contains("+notification trouble"), "{out}");
    assert!(!out.contains("-state draft"), "{out}");
}

#[test]
fn pinning_what_others_have_changed() {
    let mut t = Test::new("pin-others", &FILES);
    t.send("!select 0 notes selected=1");
    fs::write(t.root.join("Apples.md"), "Apples\n\nGreen ones\n").unwrap();
    t.notes.pin();
    // Whoever goes on writing does that in the new one.
    assert!((t.take)().contains("Green ones"));
    assert!(t.read("Apples.md").contains("pinned"));
}

#[test]
fn deleting() {
    let mut t = Test::new("deleting", &FILES);
    t.send("!select 0 notes selected=1");
    t.send("!keydown 0 body key=Delete target=notes");
    assert!(t.has("Recently deleted/Apples.md") && !t.has("Apples.md"));
    assert_eq!(t.open(), "Bread");
    // In a text, that is about the text.
    let out = t.send("!keydown 1 body key=z mod-ctrl target=text-3");
    assert!(out.contains("handled=false"), "{out}");
    t.send("!keydown 2 body key=z mod-ctrl target=notes");
    assert_eq!(
        (t.read("Apples.md"), t.open()),
        (FILES[0].1.into(), "Apples".into())
    );

    // For good
    t.send("!select 1 folders selected=3");
    let out = t.send("!press 0 do-delete");
    assert!(out.contains("+alert ask"), "{out}");
    t.send("!press 1 ask button=cancel");
    assert!(t.has("Recently deleted/Old.md"));
    t.send("!press 2 do-empty !press 3 ask button=delete");
    assert!(!t.has("Recently deleted/Old.md"));
    assert!(t.notes.open.is_none() && t.titles().is_empty());
}

#[test]
fn folders() {
    let mut t = Test::new("folders", &FILES);
    let out = t.send("!press 0 do-folder seat=c:s");
    assert!(out.contains(".focus folder-name"), "{out}");
    t.send("!change 0 folder-name value=\"At home\" entered");
    assert_eq!(t.notes.store.folders, ["At home", "Work"]);

    // By menu: the first is the one without a folder
    t.send("!select 0 notes selected=2 !activate 0 menu-to-1");
    assert!(t.has("At home/Bread.md") && !t.has("Bread.md"));
    assert_eq!(t.open(), "Bread");

    // By dragging Apples onto Work
    t.send("!dragstart 0 notes index=1 seat=c:s");
    let drag = t.notes.drags.last().unwrap().0.clone();
    let over =
        format!("drag=app:{drag} types=text/markdown actions=\"copy,move\" target=folder-3-label");
    let out = t.send(&format!("!dragover 0 folders-box {over}"));
    assert!(
        out.contains("handled=true action=move") && out.contains("highlighted"),
        "{out}"
    );
    let out = t.send(&format!("!drop 0 folders-box {over}"));
    assert!(
        t.has("Work/Apples.md") && out.contains(&format!("-drag {drag}")),
        "{out}"
    );

    // With all that is in it
    t.send("!pointerdown 0 folders-box button=2 client-x=5 client-y=5 target=folder-3");
    t.send("!activate 1 pop-folder-delete !close 0 popup");
    assert!(!t.has("Work") && t.has("Recently deleted/Plan.md"));
    t.send("!activate 2 menu-undo");
    assert!(t.has("Work/Plan.md") && t.has("Work/Apples.md"));
}

#[test]
fn pinning_and_copies() {
    let mut t = Test::new("pinning", &FILES);
    t.send("!select 0 notes selected=2 !activate 0 menu-pin");
    assert_eq!(t.titles(), ["Bread", "Plan", "Apples"]);
    assert!(
        t.read("Bread.md")
            .starts_with("---\npinned: true\n---\nBread")
    );
    // It is still the same for us, so there is no second one.
    t.write("Bread\\nand butter");
    t.wait();
    assert!(!t.has("Bread 2.md") && t.read("Bread.md").contains("pinned"));
    t.send("!activate 1 menu-duplicate");
    assert!(t.has("Bread 2.md"));
}

#[test]
fn files() {
    let mut t = Test::new("files", &FILES);
    let other = std::env::temp_dir().join(format!("byo-notes-other-{}", std::process::id()));
    fs::create_dir_all(&other).unwrap();
    let path = |name: &str| other.join(name).to_str().unwrap().to_owned();
    fs::write(path("a.md"), "# From *afar*\n").unwrap();
    fs::write(path("b.txt"), "*stars*").unwrap();
    fs::write(path("c.md"), b"\xff\xfe").unwrap();
    let out = t.send(&format!(
        "!open 0 main paths=\"{}\\n{}\\n{}\"",
        path("c.md"),
        path("a.md"),
        path("b.txt")
    ));
    assert!(out.contains("“c.md” couldn’t be opened"), "{out}");
    assert_eq!(t.read("From afar.md"), "# From *afar*\n");
    assert_eq!(t.open(), "*stars*");

    t.send("!activate 0 menu-export-txt");
    t.send(&format!("!select 0 export paths=\"{}\"", path("d.txt")));
    assert_eq!(
        fs::read_to_string(path("d.txt")).unwrap().trim_end(),
        "*stars*"
    );
    fs::remove_dir_all(&other).unwrap();
}

#[test]
fn styles() {
    let mut t = Test::new("styles", &FILES);
    let number = t.notes.open.as_ref().unwrap().number;
    let out = t.send(&format!(
        "!format 0 text-{number} bold paragraph=bullet seat=c:s"
    ));
    assert!(out.contains("selected"), "{out}");
    let out = t.send("!press 0 do-italic seat=c:s");
    assert!(
        out.contains(&format!(".format text-{number} style=italic")),
        "{out}"
    );
    let out = t.send("!press 1 do-link seat=c:s");
    assert!(
        out.contains("focus-over") && out.contains(".focus link-field"),
        "{out}"
    );
    let out = t.send("!input 0 link-field value=byo.example !press 2 do-link-set seat=c:s");
    let link = out.find("https://byo.example").expect(&out);
    // The text has the focus only as long as the card is there.
    assert!(link < out.find("-view link-card").expect(&out), "{out}");
}

#[test]
fn narrow_windows() {
    let mut t = Test::new("narrow", &FILES);
    let out = t.send("!resize 0 body width=400 height=600");
    assert!(
        out.contains("title=\"All Notes\" sidebar-title=Folders can-go-back=true"),
        "{out}"
    );
    // The field is above the list now, and there is no title there.
    assert!(out.contains("+view find-0-row"), "{out}");
    assert!(out.contains("-toolbar-item search") && out.contains("-text head-name"));
    let out = t.send("!select 0 notes selected=1");
    assert!(out.contains("showing=content"), "{out}");
    let out = t.send("!back 0 nav");
    assert!(out.contains("showing=sidebar"), "{out}");
    t.send("!back 1 split");
    assert_eq!(t.notes.step, Step::Folders);
    t.send("!select 1 folders selected=2");
    assert_eq!((t.notes.step, t.titles()), (Step::List, vec!["Plan"]));
    let out = t.send("!resize 1 body width=1000 height=600");
    assert!(out.contains("+text head-name") && out.contains("+toolbar-item search"));
}

#[test]
fn swiping_a_note_away() {
    let mut t = Test::new("swiping", &FILES);
    t.send("!resize 0 body width=400 height=600");
    t.send("!press 0 notes action=delete index=1");
    assert_eq!(t.titles(), ["Plan", "Bread"]);
    assert_eq!((t.open(), t.notes.step), ("Plan".into(), Step::List));
    assert!(t.has("Recently deleted/Apples.md"));
}

#[test]
fn ending() {
    let mut t = Test::new("ending", &FILES);
    t.write("Plan B");
    // The window is gone, so the app is, too, but not what was written.
    assert!(!t.notes.commands(parse("!close 0 w").unwrap()));
    assert!((t.take)().contains("-app-window w"));
    assert!(
        t.read("Work/Plan B.md").ends_with("Plan B\n"),
        "{}",
        t.read("Work/Plan B.md")
    );
}

#[test]
fn sharing() {
    let mut t = Test::new("sharing", &FILES);
    let out = t.send("!activate 0 menu-share seat=c:s");
    assert!(out.contains("+share share parent=w title=Plan"), "{out}");
    assert!(out.contains("More bread"), "{out}");
    assert!(t.send("!done 0 share").contains("-share share"));
    let out = t.send("!press 0 do-share");
    assert!(out.contains("+share share parent=w title=Plan"), "{out}");
    t.send("!close 0 share");
    t.send("!share 0 main text=\"Look at *this*\" title=Look url=\"https://a.org/x\"");
    assert_eq!(t.open(), "Look at *this*");
    let text = t.notes.open.as_ref().unwrap().content.rich.to_plain();
    assert_eq!(text.trim_end(), "Look at *this*\n\nhttps://a.org/x");
    assert!(t.titles().contains(&"Apples"));
}

#[test]
fn settings() {
    let mut t = Test::new("settings", &FILES);
    let out = t.send("!activate 0 menu-settings seat=c:s");
    assert!(out.contains("+app-window preferences"), "{out}");
    assert!(out.contains("Work=Work"), "{out}");
    t.send("!change 0 preference-in-folder value=Work");
    t.send("!change 1 preference-in-begin-with value=heading-1");
    assert!(!t.send("!close 0 preferences").contains("+app-window"));
    let out = t.send("!press 1 do-new seat=c:s");
    assert!(t.has("Work/New Note.md"));
    assert!(out.contains("paragraphs=\"0 heading-1\""), "{out}");

    // Others can change them, too.
    t.send("!change 2 preference-sort value=title");
    assert!(t.notes.sorts_by_title);
    // One that is gone isn't made again.
    t.send("!change 3 preference-folder value=Gone");
    assert_eq!(t.notes.folder(), "");
}

#[test]
fn routes_lead_back() {
    let mut t = Test::new("routes", &FILES);
    assert_eq!(t.notes.route(), "/");
    let out = t.send("!select 0 folders selected=2");
    assert!(
        out.contains("route=") && out.contains("/notes/Work"),
        "{out}"
    );
    // The first note is only shown next to the list, and nobody has chosen it.
    assert_eq!(
        (t.notes.route(), t.open()),
        ("/notes/Work".into(), "Plan".into())
    );
    t.send("!select 1 notes selected=0");
    assert_eq!(t.notes.route(), "/notes/Work/Plan.md");

    let out = t.send("!navigate 0 nav route=\"/notes/Bread.md\"");
    assert!(out.contains("!ack navigate 0 handled=true"), "{out}");
    assert!(out.contains("state=\"/notes/Bread.md\""), "{out}");
    // It isn't in the folder that was shown.
    assert_eq!((&t.notes.place, t.open()), (&Place::All, "Bread".into()));
    t.send("!open 0 main url=\"byo-notes:/notes/Recently%20deleted/Old.md\"");
    assert_eq!((&t.notes.place, t.open()), (&Place::Deleted, "Old".into()));
    for (route, place) in [
        ("/notes/Work", Place::Folder("Work".into())),
        ("/notes", Place::Folder(String::new())),
        ("/deleted", Place::Deleted),
        ("/folders", Place::All),
        ("/", Place::All),
    ] {
        t.send(&format!("!navigate 1 nav route=\"{route}\""));
        assert_eq!((t.notes.route().as_str(), &t.notes.place), (route, &place));
    }
    for wrong in ["/notes/none.md", "/notes/../x.md", "/what", "notes"] {
        let out = t.send(&format!("!navigate 2 nav route=\"{wrong}\""));
        assert!(out.contains("!ack navigate 2 handled=false"), "{out}");
    }
    let out = t.send("!continue 0 main type=org.byo.Notes.note state=\"/notes/Bread.md\"");
    assert!(out.contains("!ack continue 0 handled=true"), "{out}");
    assert_eq!(t.open(), "Bread");
}

/// On a phone, there is no note next to the list that could say it.
#[test]
fn nothing_in_a_narrow_list() {
    let mut t = Test::new("nothing", &[]);
    let out = t.send("!resize 0 body width=400 height=600");
    assert!(
        out.contains("+text none-title content=\"No Notes\""),
        "{out}"
    );
    let out = t.send("!resize 1 body width=1000 height=600");
    assert!(out.contains("-view none"), "{out}");
}
