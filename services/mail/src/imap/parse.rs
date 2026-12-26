//! What an IMAP server says (RFC 3501 and 9051), as far as we need it.
//!
//! The server isn't trusted. Whatever doesn't look exactly as it should is an error, and the connection
//! ends. What is only unknown is skipped, as servers may say more than one has asked for.

/// How many lists can be in each other
const DEEPEST: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Ok,
    No,
    Bad,
    /// The connection ends.
    Bye,
    /// Nobody has to log in.
    Preauth,
}

/// What can be in brackets after a [`Status`], for programs
#[derive(Debug, Clone, PartialEq)]
pub enum Code {
    Capability(Vec<String>),
    UidValidity(u32),
    UidNext(u32),
    HighestModSeq(u64),
    /// Where messages were copied to: those that they were, and those that they are now
    CopyUid(u32, Vec<u32>, Vec<u32>),
    AppendUid(u32, u32),
    /// Any other one, in large letters
    Other(String),
}

/// A folder
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listed {
    /// Such as `\Sent`, in small letters
    pub flags: Vec<String>,
    pub separator: Option<char>,
    /// As the server writes it
    pub name: String,
}

/// What there is to know about a message
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fetched {
    pub uid: Option<u32>,
    pub flags: Option<Vec<String>>,
    pub date: Option<String>,
    pub size: Option<u32>,
    pub modseq: Option<u64>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Data {
    Status(Status, Option<Code>, String),
    Capability(Vec<String>),
    List(Listed),
    Search(Vec<u32>),
    Exists(u32),
    Expunge(u32),
    Fetch(Fetched),
    /// Messages that are gone, as ranges
    Vanished(Vec<(u32, u32)>),
    /// Something that we don't need
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Response {
    Tagged {
        tag: String,
        status: Status,
        code: Option<Code>,
        text: String,
    },
    /// It waits for the rest of a command.
    Continue(String),
    Untagged(Data),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Mistake(pub &'static str);

type Result<T> = std::result::Result<T, Mistake>;

fn wrong<T>(what: &'static str) -> Result<T> {
    Err(Mistake(what))
}

/// How long the literal is that a line ends with: `{12}`. The text of a status can end like that, too, so
/// there it isn't one.
pub fn literal_of(line: &[u8], is_first: bool) -> Option<u64> {
    if is_first && is_status(line) {
        return None;
    }
    let inside = line.strip_suffix(b"}")?;
    let open = inside.iter().rposition(|b| *b == b'{')?;
    let digits = &inside[open + 1..];
    // Servers may say that they don't wait.
    let digits = digits.strip_suffix(b"+").unwrap_or(digits);
    let is_number =
        !digits.is_empty() && digits.len() < 19 && digits.iter().all(u8::is_ascii_digit);
    let number = is_number.then(|| std::str::from_utf8(digits).ok());
    number.flatten()?.parse().ok()
}

fn is_status(line: &[u8]) -> bool {
    if line.starts_with(b"+") {
        return true;
    }
    let mut words = line.split(|b| *b == b' ').skip(1);
    let word = words.next().unwrap_or_default();
    [&b"OK"[..], b"NO", b"BAD", b"BYE", b"PREAUTH"]
        .iter()
        .any(|s| word.eq_ignore_ascii_case(s))
}

struct Parser<'a> {
    rest: &'a [u8],
}

fn is_atom(byte: u8) -> bool {
    byte > b' ' && byte < 0x7f && !b"(){%*\"\\".contains(&byte)
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    fn take(&mut self, count: usize) -> &'a [u8] {
        let (taken, rest) = self.rest.split_at(count.min(self.rest.len()));
        self.rest = rest;
        taken
    }

    fn eat(&mut self, byte: u8) -> bool {
        let is_it = self.peek() == Some(byte);
        if is_it {
            self.take(1);
        }
        is_it
    }

    fn expect(&mut self, byte: u8, what: &'static str) -> Result<()> {
        match self.eat(byte) {
            true => Ok(()),
            false => wrong(what),
        }
    }

    fn space(&mut self) -> Result<()> {
        self.expect(b' ', "a space is missing")
    }

    fn take_while(&mut self, is_it: impl Fn(u8) -> bool) -> &'a [u8] {
        let end = self.rest.iter().position(|b| !is_it(*b));
        self.take(end.unwrap_or(self.rest.len()))
    }

    /// Something without spaces, in ASCII
    fn atom(&mut self) -> Result<&'a str> {
        let atom = self.take_while(|b| is_atom(b) && b != b']');
        match std::str::from_utf8(atom) {
            Ok(atom) if !atom.is_empty() => Ok(atom),
            _ => wrong("a word is missing"),
        }
    }

    fn number<T: std::str::FromStr>(&mut self) -> Result<T> {
        let digits = self.take_while(|b| b.is_ascii_digit());
        let number = std::str::from_utf8(digits)
            .ok()
            .and_then(|d| d.parse().ok());
        number.ok_or(Mistake("a number is missing"))
    }

    fn quoted(&mut self) -> Result<Vec<u8>> {
        self.expect(b'"', "a text is missing")?;
        let mut out = Vec::new();
        loop {
            match self.take(1) {
                b"\"" => return Ok(out),
                b"\\" => match self.take(1) {
                    [byte @ (b'"' | b'\\')] => out.push(*byte),
                    _ => return wrong("a backslash is in front of nothing"),
                },
                [] | b"\r" | b"\n" => return wrong("a text has no end"),
                [byte, ..] => out.push(*byte),
            }
        }
    }

    fn literal(&mut self) -> Result<Vec<u8>> {
        self.expect(b'{', "a text is missing")?;
        let length: usize = self.number()?;
        self.eat(b'+');
        self.expect(b'}', "a length has no end")?;
        self.expect(b'\r', "a line has no end")?;
        self.expect(b'\n', "a line has no end")?;
        match length <= self.rest.len() {
            true => Ok(self.take(length).to_vec()),
            false => wrong("a text is too short"),
        }
    }

    fn string(&mut self) -> Result<Vec<u8>> {
        match self.peek() {
            Some(b'{') => self.literal(),
            _ => self.quoted(),
        }
    }

    /// Text, or nothing if that is what it says
    fn text_or_nil(&mut self) -> Result<Option<Vec<u8>>> {
        match self.peek() {
            Some(b'"' | b'{') => self.string().map(Some),
            _ => match self.atom()? {
                nil if nil.eq_ignore_ascii_case("nil") => Ok(None),
                _ => wrong("a text is missing"),
            },
        }
    }

    /// Text that needs no quotes if it is simple
    fn text(&mut self) -> Result<Vec<u8>> {
        match self.peek() {
            Some(b'"' | b'{') => self.string(),
            _ => {
                let atom = self.take_while(|b| is_atom(b) || b == b']' || b >= 0x80);
                match atom.is_empty() {
                    true => wrong("a text is missing"),
                    false => Ok(atom.to_vec()),
                }
            }
        }
    }

    fn list<T>(&mut self, mut one: impl FnMut(&mut Self) -> Result<T>) -> Result<Vec<T>> {
        self.expect(b'(', "a list is missing")?;
        let mut all = Vec::new();
        while !self.eat(b')') {
            if !all.is_empty() {
                self.space()?;
            }
            all.push(one(self)?);
        }
        Ok(all)
    }

    fn flag(&mut self) -> Result<String> {
        let start = if self.eat(b'\\') { "\\" } else { "" };
        // `\*` says that one can make up others.
        if !start.is_empty() && self.eat(b'*') {
            return Ok("\\*".into());
        }
        Ok(format!("{start}{}", self.atom()?).to_ascii_lowercase())
    }

    /// Whatever comes next
    fn skip(&mut self, depth: usize) -> Result<()> {
        match self.peek() {
            Some(b'(') if depth >= DEEPEST => wrong("there are too many lists in lists"),
            Some(b'(') => {
                self.take(1);
                while !self.eat(b')') {
                    // Some servers have two spaces, and lists of people have none.
                    while self.eat(b' ') {}
                    if self.eat(b')') {
                        break;
                    }
                    self.skip(depth + 1)?;
                }
                Ok(())
            }
            Some(b'"' | b'{') => self.string().map(|_| ()),
            Some(b'\\') => self.flag().map(|_| ()),
            _ => self.text().map(|_| ()),
        }
    }

    /// `1:3,5`
    fn ranges(&mut self) -> Result<Vec<(u32, u32)>> {
        let mut all = Vec::new();
        loop {
            let from: u32 = self.number()?;
            let to = if self.eat(b':') { self.number()? } else { from };
            all.push((from.min(to), from.max(to)));
            if !self.eat(b',') {
                return Ok(all);
            }
        }
    }

    /// The same, one by one. Nobody moves millions at once.
    fn numbers(&mut self) -> Result<Vec<u32>> {
        let mut all = Vec::new();
        for (from, to) in self.ranges()? {
            if (to - from) as usize + all.len() > 1_000_000 {
                return wrong("there are too many numbers");
            }
            all.extend(from..=to);
        }
        Ok(all)
    }

    fn capabilities(&mut self) -> Result<Vec<String>> {
        let mut all = Vec::new();
        while !self.rest.is_empty() && self.peek() != Some(b']') {
            if !self.eat(b' ') {
                all.push(self.atom()?.to_ascii_uppercase());
            }
        }
        Ok(all)
    }

    fn code(&mut self) -> Result<Code> {
        let name = self.atom()?.to_ascii_uppercase();
        let code = match &*name {
            "CAPABILITY" => Code::Capability(self.capabilities()?),
            "UIDVALIDITY" => {
                self.space()?;
                Code::UidValidity(self.number()?)
            }
            "UIDNEXT" => {
                self.space()?;
                Code::UidNext(self.number()?)
            }
            "HIGHESTMODSEQ" => {
                self.space()?;
                Code::HighestModSeq(self.number()?)
            }
            "COPYUID" => {
                self.space()?;
                let validity = self.number()?;
                self.space()?;
                let from = self.numbers()?;
                self.space()?;
                Code::CopyUid(validity, from, self.numbers()?)
            }
            "APPENDUID" => {
                self.space()?;
                let validity = self.number()?;
                self.space()?;
                Code::AppendUid(validity, self.number()?)
            }
            _ => {
                self.take_while(|b| b != b']');
                Code::Other(name)
            }
        };
        self.expect(b']', "a code has no end")?;
        Ok(code)
    }

    fn status(&mut self, word: &str) -> Option<Status> {
        Some(match &*word.to_ascii_uppercase() {
            "OK" => Status::Ok,
            "NO" => Status::No,
            "BAD" => Status::Bad,
            "BYE" => Status::Bye,
            "PREAUTH" => Status::Preauth,
            _ => return None,
        })
    }

    /// What comes after a status
    fn told(&mut self) -> Result<(Option<Code>, String)> {
        if !self.rest.is_empty() {
            self.space()?;
        }
        let code = match self.eat(b'[') {
            true => Some(self.code()?),
            false => None,
        };
        let text = String::from_utf8_lossy(self.rest);
        let text = crate::codec::line(&text, 300);
        self.rest = &[];
        Ok((code, text))
    }

    fn listed(&mut self) -> Result<Listed> {
        self.space()?;
        let flags = self.list(Self::flag)?;
        self.space()?;
        let separator = self.text_or_nil()?;
        let separator = separator.and_then(|s| s.first().map(|b| char::from(*b)));
        self.space()?;
        let name = self.text()?;
        // There can be more after it, which nobody has asked for.
        self.rest = &[];
        match String::from_utf8(name) {
            Ok(name) if !name.is_empty() && !name.contains(['\r', '\n', '\0']) => Ok(Listed {
                flags,
                separator,
                name,
            }),
            _ => wrong("a folder has a name that nobody can write"),
        }
    }

    fn fetched(&mut self) -> Result<Fetched> {
        let mut all = Fetched::default();
        self.space()?;
        self.list(|p| p.attribute(&mut all))?;
        Ok(all)
    }

    fn attribute(&mut self, all: &mut Fetched) -> Result<()> {
        let name = self.take_while(|b| is_atom(b) && b != b'[');
        let name = String::from_utf8_lossy(name).to_ascii_uppercase();
        if self.eat(b'[') {
            self.section()?;
            self.space()?;
            let body = self.text_or_nil()?;
            if name == "BODY" {
                all.body = Some(body.unwrap_or_default());
            }
            return Ok(());
        }
        self.space()?;
        match &*name {
            "UID" => all.uid = Some(self.number()?),
            "FLAGS" => all.flags = Some(self.list(Self::flag)?),
            "RFC822.SIZE" => all.size = Some(self.number::<u64>()?.try_into().unwrap_or(u32::MAX)),
            "INTERNALDATE" => {
                let date = self.quoted()?;
                all.date = Some(String::from_utf8_lossy(&date).trim().to_owned());
            }
            "MODSEQ" => {
                self.expect(b'(', "a list is missing")?;
                all.modseq = Some(self.number()?);
                self.expect(b')', "a list has no end")?;
            }
            "" => return wrong("a word is missing"),
            _ => self.skip(0)?,
        }
        Ok(())
    }

    /// `HEADER.FIELDS (DATE FROM)]<0>` after the bracket
    fn section(&mut self) -> Result<()> {
        while !self.eat(b']') {
            match self.peek() {
                None => return wrong("a section has no end"),
                Some(b'"' | b'{') => drop(self.string()?),
                Some(_) => drop(self.take(1)),
            }
        }
        if self.eat(b'<') {
            let _: u64 = self.number()?;
            self.expect(b'>', "a section has no end")?;
        }
        Ok(())
    }

    fn untagged(&mut self) -> Result<Data> {
        let word = self.atom()?;
        if word.bytes().all(|b| b.is_ascii_digit()) {
            let number = word.parse().or(wrong("a number is too large"))?;
            self.space()?;
            return Ok(match &*self.atom()?.to_ascii_uppercase() {
                "EXISTS" => Data::Exists(number),
                "EXPUNGE" => Data::Expunge(number),
                "FETCH" => Data::Fetch(self.fetched()?),
                _ => {
                    self.rest = &[];
                    Data::Other
                }
            });
        }
        if let Some(status) = self.status(word) {
            let (code, text) = self.told()?;
            return Ok(Data::Status(status, code, text));
        }
        Ok(match &*word.to_ascii_uppercase() {
            "CAPABILITY" => Data::Capability(self.capabilities()?),
            "LIST" => Data::List(self.listed()?),
            "SEARCH" => Data::Search(self.found()?),
            "VANISHED" => {
                self.space()?;
                if self.peek() == Some(b'(') {
                    self.list(Self::flag)?;
                    self.space()?;
                }
                Data::Vanished(self.ranges()?)
            }
            _ => {
                self.rest = &[];
                Data::Other
            }
        })
    }

    fn found(&mut self) -> Result<Vec<u32>> {
        let mut all = Vec::new();
        while self.eat(b' ') {
            match self.peek() {
                Some(b'0'..=b'9') => all.push(self.number()?),
                // How new they are
                Some(b'(') => self.skip(0)?,
                _ => {}
            }
        }
        Ok(all)
    }

    fn response(&mut self) -> Result<Response> {
        if self.eat(b'+') {
            self.eat(b' ');
            let text = String::from_utf8_lossy(self.rest).into_owned();
            self.rest = &[];
            return Ok(Response::Continue(text));
        }
        if self.eat(b'*') {
            self.space()?;
            return Ok(Response::Untagged(self.untagged()?));
        }
        let tag = self.atom()?.to_owned();
        self.space()?;
        let word = self.atom()?;
        let status = match self.status(word) {
            Some(status @ (Status::Ok | Status::No | Status::Bad)) => status,
            _ => return wrong("an answer says nothing"),
        };
        let (code, text) = self.told()?;
        Ok(Response::Tagged {
            tag,
            status,
            code,
            text,
        })
    }
}

