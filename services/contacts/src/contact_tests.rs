use super::*;
use crate::vcard::parse;

fn card(text: &str) -> Card {
    let all = parse(format!("BEGIN:VCARD\n{text}\nEND:VCARD\n").as_bytes());
    all.into_iter().next().unwrap()
}

fn read(text: &str) -> Contact {
    Contact::read(&card(text), "x")
}

fn show(all: &[Entry]) -> Vec<(&str, &str)> {
    all.iter().map(|e| (&*e.label, &*e.value)).collect()
}

fn entry(label: &str, value: &str) -> Entry {
    Entry {
        label: label.into(),
        value: value.into(),
    }
}

/// As the Contacts app of a Mac exports it
const APPLE: &str = "VERSION:3.0\n\
    PRODID:-//Apple Inc.//macOS 14.0//EN\n\
    N:Silva;Ana;Maria;Dr.;\n\
    FN:Dr. Ana Maria Silva\n\
    ORG:Example\\, Inc.;Research;\n\
    TITLE:Engineer\n\
    item1.EMAIL;type=INTERNET;type=pref:ana@example.org\n\
    item1.X-ABLabel:_$!<School>!$_\n\
    EMAIL;type=INTERNET;type=HOME:ana@home.example\n\
    TEL;type=IPHONE;type=CELL;type=VOICE;type=pref:+351 912 345 678\n\
    TEL;type=HOME;type=FAX:21 000\n\
    item2.TEL:22 000\n\
    item2.X-ABLabel:Boat\n\
    item3.ADR;type=HOME;type=pref:;;Rua Augusta 1\\n2.º Esq.;Lisboa;;1100-048;Portugal\n\
    item3.X-ABADR:pt\n\
    item4.URL;type=pref:https\\://example.org\n\
    item4.X-ABLabel:_$!<HomePage>!$_\n\
    BDAY;X-APPLE-OMIT-YEAR=1604:1604-02-29\n\
    NOTE:One\\nTwo\n\
    X-ABUID:1234:ABPerson";

/// As contacts.google.com does
const GOOGLE: &str = "VERSION:3.0\n\
    FN:Bo Lund\n\
    N:Lund;Bo;;;\n\
    EMAIL;TYPE=INTERNET;TYPE=WORK:bo@work.example\n\
    item1.EMAIL;TYPE=INTERNET:bo@example.org\n\
    item1.X-ABLabel:\n\
    TEL;TYPE=CELL:+46701234567\n\
    TEL:08 123\n\
    BDAY:19850412\n\
    PHOTO:https://lh3.googleusercontent.com/contacts/abc\n\
    CATEGORIES:Family,myContacts";

const NEXTCLOUD: &str = "VERSION:4.0\n\
    UID:urn:uuid:11\n\
    FN:Chloé Martin\n\
    N:Martin;Chloé;;;\n\
    TEL;VALUE=uri;PREF=1;TYPE=\"voice,home\":tel:+33-1-23-45\n\
    ADR;TYPE=work;LABEL=\"1 Rue A\\nParis\":;;1 Rue A;Paris;;75001;France\n\
    BDAY:--0412\n\
    CATEGORIES:Club\\, chess,Work";

#[test]
fn from_a_mac() {
    let ana = read(APPLE);
    assert_eq!(
        (&*ana.given, &*ana.middle, &*ana.prefix),
        ("Ana", "Maria", "Dr.")
    );
    assert_eq!(
        (&*ana.company, &*ana.department),
        ("Example, Inc.", "Research")
    );
    assert!(!ana.is_company);
    let emails = [("school", "ana@example.org"), ("home", "ana@home.example")];
    assert_eq!(show(&ana.emails), emails);
    let phones = [
        ("iphone", "+351 912 345 678"),
        ("home fax", "21 000"),
        ("Boat", "22 000"),
    ];
    assert_eq!(show(&ana.phones), phones);
    let address = split_address(&ana.addresses[0].value);
    assert_eq!(
        (&*address[2], &*address[5]),
        ("Rua Augusta 1\n2.º Esq.", "1100-048")
    );
    assert_eq!(show(&ana.urls), [("homepage", "https://example.org")]);
    let day = Day {
        year: None,
        month: 2,
        day: 29,
    };
    assert_eq!(ana.birthday, Some(day));
    assert_eq!(ana.notes, "One\nTwo");
    assert_eq!(ana.sort_key(false), "Silva Ana Maria");
    assert_eq!(ana.sort_key(true), "Ana Silva Maria");
}

