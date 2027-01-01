//! Hands mail to a server that sends it on (RFC 5321 and 6409).

use byo_kit::tr;
use std::io::{self, BufRead, BufReader, ErrorKind, Read, Write};

use zeroize::Zeroizing;

use crate::imap::Progress;
use crate::net::{self, Security, Server, Stopper, Stream, Trouble};

const LONGEST_LINE: u64 = 4096;
const MOST_LINES: usize = 200;

type Result<T> = std::result::Result<T, Trouble>;

/// Who a mail is from and to, for the servers
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Envelope {
    pub from: String,
    pub to: Vec<String>,
}

/// How sending went
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// It can be tried again.
    Later(Trouble),
    /// It won't work next time, either.
    Never(String),
    /// The connection ended after all of it was there, but before the server has said that it has it.
    /// If it was sent again, it could arrive twice.
    Unsure,
}

impl From<Trouble> for Failure {
    fn from(trouble: Trouble) -> Self {
        Self::Later(trouble)
    }
}

struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        crate::codec::line(&self.lines.join(" "), 300)
    }

    fn is_good(&self) -> bool {
        (200..400).contains(&self.code)
    }

    /// The server says no, for now or for good.
    fn failure(&self) -> Failure {
        let said = tr!("The server responded: {answer}", answer = self.text());
        match self.code {
            500..600 => Failure::Never(said),
            _ => Failure::Later(Trouble::Refused(self.text())),
        }
    }
}

pub struct Client<S: Read + Write> {
    stream: BufReader<S>,
    can: Vec<String>,
    /// Told how much of a mail has gone: so many bytes of so many
    pub progress: Option<Progress>,
}

impl Client<Stream> {
    pub fn connect(server: &Server, name: &str, password: &str, stopper: &Stopper) -> Result<Self> {
        let mut client = Client::new(net::connect(server, stopper)?)?;
        if server.security == Security::StartTls {
            client = client.start_tls(server)?;
        }
        client.log_in(name, password)?;
        Ok(client)
    }

    fn start_tls(mut self, server: &Server) -> Result<Self> {
        if !self.can("STARTTLS") {
            return Err(Trouble::Offline(tr!(
                "{server} doesn’t offer encryption on port {port}.",
                server = server.host,
                port = server.port
            )));
        }
        let reply = self.ask("STARTTLS")?;
        if reply.code != 220 {
            return Err(Trouble::Refused(reply.text()));
        }
        // Whatever came with the answer wasn't encrypted, so anyone could have put it there.
        if !self.stream.buffer().is_empty() {
            return Err(Trouble::Broken(
                "data arrived before encryption started".into(),
            ));
        }
        let Stream::Plain(stream) = self.stream.into_inner() else {
            return Err(Trouble::Broken(
                "the connection is already encrypted".into(),
            ));
        };
        let mut client = Self {
            stream: BufReader::new(net::encrypt(stream, server)?),
            can: Vec::new(),
            progress: None,
        };
        client.greet()?;
        Ok(client)
    }
}

impl<S: Read + Write> Client<S> {
    pub fn new(stream: S) -> Result<Self> {
        let mut client = Self {
            stream: BufReader::new(stream),
            can: Vec::new(),
            progress: None,
        };
        let reply = client.reply()?;
        if reply.code != 220 {
            return Err(Trouble::Offline(reply.text()));
        }
        client.greet()?;
        Ok(client)
    }

