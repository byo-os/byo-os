//! As much of HTTP/2 (RFC 9113) as a gRPC server for one client on a local socket needs. It neither reads nor writes by itself:
//! what comes in is given to it, and what has to go out is fetched from it, so that all of it can be tested.

use std::collections::BTreeMap;

use crate::hpack::Decoder;

/// What each client says first
const PREFACE: &[u8] = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n";

/// How large a frame can be, if nobody has agreed to anything else
const FRAME: usize = 16 * 1024;

/// The rules of someone with long lists are large, but not that large.
const MESSAGE: usize = 16 * 1024 * 1024;

/// How much may be sent before the other side says that it has read some of it
const WINDOW: i64 = 65535;

/// More at once is nothing that one daemon does.
const STREAMS: usize = 100;

// The kinds of frames
const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RESET: u8 = 3;
const SETTINGS: u8 = 4;
const PING: u8 = 6;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;

// Their flags. The first one means another thing for each kind.
const LAST: u8 = 1;
const ACK: u8 = 1;
const ALL_HEADERS: u8 = 4;
const PADDED: u8 = 8;
const PRIORITY: u8 = 0x20;

/// What gRPC calls an error
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Status {
    Ok = 0,
    Unknown = 2,
    Unimplemented = 12,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// Someone has called a method, or said something more in a call that goes on.
    Message {
        call: u32,
        path: String,
        data: Vec<u8>,
    },
    /// Nobody waits for the answer any more.
    Canceled(u32),
}

/// The other side doesn't speak HTTP/2 as it should. The connection has to be closed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Broken(pub &'static str);

struct Call {
    path: String,
    /// What has come of the next message
    data: Vec<u8>,
    /// How much may still be sent
    window: i64,
    has_headers: bool,
    /// What couldn't be sent yet
    waits: Vec<u8>,
    /// What comes after all of that
    end: Option<Vec<u8>>,
}

pub struct Http {
    input: Vec<u8>,
    output: Vec<u8>,
    has_begun: bool,
    decoder: Decoder,
    /// Headers that go on in the next frame: of which call, and whether it says nothing after them
    headers: Option<(u32, bool, Vec<u8>)>,
    calls: BTreeMap<u32, Call>,
    window: i64,
    /// What a new call may send
    first_window: i64,
    last_call: u32,
}

impl Http {
    pub fn new() -> Self {
        let mut new = Self {
            input: Vec::new(),
            output: Vec::new(),
            has_begun: false,
            decoder: Decoder::default(),
            headers: None,
            calls: BTreeMap::new(),
            window: WINDOW,
            first_window: WINDOW,
            last_call: 0,
        };
        // A server says that first. Without anything in it, all is as usual.
        new.frame(SETTINGS, 0, 0, &[]);
        new
    }

