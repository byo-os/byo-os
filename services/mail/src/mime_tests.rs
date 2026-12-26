use super::*;

fn read(text: &str) -> Message {
    Message::read(text.replace('\n', "\r\n").as_bytes())
}

fn person(name: &str, address: &str) -> Person {
    Person {
        name: name.into(),
        address: address.into(),
    }
}

fn count(part: &Part) -> usize {
    1 + part.children.iter().map(count).sum::<usize>()
}

#[test]
fn headers() {
    let text =
        b"From someone\r\nSubject: =?utf-8?Q?caf=C3=A9?=\r\n =?utf-8?Q?s?= now\r\nsubject: no\r\n\
                 : x\r\nReferences: <a@b> <broken <c@d>\r\n\t<e@f>\r\n\r\nSubject: body";
    let (all, body) = Headers::parse(text);
    assert_eq!(all.text("subject", 100), "cafés now");
    assert_eq!(all.ids("references"), ["a@b", "c@d", "e@f"]);
    assert_eq!(&text[body..], b"Subject: body");
    // What comes from elsewhere can't be more than one line.
    let (all, _) = Headers::parse(b"Subject: =?utf-8?Q?a=0D=0ABcc:_x?=\n\n");
    assert_eq!(all.text("subject", 100), "a Bcc: x");
    assert_eq!(Headers::parse(b"").1, 0);
    assert_eq!(Headers::parse(b"a").1, 1);
}

#[test]
fn many_references() {
    let ids: String = (0..500).map(|i| format!("<{i}@x> ")).collect();
    let (all, _) = Headers::parse(format!("References: {ids}\n\n").as_bytes());
    let ids = all.ids("references");
    assert_eq!(
        (ids.len(), &*ids[0], &*ids[1], &*ids[59]),
        (60, "0@x", "441@x", "499@x")
    );
}

#[test]
fn dates() {
    let date = |text: &str| {
        let (all, _) = Headers::parse(format!("Date: {text}\n\n").as_bytes());
        all.date().map(|d| d.to_string())
    };
    let wanted = Some("2026-12-24T17:00:00Z".to_owned());
    assert_eq!(date("Thu, 24 Dec 2026 18:00:00 +0100"), wanted);
    assert_eq!(date("Mon, 24 Dec 2026 18:00:00 +0100 (CET)"), wanted);
    assert_eq!(date("24 Dec 2026 17:00:00 GMT"), wanted);
    assert_eq!(date("yesterday"), None);
}

#[test]
fn lists_of_people() {
    let all = [
        ("ana@example.org", vec![person("", "ana@example.org")]),
        (
            "Ana Silva <ana@example.org>, bo@x.org",
            vec![
                person("Ana Silva", "ana@example.org"),
                person("", "bo@x.org"),
            ],
        ),
        (
            r#""Silva, \"Ana\"" <ana@x.org>;"#,
            vec![person("Silva, \"Ana\"", "ana@x.org")],
        ),
        (
            "ana@x.org (Ana (the one) Silva)",
            vec![person("Ana (the one) Silva", "ana@x.org")],
        ),
        ("undisclosed-recipients:;", vec![]),
        (
            "Friends: a@x.org, B <b@x.org>;, c@x.org",
            vec![
                person("", "a@x.org"),
                person("B", "b@x.org"),
                person("", "c@x.org"),
            ],
        ),
        // A comma in a word isn't one between people.
        (
            "=?utf-8?Q?Silva=2C_Ana_=3Cno=40x=3E?= <ana@x.org>",
            vec![person("Silva, Ana <no@x>", "ana@x.org")],
        ),
        ("<@a,@b:ana@x.org>", vec![person("", "ana@x.org")]),
        ("'Ana' <ana@x.org>", vec![person("Ana", "ana@x.org")]),
        ("ana@x.org <ana@x.org>", vec![person("", "ana@x.org")]),
        ("Ana <a@x.org> <b@x.org>", vec![person("Ana", "a@x.org")]),
        ("\"no end", vec![person("", "noend")]),
        ("(((", vec![]),
        ("<", vec![]),
    ];
    for (text, wanted) in all {
        assert_eq!(people(text), wanted, "{text}");
    }
    let silva = person("Silva, \"Ana\"", "ana@x.org");
    assert_eq!(people(&silva.show()), [silva]);
    assert_eq!(people(&"a@b,".repeat(100_000)).len(), MOST_PEOPLE);
}

