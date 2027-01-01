//! The whole service, by its commands, with a server that is in these tests

use std::sync::mpsc::Receiver;

use byo_kit::out::test_out;

use super::*;
use crate::test_server::Server;

struct Test {
    server: Server,
    mailer: Mailer,
    inputs: Receiver<Input>,
    take: Box<dyn Fn() -> String>,
    root: PathBuf,
}

impl Drop for Test {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn mail(subject: &str, more: &str, text: &str) -> String {
    let id = subject.replace([' ', ':'], "-");
    // Not long ago, so that they are fetched before someone asks
    let date = jiff::Zoned::now()
        .strftime("%a, %d %b %Y %H:%M:%S %z")
        .to_string();
    format!(
        "Date: {date}\nFrom: Bo Lund <bo@x.org>\nTo: Ana <ana@localhost>\nSubject: {subject}\n\
         Message-ID: <{id}@x.org>\n{more}\n{text}\n"
    )
}

impl Test {
    fn new(name: &str) -> Self {
        let server = Server::start("ana@localhost", "secret", 0, 0).unwrap();
        let root =
            std::env::temp_dir().join(format!("byo-mail-main-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let (sender, inputs) = mpsc::channel();
        let (out, take) = test_out();
        let mut mailer = Mailer::new(out, root.clone(), sender);
        mailer.start();
        Self {
            server,
            mailer,
            inputs,
            take: Box::new(take),
            root,
        }
    }

    fn send(&mut self, text: &str) -> String {
        let commands = byo::parser::parse(text).unwrap();
        self.mailer.take(Input::Commands(commands));
        (self.take)()
    }

    /// Go on until all of this was said. Returns everything since.
    fn wait_for(&mut self, wanted: &[&str]) -> String {
        let mut out = String::new();
        let until = Instant::now() + Duration::from_secs(15);
        while !wanted.iter().all(|w| out.contains(w)) {
            assert!(Instant::now() < until, "{wanted:?} isn't in: {out}");
            self.mailer.tick();
            if let Ok(input) = self.inputs.recv_timeout(Duration::from_millis(50)) {
                self.mailer.take(input);
            }
            if self.mailer.is_changed {
                self.mailer.tell();
            }
            out += &(self.take)();
        }
        out
    }

    fn go_on_until(&mut self, is_done: impl Fn(&Mailer) -> bool) {
        let until = Instant::now() + Duration::from_secs(15);
        while !is_done(&self.mailer) {
            assert!(Instant::now() < until, "it takes too long");
            self.mailer.tick();
            if let Ok(input) = self.inputs.recv_timeout(Duration::from_millis(50)) {
                self.mailer.take(input);
            }
        }
    }

    fn servers(&self) -> String {
        format!(
            "imap-host=127.0.0.1 imap-port={} imap-security=none smtp-host=127.0.0.1 smtp-port={} \
             smtp-security=none",
            self.server.imap.port(),
            self.server.smtp.port()
        )
    }

    fn add_account(&mut self) {
        let servers = self.servers();
        self.send(&format!(
            "?add-account 1 mail:all address=\"ana@localhost\" name=Ana password=secret {servers} \
             signature=\"Ana\\nof X\" parent=byo-mailbox:setup"
        ));
        self.wait_for(&[".add-account 1 id=a1", "state=ok"]);
        self.go_on_until(|m| {
            let inbox = m.accounts["a1"].mailbox.role(Role::Inbox);
            inbox.is_some_and(|f| f.is_known())
        });
    }

    /// The ID of the first mail in the inbox with this subject
    fn id(&self, subject: &str) -> String {
        let live = &self.mailer.accounts["a1"];
        let mut mails = live.mailbox.mails();
        let found = mails.find(|m| m.subject == subject && m.is_shown());
        format!("a1-{}", found.unwrap().key)
    }
}

/// The number of a request that was sent
fn seq(out: &str, start: &str) -> u64 {
    let (_, rest) = out
        .split_once(start)
        .unwrap_or_else(|| panic!("no {start} in {out}"));
    rest.trim_start()
        .split(' ')
        .next()
        .unwrap()
        .parse()
        .unwrap()
}

#[test]
fn accounts_and_passwords() {
    let mut t = Test::new("accounts");
    assert!((t.take)().contains("setting"));
    let servers = t.servers();
    let add = |password: &str| {
        format!("?add-account 1 mail:all address=\"ana@localhost\" password={password} {servers}")
    };
    // Nothing is made before it is known to work.
    t.send(&add("wrong"));
    let out = t.wait_for(&[".add-account 1"]);
    assert!(
        out.contains("kind=login") && out.contains("at=imap"),
        "{out}"
    );
    assert!(t.mailer.accounts.is_empty());
    assert!(
        t.send(&add("\"\""))
            .contains("error=\"Enter the password.\"")
    );
    let far = add("x").replace("127.0.0.1", "mail.example.org");
    assert!(t.send(&far).contains("Without encryption"));

    t.send(&add("secret"));
    let out = t.wait_for(&[".add-account 1 id=a1", "?entries"]);
    // It is locked, so someone has to unlock it before the password can be kept.
    let number = seq(&out, "?entries");
    let out = t.send(&format!(".entries {number} error=locked"));
    let number = seq(&out, "?unlock");
    let out = t.send(&format!(".unlock {number} vault=v-x"));
    let number = seq(&out, "?entries");
    let out = t.send(&format!(".entries {number} count=0 ids=\"\""));
    assert!(
        out.contains("passwords:all") && out.contains("password=secret"),
        "{out}"
    );
    assert!(out.contains("fields=\"byo-mail="), "{out}");
    let number = seq(&out, "?put");
    t.send(&format!(".put {number} id=e1"));
    assert!(!t.mailer.accounts["a1"].is_unsaved);
    // It isn't in any of our files.
    let file = std::fs::read_to_string(t.root.join("a1/account.json")).unwrap();
    assert!(file.contains("ana@localhost") && !file.contains("secret"));
    assert!(t.send(&add("secret")).contains("already been added"));

    // The next time, it comes from there.
    let (sender, inputs) = mpsc::channel();
    let (out, take) = test_out();
    t.mailer = Mailer::new(out, t.root.clone(), sender);
    (t.inputs, t.take) = (inputs, Box::new(take));
    t.mailer.start();
    let out = (t.take)();
    let number = seq(&out, "?entries");
    let out = t.send(&format!(".entries {number} error=locked"));
    assert!(t.mailer.accounts["a1"].health == Health::Locked, "{out}");
    let out = t.send("+vaults passwords:all version=3");
    let number = seq(&out, "?entries");
    let out = t.send(&format!(".entries {number} ids=e1"));
    let number = seq(&out, "?secret");
    t.send(&format!(".secret {number} text=secret"));
    t.wait_for(&["state=ok"]);

    let out = t.send("?account 5 mail:all id=a1");
    assert!(
        out.contains("imap-host=127.0.0.1") && !out.contains("secret"),
        "{out}"
    );
    let out = t.send("?change-account 6 mail:all id=a1 label=Home");
    assert!(
        out.contains(".change-account 6 id=a1") && out.contains("label=Home"),
        "{out}"
    );
    let out = t.send("?remove-account 7 mail:all id=a1");
    assert!(
        out.contains("-mail-account a1") && out.contains(".remove-account 7"),
        "{out}"
    );
    assert!(!t.root.join("a1").exists());
}

#[test]
fn lists_and_mails() {
    let mut t = Test::new("lists");
    t.server
        .deliver("INBOX", &["\\Seen"], &mail("Tea", "", "At 5?"));
    let more = "In-Reply-To: <Tea@x.org>\nReferences: <Tea@x.org>\n";
    t.server
        .deliver("INBOX", &[], &mail("Re: Tea", more, "Yes"));
    let page = "Content-Type: multipart/mixed; boundary=b\n";
    let parts = "--b\nContent-Type: text/html\n\n<p>Hi <b>you</b></p>\n--b\nContent-Type: text/plain; \
                 name=run.sh\nContent-Disposition: attachment\n\n#!/bin/sh\n--b\nContent-Type: text/csv; \
                 name=\"../a.csv\"\nContent-Disposition: attachment\n\n1,2\n--b--";
    t.server.deliver("INBOX", &[], &mail("Files", page, parts));
    t.add_account();
    t.go_on_until(|m| m.accounts["a1"].mailbox.mails().all(|m| m.has_body));
    let out = t.send("?list 2 all");
    assert!(out.contains("count=3"), "{out}");
    let out = t.send("?list 3 all threads");
    assert!(
        out.contains("count=2") && out.contains("counts=\"1\\n2\""),
        "{out}"
    );
    assert!(t.send("?list 4 all text=\"tea lund\"").contains("count=2"));
    assert!(t.send("?list 4 all text=nothing").contains("count=0"));
    assert!(t.send("?list 5 all unread").contains("count=2"));
    let out = t.send("?list 5 all limit=1 summaries");
    assert!(
        out.contains("count=3") && out.contains("subjects=Files"),
        "{out}"
    );
    let (tea, files) = (t.id("Tea"), t.id("Files"));
    let out = t.send(&format!("?summaries 6 all ids=\"{files}\\na1-99\\n{tea}\""));
    assert!(out.contains("subjects=\"Files\\n\\nTea\""), "{out}");
    assert!(
        out.contains("marks=\"unread\\n\\n\"") && out.contains("files=\"yes\\n\\n\""),
        "{out}"
    );
    assert!(
        t.send(&format!("?thread 7 all id={tea}"))
            .contains("count=2")
    );

    let out = t.send(&format!("?message 8 mail:all id={files}"));
    assert!(
        out.contains("files=\"run.sh\\na.csv\"") && out.contains("risky=\"yes\\n\""),
        "{out}"
    );
    assert!(
        out.contains("<b>you</b>") && out.contains("Hi you"),
        "{out}"
    );
    let out = t.send(&format!("?attachment 9 all id={files} file=0"));
    assert!(
        out.contains("error=\"This file can run as a program"),
        "{out}"
    );
    let folder = t.root.join("saved");
    std::fs::create_dir_all(&folder).unwrap();
    for name in ["a.csv", "a 2.csv"] {
        let path = folder.display();
        t.send(&format!(
            "?attachment 9 all id={files} file=1 path=\"{path}\""
        ));
        assert_eq!(
            std::fs::read_to_string(folder.join(name)).unwrap().trim(),
            "1,2"
        );
    }
    assert!(t.send("?message 10 all id=a1-99").contains("error="));
    assert!(t.send("?message 10 all id=\"../x\"").contains("error="));

    // Changing them, and taking it back
    let out = t.send(&format!(
        "?move 11 all ids=\"{tea}\\n{files}\" role=archive"
    ));
    assert!(
        out.contains(".move 11 count=2") && out.contains("unread=1"),
        "{out}"
    );
    let out = t.send(&format!("?mark 12 all ids={files} flag=flagged"));
    assert!(out.contains(".mark 12 count=1"), "{out}");
    assert!(t.send("?list 13 all view=flagged").contains("count=1"));
    assert!(t.send("?undo 14 all").contains("what=Flag"));
    assert!(t.send("?undo 15 all").contains("what=Archive"));
    assert!(t.send("?undo 16 all").contains("error="));
    assert!(t.send("?list 17 all").contains("count=3"));
    let out = t.send(&format!("?move 18 all ids={tea} role=archive threads"));
    assert!(out.contains(".move 18 count=2"), "{out}");
    t.send("?undo 18 all");
    t.send(&format!("?delete 18 all ids={tea}"));
    assert!(
        t.send(&format!("?delete 19 all ids={tea}"))
            .contains("error=")
    );
    t.send(&format!("?delete 20 all ids={tea} forever"));
    assert!(t.send("?list 21 all").contains("count=2"));
    assert!(t.send("?nonsense 22 all").contains("error=unhandled"));
    assert!(t.send("?list 23 other").contains("error=unhandled"));

    // The server also looks into the mails.
    t.send("?search 24 all text=\"at 5\"");
    t.wait_for(&[".search 24 count=0"]);
    t.send("?search 25 all text=\"Yes\"");
    t.wait_for(&[".search 25 count=1"]);
    assert!(t.server.mails("INBOX").len() == 2 && t.server.mails("Trash").is_empty());
}

#[test]
fn news() {
    let mut t = Test::new("news");
    t.add_account();
    t.send("+opener apps:opener");
    t.server
        .deliver("INBOX", &[], &mail("Now", "", "Come here"));
    let out = t.wait_for(&["+notification new-a1-1"]);
    assert!(
        out.contains("body=\"Now\\nCome here\"") && out.contains("+action archive-a1-1"),
        "{out}"
    );
    let out = t.send("!activate 0 reply-a1-1");
    assert!(
        out.contains("url=byo-mail:reply/a1-1") || out.contains("url=\"byo-mail:reply/a1-1\""),
        "{out}"
    );
    assert!(out.contains("-notification new-a1-1"), "{out}");
    t.server.deliver("INBOX", &[], &mail("Later", "", "x"));
    t.wait_for(&["+notification new-a1-2"]);
    // Someone reads it.
    let out = t.send("?mark 1 all ids=a1-2 flag=seen quiet");
    assert!(out.contains("-notification new-a1-2"), "{out}");
    assert!(t.send("?undo 2 all").contains("error="));
    t.server.deliver("INBOX", &[], &mail("More", "", "x"));
    t.wait_for(&["+notification new-a1-3"]);
    t.send("!activate 1 archive-a1-3");
    let server = t.server.clone();
    t.go_on_until(|_| !server.mails("Archive").is_empty());
}

#[test]
fn writing() {
    let mut t = Test::new("writing");
    t.server.deliver("INBOX", &[], &mail("Tea", "", "At 5?"));
    t.add_account();
    let tea = t.id("Tea");
    t.send(&format!("?begin 2 all how=reply id={tea}"));
    // It may have to be fetched first.
    if t.mailer.drafts.get("d1").is_none() {
        t.wait_for(&[".begin 2"]);
    }
    let draft = t.mailer.drafts.get("d1").unwrap().clone();
    assert_eq!(
        (&*draft.to, &*draft.subject),
        ("Bo Lund <bo@x.org>", "Re: Tea")
    );
    assert!(draft.text.contains("> At 5?") && draft.text.ends_with("\n\n-- \nAna\nof X"));
    let file = t.root.join("note.txt");
    std::fs::write(&file, "hello").unwrap();
    let out = t.send(&format!("?attach 3 all id=d1 paths=\"{}\"", file.display()));
    assert!(out.contains("files=note.txt numbers=1"), "{out}");
    assert!(
        t.send("?attach 3 all id=d1 paths=\"/dev/zero\"")
            .contains("error=")
    );
    t.send("?put-draft 4 all id=d1 to=\"nobody\" text=Yes");
    assert!(
        t.send("?send 5 all id=d1")
            .contains("isn’t a valid email address")
    );
    t.send("?put-draft 6 all id=d1 to=\"ana@localhost\" text=Yes rich=true spans=\"0-3 bold\"");

    // Stopped in time, and then sent
    let out = t.send("?send 7 all id=d1");
    assert!(out.contains("delay=10"), "{out}");
    assert!(
        t.send("?put-draft 8 all id=d1 text=No")
            .contains("already being sent")
    );
    assert!(t.send("?drafts 9 all").contains("states=waiting"));
    assert!(t.send("?unsend 10 all id=d1").contains(".unsend 10 id=d1"));
    t.mailer.tick();
    assert_eq!(t.server.mails("INBOX").len(), 1);
    t.send("!change 0 send-delay value=0");
    t.send("?send 11 all id=d1");
    t.go_on_until(|m| m.drafts.get("d1").is_none());
    let arrived = t.server.text("INBOX", 2);
    let arrived = mime::Message::read(arrived.as_bytes());
    assert!(arrived.html.unwrap().contains("<b>Yes</b>") && arrived.attachments.len() == 1);
    assert_eq!(t.server.mails("Sent").len(), 1);
    let (_, mail) = t.mailer.mail(&tea).unwrap();
    assert!(mail.is(store::ANSWERED));

    // One that nobody has
    t.server.refuse("gone@x.org");
    t.send("?begin 12 all to=\"gone@x.org\" subject=\"Hi\\nBcc: x@y.z\" text=x");
    t.send("?send 13 all id=d2");
    let out = t.wait_for(&["+notification problem-"]);
    assert!(out.contains("couldn’t be sent"), "{out}");
    let out = t.send("?draft 14 all id=d2");
    assert!(
        out.contains("state=failed") && out.contains("5.1.1"),
        "{out}"
    );
    // It can be changed and tried again.
    t.send("?put-draft 15 all id=d2 to=\"ana@localhost\"");
    assert!(t.send("?draft 16 all id=d2").contains("state=draft"));
    t.send("?remove-draft 17 all id=d2");
    assert!(t.send("?drafts 18 all").contains("count=0"));
    // One without anything in it isn't there yet for others.
    assert!(t.send("?begin 19 all").contains("id=d3"));
    assert!(t.send("?drafts 20 all").contains("count=0"));
    t.send("?put-draft 21 all id=d3 subject=Tea");
    assert!(t.send("?drafts 22 all").contains("ids=d3"));
    t.send("?put-draft 23 all id=d3 subject=\"\"");
    assert!(t.send("?drafts 24 all").contains("count=0"));
}