    fn reply(&mut self) -> Result<Reply> {
        let mut lines = Vec::new();
        let mut code = None;
        loop {
            let mut line = Vec::new();
            (&mut self.stream)
                .take(LONGEST_LINE)
                .read_until(b'\n', &mut line)?;
            if line.is_empty() {
                return Err(io::Error::from(ErrorKind::UnexpectedEof).into());
            }
            let line = String::from_utf8_lossy(line.trim_ascii_end()).into_owned();
            let number: Option<u16> = line.get(..3).and_then(|n| n.parse().ok());
            let rest = line.get(3..).unwrap_or_default();
            let is_same = code.is_none_or(|c| Some(c) == number);
            let is_last = !rest.starts_with('-');
            let is_fine = rest.is_empty() || rest.starts_with(['-', ' ']);
            let Some(number) = number.filter(|n| (200..600).contains(n) && is_same && is_fine)
            else {
                return Err(Trouble::Broken("it isn’t a mail server".into()));
            };
            code = Some(number);
            lines.push(rest.get(1..).unwrap_or_default().to_owned());
            if is_last {
                return Ok(Reply {
                    code: number,
                    lines,
                });
            }
            if lines.len() > MOST_LINES {
                return Err(Trouble::Broken("a response doesn’t end".into()));
            }
        }
    }

    fn write(&mut self, data: &[u8]) -> Result<()> {
        let stream = self.stream.get_mut();
        Ok(stream.write_all(data).and_then(|()| stream.flush())?)
    }

    fn ask(&mut self, line: &str) -> Result<Reply> {
        let line = Zeroizing::new(format!("{line}\r\n"));
        self.write(line.as_bytes())?;
        self.reply()
    }

    fn greet(&mut self) -> Result<()> {
        // The name of this computer is nobody's business.
        let reply = self.ask("EHLO [127.0.0.1]")?;
        if !reply.is_good() {
            return Err(Trouble::Refused(reply.text()));
        }
        let lines = reply.lines.iter().skip(1);
        self.can = lines.map(|l| l.trim().to_ascii_uppercase()).collect();
        Ok(())
    }

    fn can(&self, what: &str) -> bool {
        let mut all = self.can.iter();
        all.any(|c| c.split(' ').next() == Some(what))
    }

    fn can_log_in(&self, how: &str) -> bool {
        // Some very old ones write `AUTH=LOGIN`.
        let all = self.can.iter().filter(|c| c.starts_with("AUTH"));
        let mut words = all.flat_map(|c| c.split([' ', '='])).skip(1);
        words.any(|w| w == how)
    }

    pub fn log_in(&mut self, name: &str, password: &str) -> Result<()> {
        let encode = |text: &str| Zeroizing::new(byo_kit::out::base64(text.as_bytes()));
        let reply = if self.can_log_in("PLAIN") {
            let both = Zeroizing::new(format!("\0{name}\0{password}"));
            self.ask(&Zeroizing::new(format!("AUTH PLAIN {}", *encode(&both))))?
        } else if self.can_log_in("LOGIN") {
            let mut reply = self.ask("AUTH LOGIN")?;
            for text in [name, password] {
                if reply.code == 334 {
                    reply = self.ask(&encode(text))?;
                }
            }
            reply
        } else {
            return Err(Trouble::Login(
                tr!("it doesn’t allow sign-in with a password").into(),
            ));
        };
        match reply.code {
            200..300 => Ok(()),
            // Too many connections, for example
            400..500 => Err(Trouble::Offline(reply.text())),
            _ => Err(Trouble::Login(reply.text())),
        }
    }