#[test]
fn addresses() {
    for good in [
        "ana@example.org",
        "a.b+c@x-y.example",
        "o'neil@localhost",
        "ü@ü.example",
    ] {
        assert!(is_address(good), "{good}");
    }
    for bad in [
        "ana",
        "@x.org",
        "a@",
        "a b@x.org",
        "a@x..org",
        "a@x.org>",
        "a\r\n@x.org",
        "a@b@c",
        "a@x.org,b",
    ] {
        assert!(!is_address(bad), "{bad:?}");
    }
}

#[test]
fn who_someone_claims_to_be() {
    let odd = |name: &str, address: &str| oddities(&person(name, address), &[]);
    assert_eq!(odd("Ana", "ana@x.org"), [""; 0]);
    assert_eq!(odd("Ana@X.org", "ana@x.org"), [""; 0]);
    assert_eq!(odd("Ana @ Bakery", "ana@x.org"), [""; 0]);
    assert_eq!(
        odd("Bank <help@bank.example>", "x@y.example"),
        ["other-address"]
    );
    assert_eq!(odd("help＠bank.example", "x@y.example"), ["other-address"]);
    assert_eq!(
        odd("Bank", "help@bаnk.example"),
        ["odd-domain"],
        "a Cyrillic letter"
    );
    assert_eq!(odd("Bank", "help@xn--bnk-5cd.example"), ["odd-domain"]);
    let other = [person("", "x@elsewhere.example")];
    assert_eq!(
        oddities(&person("Ana", "ana@x.org"), &other),
        ["other-reply"]
    );
}

#[test]
fn names_of_files() {
    let all = [
        ("a.pdf", "a.pdf"),
        ("../../etc/passwd", "passwd"),
        ("C:\\Windows\\a.txt", "a.txt"),
        (".bashrc", "bashrc"),
        ("..", "Attachment.png"),
        ("", "Attachment.png"),
        ("/", "Attachment.png"),
        ("a\u{202e}gpj.exe", "agpj.exe"),
        ("photo.jpg          .exe", "photo.jpg .exe"),
        ("a\0b\nc.txt", "ab c.txt"),
        ("-rf", "rf"),
    ];
    for (name, wanted) in all {
        assert_eq!(file_name(name, "image/png"), wanted, "{name:?}");
    }
    let long = file_name(&("ü".repeat(300) + ".pdf"), "application/pdf");
    assert!(long.len() < 160 && long.ends_with(".pdf"), "{long}");
}

#[test]
fn params() {
    let get = |text: &str, name: &str| Value::parse(text).get(name).map(str::to_owned);
    assert_eq!(
        get("text/plain; CHARSET=\"utf-8\"", "charset").unwrap(),
        "utf-8"
    );
    assert_eq!(
        get("a/b; name=\"x;y=\\\"z\\\"\"; b=c", "name").unwrap(),
        "x;y=\"z\""
    );
    let split = "attachment; filename*1*=%AC.pdf; filename*0*=utf-8''a%E2%82; filename=no.pdf";
    assert_eq!(get(split, "filename").unwrap(), "a€.pdf");
    assert_eq!(
        get("a/b; name*0=x; name*1=\"y z\"", "name").unwrap(),
        "xy z"
    );
    assert_eq!(
        get("a/b; name=\"=?utf-8?Q?=C3=A9.txt?=\"", "name").unwrap(),
        "é.txt"
    );
    assert_eq!(get("a/b; =; ;; x", "x"), None);
    assert_eq!(Value::parse("").main, "");
}

const MIXED: &str = "From: a@x.org
Content-Type: multipart/mixed; boundary=\"out er\"

ignored
--out er
Content-Type: multipart/alternative; boundary=in

--in
Content-Type: text/plain; charset=utf-8

Hello =
--in
Content-Type: multipart/related; boundary=rel

--rel
Content-Type: text/html

<b>Hello</b><img src=\"cid:p@x\">
--rel
Content-Type: image/png; name=p.png
Content-ID: <p@x>
Content-Transfer-Encoding: base64

aGk=
--rel--
--in--
--out er
Content-Type: application/pdf
Content-Disposition: attachment; filename=\"../a.pdf\"
Content-Transfer-Encoding: base64

aGVs
bG8=
--out er
Content-Type: application/pgp-signature

x
--out er--
after
";

