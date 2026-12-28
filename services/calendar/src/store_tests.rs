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

fn at(text: &str) -> DateTime {
    text.parse().unwrap()
}

impl Test {
    fn new(name: &str, files: &[(&str, &str)]) -> Self {
        let root = std::env::temp_dir().join(format!("byo-calendar-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (name, events) in files {
            let path = root.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            let text = match is_ics(&path) {
                true => format!("BEGIN:VCALENDAR\n{events}\nEND:VCALENDAR\n"),
                false => (*events).to_owned(),
            };
            std::fs::write(path, text).unwrap();
        }
        let store = Store::new(root.clone());
        Self { store, root }
    }

    /// What there is in a range, as `title start–end`
    fn list(&self, from: &str, to: &str) -> Vec<String> {
        let zoned = |t: &str| at(t).to_zoned(TimeZone::system()).unwrap();
        let all = self.store.moments(&zoned(from), &zoned(to));
        let text = all.iter().map(|m| {
            let end = m.end.strftime(if m.is_all_day { "%d" } else { "%H:%M" });
            let start = m
                .start
                .strftime(if m.is_all_day { "%m-%d" } else { "%m-%d %H:%M" });
            format!("{} {start}-{end}", m.title)
        });
        text.collect()
    }

    fn whole(&self) -> Vec<String> {
        self.list("2026-01-01T00:00", "2027-01-01T00:00")
    }

    fn keys(&self) -> Vec<String> {
        let zoned = |t: &str| at(t).to_zoned(TimeZone::system()).unwrap();
        let all = self
            .store
            .moments(&zoned("2026-01-01T00:00"), &zoned("2027-01-01T00:00"));
        all.into_iter().map(|m| m.at).collect()
    }
}

fn timed(from: &str, to: &str) -> Change {
    Change {
        time: Some((at(from), at(to), false)),
        ..Change::default()
    }
}

const DAILY: &str = "BEGIN:VEVENT\nUID:a\nSUMMARY:Run\nDTSTART:20260601T080000\nDURATION:PT30M\n\
                     RRULE:FREQ=DAILY;COUNT=5\nEXDATE:20260602T080000\nEND:VEVENT\nBEGIN:VEVENT\n\
                     UID:a\nRECURRENCE-ID:20260603T080000\nSUMMARY:Walk\nDTSTART:20260603T180000\n\
                     DTEND:20260603T190000\nX-KEPT:1\nEND:VEVENT";

#[test]
fn what_is_in_files() {
    let t = Test::new(
        "read",
        &[
            ("work/a.ics", DAILY),
            ("work/displayname", "Office\n"),
            ("work/color", "#FF0000FF"),
            (
                "account/one/b.ics",
                "BEGIN:VEVENT\nUID:b\nSUMMARY:Trip\nDTSTART;VALUE=DATE:20260530\nDTEND;VALUE=DATE:20260603\nEND:VEVENT",
            ),
            (
                "all.ics",
                "X-WR-CALNAME:Games\nBEGIN:VEVENT\nUID:c\nSUMMARY:Final\nDTSTART;TZID=W. Europe Standard Time:20260601T200000\nEND:VEVENT",
            ),
            ("notes.txt", ""),
        ],
    );
    let labels: Vec<_> = t
        .store
        .calendars
        .iter()
        .map(|c| (&*c.label, &*c.id))
        .collect();
    assert_eq!(
        labels,
        [
            ("One", "in-one"),
            ("Games", "in-all"),
            ("Office", "in-work")
        ]
    );
    assert_eq!(t.store.calendars[2].color, "#FF0000");
    let final_ = at("2026-06-01T18:00").to_zoned(TimeZone::UTC).unwrap();
    let final_ = final_
        .with_time_zone(TimeZone::system())
        .strftime("%m-%d %H:%M-%H:%M")
        .to_string();
    let mut expected = vec![
        "Trip 05-30-03".to_owned(),
        "Run 06-01 08:00-08:30".into(),
        format!("Final {final_}"),
        "Walk 06-03 18:00-19:00".into(),
        "Run 06-04 08:00-08:30".into(),
        "Run 06-05 08:00-08:30".into(),
    ];
    assert_eq!(t.whole(), expected);
    // What has begun before is still there.
    expected.truncate(1);
    assert_eq!(t.list("2026-06-02T10:00", "2026-06-02T11:00"), expected);
    assert!(t.list("2026-06-03T00:00", "2026-06-03T10:00").is_empty());
}

#[test]
fn new_ones() {
    let mut t = Test::new("new", &[]);
    assert_eq!(t.store.calendars[0].label, "Personal");
    let change = Change {
        title: Some("Lunch".into()),
        notes: Some("Two\nlines".into()),
        remind: Some(vec![10, 1440]),
        ..timed("2026-12-24T12:00", "2026-12-24T13:00")
    };
    let id = t.store.add(&change).unwrap();
    // Someone else can read it.
    let mut other = Store::new(t.root.clone());
    let (moment, details) = other.details(&id, None, "").unwrap();
    assert_eq!(
        (moment.title.as_str(), details.notes.as_str()),
        ("Lunch", "Two\nlines")
    );
    assert_eq!(details.remind, [10, 1440]);
    assert_eq!(moment.start.datetime(), at("2026-12-24T12:00"));

    let day = Change {
        time: Some((at("2026-12-25T00:00"), at("2026-12-27T00:00"), true)),
        ..Change::default()
    };
    other.change(&id, None, "", Scope::One, &day).unwrap();
    t.store.update();
    assert_eq!(t.whole(), ["Lunch 12-25-27"]);

    let work = t.store.create("Büro 2").unwrap();
    assert_eq!(t.store.calendars.len(), 2);
    t.store.set(&work, "color", "#00ff00").unwrap();
    let there = Change {
        calendar: Some(work.clone()),
        ..Change::default()
    };
    t.store.change(&id, None, "", Scope::All, &there).unwrap();
    let (moment, _) = t.store.details(&id, None, "").unwrap();
    assert_eq!(moment.calendar, work);
    t.store.set(&work, "hidden", "true").unwrap();
    assert!(t.whole().is_empty());
    t.store.set(&work, "hidden", "false").unwrap();
    t.store.remove(&id, None, "", Scope::All).unwrap();
    assert!(t.whole().is_empty() && t.store.remove(&id, None, "", Scope::All).is_err());
}

#[test]
fn one_of_many() {
    let mut t = Test::new("one", &[("a/a.ics", DAILY)]);
    let keys = t.keys();
    assert_eq!(keys[2], "20260604T080000");
    t.store
        .change(
            "a",
            None,
            &keys[2],
            Scope::One,
            &timed("2026-06-04T10:00", "2026-06-04T11:00"),
        )
        .unwrap();
    t.store.remove("a", None, &keys[3], Scope::One).unwrap();
    assert_eq!(
        t.whole(),
        [
            "Run 06-01 08:00-08:30",
            "Walk 06-03 18:00-19:00",
            "Run 06-04 10:00-11:00"
        ]
    );
    // One that is different already
    t.store
        .change(
            "a",
            None,
            &keys[1],
            Scope::One,
            &timed("2026-06-03T07:00", "2026-06-03T07:30"),
        )
        .unwrap();
    assert_eq!(t.whole()[1], "Walk 06-03 07:00-07:30");
    let text = std::fs::read_to_string(t.root.join("a/a.ics")).unwrap();
    assert!(text.contains("X-KEPT:1"), "{text}");
    t.store.remove("a", None, &keys[1], Scope::One).unwrap();
    assert_eq!(t.whole().len(), 2);
}

/// The end of a series goes with it.
#[test]
fn ends_move_too() {
    let daily = DAILY.replace(";COUNT=4", "");
    let mut t = Test::new("until", &[("a/a.ics", &daily)]);
    t.store
        .remove("a", None, "20260604T080000", Scope::Following)
        .unwrap();
    let count = t.whole().len();
    let earlier = timed("2026-06-01T07:00", "2026-06-01T07:30");
    t.store
        .change("a", None, &t.keys()[0], Scope::All, &earlier)
        .unwrap();
    assert_eq!(t.whole().len(), count, "{:?}", t.whole());
    let much_later = timed("2026-06-01T21:00", "2026-06-01T21:30");
    t.store
        .change("a", None, &t.keys()[0], Scope::All, &much_later)
        .unwrap();
    assert_eq!(t.whole().len(), count, "{:?}", t.whole());
}

#[test]
fn the_same_one_in_two_calendars() {
    let one = "BEGIN:VEVENT\nUID:x\nSUMMARY:Lunch\nDTSTART:20260601T120000\nEND:VEVENT";
    let mut t = Test::new("two", &[("a/x.ics", one), ("b/x.ics", one)]);
    let change = Change {
        title: Some("Dinner".into()),
        ..Change::default()
    };
    let id = t.store.calendars[1].id.clone();
    let read = |t: &Test, name: &str| std::fs::read_to_string(t.root.join(name));
    t.store
        .change("x", Some(&id), "", Scope::All, &change)
        .unwrap();
    assert!(read(&t, "a/x.ics").unwrap().contains("Lunch"));
    assert!(read(&t, "b/x.ics").unwrap().contains("Dinner"));
    t.store.remove("x", Some(&id), "", Scope::All).unwrap();
    assert!(read(&t, "a/x.ics").is_ok() && read(&t, "b/x.ics").is_err());
}

/// If it can't be written there, it stays where it is.
#[test]
fn moving_to_where_nothing_can_be_written() {
    let one = "BEGIN:VEVENT\nUID:x\nSUMMARY:Lunch\nDTSTART:20260601T120000\nEND:VEVENT";
    let mut t = Test::new("stays", &[("a/x.ics", one), ("b/other.ics", "")]);
    // Something is in the way.
    std::fs::create_dir(t.root.join("b/x.ics")).unwrap();
    let change = Change {
        calendar: Some(t.store.calendars[1].id.clone()),
        ..Change::default()
    };
    assert!(t.store.change("x", None, "", Scope::All, &change).is_err());
    assert_eq!(t.whole().len(), 1);
}

#[test]
fn letters_that_are_cut() {
    let line = b"BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:x\r\nSUMMARY:B\xC3\r\n \xBCro\r\nDTSTART:20260601T120000\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
    let text = ics::decode(line);
    assert!(text.contains("SUMMARY:Büro\r\n"), "{text}");
    assert_eq!(ics::decode(b"SUMMARY:B\xFCro\n"), "SUMMARY:Büro\n");
}

#[test]
fn all_of_them() {
    let mut t = Test::new("all", &[("a/a.ics", DAILY)]);
    let keys = t.keys();
    let change = Change {
        title: Some("Swim".into()),
        ..timed("2026-06-04T09:00", "2026-06-04T10:00")
    };
    t.store
        .change("a", None, &keys[2], Scope::All, &change)
        .unwrap();
    let expected = [
        "Swim 06-01 09:00-10:00",
        "Swim 06-03 18:00-19:00",
        "Swim 06-04 09:00-10:00",
        "Swim 06-05 09:00-10:00",
    ];
    assert_eq!(t.whole(), expected);
    let never = Change {
        repeat: Some(String::new()),
        ..Change::default()
    };
    t.store
        .change("a", None, &t.keys()[0], Scope::All, &never)
        .unwrap();
    assert_eq!(t.whole(), expected[..1]);
}

#[test]
fn from_one_on() {
    let mut t = Test::new("following", &[("a/a.ics", DAILY)]);
    let keys = t.keys();
    let change = Change {
        title: Some("Swim".into()),
        ..Change::default()
    };
    let id = t
        .store
        .change("a", None, &keys[2], Scope::Following, &change)
        .unwrap();
    assert_ne!(id, "a");
    let expected = [
        "Run 06-01 08:00-08:30",
        "Walk 06-03 18:00-19:00",
        "Swim 06-04 08:00-08:30",
        "Swim 06-05 08:00-08:30",
    ];
    assert_eq!(t.whole(), expected);
    t.store
        .remove(&id, None, "20260605T080000", Scope::Following)
        .unwrap();
    assert_eq!(t.whole(), expected[..3]);
    t.store.before.clear();
    t.store
        .remove("a", None, "20260601T080000", Scope::Following)
        .unwrap();
    assert_eq!(t.whole(), expected[2..3]);
    let before = std::mem::take(&mut t.store.before);
    let after = t.store.restore(before).unwrap();
    assert_eq!(t.whole(), expected[..3]);
    t.store.restore(after).unwrap();
    assert_eq!(t.whole(), expected[2..3]);
}

#[test]
fn days_of_the_week_move() {
    let event = "BEGIN:VEVENT\nUID:w\nSUMMARY:Choir\nDTSTART;TZID=Europe/Berlin:20261001T190000\n\
                 RRULE:FREQ=WEEKLY;BYDAY=TH\nEND:VEVENT";
    let mut t = Test::new("weekly", &[("a/w.ics", event)]);
    let zone = TimeZone::get("Europe/Berlin").unwrap();
    let hours = |t: &Test| {
        let (from, to) = (at("2026-10-20T00:00"), at("2026-11-08T00:00"));
        let zoned = |t: DateTime| t.to_zoned(zone.clone()).unwrap();
        let all = t.store.moments(&zoned(from), &zoned(to));
        let all = all.iter().map(|m| m.start.with_time_zone(zone.clone()));
        all.map(|s| s.strftime("%a %d %H").to_string())
            .collect::<Vec<_>>()
    };
    // The clocks change on the 25th.
    assert_eq!(hours(&t), ["Thu 22 19", "Thu 29 19", "Thu 05 19"]);
    let local = |text: &str| {
        let time = at(text).to_zoned(zone.clone()).unwrap();
        time.with_time_zone(TimeZone::system()).datetime()
    };
    let change = Change {
        time: Some((local("2026-10-23T20:00"), local("2026-10-23T21:00"), false)),
        ..Change::default()
    };
    t.store
        .change("w", None, "20261022T190000", Scope::All, &change)
        .unwrap();
    assert_eq!(hours(&t), ["Fri 23 20", "Fri 30 20", "Fri 06 20"]);
    let text = std::fs::read_to_string(t.root.join("a/w.ics")).unwrap();
    assert!(text.contains("BEGIN:VTIMEZONE"), "{text}");
    let summer = "BEGIN:DAYLIGHT\r\nDTSTART:20260329T020000\r\nTZOFFSETFROM:+0100\r\nTZOFFSETTO:+0200\r\n\
                  TZNAME:CEST\r\nRRULE:FREQ=YEARLY;BYMONTH=3;BYDAY=-1SU\r\n";
    assert!(text.contains(summer), "{text}");
}

#[test]
fn files_of_others() {
    let mut t = Test::new("import", &[("x.txt", "")]);
    let file = t.root.join("x.txt");
    std::fs::write(&file, format!("BEGIN:VCALENDAR\n{DAILY}\nBEGIN:VEVENT\nSUMMARY:No ID\nDTSTART:20260101T100000\nEND:VEVENT\nEND:VCALENDAR")).unwrap();
    assert_eq!(t.store.import(&file, None).unwrap(), 2);
    assert_eq!(t.store.import(&file, None).unwrap(), 2);
    // Those with an ID are only there once.
    assert_eq!(
        t.whole().iter().filter(|m| m.starts_with("Walk")).count(),
        1
    );
}