    /// What has to be sent now
    pub fn output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.output)
    }

    pub fn receive(&mut self, data: &[u8]) -> Result<Vec<Event>, Broken> {
        self.input.extend_from_slice(data);
        let mut events = Vec::new();
        if !self.has_begun {
            let length = self.input.len().min(PREFACE.len());
            if self.input[..length] != PREFACE[..length] {
                return Err(Broken("it isn't HTTP/2"));
            }
            if length < PREFACE.len() {
                return Ok(events);
            }
            self.input.drain(..length);
            self.has_begun = true;
        }
        let input = std::mem::take(&mut self.input);
        let mut rest = input.as_slice();
        while let Some((head, more)) = rest.split_first_chunk::<9>() {
            let length = u32::from_be_bytes([0, head[0], head[1], head[2]]) as usize;
            if length > FRAME {
                return Err(Broken("a frame is too large"));
            }
            let Some((body, after)) = more.split_at_checked(length) else {
                break;
            };
            let call = u32::from_be_bytes([head[5], head[6], head[7], head[8]]) & 0x7fff_ffff;
            self.read(head[3], head[4], call, body, &mut events)?;
            rest = after;
        }
        self.input = rest.to_vec();
        Ok(events)
    }

    fn read(
        &mut self,
        kind: u8,
        flags: u8,
        call: u32,
        body: &[u8],
        events: &mut Vec<Event>,
    ) -> Result<(), Broken> {
        if self.headers.is_some() && kind != CONTINUATION {
            return Err(Broken("headers don't go on"));
        }
        match kind {
            HEADERS => {
                let mut body = without_padding(flags, body)?;
                if flags & PRIORITY != 0 {
                    body = body.get(5..).ok_or(Broken("headers are too short"))?;
                }
                self.headers = Some((call, flags & LAST != 0, body.to_vec()));
                self.read_headers(flags)?;
            }
            CONTINUATION => {
                let Some((of, _, headers)) = &mut self.headers else {
                    return Err(Broken("no headers to go on with"));
                };
                if *of != call || headers.len() + body.len() > 8 * FRAME {
                    return Err(Broken("headers go on in a wrong way"));
                }
                headers.extend_from_slice(body);
                self.read_headers(flags)?;
            }
            DATA => {
                // It may send as much again. Nothing is read later than it comes.
                if !body.is_empty() {
                    let count = body.len() as u32;
                    self.frame(WINDOW_UPDATE, 0, 0, &count.to_be_bytes());
                    if flags & LAST == 0 && self.calls.contains_key(&call) {
                        self.frame(WINDOW_UPDATE, 0, call, &count.to_be_bytes());
                    }
                }
                let body = without_padding(flags, body)?;
                if let Some(found) = self.calls.get_mut(&call) {
                    found.data.extend_from_slice(body);
                    found.messages(call, events)?;
                }
            }
            RESET => {
                if self.calls.remove(&call).is_some() {
                    events.push(Event::Canceled(call));
                }
            }
            SETTINGS if flags & ACK == 0 => {
                self.settings(body)?;
                self.frame(SETTINGS, ACK, 0, &[]);
                self.send_what_waits();
            }
            PING if flags & ACK == 0 => {
                if body.len() != 8 {
                    return Err(Broken("a ping has a wrong size"));
                }
                self.frame(PING, ACK, 0, body);
            }
            WINDOW_UPDATE => {
                let more: [u8; 4] = body.try_into().map_err(|_| Broken("a window is odd"))?;
                let more = i64::from(u32::from_be_bytes(more) & 0x7fff_ffff);
                match call {
                    0 => self.window += more,
                    call => {
                        if let Some(found) = self.calls.get_mut(&call) {
                            found.window += more;
                        }
                    }
                }
                self.send_what_waits();
            }
            // Nothing that matters here, or that we know
            _ => {}
        }
        Ok(())
    }

    /// If all of them are there, begin the call. They have to be read in any case, as others refer to them.
    fn read_headers(&mut self, flags: u8) -> Result<(), Broken> {
        if flags & ALL_HEADERS == 0 {
            return Ok(());
        }
        let Some((call, _, data)) = self.headers.take() else {
            return Ok(());
        };
        let headers = self.decoder.read(&data);
        let headers = headers.map_err(|_| Broken("headers make no sense"))?;
        // More of them at the end of a call
        if self.calls.contains_key(&call) {
            return Ok(());
        }
        if call % 2 == 0 || call <= self.last_call {
            return Err(Broken("a call has a wrong number"));
        }
        self.last_call = call;
        let path = headers.into_iter().find(|(name, _)| name == b":path");
        let path = path.map_or(String::new(), |(_, value)| {
            String::from_utf8_lossy(&value).into_owned()
        });
        if self.calls.len() >= STREAMS {
            // “Refused”
            self.frame(RESET, 0, call, &7u32.to_be_bytes());
            return Ok(());
        }
        let new = Call {
            path,
            data: Vec::new(),
            window: self.first_window,
            has_headers: false,
            waits: Vec::new(),
            end: None,
        };
        self.calls.insert(call, new);
        Ok(())
    }

    fn settings(&mut self, body: &[u8]) -> Result<(), Broken> {
        for setting in body.chunks(6) {
            let [a, b, value @ ..] = setting else {
                return Err(Broken("settings are odd"));
            };
            let value: [u8; 4] = value.try_into().map_err(|_| Broken("settings are odd"))?;
            let value = i64::from(u32::from_be_bytes(value));
            // How much each call may send at first. It counts for those that there are as well.
            if u16::from_be_bytes([*a, *b]) == 4 {
                let more = value - self.first_window;
                self.first_window = value;
                self.calls.values_mut().for_each(|c| c.window += more);
            }
        }
        Ok(())
    }

    // What we say

    /// One message of a call. There can be more.
    pub fn send(&mut self, call: u32, message: &[u8]) {
        let Some(found) = self.calls.get_mut(&call) else {
            return;
        };
        // It isn't compressed.
        found.waits.push(0);
        let length = message.len() as u32;
        found.waits.extend(length.to_be_bytes());
        found.waits.extend_from_slice(message);
        if !std::mem::replace(&mut found.has_headers, true) {
            let mut headers = Vec::new();
            begin(&mut headers);
            self.frame(HEADERS, ALL_HEADERS, call, &headers);
        }
        self.send_what_waits();
    }

    /// The call is over.
    pub fn end(&mut self, call: u32, status: Status) {
        let Some(found) = self.calls.get_mut(&call) else {
            return;
        };
        let mut headers = Vec::new();
        if !std::mem::replace(&mut found.has_headers, true) {
            begin(&mut headers);
        }
        header(&mut headers, "grpc-status", &(status as u8).to_string());
        found.end = Some(headers);
        self.send_what_waits();
    }

    /// As much as may be sent now
    fn send_what_waits(&mut self) {
        let mut frames = Vec::new();
        for (call, found) in &mut self.calls {
            while !found.waits.is_empty() {
                let most = self.window.min(found.window).clamp(0, FRAME as i64) as usize;
                let count = most.min(found.waits.len());
                if count == 0 {
                    break;
                }
                let part: Vec<u8> = found.waits.drain(..count).collect();
                self.window -= count as i64;
                found.window -= count as i64;
                frames.push((DATA, 0, *call, part));
            }
            if found.waits.is_empty()
                && let Some(end) = found.end.take()
            {
                frames.push((HEADERS, ALL_HEADERS | LAST, *call, end));
            }
        }
        for (kind, flags, call, body) in frames {
            self.frame(kind, flags, call, &body);
            if flags & LAST != 0 {
                self.calls.remove(&call);
            }
        }
    }

    fn frame(&mut self, kind: u8, flags: u8, call: u32, body: &[u8]) {
        let length = (body.len() as u32).to_be_bytes();
        self.output
            .extend([length[1], length[2], length[3], kind, flags]);
        self.output.extend(call.to_be_bytes());
        self.output.extend_from_slice(body);
    }
}

