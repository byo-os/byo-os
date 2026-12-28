use super::*;

struct Test {
    store: Store,
    root: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn local(text: &str) -> DateTime {
    text.parse().unwrap()
}

fn now(text: &str) -> Zoned {
    local(text).to_zoned(TimeZone::system()).unwrap()
}

impl Test {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("byo-todos-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, todos) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = match is_ics(&path) {
                true => format!("BEGIN:VCALENDAR\n{todos}\nEND:VCALENDAR\n"),
                false => (*todos).to_owned(),
            };
            std::fs::write(path, text).unwrap();
        }
        let store = Store::new(root.clone());
        Self { store, root }
    }

    fn todo(&self, id: &str) -> Todo {
        self.store.todo(id).unwrap()
    }

    fn due(&self, id: &str) -> String {
        let todo = self.todo(id);
        let format = if todo.is_all_day {
            "%m-%d"
        } else {
            "%m-%d %H:%M"
        };
        let due = todo.due.map(|d| d.strftime(format).to_string());
        due.unwrap_or_default()
    }

    fn open(&self) -> Vec<String> {
        let all = self.store.todos().into_iter().filter(|t| !t.is_done);
        all.map(|t| t.title).collect()
    }

    fn add(&mut self, title: &str, change: TodoChange) -> String {
        let change = TodoChange {
            title: Some(title.into()),
            ..change
        };
        self.store.put_todo(None, &change).unwrap()
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.root.join(name)).unwrap()
    }
}

fn due(text: &str) -> TodoChange {
    let is_all_day = !text.contains('T');
    let at = match is_all_day {
        true => format!("{text}T00:00"),
        false => text.to_owned(),
    };
    TodoChange {
        due: Some(Some((local(&at), is_all_day))),
        ..TodoChange::default()
    }
}

/// As Apple's app makes them on a server
const APPLE: &str = "BEGIN:VTODO\nUID:A-1\nCREATED:20261201T100000Z\nDTSTAMP:20261201T100000Z\n\
    SUMMARY:Call\\, maybe\nDTSTART;TZID=Europe/Lisbon:20261224T170000\n\
    DUE;TZID=Europe/Lisbon:20261224T170000\nPRIORITY:1\nX-APPLE-SORT-ORDER:700\n\
    BEGIN:VALARM\nUID:x\nX-WR-ALARMUID:x\nACTION:DISPLAY\nDESCRIPTION:Reminder\n\
    TRIGGER;VALUE=DATE-TIME:20261224T170000Z\nEND:VALARM\nEND:VTODO";

/// As the app of Nextcloud does
const NEXTCLOUD: &str = "BEGIN:VTODO\nUID:n1\nCREATED:20261202T100000\nSUMMARY:Party\n\
    CATEGORIES:Fun,At home\\, big\nPERCENT-COMPLETE:50\nSTATUS:IN-PROCESS\nDUE;VALUE=DATE:20261231\n\
    X-KEPT:1\nEND:VTODO\n";

const PART: &str = "BEGIN:VTODO\nUID:n2\nCREATED:20261203T100000\nSUMMARY:Cake\nRELATED-TO:n1\n\
    COMPLETED:20261204T100000Z\nEND:VTODO\n";

#[test]
fn from_others() {
    let t = Test::new(
        "read",
        &[
            ("a/a.ics", APPLE),
            ("n/n1.ics", NEXTCLOUD),
            ("n/n2.ics", PART),
        ],
    );
    let call = t.todo("A-1");
    assert_eq!(
        (&*call.title, call.priority, call.order),
        ("Call, maybe", 1, 700)
    );
    assert_eq!(call.remind(), [0]);
    let party = t.todo("n1");
    assert_eq!(party.tags, ["Fun", "At home, big"]);
    assert!(party.is_all_day && !party.is_done);
    let cake = t.todo("n2");
    assert!(cake.is_done && cake.parent == "n1" && cake.due.is_none());
    // Neither is a calendar, so there is still one for events.
    let kinds = t
        .store
        .calendars
        .iter()
        .map(|c| (c.is_list(), c.is_calendar()));
    let kinds: Vec<_> = kinds.collect();
    assert_eq!(kinds, [(true, false), (true, false), (false, true)]);
    assert_eq!(t.store.calendars[2].label, "Personal");
}

