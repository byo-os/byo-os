use std::collections::VecDeque;

use super::*;

/// A server that expects certain commands, and answers them
struct Script {
    steps: VecDeque<(String, String)>,
    written: Vec<u8>,
    out: VecDeque<u8>,
}

impl Read for Script {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if self.out.is_empty() && !self.steps.is_empty() {
            return Err(ErrorKind::WouldBlock.into());
        }
        // In small pieces, as they may come
        let count = buffer.len().min(self.out.len()).min(7);
        for (to, from) in buffer.iter_mut().zip(self.out.drain(..count)) {
            *to = from;
        }
        Ok(count)
    }
}

impl Write for Script {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        self.written.extend(data);
        while let Some((wanted, answer)) = self.steps.front() {
            let count = wanted.len().min(self.written.len());
            assert_eq!(
                String::from_utf8_lossy(&self.written[..count]),
                wanted[..count]
            );
            if count < wanted.len() {
                break;
            }
            self.written.drain(..count);
            self.out.extend(answer.bytes());
            self.steps.pop_front();
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// All lines end as they should. What is expected begins with `>`.
fn script(greeting: &str, steps: &[(&str, &str)]) -> Result<Client<Script>> {
    let lines = |text: &str| text.replace('\n', "\r\n");
    let steps = steps.iter().map(|(a, b)| (lines(a), lines(b)));
    Client::new(Script {
        steps: steps.collect(),
        written: Vec::new(),
        out: lines(greeting).into_bytes().into(),
    })
}

fn ready(capabilities: &str, steps: &[(&str, &str)]) -> Client<Script> {
    script(&format!("* OK [CAPABILITY {capabilities}] hi\n"), steps).unwrap()
}

fn is_done(client: &Client<Script>) -> bool {
    let script = client.stream.get_ref();
    script.steps.is_empty() && script.written.is_empty()
}

#[test]
fn sets() {
    assert_eq!(show_set(&[5, 1, 2, 3, 3, 9, 8]), "1:3,5,8:9");
    assert_eq!(show_set(&[u32::MAX]), "4294967295");
}

#[test]
fn logging_in() {
    let mut client = ready(
        "IMAP4rev1 AUTH=PLAIN",
        &[
            ("b1 AUTHENTICATE PLAIN\n", "+ \n"),
            // Nul, ana, nul, pä"ss
            ("AGFuYQBww6Qic3M=\n", "b1 OK\n"),
            ("b2 CAPABILITY\n", "* CAPABILITY IMAP4rev1 MOVE\nb2 OK\n"),
        ],
    );
    client.log_in("ana", "pä\"ss").unwrap();
    assert!(client.can("MOVE").unwrap() && !client.can("AUTH=PLAIN").unwrap());
    assert!(is_done(&client));

    let mut client = ready(
        "IMAP4rev1",
        &[
            ("b1 LOGIN \"ana\" {6}\n", "+ go\n"),
            ("pä\"ss\n", "b1 NO [AUTHENTICATIONFAILED] Wrong password\n"),
        ],
    );
    assert_eq!(
        client.log_in("ana", "pä\"ss"),
        Err(Trouble::Login("Wrong password".into()))
    );
    assert!(is_done(&client) && !client.is_over());

    let mut client = ready(
        "IMAP4rev1",
        &[
            (
                "b1 LOGIN \"ana\" \"a\\\\b\\\"\"\n",
                "b1 OK [CAPABILITY X] in\n",
            ),
            ("b2 CAPABILITY\n", "b2 OK\n"),
        ],
    );
    client.log_in("ana", "a\\b\"").unwrap();

    let mut client = ready("IMAP4rev1 LOGINDISABLED", &[]);
    assert!(matches!(client.log_in("ana", "x"), Err(Trouble::Login(_))));
}

#[test]
fn greetings() {
    assert!(
        matches!(script("* BYE full\n", &[]).err(), Some(Trouble::Offline(why)) if why == "full")
    );
    assert!(matches!(
        script("* PREAUTH hi\n", &[]).err(),
        Some(Trouble::Offline(_))
    ));
    assert!(matches!(
        script("HTTP/1.1 400 Bad\n", &[]).err(),
        Some(Trouble::Broken(_))
    ));
    assert!(matches!(
        script("* OK hi", &[]).err(),
        Some(Trouble::Offline(_))
    ));
    assert!(matches!(script("", &[]).err(), Some(Trouble::Offline(_))));
}

#[test]
fn folders() {
    let mut client = ready(
        "SPECIAL-USE LIST-EXTENDED",
        &[(
            "b1 LIST \"\" \"*\" RETURN (SPECIAL-USE)\n",
            "* LIST (\\Sent) \"/\" Sent\n* 3 EXISTS\n* LIST () \"/\" {5}\na \"b\"\nb1 OK\n",
        )],
    );
    let names: Vec<_> = client
        .folders()
        .unwrap()
        .into_iter()
        .map(|f| f.name)
        .collect();
    assert_eq!(names, ["Sent", "a \"b\""]);
}

#[test]
fn a_folder_and_what_is_in_it() {
    let mut client = ready(
        "CONDSTORE",
        &[
            (
                "b1 EXAMINE \"INBOX\" (CONDSTORE)\n",
                "* 3 EXISTS\n* OK [UIDVALIDITY 9] x\n* OK [UIDNEXT 12] x\n* OK [HIGHESTMODSEQ 77] x\n\
             b1 OK [READ-ONLY] done\n",
            ),
            ("b2 UID SEARCH ALL\n", "* SEARCH 1 5\n* SEARCH 11\nb2 OK\n"),
            (
                "b3 UID FETCH 5 (UID BODY.PEEK[])\n",
                "* 2 FETCH (UID 5 BODY[] {8}\na: b\n\n)\n* 3 FETCH (UID 11 FLAGS (\\Seen))\nb3 OK\n",
            ),
            ("b4 UID FETCH 6 (UID BODY.PEEK[])\n", "b4 OK nothing\n"),
            ("b5 UID SEARCH CHARSET UTF-8 TEXT {3}\n", "+\n"),
            ("é!\n", "b5 NO [BADCHARSET] no\n"),
        ],
    );
    let wanted = Selected {
        validity: 9,
        next: 12,
        count: 3,
        modseq: 77,
    };
    assert_eq!(client.select("INBOX", false), Ok(wanted));
    assert_eq!(client.search(None), Ok(vec![1, 5, 11]));
    let told = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let copy = told.clone();
    client.progress = Some(Box::new(move |done, all| {
        copy.lock().unwrap().push((done, all))
    }));
    assert_eq!(client.message(5), Ok(Some(b"a: b\r\n\r\n".to_vec())));
    assert_eq!(*told.lock().unwrap(), [(8, 8)]);
    assert_eq!(client.message(6), Ok(None));
    assert_eq!(
        client.search(Some("é!")),
        Err(Trouble::Refused("no".into()))
    );
    assert!(is_done(&client) && !client.is_over());
}

#[test]
fn moving() {
    let mut client = ready(
        "MOVE UIDPLUS",
        &[
            (
                "b1 UID MOVE 1:2,9 \"Archive\"\n",
                "* OK [COPYUID 5 1:2,9 20:22] x\n* 1 EXPUNGE\n* 1 EXPUNGE\n* 5 EXPUNGE\nb1 OK done\n",
            ),
            ("b2 UID STORE 3 +FLAGS.SILENT (\\Deleted)\n", "b2 OK\n"),
            ("b3 UID EXPUNGE 3\n", "* 1 EXPUNGE\nb3 OK\n"),
        ],
    );
    assert_eq!(
        client.move_to(&[9, 1, 2], "Archive"),
        Ok(vec![(1, 20), (2, 21), (9, 22)])
    );
    client.delete(&[3]).unwrap();
    assert!(is_done(&client));

    // An old server
    let mut client = ready(
        "IMAP4rev1",
        &[
            ("b1 UID COPY 1 \"Trash\"\n", "b1 OK copied\n"),
            ("b2 UID STORE 1 +FLAGS.SILENT (\\Deleted)\n", "b2 OK\n"),
            ("b3 EXPUNGE\n", "* 1 EXPUNGE\nb3 OK\n"),
            (
                "b4 UID COPY 2 \"Trash\"\n",
                "b4 NO [TRYCREATE] there is none\n",
            ),
        ],
    );
    assert_eq!(client.move_to(&[1], "Trash"), Ok(vec![]));
    // Nothing is deleted that wasn't copied.
    assert!(client.move_to(&[2], "Trash").is_err());
    assert!(is_done(&client));
}

#[test]
fn sending_a_mail_there() {
    let mut client = ready(
        "UIDPLUS",
        &[
            ("b1 APPEND \"Sent\" (\\Seen) {3}\n", "* 4 EXISTS\n+ ok\n"),
            ("hi!\n", "b1 OK [APPENDUID 7 31] done\n"),
            ("b2 CREATE \"Archive\"\n", "b2 OK\n"),
            ("b3 SUBSCRIBE \"Archive\"\n", "b3 NO no\n"),
        ],
    );
    assert_eq!(client.append("Sent", "\\Seen", b"hi!"), Ok(Some(31)));
    assert_eq!(client.create("Archive"), Ok(()));
    assert!(is_done(&client));
}

#[test]
fn waiting() {
    let mut client = ready(
        "IDLE",
        &[
            ("b1 IDLE\n", "+ idling\n* 5 EXISTS\n"),
            ("DONE\n", "* 1 RECENT\nb1 OK\n"),
            ("b2 IDLE\n", "+ idling\n"),
            ("DONE\n", "b2 OK\n"),
        ],
    );
    assert_eq!(client.idle(), Ok(true));
    // Nothing came until the time was over.
    assert_eq!(client.idle(), Ok(false));
    assert!(is_done(&client));
}

#[test]
fn servers_that_dont_behave() {
    // Another tag, too much, and an end in the middle
    let mut client = ready("X", &[("b1 NOOP\n", "b7 OK\n")]);
    assert!(matches!(client.noop(), Err(Trouble::Broken(_))) && client.is_over());
    let mut client = ready("X", &[("b1 NOOP\n", "* 1 FETCH (BODY[] {99999999999}\n")]);
    assert!(matches!(client.noop(), Err(Trouble::Broken(_))) && client.is_over());
    let mut client = ready("X", &[("b1 NOOP\n", "* 1 FETCH (BODY[] {50}\nabc")]);
    assert!(matches!(client.noop(), Err(Trouble::Offline(_))) && client.is_over());
    let mut client = ready("X", &[("b1 NOOP\n", "* BYE see you\n")]);
    assert_eq!(client.noop(), Err(Trouble::Offline("see you".into())));
    assert!(client.is_over());
    // It wants more, although there is nothing more to say.
    let mut client = ready("X", &[("b1 NOOP\n", "+ and?\n")]);
    assert!(matches!(client.noop(), Err(Trouble::Broken(_))));
}