impl Call {
    /// Those that are complete
    fn messages(&mut self, call: u32, events: &mut Vec<Event>) -> Result<(), Broken> {
        while let Some((head, rest)) = self.data.split_first_chunk::<5>() {
            if head[0] != 0 {
                return Err(Broken("a message is compressed"));
            }
            let length = u32::from_be_bytes([head[1], head[2], head[3], head[4]]) as usize;
            if length > MESSAGE {
                return Err(Broken("a message is too large"));
            }
            let Some((message, rest)) = rest.split_at_checked(length) else {
                break;
            };
            events.push(Event::Message {
                call,
                path: self.path.clone(),
                data: message.to_vec(),
            });
            self.data = rest.to_vec();
        }
        Ok(())
    }
}

fn without_padding(flags: u8, body: &[u8]) -> Result<&[u8], Broken> {
    if flags & PADDED == 0 {
        return Ok(body);
    }
    let odd = Broken("the padding is odd");
    let (count, rest) = body.split_first().ok_or(odd)?;
    let length = rest.len().checked_sub(usize::from(*count)).ok_or(odd)?;
    Ok(&rest[..length])
}

/// What comes before the first message
fn begin(out: &mut Vec<u8>) {
    header(out, ":status", "200");
    header(out, "content-type", "application/grpc");
}

/// A header with nothing compressed. All of ours are short.
fn header(out: &mut Vec<u8>, name: &str, value: &str) {
    out.push(0);
    for text in [name, value] {
        out.push(text.len() as u8);
        out.extend(text.bytes());
    }
}

/// For tests: what a client says
#[cfg(test)]
pub mod client {
    use super::*;

    pub fn frame(kind: u8, flags: u8, call: u32, body: &[u8]) -> Vec<u8> {
        let mut out = (body.len() as u32).to_be_bytes()[1..].to_vec();
        out.extend([kind, flags]);
        out.extend(call.to_be_bytes());
        out.extend_from_slice(body);
        out
    }