#[test]
fn from_google_and_nextcloud() {
    let bo = read(GOOGLE);
    assert_eq!(
        show(&bo.emails),
        [("work", "bo@work.example"), ("", "bo@example.org")]
    );
    assert_eq!(
        show(&bo.phones),
        [("mobile", "+46701234567"), ("", "08 123")]
    );
    assert_eq!(bo.birthday.unwrap().show(), "1985-04-12");
    assert_eq!(bo.groups, ["Family"]);
    assert!(!bo.has_photo);

    let chloe = read(NEXTCLOUD);
    assert_eq!(show(&chloe.phones), [("home", "+33-1-23-45")]);
    assert_eq!(chloe.birthday.unwrap().show(), "--04-12");
    assert_eq!(chloe.groups, ["Club, chess", "Work"]);
}

#[test]
fn from_an_old_phone() {
    let text = "VERSION:2.1\nN:;Mum;;;\nFN:Mum\nTEL;CELL:912\nTEL;WORK;PREF:21\nTEL;X-Boat:3\n\
                EMAIL;HOME:mum@example.org";
    let mum = read(text);
    let phones = [("mobile", "912"), ("work", "21"), ("", "3")];
    assert_eq!(show(&mum.phones), phones);
    assert_eq!((&*mum.name, &*mum.phone), ("Mum", "21"));
}

#[test]
fn names_that_are_missing() {
    assert_eq!(read("N:Silva;Ana;;;").name, "Ana Silva");
    assert_eq!(read("N:山田;太郎;;;").name, "山田太郎");
    assert_eq!(read("EMAIL:a@b.org").name, "a@b.org");
    let shop = read("N:;;;;\nORG:Bakery;\nFN:Bakery");
    assert!(shop.is_company && shop.name == "Bakery");
    assert_eq!(read("NOTE:x").name, "");
}

#[test]
fn days() {
    for (text, expected) in [
        ("1985-04-12", "1985-04-12"),
        ("19850412", "1985-04-12"),
        ("1985-04-12T00:00:00Z", "1985-04-12"),
        ("--0412", "--04-12"),
        ("--04-12", "--04-12"),
        ("--0229", "--02-29"),
    ] {
        let day = Day::parse(text).map(Day::show);
        assert_eq!(day.as_deref(), Some(expected), "{text}");
    }
    for text in ["", "1985", "1985-13-01", "circa 1800", "--", "ab", "äöü-1"] {
        assert_eq!(Day::parse(text), None, "{text}");
    }
}

#[test]
fn only_what_is_changed_is_different() {
    let mut ana = card(APPLE);
    let before = ana.clone();
    let new = Change {
        texts: vec![("notes", "Three".into())],
        phones: Some(read(APPLE).phones),
        ..Change::default()
    };
    change(&mut ana, &new);
    let is_same = |l: &&Line| l.name != "NOTE" && l.name != "REV";
    let a: Vec<_> = ana.lines.iter().filter(is_same).collect();
    let b: Vec<_> = before.lines.iter().filter(is_same).collect();
    // The lines of numbers are next to each other now.
    assert_eq!(a.len(), b.len());
    assert!(b.iter().all(|l| a.contains(l)));
    assert_eq!(ana.content("NOTE"), "Three");
}

#[test]
fn numbers_with_labels() {
    let mut ana = card(APPLE);
    let phones = vec![
        entry("mobile", "+351 912 345 678"),
        entry("Boat", "22 111"),
        entry("Van, old", "5"),
        entry("work", "6"),
        entry("home", ""),
    ];
    let new = Change {
        phones: Some(phones.clone()),
        ..Change::default()
    };
    change(&mut ana, &new);
    let text = ana.write();
    for line in [
        "TEL;TYPE=VOICE;TYPE=pref;TYPE=CELL:+351 912 345 678",
        "item2.TEL:22 111",
        "item2.X-ABLABEL:Boat",
        "item5.TEL:5",
        "item5.X-ABLABEL:Van\\, old",
        "TEL;TYPE=WORK:6",
        "item1.X-ABLABEL:_$!<School>!$_",
    ] {
        assert!(text.contains(&format!("\r\n{line}\r\n")), "{line}: {text}");
    }
    assert!(!text.contains("21 000"), "{text}");
    assert_eq!(Contact::read(&ana, "x").phones, phones[..4]);
    assert_eq!(parse(text.as_bytes()), [ana]);
}

