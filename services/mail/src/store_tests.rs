use super::*;
use crate::net::Security;

/// A folder that is gone afterwards
struct Temp(PathBuf);

impl Temp {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("byo-mail-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        Self(path)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn listed(name: &str, flags: &[&str]) -> Listed {
    Listed {
        name: name.into(),
        flags: flags.iter().map(|f| (*f).to_owned()).collect(),
        separator: Some('/'),
    }
}

fn mailbox(temp: &Temp) -> Mailbox {
    let account = Account {
        label: "Work".into(),
        imap: Server::new("x.org", 993, Security::Tls),
        ..Account::default()
    };
    let mut all = Mailbox::create(temp.0.join("a1"), account).unwrap();
    let folders = [
        ("Papierkorb", &[][..]),
        ("Sent", &["\\sent"][..]),
        ("INBOX", &[][..]),
    ];
    all.set_folders(folders.iter().map(|(n, f)| listed(n, f)).collect())
        .unwrap();
    all
}

fn id(all: &Mailbox, role: Role) -> u32 {
    all.role(role).unwrap().id
}

fn mail(uid: u32, message: &str, refs: &[&str]) -> Mail {
    Mail {
        uid,
        message_id: message.into(),
        refs: refs.iter().map(|r| (*r).to_owned()).collect(),
        size: 100,
        subject: "Größe".into(),
        ..Mail::default()
    }
}

#[test]
fn folders() {
    let temp = Temp::new("folders");
    let mut all = mailbox(&temp);
    let shown = |all: &Mailbox| -> Vec<_> {
        let all = all.folders().iter();
        all.map(|f| (f.label.clone(), f.role)).collect()
    };
    assert_eq!(
        shown(&all),
        [
            ("Inbox".into(), Role::Inbox),
            ("Sent".into(), Role::Sent),
            ("Papierkorb".into(), Role::Trash),
        ]
    );
    assert_eq!(all.new_name(Role::Archive), "Archive");
    let trash = id(&all, Role::Trash);
    let inbox = id(&all, Role::Inbox);
    all.add(inbox, mail(1, "a", &[]));
    all.add(trash, mail(1, "b", &[]));
    all.place(1, trash);
    // One is gone, and there are others.
    let new = vec![
        listed("INBOX", &[][..]),
        listed("INBOX/Archive", &[]),
        listed("INBOX/B&APw-cher", &[]),
        listed("INBOX/Gone", &["\\nonexistent"]),
        listed("INBOX/Shelf", &["\\noselect"]),
    ];
    all.set_folders(new).unwrap();
    assert_eq!(shown(&all)[2].0, "Bücher");
    assert_eq!(all.folders().len(), 4);
    assert_eq!(id(&all, Role::Inbox), inbox);
    assert_eq!(all.new_name(Role::Trash), "INBOX/Trash");
    assert_eq!(
        all.mails().map(|m| (m.key, m.folder)).collect::<Vec<_>>(),
        [(1, inbox)]
    );
    // Nothing goes to where nothing can be.
    let shelf = all.folders().iter().find(|f| f.is_shelf).unwrap().id;
    all.place(1, shelf);
    assert_eq!(all.mail(1).unwrap().folder, inbox);
}

#[test]
fn it_is_there_again() {
    let temp = Temp::new("again");
    let mut all = mailbox(&temp);
    let inbox = id(&all, Role::Inbox);
    let mut first = mail(7, "a", &[]);
    first.there = SEEN;
    assert_eq!(all.add(inbox, first), Some(1));
    assert_eq!(all.add(inbox, mail(8, "b", &[])), Some(2));
    assert_eq!(all.add(inbox, mail(8, "b", &[])), None);
    all.add(inbox, mail(9, "c", &[]));
    all.mark(1, FLAGGED, true);
    all.add_body(2, b"Subject: x\r\n\r\nHello  there\r\n> old\r\n")
        .unwrap();
    all.keep(inbox, &[7, 8]);
    let now = Selected {
        validity: 5,
        next: 10,
        count: 2,
        modseq: 3,
    };
    all.set_read(inbox, &now).unwrap();
    drop(all);
    // The computer goes off while a line is written.
    let path = temp.0.join("a1/index.jsonl");
    let mut log = File::options().append(true).open(&path).unwrap();
    log.write_all(b"{\"gone\":2}\n{\"gone\":").unwrap();
    let all = Mailbox::load(temp.0.join("a1")).unwrap();
    assert_eq!((&*all.account.id, &*all.account.label), ("a1", "Work"));
    assert_eq!(all.folder(inbox).unwrap().next, 10);
    let one = all.mail(1).unwrap();
    assert_eq!((one.flags, one.there, one.uid), (SEEN | FLAGGED, SEEN, 7));
    assert!(all.mail(2).is_none() && all.mail(3).is_none());
    assert_eq!(all.uids(inbox), [7]);
    assert!(all.body(1).is_err());
}

#[test]
fn changes_reach_the_server() {
    let temp = Temp::new("changes");
    let mut all = mailbox(&temp);
    let (inbox, trash) = (id(&all, Role::Inbox), id(&all, Role::Trash));
    for uid in 1..=3 {
        all.add(inbox, mail(uid, &format!("m{uid}"), &[]));
    }
    assert_eq!(all.next_change(), None);
    all.mark(1, SEEN, true);
    all.mark(3, SEEN, true);
    all.place(3, trash);
    let flag = all.next_change().unwrap();
    assert_eq!(
        flag,
        Change::Flag {
            folder: inbox,
            keys: vec![1, 3],
            flag: SEEN,
            is_on: true
        }
    );
    // Someone changes it back while the server is told.
    all.mark(1, SEEN, false);
    all.did(&flag, &[]);
    let back = all.next_change().unwrap();
    assert!(matches!(&back, Change::Flag { keys, is_on: false, .. } if *keys == [1]));
    all.did(&back, &[]);
    let change = all.next_change().unwrap();
    assert_eq!(
        change,
        Change::Move {
            folder: inbox,
            keys: vec![3],
            to: trash
        }
    );
    all.did(&change, &[(3, 40)]);
    assert_eq!(all.next_change(), None);
    assert_eq!(all.key_of(trash, 40), Some(3));
    all.let_go(3);
    assert!(!all.mail(3).unwrap().is_shown());
    let change = all.next_change().unwrap();
    all.did(&change, &[]);
    assert!(all.mail(3).is_none());
    // The server refuses something.
    all.place(2, trash);
    let change = all.next_change().unwrap();
    all.give_up(&change);
    assert_eq!(
        (all.mail(2).unwrap().folder, all.next_change()),
        (inbox, None)
    );
}

#[test]
fn moved_without_a_number() {
    let temp = Temp::new("moved");
    let mut all = mailbox(&temp);
    let (inbox, trash) = (id(&all, Role::Inbox), id(&all, Role::Trash));
    all.add(inbox, mail(1, "a", &[]));
    all.add(inbox, mail(2, "b", &[]));
    all.place(1, trash);
    all.place(2, trash);
    let change = all.next_change().unwrap();
    all.did(&change, &[]);
    assert_eq!(all.next_change(), None);
    assert_eq!(all.add(trash, mail(9, "a", &[])), None);
    all.set_read(trash, &Selected::default()).unwrap();
    // The other one never arrived.
    let left: Vec<_> = all.mails().map(|m| (m.key, m.uid)).collect();
    assert_eq!(left, [(1, 9)]);
}

#[test]
fn what_others_change() {
    let temp = Temp::new("others");
    let mut all = mailbox(&temp);
    let inbox = id(&all, Role::Inbox);
    all.add(inbox, mail(1, "a", &[]));
    all.mark(1, FLAGGED, true);
    // It was read elsewhere. Our own change stays.
    all.set_there(inbox, 1, SEEN);
    let one = all.mail(1).unwrap();
    assert_eq!((one.flags, one.there), (SEEN | FLAGGED, SEEN));
    all.set_there(inbox, 1, SEEN | DELETED);
    assert!(!all.mail(1).unwrap().is_shown());
    all.drop_ranges(inbox, &[(1, 5)]);
    assert_eq!(all.mails().count(), 0);
    all.add(inbox, mail(1, "a", &[]));
    all.reset(inbox);
    assert_eq!(all.mails().count(), 0);
}

#[test]
fn threads() {
    let temp = Temp::new("threads");
    let mut all = mailbox(&temp);
    let inbox = id(&all, Role::Inbox);
    all.add(inbox, mail(1, "a", &[]));
    all.add(inbox, mail(2, "x", &[]));
    all.add(inbox, mail(3, "c", &["b"]));
    all.add(inbox, mail(4, "", &[]));
    all.add(inbox, mail(5, "", &[]));
    assert_ne!(all.thread(1), all.thread(3));
    // The one between them arrives last.
    all.add(inbox, mail(6, "b", &["a"]));
    assert_eq!((all.thread(1), all.thread(3), all.thread(6)), (1, 1, 1));
    assert_eq!((all.thread(2), all.thread(4), all.thread(5)), (2, 4, 5));
}

#[test]
fn finding() {
    let mut one = mail(1, "a", &[]);
    one.from.name = "Zoë".into();
    let words = |text: &str| -> Vec<_> { simplify(text).split(' ').map(str::to_owned).collect() };
    assert!(one.has_words(&words("ZOE größe")));
    assert!(!one.has_words(&words("zoe bo")));
}

#[test]
fn flags() {
    let all = ["\\seen", "$forwarded", "$junk"].map(str::to_owned);
    assert_eq!(read_flags(&all), SEEN | FORWARDED);
}

#[test]
fn new_folders() {
    let temp = Temp::new("new");
    let mut all = mailbox(&temp);
    let inbox = id(&all, Role::Inbox);
    all.add(inbox, mail(1, "a", &[]));
    let archive = all.need(Role::Archive);
    assert_eq!(all.need(Role::Archive), archive);
    all.place(1, archive);
    // The server says what it has before it is told.
    let old = || vec![listed("INBOX", &[])];
    all.set_folders(old()).unwrap();
    assert_eq!(all.mail(1).unwrap().folder, archive);
    all.made("Archive", true);
    let mut new = old();
    new.push(listed("Archive", &["\\archive"]));
    all.set_folders(new).unwrap();
    assert_eq!(id(&all, Role::Archive), archive);
    // It doesn't want another one.
    let trash = all.need(Role::Trash);
    all.place(1, trash);
    all.made("Trash", false);
    assert!(all.role(Role::Trash).is_none());
    assert_eq!(all.mail(1).unwrap().folder, inbox);
}
