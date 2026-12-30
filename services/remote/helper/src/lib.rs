//! What is on the other computer: a small program that finds the apps there, and keeps them running while the
//! connection is lost. `byo-remote-run` uses the same [`link`] at our end. See `services/remote/REMOTE.md`.

#[cfg(not(target_os = "wasi"))]
pub mod apps;
#[cfg(not(target_os = "wasi"))]
pub mod folder;
#[cfg(not(target_os = "wasi"))]
pub mod keeper;
#[cfg(not(target_os = "wasi"))]
pub mod link;
#[cfg(not(target_os = "wasi"))]
pub mod system;

/// If it is another one, the two ends don't understand each other. It is also in [`HELLO`] and [`ANSWER`].
pub const VERSION: u32 = 1;

/// What the first lines of all versions begin with
pub const HELLO_START: &str = "byo-remote-link ";
pub const ANSWER_START: &str = "byo-remote-answer ";

/// What comes before the first frame. The shell of the other computer may have written something else by then.
pub const HELLO: &[u8] = b"\nbyo-remote-link 1\n";

/// The same before the answers to all other commands
pub const ANSWER: &str = "byo-remote-answer 1";

/// Bytes as they can be in a line or an argument: all but letters, digits and a few signs as `%20`
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

pub fn decode(text: &str) -> String {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let Some((first, after)) = rest.split_first() {
        let code = after.get(..2).filter(|_| *first == b'%');
        let code = code.and_then(|c| std::str::from_utf8(c).ok());
        let code = code.and_then(|c| u8::from_str_radix(c, 16).ok());
        rest = if code.is_some() { &after[2..] } else { after };
        bytes.push(code.unwrap_or(*first));
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// A name that nobody can guess, for one app that runs there
pub fn new_token() -> std::io::Result<String> {
    use std::io::Read;
    let mut bytes = [0; 16];
    std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// It becomes the name of a file there.
pub fn is_token(text: &str) -> bool {
    text.len() == 32 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_in_a_line() {
        for text in ["", "a b", "ü%20\n\t'", "/home/ana/a.txt", "100%", "%4"] {
            let encoded = encode(text);
            assert_eq!(decode(&encoded), text);
            assert!(!encoded.contains([' ', '\n', '\t', '\'']), "{encoded}");
        }
        assert_eq!(decode("%zz%"), "%zz%");
    }

    #[test]
    fn each_version_says_which_one_it_is() {
        let hello = format!("\n{HELLO_START}{VERSION}\n");
        assert_eq!(hello.as_bytes(), HELLO);
        assert_eq!(format!("{ANSWER_START}{VERSION}"), ANSWER);
    }

    #[test]
    fn tokens() {
        let token = new_token().unwrap();
        assert!(is_token(&token), "{token}");
        for wrong in ["", "../x", &token[1..], &format!("{}/", &token[1..])] {
            assert!(!is_token(wrong), "{wrong}");
        }
    }
}