#[test]
fn new_ones_and_changes() {
    let mut t = Test::new("new", &[("n/n1.ics", NEXTCLOUD)]);
    let id = t.add(
        "Milk",
        TodoChange {
            remind: Some(vec![0, 30]),
            tags: Some(vec!["a, b".into(), "c".into()]),
            is_flagged: Some(true),
            ..due("2026-12-24T17:00")
        },
    );
    let mut other = Store::new(t.root.clone());
    let milk = other.todo(&id).unwrap();
    assert_eq!(milk.remind(), [0, 30]);
    assert!(milk.is_flagged && milk.tags == ["a, b", "c"]);
    assert_eq!(milk.due, Some(now("2026-12-24T17:00")));
    let text = t.read(&format!("n/{id}.ics"));
    assert!(text.contains("TRIGGER;RELATED=END:-PT30M"), "{text}");

    other.put_todo(Some(&id), &due("2026-12-26")).unwrap();
    t.store = Store::new(t.root.clone());
    assert_eq!(t.due(&id), "12-26");
    let none = TodoChange {
        due: Some(None),
        ..TodoChange::default()
    };
    t.store.put_todo(Some(&id), &none).unwrap();
    assert!(t.due(&id).is_empty() && t.todo(&id).alarms.is_empty());
    let repeat = TodoChange {
        repeat: Some("FREQ=DAILY".into()),
        ..TodoChange::default()
    };
    assert!(t.store.put_todo(Some(&id), &repeat).is_err());

    // On a day, at 9
    let morning = TodoChange {
        remind: Some(vec![-540]),
        ..TodoChange::default()
    };
    t.store.put_todo(Some("n1"), &morning).unwrap();
    assert_eq!(t.todo("n1").alarms, [now("2026-12-31T09:00")]);
    let text = t.read("n/n1.ics");
    assert!(text.contains("TRIGGER;RELATED=END:PT540M"), "{text}");
    assert!(
        text.contains("X-KEPT:1") && text.contains("PERCENT-COMPLETE:50"),
        "{text}"
    );
}

#[test]
fn times_of_their_own_move() {
    let mut t = Test::new("absolute", &[("a/a.ics", APPLE)]);
    let zone = TimeZone::get("Europe/Lisbon").unwrap();
    let at = |t: &str| local(t).to_zoned(zone.clone()).unwrap();
    let here = at("2026-12-25T18:00").with_time_zone(TimeZone::system());
    let change = TodoChange {
        due: Some(Some((here.datetime(), false))),
        ..TodoChange::default()
    };
    t.store.put_todo(Some("A-1"), &change).unwrap();
    assert_eq!(t.todo("A-1").alarms, [at("2026-12-25T18:00")]);
    let text = t.read("a/a.ics");
    for line in [
        "DTSTART;TZID=Europe/Lisbon:20261225T180000",
        "DUE;TZID=Europe/Lisbon:20261225T180000",
        "TRIGGER;VALUE=DATE-TIME:20261225T180000Z",
        "X-WR-ALARMUID:x",
    ] {
        assert!(text.contains(line), "{line}: {text}");
    }
}

#[test]
fn done_with_all_parts() {
    let mut t = Test::new("done", &[("n/n1.ics", NEXTCLOUD), ("n/n2.ics", PART)]);
    let part = TodoChange {
        parent: Some("n2".into()),
        ..TodoChange::default()
    };
    let deep = t.add("Eggs", part.clone());
    let time = now("2026-12-20T10:00");
    t.store.complete("n1", true, &time).unwrap();
    assert!(t.open().is_empty());
    assert_eq!(t.todo(&deep).completed, Some(time.clone()));
    // Only this one, as nobody knows about the others
    t.store.complete("n1", false, &time).unwrap();
    assert_eq!(t.open(), ["Party"]);
    assert!(!t.read("n/n1.ics").contains("COMPLETED:"));
    assert!(t.store.put_todo(Some("n1"), &part).is_err());

    // To another list, together
    let list = t.store.create_list("Shop").unwrap();
    let there = TodoChange {
        list: Some(list.clone()),
        ..TodoChange::default()
    };
    t.store.put_todo(Some("n1"), &there).unwrap();
    assert!(t.store.todos().iter().all(|t| t.list == list));
    // Something that leaves what it was a part of
    t.store
        .put_todo(
            Some("n2"),
            &TodoChange {
                list: Some("in-n".into()),
                ..TodoChange::default()
            },
        )
        .unwrap();
    assert_eq!(t.todo("n2").parent, "");
    // It had nothing in it for a moment.
    let is_list = |c: &Calendar| c.id == "in-n" && c.is_list();
    assert!(t.store.calendars.iter().any(is_list));
    assert_eq!(t.todo(&deep).list, "in-n");

    t.store.before.clear();
    t.store.remove_todo("n2").unwrap();
    assert_eq!(t.store.todos().len(), 1);
    let before = std::mem::take(&mut t.store.before);
    t.store.restore(before).unwrap();
    assert_eq!(t.store.todos().len(), 3);
}