    /// Hand over one mail. Its lines end with `\r\n`.
    pub fn send(&mut self, envelope: &Envelope, data: &[u8]) -> std::result::Result<(), Failure> {
        let size = self.can.iter().find_map(|c| c.strip_prefix("SIZE "));
        let largest: usize = size.and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        if largest > 0 && data.len() > largest {
            let limit = largest.div_ceil(1_000_000);
            return Err(Failure::Never(tr!(
                "This message is too large. The server accepts messages of up to {limit} MB.",
                limit
            )));
        }
        let mut people = envelope.to.iter().chain([&envelope.from]);
        let is_ascii = people.all(|a| a.is_ascii()) && data.is_ascii();
        let mut more = String::new();
        if size.is_some() {
            more += &format!(" SIZE={}", data.len());
        }
        if !is_ascii {
            if !self.can("SMTPUTF8") {
                return Err(Failure::Never(
                    tr!("The server doesn’t support special characters in addresses.").into(),
                ));
            }
            more += " BODY=8BITMIME SMTPUTF8";
        }
        // Whoever has checked the addresses may have forgotten something.
        if !(envelope.to.iter().chain([&envelope.from])).all(|a| crate::mime::is_address(a)) {
            return Err(Failure::Never(
                tr!("One of the addresses isn’t valid.").into(),
            ));
        }
        self.expect(&format!("MAIL FROM:<{}>{more}", envelope.from), 250)?;
        for address in &envelope.to {
            let reply = self.ask(&format!("RCPT TO:<{address}>"))?;
            if !matches!(reply.code, 250 | 251) {
                // Nobody gets it unless all do, so that it isn't unclear who has it.
                return Err(match reply.failure() {
                    Failure::Never(said) => Failure::Never(format!("{address}: {said}")),
                    other => other,
                });
            }
        }
        self.expect("DATA", 354)?;
        let data = stuff(data);
        let mut done = 0;
        for part in data.chunks(64 << 10) {
            let is_last = done + part.len() == data.len();
            if let Err(e) = self.write(part) {
                // Some of it can arrive although it fails, and with the end, that is all.
                return Err(if is_last { Failure::Unsure } else { e.into() });
            }
            done += part.len();
            if let Some(progress) = &mut self.progress {
                progress(done as u64, data.len() as u64);
            }
        }
        match self.reply() {
            Ok(reply) if reply.code == 250 => {
                // It has it, whatever comes now.
                let _ = self.write(b"QUIT\r\n");
                Ok(())
            }
            Ok(reply) => Err(reply.failure()),
            Err(_) => Err(Failure::Unsure),
        }
    }

    fn expect(&mut self, line: &str, code: u16) -> std::result::Result<(), Failure> {
        let reply = self.ask(line)?;
        match reply.code == code {
            true => Ok(()),
            false => Err(reply.failure()),
        }
    }
}