#[test]
fn addresses_and_names() {
    let mut chloe = card(NEXTCLOUD);
    let mut parts = split_address(&read(NEXTCLOUD).addresses[0].value);
    parts[3] = "Lyon; centre".into();
    let new = Change {
        texts: vec![
            ("family", "Durand".into()),
            ("company", "Bistro".into()),
            ("department", "Kitchen".into()),
        ],
        addresses: Some(vec![entry("work", &join_address(&parts))]),
        birthday: Some(Day::parse("1990-01-02")),
        groups: Some(vec!["Work".into(), "A, B".into()]),
        ..Change::default()
    };
    change(&mut chloe, &new);
    let text = chloe.write();
    for line in [
        "FN:Chloé Durand",
        "N:Durand;Chloé;;;",
        "ORG:Bistro;Kitchen",
        "ADR;TYPE=work:;;1 Rue A;Lyon\\; centre;;75001;France",
        "BDAY:19900102",
        "CATEGORIES:Work,A\\, B",
        "TEL;VALUE=uri;PREF=1;TYPE=\"voice,home\":tel:+33-1-23-45",
    ] {
        assert!(text.contains(&format!("\r\n{line}\r\n")), "{line}: {text}");
    }
    let mut ana = card(APPLE);
    let new = Change {
        birthday: Some(Day::parse("--12-24")),
        ..Change::default()
    };
    change(&mut ana, &new);
    let line = ana.line("BDAY").unwrap();
    assert_eq!(line.value, "1604-12-24");
    assert_eq!(Contact::read(&ana, "x").birthday, Day::parse("--1224"));
    let new = Change {
        birthday: Some(None),
        ..Change::default()
    };
    change(&mut ana, &new);
    assert!(ana.line("BDAY").is_none());
}

#[test]
fn a_new_one() {
    let mut new = Card::new("id");
    change(&mut new, &Change::default());
    // Others need both, even if there is nothing in them.
    assert!(new.line("FN").is_some() && new.line("N").is_some());
    let photo = vec![7; 100];
    let with = Change {
        texts: vec![("company", "Bakery".into())],
        photo: Some(Some(photo.clone())),
        ..Change::default()
    };
    change(&mut new, &with);
    assert_eq!(new.content("FN"), "Bakery");
    assert_eq!(super::photo(&parse(new.write().as_bytes())[0]), Some(photo));
    assert!(Contact::read(&new, "id").has_photo);
    let renamed = Change {
        texts: vec![("company", "Café".into())],
        photo: Some(None),
        ..Change::default()
    };
    change(&mut new, &renamed);
    assert_eq!(new.content("FN"), "Café");
    assert!(super::photo(&new).is_none());
}

#[test]
fn two_become_one() {
    let mut one = card(APPLE);
    let other = "VERSION:2.1\nN:Silva;Ana;;;\nFN:Ana Silva\nTEL;CELL:912345678\nTEL;HOME:55 555\n\
                 ORG:Other\nEMAIL;HOME:ANA@example.org\nBDAY:1980-02-29\nitem1.X-GAME:chess\n\
                 item1.X-ABLabel:Game\nNOTE:Three";
    merge(&mut one, "a", &card(other), "b");
    let ana = Contact::read(&one, "a");
    // The same number, written in another way
    assert_eq!(ana.phones.len(), 4);
    assert_eq!(show(&ana.phones)[3], ("home", "55 555"));
    assert_eq!(ana.emails.len(), 2);
    assert_eq!(ana.birthday.unwrap().show(), "1980-02-29");
    assert_eq!(ana.name, "Dr. Ana Maria Silva");
    assert_eq!(
        ana.notes,
        "One\nTwo\nAlso: Ana Silva\nCompany: Other\nThree"
    );
    let text = one.write();
    assert!(
        text.contains("item1m.X-GAME:chess\r\nitem1m.X-ABLABEL:Game"),
        "{text}"
    );
}

#[test]
fn numbers_that_are_the_same() {
    assert_eq!(
        plain_number("+351 912-345-678"),
        plain_number("912 345 678")
    );
    assert_eq!(
        plain_number("0049 30 123456"),
        plain_number("+49 (30) 123456")
    );
    assert_ne!(plain_number("912 345 678"), plain_number("912 345 679"));
}
