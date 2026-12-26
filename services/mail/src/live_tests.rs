//! An account against a server that is in these tests, over real connections on this computer

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use zeroize::Zeroizing;

use super::*;
use crate::mime::Person;
use crate::net::{Security, Server as Address};
use crate::store::{Account, FLAGGED};
use crate::test_server::Server;

const HOUR: Duration = Duration::from_secs(3600);

struct Test {
    server: Server,
    live: Live,
    events: Receiver<Event>,
    folder: PathBuf,
    out: Vec<Outcome>,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn mail(subject: &str, more: &str) -> String {
    let id = subject.replace(' ', "-");
    format!(
        "Date: Thu, 24 Dec 2026 11:00:00 +0000\nFrom: Bo <bo@x.org>\nTo: ana@localhost\n\
         Subject: {subject}\nMessage-ID: <{id}@x.org>\n{more}\nThis is {subject}.\n"
    )
}

/// The day of the mails in these tests, for what counts as old
const TODAY: i64 = 1_798_110_000;

impl Test {
    fn new(name: &str) -> Self {
        let server = Server::start("ana@localhost", "secret", 0, 0).unwrap();
        let folder =
            std::env::temp_dir().join(format!("byo-mail-live-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        let account = Account {
            label: "Test".into(),
            person: Person {
                name: "Ana".into(),
                address: "ana@localhost".into(),
            },
            imap: Address::new("127.0.0.1", server.imap.port(), Security::None),
            smtp: Address::new("127.0.0.1", server.smtp.port(), Security::None),
            login: "ana@localhost".into(),
            ..Account::default()
        };
        let live = Live::new(Mailbox::create(folder.join("a1"), account).unwrap());
        Self {
            server,
            live,
            events: mpsc::channel().1,
            folder,
            out: Vec::new(),
        }
    }

    fn start(&mut self, password: &str) {
        let (sender, events) = mpsc::channel();
        self.events = events;
        let sender = std::sync::Mutex::new(sender);
        let tell: Tell = Arc::new(move |event| {
            let _ = sender.lock().unwrap().send(event);
        });
        self.live
            .start(Arc::new(Zeroizing::new(password.into())), tell);
    }

    /// Go on until there is nothing more to do.
    fn settle(&mut self) {
        loop {
            self.out.extend(self.live.pump(Instant::now(), HOUR, TODAY));
            if self.live.running.is_none() {
                return;
            }
            let event = self.events.recv_timeout(Duration::from_secs(10)).unwrap();
            self.out.extend(self.live.event(event));
        }
    }

    /// The other thread says when something has changed.
    fn wait_for(&mut self, subject: &str) {
        while !self.subjects(Role::Inbox).iter().any(|s| s == subject) {
            let event = self.events.recv_timeout(Duration::from_secs(10)).unwrap();
            self.out.extend(self.live.event(event));
            self.settle();
        }
    }

    fn id(&self, role: Role) -> u32 {
        self.live.mailbox.role(role).unwrap().id
    }

    fn subjects(&self, role: Role) -> Vec<String> {
        let id = self.id(role);
        let mails = self.live.mailbox.mails();
        let mails = mails.filter(|m| m.folder == id && m.is_shown());
        mails.map(|m| m.subject.clone()).collect()
    }

    fn key(&self, subject: &str) -> u32 {
        let mut mails = self.live.mailbox.mails();
        mails.find(|m| m.subject == subject).unwrap().key
    }

    fn read_again(&mut self) {
        for folder in [Role::Inbox, Role::Trash, Role::Archive] {
            let id = self.id(folder);
            self.live.look_at(id, Duration::ZERO);
        }
        self.settle();
    }
}

fn everything(is_old: bool) {
    let mut t = Test::new(if is_old { "old" } else { "all" });
    if is_old {
        t.server.be_old();
    }
    t.server.deliver("INBOX", &["\\Seen"], &mail("one", ""));
    t.server.deliver("INBOX", &[], &mail("two", ""));
    t.server.deliver("Archive", &[], &mail("three", ""));
    t.start("secret");
    t.settle();
    assert_eq!(t.live.health, Health::Fine);
    assert_eq!(t.subjects(Role::Inbox), ["one", "two"]);
    assert_eq!(t.subjects(Role::Archive), ["three"]);
    let two = t.key("two");
    let mail_two = t.live.mailbox.mail(two).unwrap();
    // They are here before anyone asks.
    assert!(mail_two.has_body);
    assert_eq!(mail_two.snippet, "This is two.");
    assert!(t.live.news.is_empty());

    // Something new, and something that others have done
    let uid = t.server.deliver("INBOX", &[], &mail("four", ""));
    t.server.change("INBOX", 1, None);
    t.server.change("INBOX", 2, Some("\\Seen \\Flagged"));
    t.read_again();
    assert_eq!(t.subjects(Role::Inbox), ["two", "four"]);
    assert!(t.live.mailbox.mail(two).unwrap().is(SEEN | FLAGGED));
    let four = t.key("four");
    assert_eq!(t.live.news, [four]);

    // Something that is done here
    let trash = t.id(Role::Trash);
    t.live.mailbox.mark(four, SEEN, true);
    t.live.mailbox.place(four, trash);
    t.settle();
    assert_eq!(t.server.mails("Trash"), [(1, "\\Seen".to_owned())]);
    assert!(t.server.mails("INBOX").iter().all(|m| m.0 != uid));
    // It is still the same one here, with what is in it.
    assert_eq!(t.key("four"), four);
    let mail_four = t.live.mailbox.mail(four).unwrap();
    assert!(mail_four.has_body && mail_four.uid == 1 && mail_four.home == trash);
    // Undone, and then for good
    let inbox = t.id(Role::Inbox);
    t.live.mailbox.place(four, inbox);
    t.settle();
    assert_eq!(t.server.mails("Trash").len(), 0);
    assert_eq!(t.subjects(Role::Inbox).len(), 2);
    t.live.mailbox.let_go(four);
    t.settle();
    assert_eq!(t.server.mails("INBOX").len(), 1);
    assert_eq!(t.live.news, [four]);

    // The server counts anew.
    t.server.renumber("INBOX");
    t.read_again();
    assert_eq!(t.subjects(Role::Inbox), ["two"]);
    assert!(
        t.out.iter().all(|o| !matches!(o, Outcome::Undone(_))),
        "{:?}",
        t.out
    );
}

#[test]
fn a_new_server() {
    everything(false);
}

#[test]
fn an_old_server() {
    everything(true);
}

#[test]
fn only_what_is_different_is_asked_for() {
    let mut t = Test::new("different");
    t.server.deliver("INBOX", &[], &mail("one", ""));
    t.start("secret");
    t.settle();
    t.server.log();
    t.read_again();
    let log = t.server.log().join("\n");
    assert!(!log.contains("FETCH") && !log.contains("SEARCH"), "{log}");
}

#[test]
fn folders_that_arent_there() {
    let mut t = Test::new("folders");
    t.server.deliver("INBOX", &[], &mail("one", ""));
    t.start("secret");
    t.settle();
    let one = t.key("one");
    // Nobody can put anything into this one, as the server has deleted it in the meantime.
    let mut folders: Vec<_> = Vec::new();
    for folder in t.live.mailbox.folders() {
        if folder.role != Role::Archive {
            folders.push(crate::imap::Listed {
                name: folder.name.clone(),
                ..Default::default()
            });
        }
    }
    t.live.mailbox.set_folders(folders).unwrap();
    let archive = t.live.mailbox.need(Role::Archive);
    t.live.mailbox.place(one, archive);
    t.settle();
    assert_eq!(t.server.mails("Archive").len(), 1);
    assert_eq!(t.subjects(Role::Archive), ["one"]);
}

#[test]
fn finding() {
    let mut t = Test::new("finding");
    t.server.deliver("INBOX", &[], &mail("one", ""));
    t.server.deliver("Archive", &[], &mail("two", ""));
    t.server.deliver("Trash", &[], &mail("this is one", ""));
    t.start("secret");
    t.settle();
    t.live.search(7, "THIS is one", None).unwrap();
    t.live.search(8, "\"nothing\\", None).unwrap();
    t.out.clear();
    t.settle();
    let one = t.key("one");
    // The other thread may have found something to do, too.
    t.out.retain(|o| matches!(o, Outcome::Found(..)));
    assert_eq!(
        t.out,
        [
            Outcome::Found(7, Ok(vec![one])),
            Outcome::Found(8, Ok(vec![]))
        ]
    );
}

#[test]
fn passwords_and_connections() {
    let mut t = Test::new("password");
    t.start("wrong");
    t.settle();
    assert!(matches!(&t.live.health, Health::Login(why) if why.contains("Wrong name")));
    assert!(!t.live.is_connected() && t.live.password.is_none());
    assert!(t.live.want(1).is_err());
    assert!(t.live.search(1, "x", None).is_err());
    // Nobody listens there.
    t.live.mailbox.account.imap.port = 1;
    t.start("secret");
    t.settle();
    assert!(matches!(t.live.health, Health::Offline(_)));
    assert!(t.live.next_time().unwrap() > Instant::now());
}

#[test]
fn new_mail_is_told() {
    let mut t = Test::new("idle");
    t.start("secret");
    t.settle();
    t.server.deliver("INBOX", &[], &mail("now", ""));
    t.wait_for("now");
    // Also while it waits already
    t.server.deliver("INBOX", &[], &mail("later", ""));
    t.wait_for("later");
    assert_eq!(t.live.news.len(), 2);
}

#[test]
fn sending() {
    let mut t = Test::new("sending");
    t.start("secret");
    t.settle();
    let send = |t: &Test, to: &str| {
        let (sender, result) = mpsc::channel();
        let letter = crate::compose::Letter {
            from: t.live.mailbox.account.person.clone(),
            to: crate::mime::people(to),
            subject: "Tea".into(),
            text: ".\nAt 5?".into(),
            id: "tea@localhost".into(),
            ..Default::default()
        };
        let envelope = crate::smtp::Envelope {
            from: "ana@localhost".into(),
            to: vec![to.into()],
        };
        let password = t.live.password.clone().unwrap();
        let account = &t.live.mailbox.account;
        crate::work::send(
            account,
            &password,
            letter,
            envelope,
            Box::new(|_, _| {}),
            move |r| {
                let _ = sender.send(r);
            },
        );
        result.recv_timeout(Duration::from_secs(10)).unwrap()
    };
    t.server.refuse("nobody@localhost");
    let refused = send(&t, "nobody@localhost");
    assert!(matches!(refused, Err(crate::smtp::Failure::Never(why)) if why.contains("5.1.1")));
    let data = send(&t, "ana@localhost").unwrap();
    let arrived = t.server.text("INBOX", 1);
    assert_eq!(
        crate::mime::Message::read(arrived.as_bytes()).text,
        ".\nAt 5?"
    );
    t.live.keep("d1".into(), data);
    t.settle();
    assert!(t.out.contains(&Outcome::Kept("d1".into(), Ok(()))));
    assert_eq!(t.subjects(Role::Sent), ["Tea"]);
    let account = &t.live.mailbox.account;
    assert_eq!(crate::work::check(account, "secret"), Ok(()));
    assert!(matches!(
        crate::work::check(account, "x"),
        Err(("imap", Trouble::Login(_)))
    ));
}
