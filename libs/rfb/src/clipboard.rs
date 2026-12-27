//! Text on the clipboard: the messages of the extension that knows Unicode, and only sends what someone asks for, and
//! those for servers without it.

use std::io::{Read as _, Write as _};

use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;

use crate::client::Problem;

/// The longest text that is taken
pub const MOST: usize = 16 << 20;

const TEXT: u32 = 1;
const CAPS: u32 = 1 << 24;
const REQUEST: u32 = 1 << 25;
const PEEK: u32 = 1 << 26;
const NOTIFY: u32 = 1 << 27;
const PROVIDE: u32 = 1 << 28;

/// What the other side says with the extension
#[derive(Debug, Clone, PartialEq)]
pub enum Said {
    /// It knows the extension.
    Hello,
    /// It wants our text.
    Wants,
    /// It wants to know whether we have any.
    Asks,
    /// Whether it has text
    Has(bool),
    Text(String),
    Other,
}

pub fn parse(data: &[u8]) -> Result<Said, Problem> {
    let Some((flags, data)) = data.split_first_chunk::<4>() else {
        return Err(Problem::Broken("an empty message about the clipboard"));
    };
    let flags = u32::from_be_bytes(*flags);
    let is_text = flags & TEXT != 0;
    Ok(match flags {
        f if f & CAPS != 0 => Said::Hello,
        f if f & REQUEST != 0 && is_text => Said::Wants,
        f if f & PEEK != 0 => Said::Asks,
        f if f & NOTIFY != 0 => Said::Has(is_text),
        f if f & PROVIDE != 0 && is_text => Said::Text(unpack(data)?),
        _ => Said::Other,
    })
}

/// Text is the first of what there can be.
fn unpack(data: &[u8]) -> Result<String, Problem> {
    let broken = |_| Problem::Broken("damaged text from the clipboard");
    let mut stream = ZlibDecoder::new(data);
    let mut size = [0; 4];
    stream.read_exact(&mut size).map_err(broken)?;
    let size = u32::from_be_bytes(size) as usize;
    if size > MOST {
        return Err(Problem::Broken("too much text on the clipboard"));
    }
    let mut text = Vec::new();
    // Some leave out the zero that belongs at the end, or say that there is more than there is.
    let mut stream = stream.take(size as u64);
    stream.read_to_end(&mut text).map_err(broken)?;
    Ok(clean(&String::from_utf8_lossy(&text)))
}

fn clean(text: &str) -> String {
    text.trim_end_matches('\0').replace("\r\n", "\n")
}

fn message(flags: u32, data: &[u8]) -> Vec<u8> {
    let length = -(data.len() as i32 + 4);
    let mut message = vec![6, 0, 0, 0];
    message.extend(length.to_be_bytes());
    message.extend(flags.to_be_bytes());
    message.extend(data);
    message
}

/// What we can do. No text may be sent without being asked for.
pub fn hello() -> Vec<u8> {
    let flags = CAPS | TEXT | REQUEST | PEEK | NOTIFY | PROVIDE;
    message(flags, &0_u32.to_be_bytes())
}

pub fn wants() -> Vec<u8> {
    message(REQUEST | TEXT, &[])
}

pub fn has(has_text: bool) -> Vec<u8> {
    message(NOTIFY | if has_text { TEXT } else { 0 }, &[])
}

/// `is_exact` is for QEMU, which passes text on as it is, instead of taking the line breaks and the zero out again that the
/// protocol wants.
pub fn give(text: &str, is_exact: bool) -> Vec<u8> {
    let text = match is_exact {
        true => text.to_owned(),
        false => clean(text).replace('\n', "\r\n") + "\0",
    };
    let mut stream = ZlibEncoder::new(Vec::new(), Compression::default());
    let result = stream
        .write_all(&(text.len() as u32).to_be_bytes())
        .and_then(|()| stream.write_all(text.as_bytes()))
        .and_then(|()| stream.finish());
    message(PROVIDE | TEXT, &result.expect("there is memory"))
}

/// Without the extension, there is only Latin-1.
pub fn plain(text: &str) -> Vec<u8> {
    let text = text.replace("\r\n", "\n");
    let bytes = text.chars().map(|c| u8::try_from(c).unwrap_or(b'?'));
    let bytes: Vec<u8> = bytes.collect();
    let mut message = vec![6, 0, 0, 0];
    message.extend((bytes.len() as u32).to_be_bytes());
    message.extend(bytes);
    message
}

pub fn from_plain(bytes: &[u8]) -> String {
    clean(&bytes.iter().map(|b| char::from(*b)).collect::<String>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Without what is before the flags
    fn read(message: &[u8]) -> Said {
        let length = i32::from_be_bytes(message[4..8].try_into().unwrap());
        assert_eq!(length, -(message.len() as i32 - 8));
        parse(&message[8..]).unwrap()
    }

    #[test]
    fn there_and_back() {
        assert_eq!(read(&hello()), Said::Hello);
        assert_eq!(read(&wants()), Said::Wants);
        assert_eq!(read(&has(true)), Said::Has(true));
        assert_eq!(read(&has(false)), Said::Has(false));
        let text = "Grüße\n日本";
        for is_exact in [true, false] {
            assert_eq!(read(&give(text, is_exact)), Said::Text(text.into()));
        }
        assert!(parse(&[0, 0]).is_err());
        assert!(parse(&[0x10, 0, 0, 1, 1, 2, 3]).is_err());
        assert_eq!(from_plain(&plain("é\r\nπ")[8..]), "é\n?");
    }
}
