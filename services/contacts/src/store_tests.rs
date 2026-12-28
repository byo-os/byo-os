use super::*;
use crate::contact::Entry as Value;

struct Test {
    store: Store,
    root: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn card(text: &str) -> String {
    format!("BEGIN:VCARD\nVERSION:3.0\n{text}\nEND:VCARD\n")
}

impl Test {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("byo-contacts-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, text) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        let store = Store::new(root.clone());
        Self { store, root }
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.store.all().into_iter().map(|c| c.1.name).collect();
        names.sort();
        names
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.join(name)).unwrap()
    }
}

fn texts(all: &[(&'static str, &str)]) -> Change {
    Change {
        texts: all.iter().map(|(n, v)| (*n, (*v).to_owned())).collect(),
        ..Change::default()
    }
}

fn in_groups(all: &[&str]) -> Change {
    Change {
        groups: Some(all.iter().map(|g| (*g).to_owned()).collect()),
        ..Change::default()
    }
}

fn labels(store: &Store) -> Vec<(&str, &str)> {
    let books = store.books.iter();
    books.map(|b| (&*b.label, &*b.id)).collect()
}

#[test]
fn what_is_in_folders() {
    let t = Test::new(
        "read",
        &[
            ("work/a.vcf", &card("UID:a\nFN:Ana")),
            ("work/displayname", "Office\n"),
            ("account/one/b.vcf", &card("FN:Bo")),
            ("all.vcf", &(card("UID:c\nFN:Cy") + &card("UID:d\nFN:Di"))),
            ("notes.txt", ""),
        ],
    );
    let name = t.root.file_name().unwrap().to_string_lossy().into_owned();
    let found = labels(&t.store);
    assert_eq!(found[0].1, format!("in-{name}"));
    assert_eq!(found[1..], [("One", "in-one"), ("Office", "in-work")]);
    assert_eq!(t.names(), ["Ana", "Bo", "Cy", "Di"]);
    // Without an ID, it has that of its file.
    assert_eq!(t.store.get("b").unwrap().1.name, "Bo");
}

#[test]
fn new_ones() {
    let mut t = Test::new("new", &[]);
    assert_eq!(labels(&t.store), [("Personal", "in-personal")]);
    let mut change = texts(&[("given", "Ana"), ("family", "Silva")]);
    change.phones = Some(vec![Value {
        label: "mobile".into(),
        value: "912".into(),
    }]);
    let id = t.store.put(None, &change).unwrap();
    // Someone else can read it.
    let other = Store::new(t.root.clone());
    assert_eq!(other.get(&id).unwrap().1.phones[0].value, "912");
    assert!(t.root.join(format!("personal/{id}.vcf")).exists());

    let work = t.store.create("Büro").unwrap();
    assert_eq!(labels(&t.store).len(), 2);
    let there = Change {
        book: Some(work.clone()),
        ..Change::default()
    };
    t.store.put(Some(&id), &there).unwrap();
    assert_eq!(t.store.get(&id).unwrap().0, work);
    assert_eq!(t.names(), ["Ana Silva"]);

    t.store.before.clear();
    t.store.remove(&id).unwrap();
    assert!(t.names().is_empty() && t.store.remove(&id).is_err());
    let before = std::mem::take(&mut t.store.before);
    let after = t.store.restore(before).unwrap();
    assert_eq!(t.names(), ["Ana Silva"]);
    t.store.restore(after).unwrap();
    assert!(t.names().is_empty());
}

/// Google writes them without any IDs.
#[test]
fn several_in_the_same_file() {
    let all: String = ["A", "B", "C", "D"]
        .map(|n| card(&format!("FN:{n}")))
        .concat();
    let mut t = Test::new("several", &[("a/all.vcf", &all)]);
    t.store.remove("all").unwrap();
    t.store.remove("all-1").unwrap();
    assert_eq!(t.names(), ["C", "D"]);
    let mut t = Test::new("several", &[("a/all.vcf", &all)]);
    let ids = ["all", "all-1", "all-2"].map(str::to_owned);
    t.store.merge(&ids).unwrap();
    assert_eq!(t.names(), ["A", "D"]);
}

#[test]
fn others_in_the_same_file_stay() {
    let both = card("FN:Ana\nX-KEPT:1") + &card("FN:Bo\nX-KEPT:2");
    let mut t = Test::new("same", &[("a/all.vcf", &both)]);
    t.store
        .put(Some("all-1"), &texts(&[("notes", "Hi")]))
        .unwrap();
    let text = t.read("a/all.vcf");
    assert!(
        text.contains("X-KEPT:1") && text.contains("X-KEPT:2"),
        "{text}"
    );
    assert!(
        text.contains("UID:all-1") && text.contains("NOTE:Hi"),
        "{text}"
    );
    t.store.remove("all").unwrap();
    assert_eq!(t.names(), ["Bo"]);
}

const FRIENDS: &str = "BEGIN:VCARD\nVERSION:3.0\nUID:g\nN:Friends\nFN:Friends\n\
                       X-ADDRESSBOOKSERVER-KIND:group\nX-ADDRESSBOOKSERVER-MEMBER:urn:uuid:a\n\
                       END:VCARD\n";

#[test]
fn groups() {
    let mut t = Test::new(
        "groups",
        &[
            ("x/a.vcf", &card("UID:a\nFN:Ana\nCATEGORIES:Work")),
            ("x/b.vcf", &card("UID:b\nFN:Bo")),
            ("x/g.vcf", FRIENDS),
        ],
    );
    assert_eq!(t.names(), ["Ana", "Bo"]);
    assert_eq!(t.store.groups(), ["Friends", "Work"]);
    assert_eq!(t.store.get("a").unwrap().1.groups, ["Work", "Friends"]);
    t.store
        .put(Some("b"), &in_groups(&["Friends", "Club"]))
        .unwrap();
    t.store.put(Some("a"), &in_groups(&["Work"])).unwrap();
    let text = t.read("x/g.vcf");
    assert!(
        text.contains("uuid:b") && !text.contains("uuid:a"),
        "{text}"
    );
    assert!(t.read("x/b.vcf").contains("CATEGORIES:Club\r\n"));
    t.store.rename_group("Work", Some("Office")).unwrap();
    t.store.rename_group("Friends", Some("Pals")).unwrap();
    assert_eq!(t.store.groups(), ["Club", "Office", "Pals"]);
    assert_eq!(t.store.get("b").unwrap().1.groups, ["Club", "Pals"]);
    t.store.rename_group("Pals", None).unwrap();
    t.store.rename_group("Office", None).unwrap();
    assert_eq!(t.store.groups(), ["Club"]);
    assert!(t.store.rename_group("Office", None).is_err());
    assert_eq!(t.names(), ["Ana", "Bo"]);
}

#[test]
fn duplicates() {
    let mut t = Test::new(
        "duplicates",
        &[
            (
                "x/a.vcf",
                &card("UID:a\nFN:Ana Silva\nTEL:+351 912 345 678"),
            ),
            (
                "x/b.vcf",
                &card("UID:b\nFN:SILVA\\, Ána\nCATEGORIES:Work\nX-ODD:1"),
            ),
            ("x/c.vcf", &card("UID:c\nFN:A. Silva\nTEL:912345678")),
            // The same family
            ("x/d.vcf", &card("UID:d\nFN:Rui\nTEL:912345678")),
            ("x/e.vcf", &card("UID:e\nFN:Eve\nEMAIL:e@x.org")),
        ],
    );
    assert_eq!(t.store.duplicates(), [["a", "b", "c"]]);
    let ids = ["a", "b", "c"].map(str::to_owned);
    t.store.before.clear();
    assert_eq!(t.store.merge(&ids).unwrap(), "a");
    assert_eq!(t.names(), ["Ana Silva", "Eve", "Rui"]);
    let ana = t.store.get("a").unwrap().1;
    assert_eq!(
        (ana.phones.len(), &*ana.groups),
        (1, &["Work".to_owned()][..])
    );
    assert!(t.read("x/a.vcf").contains("X-ODD:1"));
    let before = std::mem::take(&mut t.store.before);
    t.store.restore(before).unwrap();
    assert_eq!(t.names().len(), 5);
}

#[test]
fn files_of_others() {
    let mut t = Test::new("import", &[("x/a.vcf", &card("UID:a\nFN:Ana"))]);
    let file = t.root.join("new.txt");
    let old = "BEGIN:VCARD\r\nVERSION:2.1\r\nN:Lund;Bo\r\nTEL;CELL:1\r\nEND:VCARD\r\n";
    std::fs::write(&file, card("UID:a\nFN:Ana Silva") + old).unwrap();
    let ids = t.store.import(&file, None).unwrap();
    assert_eq!(ids.len(), 2);
    assert_eq!(t.names(), ["Ana Silva", "Bo Lund"]);
    let text = t.store.export(&ids);
    assert_eq!(text.matches("VERSION:3.0").count(), 2, "{text}");
    assert!(text.contains("TEL;TYPE=CELL:1"), "{text}");
}
