//! What an answer to a mail begins with, or one that passes it on.

use byo_kit::tr;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::mime::{Headers, Message, Person};
use crate::plain;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum How {
    Reply,
    ReplyAll,
    Forward,
}

impl How {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "reply" => Some(Self::Reply),
            "reply-all" => Some(Self::ReplyAll),
            "forward" => Some(Self::Forward),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Start {
    pub to: String,
    pub cc: String,
    pub subject: String,
    pub text: String,
    pub answers: Option<String>,
    pub references: Vec<String>,
}

/// What programs in several languages put in front of a subject
const PREFIXES: [&str; 12] = [
    "re:", "aw:", "fw:", "fwd:", "wg:", "tr:", "rv:", "res:", "enc:", "antw:", "sv:", "vs:",
];

/// The subject itself, without any `Re: Fwd: AW:` before it
pub fn bare(subject: &str) -> &str {
    let mut rest = subject.trim();
    loop {
        let next = PREFIXES.iter().find_map(|prefix| {
            let start = rest.get(..prefix.len())?;
            let is_it = start.eq_ignore_ascii_case(prefix);
            is_it.then(|| rest[prefix.len()..].trim_start())
        });
        match next {
            Some(next) => rest = next,
            None => return rest,
        }
    }
}

fn show(people: &[Person]) -> String {
    people
        .iter()
        .map(Person::show)
        .collect::<Vec<_>>()
        .join(", ")
}

/// All of them once, without some
fn without(people: Vec<Person>, others: &[Person]) -> Vec<Person> {
    let mut all: Vec<Person> = Vec::new();
    for person in people {
        let is_there = |p: &Person| p.is(&person.address);
        if !person.address.is_empty() && !others.iter().any(is_there) && !all.iter().any(is_there) {
            all.push(person);
        }
    }
    all
}

fn when(date: Option<Timestamp>) -> String {
    let date = date.map(|d| d.to_zoned(TimeZone::system()));
    date.map_or(String::new(), |d| {
        byo_kit::formats::time(&d, "%-d %B %Y at %H:%M")
    })
}

/// `own` are all addresses of the person who answers.
pub fn begin(how: How, headers: &Headers, mail: &Message, own: &[Person]) -> Start {
    let from = headers.people("from");
    let subject = headers.text("subject", 1000);
    let subject = bare(&subject);
    let id = headers.ids("message-id").into_iter().next();
    let who = from
        .first()
        .map(|p| p.title().to_owned())
        .unwrap_or_default();
    let date = when(headers.date());
    if how == How::Forward {
        let mut text = format!("\n\n-------- {} --------\n", tr!("Forwarded message"));
        for (name, value) in [
            // Translators: Who sent an email, in front of the name
            (tr!("From"), show(&from)),
            (tr!("Date"), date),
            (tr!("Subject"), headers.text("subject", 1000)),
            // Translators: The people who get an email
            (tr!("To"), show(&headers.people("to"))),
            (tr!("Cc"), show(&headers.people("cc"))),
        ] {
            if !value.is_empty() {
                text += &format!("{name}: {value}\n");
            }
        }
        return Start {
            // Not translated, as programs for mail look for this, and for “Re:”.
            subject: format!("Fwd: {subject}"),
            text: format!("{text}\n{}\n", mail.text),
            references: id.into_iter().collect(),
            ..Start::default()
        };
    }
    let is_ours = |p: &Person| own.iter().any(|o| o.is(&p.address));
    let mut to = headers.people("reply-to");
    if to.is_empty() {
        to = from.clone();
    }
    // Whoever answers their own mail means those who got it.
    if from.iter().all(is_ours) && !from.is_empty() {
        to = headers.people("to");
    }
    let mut cc = Vec::new();
    if how == How::ReplyAll {
        to.extend(headers.people("to"));
        cc = headers.people("cc");
    }
    let mut people = without(to.clone(), own);
    if people.is_empty() {
        people = without(to, &[]);
    }
    let own_and_people: Vec<_> = own.iter().chain(&people).cloned().collect();
    let cc = without(cc, &own_and_people);
    let mut references = headers.ids("references");
    if references.is_empty() {
        references = headers.ids("in-reply-to");
    }
    references.extend(id.clone());
    // The first one and the last ones are what matters.
    if references.len() > 20 {
        references.drain(1..references.len() - 19);
    }
    // Translators: Above the text of the message that is answered
    let start = match date.is_empty() {
        true => tr!("{who} wrote:", who),
        false => tr!("On {date}, {who} wrote:", date, who),
    };
    let quoted = plain::quote(plain::without_signature(&mail.text));
    Start {
        to: show(&people),
        cc: show(&cc),
        subject: format!("Re: {subject}"),
        text: format!("\n\n{start}\n{quoted}\n"),
        answers: id,
        references,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "From: Bo <bo@x.org>\r\nTo: Ana <ana@x.org>, Cy <cy@x.org>\r\n\
        Cc: Di <di@x.org>, BO@x.org\r\nSubject: AW: re: Tea\r\nMessage-ID: <2@x>\r\n\
        References: <1@x>\r\n\r\nAt 5?\r\n> why\r\n-- \r\nBo\r\n";

    fn start(how: How, mail: &str) -> Start {
        let own = crate::mime::people("Ana <ana@x.org>, ana@home.org");
        let (headers, _) = Headers::parse(mail.as_bytes());
        begin(how, &headers, &Message::read(mail.as_bytes()), &own)
    }

    #[test]
    fn answers() {
        let one = start(How::Reply, MAIL);
        assert_eq!((&*one.to, &*one.cc), ("Bo <bo@x.org>", ""));
        assert_eq!(one.subject, "Re: Tea");
        assert_eq!(one.text, "\n\nBo wrote:\n> At 5?\n>> why\n");
        assert_eq!(one.answers.as_deref(), Some("2@x"));
        assert_eq!(one.references, ["1@x", "2@x"]);
        let all = start(How::ReplyAll, MAIL);
        assert_eq!(
            (&*all.to, &*all.cc),
            ("Bo <bo@x.org>, Cy <cy@x.org>", "Di <di@x.org>")
        );
        let list = MAIL.replace("Subject", "Reply-To: list@x.org\r\nSubject");
        assert_eq!(start(How::Reply, &list).to, "list@x.org");
        // One's own
        let own = MAIL.replace("From: Bo <bo@x.org>", "From: ana@home.org");
        assert_eq!(start(How::Reply, &own).to, "Cy <cy@x.org>");
    }

    #[test]
    fn passing_on() {
        let one = start(How::Forward, MAIL);
        assert_eq!(
            (&*one.to, &*one.subject, one.answers),
            ("", "Fwd: Tea", None)
        );
        assert!(
            one.text
                .contains("From: Bo <bo@x.org>\nSubject: AW: re: Tea\nTo: Ana")
        );
        assert!(one.text.contains("\n\nAt 5?\n> why\n"));
    }

    #[test]
    fn subjects() {
        assert_eq!(bare(" Re: RE:Fwd: x"), "x");
        assert_eq!(bare("Return: x"), "Return: x");
        assert_eq!(bare("é"), "é");
        assert_eq!(bare("Re:"), "");
    }
}