#[test]
fn parts() {
    let mail = read(MIXED);
    assert_eq!(mail.text, "Hello =");
    assert_eq!(
        mail.html.as_deref(),
        Some("<b>Hello</b><img src=\"data:image/png;base64,aGk=\">")
    );
    let names: Vec<_> = mail
        .attachments
        .iter()
        .map(|a| (&*a.name, a.size, a.is_inline))
        .collect();
    assert_eq!(names, [("p.png", 2, true), ("a.pdf", 5, false)]);
    let (file, content) = Message::file(MIXED.as_bytes(), 1).unwrap();
    assert_eq!(
        (&*file.kind, &content[..]),
        ("application/pdf", &b"hello"[..])
    );
    assert!(Message::file(MIXED.as_bytes(), 2).is_none());
}

#[test]
fn only_a_page() {
    let mail = read(
        "Content-Type: text/html; charset=iso-8859-1\nContent-Transfer-Encoding: quoted-printable\n\n<p>caf=E9</p>",
    );
    assert_eq!(
        (&*mail.text, mail.html.as_deref()),
        ("café", Some("<p>café</p>"))
    );
    let mail = Message::read(b"Content-Type: text/html\n\n<meta charset=\"windows-1251\">\xcf\xf0");
    assert_eq!(mail.text, "Пр");
}

#[test]
fn a_page_and_a_text_below() {
    let mail = read(
        "Content-Type: multipart/mixed; boundary=x\n\n--x\nContent-Type: text/html\n\n<b>a</b>\n--x\n\n\
         footer <c>\n--x--\n",
    );
    assert_eq!(mail.text, "a\n\nfooter <c>");
    assert!(mail.html.unwrap().ends_with("footer &lt;c&gt;</div>"));
}

#[test]
fn broken_ones() {
    // There is no end, the boundary is missing, or there is nothing at all.
    let cut = read("Content-Type: multipart/mixed; boundary=x\n\n--x\n\nhello\nwor");
    assert_eq!(cut.text, "hello\nwor");
    assert_eq!(read("Content-Type: multipart/mixed\n\nhello").text, "hello");
    assert_eq!(
        read("Content-Type: multipart/mixed; boundary=x\n\nhello").text,
        "hello"
    );
    assert_eq!(read("Content-Type: nonsense\n\nhello").text, "hello");
    assert_eq!(read("").text, "");
    assert_eq!(read("\n\n\n").text, "");
    let mail = read("Content-Type: text/plain; format=flowed\n\na \nb\n");
    assert_eq!(mail.text, "a b");
}

#[test]
fn a_mail_in_a_mail() {
    let mail = read(
        "Content-Type: multipart/mixed; boundary=x\n\n--x\nContent-Type: message/rfc822\n\n\
         Subject: a/b\n\ninside\n--x--\n",
    );
    assert_eq!((&*mail.text, &*mail.attachments[0].name), ("", "a-b.eml"));
}

#[test]
fn encrypted() {
    let mail = read(
        "Content-Type: multipart/encrypted; boundary=x\n\n--x\nContent-Type: application/pgp-encrypted\n\n\
         Version: 1\n--x--\n",
    );
    assert!(mail.is_encrypted);
}

#[test]
fn bombs() {
    // Each is in the one before it.
    let mut deep = String::new();
    for i in 0..5000 {
        deep += &format!("Content-Type: multipart/mixed; boundary=b{i}\n\n--b{i}\n");
    }
    assert!(count(&Part::parse(deep.as_bytes())) <= DEEPEST + 2);
    let wide = "--x\n\na\n".repeat(100_000);
    let wide = format!("Content-Type: multipart/mixed; boundary=x\n\n{wide}");
    assert!(count(&Part::parse(wide.as_bytes())) <= MOST_PARTS + 1);
    let headers = "a: b\n".repeat(100_000);
    assert_eq!(Headers::parse(headers.as_bytes()).0.0.len(), MOST_HEADERS);
    // The same picture many times
    let page = "<img src=\"cid:p\">".repeat(50_000);
    let data = "QUJD".repeat(20_000);
    let mail = Message::read(
        format!(
            "Content-Type: multipart/related; boundary=x\n\n--x\nContent-Type: text/html\n\n{page}\n--x\n\
             Content-Type: image/png\nContent-ID: <p>\nContent-Transfer-Encoding: base64\n\n{data}\n--x--"
        )
        .as_bytes(),
    );
    assert!(mail.html.unwrap().len() < MOST_PICTURES + (2 << 20));
}