    pub fn hello() -> Vec<u8> {
        [PREFACE, &frame(SETTINGS, 0, 0, &[])].concat()
    }

    /// The headers of a call, and its first message
    pub fn call(call: u32, path: &str, message: &[u8], is_last: bool) -> Vec<u8> {
        let mut headers = Vec::new();
        header(&mut headers, ":method", "POST");
        header(&mut headers, ":path", path);
        let mut out = frame(HEADERS, ALL_HEADERS, call, &headers);
        out.extend(say(call, message, is_last));
        out
    }

    pub fn say(call: u32, message: &[u8], is_last: bool) -> Vec<u8> {
        let mut data = vec![0];
        data.extend((message.len() as u32).to_be_bytes());
        data.extend_from_slice(message);
        frame(DATA, u8::from(is_last), call, &data)
    }

    pub fn cancel(call: u32) -> Vec<u8> {
        frame(RESET, 0, call, &8u32.to_be_bytes())
    }

    /// The frames in what a server has sent
    pub fn frames(mut data: &[u8]) -> Vec<(u8, u8, u32, Vec<u8>)> {
        let mut all = Vec::new();
        while !data.is_empty() {
            let length = u32::from_be_bytes([0, data[0], data[1], data[2]]) as usize;
            let call = u32::from_be_bytes([data[5], data[6], data[7], data[8]]);
            all.push((data[3], data[4], call, data[9..9 + length].to_vec()));
            data = &data[9 + length..];
        }
        all
    }