/// Add one that repeats, complete it at these times, and say when it is due after each.
#[track_caller]
fn repeat(rule: &str, first: &str, done: &[(&str, &str)]) {
    let name = format!("repeat-{}", rule.replace(['=', ';', ','], ""));
    let mut t = Test::new(&name, &[]);
    let change = TodoChange {
        repeat: Some(rule.into()),
        remind: Some(vec![10]),
        ..due(first)
    };
    let id = t.add("x", change);
    for (i, (at, expected)) in done.iter().enumerate() {
        t.store.complete(&id, true, &now(at)).unwrap();
        let shown = match t.todo(&id).is_done {
            true => "over".to_owned(),
            false => t.due(&id),
        };
        assert_eq!(shown, *expected, "{rule} {at}");
        let is_over = *expected == "over";
        // One for each time that it was done, and the one that goes on
        let count = t.store.todos().len();
        assert_eq!(count, i + 2 - usize::from(is_over), "{rule}");
        if !is_over {
            assert_eq!(t.todo(&id).remind(), [10]);
        }
    }
}

#[test]
fn repeating() {
    repeat(
        "FREQ=DAILY",
        "2026-06-01T17:00",
        &[
            ("2026-06-01T09:00", "06-02 17:00"),
            // Three were missed.
            ("2026-06-05T09:00", "06-05 17:00"),
            ("2026-06-05T18:00", "06-06 17:00"),
        ],
    );
    repeat(
        "FREQ=DAILY;COUNT=4",
        "2026-06-01",
        &[
            ("2026-06-01T09:00", "06-02"),
            ("2026-06-04T09:00", "06-04"),
            ("2026-06-04T10:00", "over"),
        ],
    );
    repeat(
        "FREQ=WEEKLY;BYDAY=MO,TH",
        "2026-06-01T08:00",
        &[
            ("2026-06-01T09:00", "06-04 08:00"),
            ("2026-06-04T09:00", "06-08 08:00"),
        ],
    );
    repeat(
        "FREQ=WEEKLY;INTERVAL=2;BYDAY=MO",
        "2026-06-01",
        &[("2026-06-01T09:00", "06-15"), ("2026-06-16T09:00", "06-29")],
    );
    repeat(
        "FREQ=MONTHLY;BYMONTHDAY=-1",
        "2026-01-31",
        &[("2026-01-31T09:00", "02-28"), ("2026-02-28T09:00", "03-31")],
    );
    repeat(
        "FREQ=YEARLY;UNTIL=20270601",
        "2026-06-01",
        &[("2026-06-01T09:00", "06-01"), ("2027-06-01T09:00", "over")],
    );
}

#[test]
fn parts_of_what_repeats_are_to_be_done_again() {
    let mut t = Test::new("again", &[]);
    let change = TodoChange {
        repeat: Some("FREQ=WEEKLY".into()),
        ..due("2026-06-01")
    };
    let id = t.add("Clean", change);
    let part = TodoChange {
        parent: Some(id.clone()),
        ..TodoChange::default()
    };
    let kitchen = t.add("Kitchen", part);
    let time = now("2026-06-01T10:00");
    t.store.complete(&kitchen, true, &time).unwrap();
    t.store.before.clear();
    t.store.complete(&id, true, &time).unwrap();
    assert_eq!(t.due(&id), "06-08");
    assert!(!t.todo(&kitchen).is_done);
    let before = std::mem::take(&mut t.store.before);
    t.store.restore(before).unwrap();
    assert!(t.due(&id) == "06-01" && t.todo(&kitchen).is_done);
    assert_eq!(t.store.todos().len(), 2);
}

