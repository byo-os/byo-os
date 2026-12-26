//! A server with a few mails in it, to try the mail client without an account:
//!
//! ```sh
//! cargo run -p byo-mail --example test-server
//! ```
//!
//! It says what to enter. Everything is only in memory. What is sent to `ana@localhost` arrives there, and
//! what is sent to anyone else goes nowhere. Each line that is typed into the terminal is a new mail.

#[path = "../src/test_server.rs"]
mod test_server;

use std::io::BufRead;

use test_server::Server;

const ADDRESS: &str = "ana@localhost";
const PASSWORD: &str = "test";

fn mail(from: &str, subject: &str, id: &str, more: &str, text: &str) -> String {
    format!(
        "Date: Thu, 24 Dec 2026 11:00:00 +0000\nFrom: {from}\nTo: Ana Silva <{ADDRESS}>\nSubject: {subject}\n\
         Message-ID: <{id}@example.org>\nMIME-Version: 1.0\n{more}\n{text}\n"
    )
}

const PLAIN: &str = "Content-Type: text/plain; charset=utf-8\n";

const PAGE: &str = r#"<html><body style="font-family: sans-serif"><h2>Winter sale</h2>
<p>All <b>gloves</b> are cheaper this week. <a href="https://shop.example.com/gloves?from=mail">Look at them</a>.</p>
<img src="https://tracker.example.com/pixel.gif?who=ana" width="600" height="200" alt="A pair of gloves">
<p style="color: gray">You get this because you once bought a hat.</p></body></html>"#;

fn fill(server: &Server) {
    let bo = "Bo Lund <bo@example.org>";
    let first =
        "Hi Ana,\n\nshall we meet on Friday at 5? The café at the station has\ngood cake.\n\nBo\n";
    server.deliver(
        "INBOX",
        &["\\Seen"],
        &mail(bo, "Friday", "f1", PLAIN, first),
    );
    let answer = "In-Reply-To: <f1@example.org>\nReferences: <f1@example.org>\n";
    let own = mail(
        "Ana Silva <ana@localhost>",
        "Re: Friday",
        "f2",
        &format!("{answer}{PLAIN}"),
        "On 24 December, Bo Lund wrote:\n> shall we meet on Friday at 5?\n\nYes! See you there.\n",
    );
    server.deliver("Sent", &["\\Seen"], &own);
    let answer = "In-Reply-To: <f2@example.org>\nReferences: <f1@example.org> <f2@example.org>\n";
    let last = "Great. I’ll bring the photos: https://example.org/photos\n\n> Yes! See you there.\n\n-- \nBo\n";
    server.deliver(
        "INBOX",
        &[],
        &mail(bo, "Re: Friday", "f3", &format!("{answer}{PLAIN}"), last),
    );
    let page = "Content-Type: text/html; charset=utf-8\n";
    server.deliver(
        "INBOX",
        &[],
        &mail(
            "Shop <news@shop.example.com>",
            "Winter sale",
            "s1",
            page,
            PAGE,
        ),
    );
    let odd = "\"service@bank.example.com\" <x92@mailer.example.net>";
    server.deliver(
        "INBOX",
        &[],
        &mail(
            odd,
            "Your account will be closed",
            "o1",
            PLAIN,
            "Dear customer,\n\nplease log in within 24 hours: https://bank.example.net/login\n",
        ),
    );
    let mixed = "Content-Type: multipart/mixed; boundary=line\n";
    let parts = "--line\nContent-Type: text/plain; charset=utf-8\n\nHere is the plan, and a script that nobody should start.\n\
        --line\nContent-Type: text/csv; name=\"plan.csv\"\nContent-Disposition: attachment; filename=\"plan.csv\"\n\n\
        day,what\nFriday,cake\n\
        --line\nContent-Type: application/octet-stream\nContent-Disposition: attachment; filename=\"../../start.sh\"\n\n\
        #!/bin/sh\necho hello\n--line--\n";
    let cy = "=?utf-8?Q?Zo=C3=AB?= Roth <zoe@example.org>";
    server.deliver(
        "INBOX",
        &["\\Flagged"],
        &mail(cy, "The plan", "p1", mixed, parts),
    );
    for i in 1..=300 {
        let text = format!("This is number {i}, so that the list is long enough to scroll.\n");
        server.deliver(
            "Archive",
            &["\\Seen"],
            &mail(bo, &format!("Old news {i}"), &format!("a{i}"), PLAIN, &text),
        );
    }
}

fn main() -> std::io::Result<()> {
    let server = Server::start(ADDRESS, PASSWORD, 1143, 1025)?;
    fill(&server);
    println!("Add an account in Mail, and enter:");
    println!("  Address:   {ADDRESS}\n  Password:  {PASSWORD}");
    println!(
        "  Incoming:  localhost, port {}, no encryption",
        server.imap.port()
    );
    println!(
        "  Outgoing:  localhost, port {}, no encryption",
        server.smtp.port()
    );
    println!("\nType something to get a mail with it.");
    for (i, line) in std::io::stdin().lock().lines().enumerate() {
        let from = "Terminal <terminal@localhost>";
        server.deliver(
            "INBOX",
            &[],
            &mail(from, &line?, &format!("t{i}"), PLAIN, "This was typed."),
        );
    }
    // Without a terminal, it goes on until someone ends it.
    loop {
        std::thread::park();
    }
}