    /// The messages in what a server has sent for a call
    pub fn messages(data: &[u8], of: u32) -> Vec<Vec<u8>> {
        let all = frames(data).into_iter();
        let all = all.filter(|(kind, _, call, _)| *kind == DATA && *call == of);
        let mut data: Vec<u8> = all.flat_map(|f| f.3).collect();
        let mut messages = Vec::new();
        while data.len() >= 5 {
            let length = u32::from_be_bytes([data[1], data[2], data[3], data[4]]) as usize;
            messages.push(data[5..5 + length].to_vec());
            data.drain(..5 + length);
        }
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::client::{call, cancel, frame, frames, hello, messages, say};
    use super::*;

    fn message(call: u32, path: &str, data: &[u8]) -> Event {
        Event::Message {
            call,
            path: path.into(),
            data: data.into(),
        }
    }

    fn started() -> Http {
        let mut http = Http::new();
        assert_eq!(http.receive(&hello()), Ok(Vec::new()));
        // Ours, and that we have theirs
        let kinds: Vec<_> = frames(&http.output()).iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(kinds, [(SETTINGS, 0), (SETTINGS, ACK)]);
        http
    }

    #[test]
    fn a_question_and_its_answer() {
        let mut http = Http::new();
        let all = [hello(), call(1, "/a.B/C", b"hi", true)].concat();
        // It can come in any pieces.
        let mut events = Vec::new();
        for byte in all {
            events.extend(http.receive(&[byte]).unwrap());
        }
        assert_eq!(events, [message(1, "/a.B/C", b"hi")]);
        http.output();
        http.send(1, b"hello");
        http.end(1, Status::Ok);
        let out = http.output();
        assert_eq!(messages(&out, 1), [b"hello"]);
        let kinds: Vec<_> = frames(&out).iter().map(|f| (f.0, f.1)).collect();
        assert_eq!(
            kinds,
            [
                (HEADERS, ALL_HEADERS),
                (DATA, 0),
                (HEADERS, ALL_HEADERS | LAST)
            ]
        );
        assert!(http.calls.is_empty());
        // Nobody is there for it any more.
        http.send(1, b"again");
        assert!(http.output().is_empty());
    }

    #[test]
    fn an_error() {
        let mut http = started();
        http.receive(&call(1, "/x", b"", true)).unwrap();
        http.output();
        http.end(1, Status::Unimplemented);
        let all = frames(&http.output());
        let [(HEADERS, 5, 1, headers)] = all.as_slice() else {
            panic!("{all:?}");
        };
        let headers = Decoder::default().read(headers).unwrap();
        let has = |name: &[u8], value: &[u8]| headers.iter().any(|h| h.0 == name && h.1 == value);
        assert!(has(b":status", b"200") && has(b"grpc-status", b"12"));
    }

    #[test]
    fn a_call_that_goes_on() {
        let mut http = started();
        let events = http.receive(&call(3, "/n", b"1", false)).unwrap();
        assert_eq!(events, [message(3, "/n", b"1")]);
        http.output();
        http.send(3, b"a");
        http.send(3, b"b");
        assert_eq!(messages(&http.output(), 3), [b"a", b"b"]);
        let events = http.receive(&say(3, b"2", false)).unwrap();
        assert_eq!(events, [message(3, "/n", b"2")]);
        // What was read can be sent again.
        let updates = frames(&http.output());
        assert_eq!(updates.len(), 2);
        assert!(
            updates
                .iter()
                .all(|f| f.0 == WINDOW_UPDATE && f.3 == [0, 0, 0, 6])
        );
        let events = http.receive(&cancel(3)).unwrap();
        assert_eq!(events, [Event::Canceled(3)]);
    }

    #[test]
    fn only_as_much_as_the_other_side_wants() {
        let mut http = started();
        // Ten bytes for each call
        let settings = frame(SETTINGS, 0, 0, &[0, 4, 0, 0, 0, 10]);
        http.receive(&settings).unwrap();
        http.receive(&call(1, "/x", b"", true)).unwrap();
        http.output();
        http.send(1, b"0123456789");
        http.end(1, Status::Ok);
        let count = |http: &mut Http| {
            let all = frames(&http.output());
            let count: usize = all.iter().filter(|f| f.0 == DATA).map(|f| f.3.len()).sum();
            (count, all.iter().any(|f| f.1 & LAST != 0 && f.0 == HEADERS))
        };
        assert_eq!(count(&mut http), (10, false));
        http.receive(&frame(WINDOW_UPDATE, 0, 1, &[0, 0, 0, 3]))
            .unwrap();
        assert_eq!(count(&mut http), (3, false));
        http.receive(&frame(WINDOW_UPDATE, 0, 1, &[0, 0, 0, 9]))
            .unwrap();
        assert_eq!(count(&mut http), (2, true));
    }

    #[test]
    fn headers_in_pieces() {
        let mut http = started();
        let mut headers = Vec::new();
        header(&mut headers, ":path", "/long");
        // With padding, and what comes first
        let padded = [&[2, 0, 0, 0, 0, 9][..], &headers[..4], &[0, 0]].concat();
        let first = frame(HEADERS, PADDED | PRIORITY, 1, &padded);
        let rest = frame(CONTINUATION, ALL_HEADERS, 1, &headers[4..]);
        http.receive(&[first.clone(), rest].concat()).unwrap();
        assert_eq!(http.calls[&1].path, "/long");
        let mut http = started();
        http.receive(&first).unwrap();
        assert!(http.receive(&say(1, b"", true)).is_err());
    }

    #[test]
    fn pings() {
        let mut http = started();
        http.receive(&frame(PING, 0, 0, b"12345678")).unwrap();
        let out = frames(&http.output());
        assert_eq!(out, [(PING, ACK, 0, b"12345678".to_vec())]);
        http.receive(&frame(PING, ACK, 0, b"12345678")).unwrap();
        assert!(http.output().is_empty());
    }

    #[test]
    fn what_makes_no_sense() {
        assert!(Http::new().receive(b"GET / HTTP/1.1").is_err());
        assert!(started().receive(&[255; 9]).is_err());
        let compressed = [&call(1, "/x", b"", false)[..], &frame(DATA, 0, 1, &[1; 5])].concat();
        assert!(started().receive(&compressed).is_err());
        let large = frame(DATA, 0, 1, &[0, 255, 255, 255, 255]);
        let large = [&call(1, "/x", b"", false)[..], &large].concat();
        assert!(started().receive(&large).is_err());
        let padded = frame(DATA, PADDED, 1, &[9, 0]);
        assert!(started().receive(&padded).is_err());
        // The same number twice
        let mut http = started();
        http.receive(&call(1, "/x", b"", true)).unwrap();
        http.end(1, Status::Ok);
        assert!(http.receive(&call(1, "/x", b"", true)).is_err());
    }
}