#[test]
fn orders() {
    assert_eq!(arranged(&[1, 2, 3]), [1, 2, 3]);
    // The last one goes to the start.
    assert_eq!(arranged(&[9, 1, 5]), [1 - STEP, 1, 5]);
    assert_eq!(arranged(&[10, 90, 20]), [10, 15, 20]);
    assert_eq!(arranged(&[10, 20, 5]), [10, 20, 20 + STEP]);
    // No space
    assert_eq!(
        arranged(&[1, 9, 2, 3]),
        [1, 1 + STEP, 1 + 2 * STEP, 1 + 3 * STEP]
    );
    for orders in [
        &[5, 5, 5, 5][..],
        &[4, 3, 2, 1],
        &[7],
        &[],
        &[0, 8, 1, 8, 2],
    ] {
        let new = arranged(orders);
        assert!(new.is_sorted_by(|a, b| a < b), "{orders:?} {new:?}");
    }

    let mut t = Test::new("order", &[]);
    let ids = ["a", "b", "c"].map(|n| t.add(n, TodoChange::default()));
    let wanted = [
        ids[2].clone(),
        ids[0].clone(),
        "gone".into(),
        ids[1].clone(),
    ];
    t.store.arrange(&wanted).unwrap();
    assert_eq!(t.open(), ["c", "a", "b"]);
}

#[test]
fn lists() {
    let event = "BEGIN:VEVENT\nUID:e\nSUMMARY:E\nDTSTART:20260601T080000\nEND:VEVENT\n";
    let both = format!("{event}{NEXTCLOUD}");
    let mut t = Test::new("lists", &[("both/both.ics", &both)]);
    let calendar = &t.store.calendars[0];
    assert!(calendar.is_list() && calendar.is_calendar());
    assert!(t.store.remove_list("in-both").is_err());
    let shop = t.store.create_list("Shop").unwrap();
    t.store.set(&shop, "icon", "sf:cart").unwrap();
    t.store.set(&shop, "order", "4").unwrap();
    let found = t.store.calendars.iter().find(|c| c.id == shop).unwrap();
    assert_eq!((&*found.symbol, found.place), ("sf:cart", Some(4)));
    assert!(found.is_list() && !found.is_calendar());
    // Events don't go there by themselves.
    let change = Change {
        time: Some((local("2026-06-02T10:00"), local("2026-06-02T11:00"), false)),
        ..Change::default()
    };
    let id = t.store.add(&change).unwrap();
    assert_eq!(
        t.store.details(&id, None, "").unwrap().0.calendar,
        "in-both"
    );

    let there = TodoChange {
        list: Some(shop.clone()),
        ..TodoChange::default()
    };
    t.add("Milk", there);
    t.store.before.clear();
    t.store.remove_list(&shop).unwrap();
    assert!(!t.root.join("shop").exists());
    let before = std::mem::take(&mut t.store.before);
    t.store.restore(before).unwrap();
    let mut open = t.open();
    open.sort();
    assert_eq!(open, ["Milk", "Party"]);
    let found = t.store.calendars.iter().find(|c| c.id == shop).unwrap();
    assert_eq!((&*found.label, &*found.symbol), ("Shop", "sf:cart"));

    // The event in the same file stays.
    t.store.remove_todo("n1").unwrap();
    assert!(t.read("both/both.ics").contains("SUMMARY:E"));
    let file = t.root.join("x.txt");
    std::fs::write(
        &file,
        format!("BEGIN:VCALENDAR\n{APPLE}\n{NEXTCLOUD}{event}END:VCALENDAR"),
    )
    .unwrap();
    assert_eq!(t.store.import_todos(&file, Some(&shop)).unwrap(), 2);
    assert_eq!(t.store.import_todos(&file, Some(&shop)).unwrap(), 2);
    assert_eq!(t.store.todos().len(), 3);
}