/// A line with only a dot is the end, so those in the mail get another one.
fn stuff(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 100);
    for line in data.split_inclusive(|b| *b == b'\n') {
        if line.starts_with(b".") {
            out.push(b'.');
        }
        out.extend(line);
    }
    if !out.ends_with(b"\r\n") {
        out.extend(b"\r\n");
    }
    out.extend(b".\r\n");
    out
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// A server that answers what it is told to, line by line, and keeps what it gets
    struct Script {
        answers: Vec<&'static str>,
        out: Vec<u8>,
        got: Rc<RefCell<String>>,
        is_reading: bool,
    }

    impl Read for Script {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            let count = buffer.len().min(self.out.len());
            buffer[..count].copy_from_slice(&self.out[..count]);
            self.out.drain(..count);
            Ok(count)
        }
    }

    impl Write for Script {
        fn write(&mut self, data: &[u8]) -> io::Result<usize> {
            let text = String::from_utf8_lossy(data);
            *self.got.borrow_mut() += &text;
            if (!self.is_reading || text.ends_with("\r\n.\r\n")) && !self.answers.is_empty() {
                let answer = self.answers.remove(0);
                self.is_reading = answer.starts_with("354");
                self.out.extend(answer.replace('\n', "\r\n").bytes());
            }
            Ok(data.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    fn client(answers: &[&'static str]) -> (Result<Client<Script>>, Rc<RefCell<String>>) {
        let got = Rc::new(RefCell::new(String::new()));
        let script = Script {
            answers: answers[1..].to_vec(),
            out: answers[0].replace('\n', "\r\n").into_bytes(),
            got: got.clone(),
            is_reading: false,
        };
        (Client::new(script), got)
    }

    fn envelope(to: &[&str]) -> Envelope {
        Envelope {
            from: "ana@x.org".into(),
            to: to.iter().map(|t| (*t).to_owned()).collect(),
        }
    }

    const HELLO: &str = "250-hi\n250-SIZE 1000\n250-AUTH LOGIN PLAIN\n250 8BITMIME\n";

    #[test]
    fn a_mail() {
        let (client, got) = client(&[
            "220-hi\n220 there\n",
            HELLO,
            "235 in\n",
            "250 ok\n",
            "250 ok\n",
            "251 ok\n",
            "354 go\n",
            "250 sent\n",
        ]);
        let mut client = client.unwrap();
        client.log_in("ana", "x").unwrap();
        let mail = b"A: b\r\n\r\n.\r\n..x\r\nend";
        assert_eq!(
            client.send(&envelope(&["bo@x.org", "cy@x.org"]), mail),
            Ok(())
        );
        assert_eq!(
            *got.borrow(),
            "EHLO [127.0.0.1]\r\nAUTH PLAIN AGFuYQB4\r\nMAIL FROM:<ana@x.org> SIZE=19\r\n\
             RCPT TO:<bo@x.org>\r\nRCPT TO:<cy@x.org>\r\nDATA\r\n\
             A: b\r\n\r\n..\r\n...x\r\nend\r\n.\r\nQUIT\r\n"
        );
    }

    #[test]
    fn logging_in() {
        let (one, got) = client(&[
            "220 hi\n",
            "250-hi\n250 AUTH=LOGIN\n",
            "334 VXNlcm5hbWU6\n",
            "334 UGFzc3dvcmQ6\n",
            "535 5.7.8 No\n",
        ]);
        let error = one.unwrap().log_in("ana", "x");
        assert_eq!(error, Err(Trouble::Login("5.7.8 No".into())));
        assert!(got.borrow().ends_with("AUTH LOGIN\r\nYW5h\r\neA==\r\n"));
        // Nothing secret is said to someone who doesn't take it.
        let (none, got) = client(&["220 hi\n", "250 hi\n"]);
        assert!(matches!(
            none.unwrap().log_in("ana", "x"),
            Err(Trouble::Login(_))
        ));
        assert_eq!(*got.borrow(), "EHLO [127.0.0.1]\r\n");
    }

    #[test]
    fn refused() {
        let send = |answers: &[&'static str], to: &str, mail: &[u8]| {
            let all: Vec<_> = ["220 hi\n", HELLO].iter().chain(answers).copied().collect();
            let (one, _) = client(&all);
            one.unwrap().send(&envelope(&[to]), mail)
        };
        let never = |result| match result {
            Err(Failure::Never(why)) => why,
            other => panic!("{other:?}"),
        };
        let gone = send(&["250 ok\n", "550 5.1.1 Nobody\n"], "bo@x.org", b"");
        assert_eq!(never(gone), "bo@x.org: The server responded: 5.1.1 Nobody");
        let busy = send(&["250 ok\n", "451 busy\n"], "bo@x.org", b"");
        assert_eq!(busy, Err(Failure::Later(Trouble::Refused("busy".into()))));
        assert!(never(send(&[], "bo@x.org", &[b'x'; 1001])).contains("up to 1 MB"));
        assert!(never(send(&[], "bö@x.org", b"")).contains("special characters"));
        assert!(never(send(&[], "bo@x.org>\r\nRCPT TO:<cy@x.org", b"")).contains("addresses"));
        // The connection ends once all of it is there.
        let gone = send(&["250 ok\n", "250 ok\n", "354 go\n"], "bo@x.org", b"x");
        assert_eq!(gone, Err(Failure::Unsure));
        let early = send(&["250 ok\n"], "bo@x.org", b"x");
        assert!(matches!(early, Err(Failure::Later(Trouble::Offline(_)))));
    }

    #[test]
    fn others() {
        for bad in [
            "* OK IMAP\n",
            "",
            "2\n",
            "220-a\n221 b\n",
            "999 x\n",
            "220x\n",
        ] {
            assert!(client(&[bad]).0.is_err(), "{bad}");
        }
        let endless: &'static str = Box::leak("220-a\n".repeat(1000).into_boxed_str());
        assert!(client(&[endless]).0.is_err());
    }
}