/// Read one response, with all literals in it, but without the line break at its end.
pub fn response(data: &[u8]) -> Result<Response> {
    let mut parser = Parser { rest: data };
    let response = parser.response()?;
    // Some servers have a space there.
    parser.take_while(|b| b == b' ');
    match parser.rest.is_empty() {
        true => Ok(response),
        false => wrong("there is more than there should be"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(text: &str) -> Data {
        match response(text.as_bytes()) {
            Ok(Response::Untagged(data)) => data,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn texts(all: &[&str]) -> Vec<String> {
        all.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn answers() {
        let tagged = |status, code, text: &str| {
            Ok(Response::Tagged {
                tag: "a1".into(),
                status,
                code,
                text: text.into(),
            })
        };
        assert_eq!(response(b"a1 OK done"), tagged(Status::Ok, None, "done"));
        assert_eq!(response(b"a1 no"), tagged(Status::No, None, ""));
        let moved = Code::CopyUid(7, vec![1, 2, 3, 9], vec![4, 5, 6, 8]);
        assert_eq!(
            response(b"a1 OK [COPYUID 7 1:3,9 4:6,8] Done"),
            tagged(Status::Ok, Some(moved), "Done")
        );
        assert_eq!(
            response(b"a1 OK [APPENDUID 7 12] x"),
            tagged(Status::Ok, Some(Code::AppendUid(7, 12)), "x")
        );
        assert_eq!(
            response(b"a1 NO [ALERT x y] Go {3}"),
            tagged(Status::No, Some(Code::Other("ALERT".into())), "Go {3}")
        );
        assert_eq!(response(b"+ go on"), Ok(Response::Continue("go on".into())));
        assert_eq!(response(b"+"), Ok(Response::Continue(String::new())));
    }

    #[test]
    fn what_comes_by_itself() {
        assert_eq!(data("* 12 EXISTS"), Data::Exists(12));
        assert_eq!(data("* 3 EXPUNGE "), Data::Expunge(3));
        assert_eq!(data("* 0 RECENT"), Data::Other);
        assert_eq!(data("* SEARCH 1 2 3"), Data::Search(vec![1, 2, 3]));
        assert_eq!(data("* SEARCH"), Data::Search(vec![]));
        assert_eq!(data("* SEARCH 4 (MODSEQ 917)"), Data::Search(vec![4]));
        assert_eq!(
            data("* CAPABILITY IMAP4rev1 idle"),
            Data::Capability(texts(&["IMAP4REV1", "IDLE"]))
        );
        assert_eq!(
            data("* VANISHED (EARLIER) 1:3,7"),
            Data::Vanished(vec![(1, 3), (7, 7)])
        );
        assert_eq!(
            data("* VANISHED 5:4294967295"),
            Data::Vanished(vec![(5, u32::MAX)])
        );
        assert_eq!(
            data("* OK [UIDVALIDITY 3857529045] UIDs valid"),
            Data::Status(
                Status::Ok,
                Some(Code::UidValidity(3_857_529_045)),
                "UIDs valid".into()
            )
        );
        assert_eq!(
            data("* OK [PERMANENTFLAGS (\\Deleted \\*)] Limited"),
            Data::Status(
                Status::Ok,
                Some(Code::Other("PERMANENTFLAGS".into())),
                "Limited".into()
            )
        );
        assert_eq!(data("* NAMESPACE ((\"\" \"/\")) NIL NIL"), Data::Other);
        assert_eq!(
            data("* BYE"),
            Data::Status(Status::Bye, None, String::new())
        );
    }

    #[test]
    fn folders() {
        let folder = |flags: &[&str], separator, name: &str| {
            Data::List(Listed {
                flags: texts(flags),
                separator,
                name: name.into(),
            })
        };
        assert_eq!(
            data("* LIST (\\HasNoChildren \\Sent) \"/\" \"Sent Items\""),
            folder(&["\\hasnochildren", "\\sent"], Some('/'), "Sent Items")
        );
        assert_eq!(data("* LIST () NIL INBOX"), folder(&[], None, "INBOX"));
        assert_eq!(
            data("* LIST () \"\\\\\" \"a\\\"b\""),
            folder(&[], Some('\\'), "a\"b")
        );
        assert_eq!(
            data("* LIST () \".\" {4}\r\na\"(b"),
            folder(&[], Some('.'), "a\"(b")
        );
        assert_eq!(
            data("* LIST () \".\" [Gmail]/x"),
            folder(&[], Some('.'), "[Gmail]/x")
        );
    }

    #[test]
    fn messages() {
        let text = "* 7 FETCH (UID 12 FLAGS (\\Seen $Junk) INTERNALDATE \" 1-Jan-2026 10:00:00 +0100\" \
                    RFC822.SIZE 4000 MODSEQ (99) ENVELOPE (\"x\" ((\"a\" NIL {1}\r\n) \"c\")(NIL)) NIL) \
                    BODY[HEADER.FIELDS (DATE \"X]Y\")] {5}\r\na\r\n)( BODY[TEXT]<0> NIL)";
        // The last body counts, and it is empty.
        let Data::Fetch(all) = data(text) else {
            panic!()
        };
        assert_eq!(
            (all.uid, all.size, all.modseq),
            (Some(12), Some(4000), Some(99))
        );
        assert_eq!(all.flags, Some(texts(&["\\seen", "$junk"])));
        assert_eq!(all.date.as_deref(), Some("1-Jan-2026 10:00:00 +0100"));
        assert_eq!(all.body.as_deref(), Some(&b""[..]));
        let Data::Fetch(all) = data("* 1 FETCH (BODY[] {3}\r\n)\r\n UID 5)") else {
            panic!()
        };
        assert_eq!(
            (all.uid, all.body.as_deref()),
            (Some(5), Some(&b")\r\n"[..]))
        );
        assert_eq!(data("* 1 FETCH ()"), Data::Fetch(Fetched::default()));
    }

    #[test]
    fn nonsense() {
        let deep = format!("* 1 FETCH (X {})", "(".repeat(100_000));
        for bad in [
            "",
            "*",
            "* ",
            "a1",
            "a1 ",
            "a1 HELLO",
            "a1 BYE x",
            "* 1 FETCH (UID)",
            "* 1 FETCH (UID x)",
            "* 1 FETCH (UID 1",
            "* 1 FETCH (UID 1) x",
            "* 1 FETCH (UID 99999999999)",
            "* 1 FETCH (FLAGS \\Seen)",
            "* 1 FETCH (BODY[] {9}\r\nabc)",
            "* 1 FETCH (BODY[] {99999999999999999999}\r\nabc)",
            "* 1 FETCH (BODY[ {1}\r\nx",
            "* 1 FETCH (BODY[] \"abc)",
            "* 1 FETCH (BODY[] abc)",
            "* 99999999999 EXISTS",
            "* LIST",
            "* LIST () \"/\"",
            "* LIST () \"/\" \"\"",
            "* LIST () \"/\" {3}\r\na\r\n",
            "* VANISHED 1:",
            "* VANISHED",
            "* OK [UIDNEXT x] y",
            "* OK [COPYUID 1 1:4294967295 1] x",
            "* OK [ALERT",
            &deep,
        ] {
            let result = response(bad.as_bytes());
            assert!(result.is_err(), "{bad:.60}: {result:?}");
        }
        // Any bytes at all
        let mut seed = 7_u32;
        for start in [&b"* 1 FETCH ("[..], b"* LIST (", b"* OK [", b"a "] {
            for _ in 0..3000 {
                let mut text = start.to_vec();
                for _ in 0..24 {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    let signs = b"()[]{}\"\\ 1:,ABODYUID\r\n\0\xff*%<>";
                    text.push(signs[(seed >> 16) as usize % signs.len()]);
                }
                let _ = response(&text);
            }
        }
    }

    #[test]
    fn literals() {
        assert_eq!(literal_of(b"* 1 FETCH (BODY[] {12}", true), Some(12));
        assert_eq!(literal_of(b" UID 1 BODY[] {0}", false), Some(0));
        assert_eq!(literal_of(b"* OK look at {12}", true), None);
        assert_eq!(literal_of(b"a1 NO {12}", true), None);
        assert_eq!(literal_of(b"+ {12}", true), None);
        assert_eq!(literal_of(b"* 1 FETCH {}", true), None);
        assert_eq!(literal_of(b"* 1 FETCH {-1}", true), None);
        assert_eq!(
            literal_of(b"* 1 FETCH {99999999999999999999999}", true),
            None
        );
        assert_eq!(literal_of(b"{1", true), None);
    }
}
