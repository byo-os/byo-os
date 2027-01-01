//! [greetd](https://man.sr.ht/~kennylevinsen/greetd/), which starts sessions. It talks to PAM for us, over a socket.
//! Messages are JSON, each after its length.

use std::io::{self, Read, Write};
use std::os::unix::net::UnixStream;

use serde_json::{Value, json};
use zeroize::Zeroize;

use crate::talk::Asker;
use byo_kit::tr;

/// No answer is that long.
const MOST: u32 = 1 << 20;

fn write(stream: &mut impl Write, message: &Value) -> io::Result<()> {
    let mut text = message.to_string();
    let length = u32::try_from(text.len()).map_err(io::Error::other)?;
    let result = stream
        .write_all(&length.to_ne_bytes())
        .and_then(|()| stream.write_all(text.as_bytes()));
    text.zeroize();
    result?;
    stream.flush()
}

fn read(stream: &mut impl Read) -> io::Result<Value> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_ne_bytes(length);
    if length > MOST {
        return Err(io::Error::other("the answer is too long"));
    }
    let mut text = vec![0; length as usize];
    stream.read_exact(&mut text)?;
    serde_json::from_slice(&text).map_err(io::Error::other)
}

/// What there is to say about an error. It is empty if it was only the wrong password.
fn problem(answer: &Value) -> String {
    let text = |name: &str| answer[name].as_str().unwrap_or_default();
    match text("error_type") {
        "auth_error" => String::new(),
        _ => match text("description") {
            "" => tr!("Login failed").to_owned(),
            text => text.to_owned(),
        },
    }
}

/// Log in as someone, and start their session once we have ended.
pub fn log_in(
    stream: UnixStream,
    user: &str,
    session: &[String],
    environment: &[String],
    asker: &Asker,
) -> Result<(), String> {
    let mut stream = stream;
    let mut say = |message: Value| {
        write(&mut stream, &message)
            .and_then(|()| read(&mut stream))
            .map_err(|e| e.to_string())
    };
    // Someone may have begun before, and changed their mind. There can only be one of these.
    say(json!({ "type": "cancel_session" }))?;
    let mut answer = say(json!({ "type": "create_session", "username": user }))?;
    loop {
        match answer["type"].as_str() {
            Some("success") => break,
            Some("auth_message") => {
                let text = answer["auth_message"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned();
                let kind = answer["auth_message_type"].as_str().unwrap_or_default();
                let response = match kind {
                    "visible" | "secret" => {
                        let Some(response) = asker.ask(&text, kind == "secret") else {
                            // The next one cancels it. If we did, it might be that one which is cancelled.
                            return Err(String::new());
                        };
                        Some(response)
                    }
                    kind => {
                        asker.tell(&text, kind == "error");
                        None
                    }
                };
                answer = say(json!({
                    "type": "post_auth_message_response",
                    "response": response.as_ref().map(|r| r.as_str()),
                }))?;
            }
            _ => {
                // greetd wants to hear that before there can be another one.
                let _ = say(json!({ "type": "cancel_session" }));
                return Err(problem(&answer));
            }
        }
    }
    let answer = say(json!({ "type": "start_session", "cmd": session, "env": environment }))?;
    match answer["type"].as_str() {
        Some("success") => Ok(()),
        _ => {
            let _ = say(json!({ "type": "cancel_session" }));
            Err(match problem(&answer) {
                text if text.is_empty() => tr!("The session couldn’t be started").into(),
                text => text,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;
    use crate::talk::{Say, Talk};

    /// What someone who answers with that gets to hear, from something like greetd.
    fn talk(password: &'static str) -> (Vec<Say>, Vec<Value>) {
        let (ours, mut theirs) = UnixStream::pair().unwrap();
        let server = std::thread::spawn(move || {
            let mut heard = Vec::new();
            while let Ok(message) = read(&mut theirs) {
                let answer = match message["type"].as_str().unwrap() {
                    "create_session" => {
                        json!({ "type": "auth_message", "auth_message_type": "info", "auth_message": "Hello" })
                    }
                    "post_auth_message_response" => match message["response"].as_str() {
                        None => {
                            json!({ "type": "auth_message", "auth_message_type": "secret", "auth_message": "Password:" })
                        }
                        Some("right") => json!({ "type": "success" }),
                        Some(_) => {
                            json!({ "type": "error", "error_type": "auth_error", "description": "AUTH_ERR" })
                        }
                    },
                    _ => json!({ "type": "success" }),
                };
                heard.push(message);
                write(&mut theirs, &answer).unwrap();
            }
            heard
        });
        let (sender, says) = channel();
        let run =
            |asker: &Asker| log_in(ours, "ada", &["byo-session".into()], &["A=b".into()], asker);
        let talk = Talk::start(run, move |say| sender.send(say).unwrap());
        let mut all = Vec::new();
        for say in says {
            if matches!(say, Say::Ask { .. }) {
                talk.answer(password.to_owned().into());
            }
            all.push(say);
        }
        (all, server.join().unwrap())
    }

    #[test]
    fn logging_in() {
        let (says, heard) = talk("right");
        let hello = Say::Tell {
            text: "Hello".into(),
            is_wrong: false,
        };
        let ask = Say::Ask {
            text: "Password:".into(),
            is_secret: true,
        };
        assert_eq!(says, [hello.clone(), ask.clone(), Say::End(Ok(()))]);
        assert_eq!(heard[0], json!({ "type": "cancel_session" }));
        assert_eq!(
            heard[1],
            json!({ "type": "create_session", "username": "ada" })
        );
        assert_eq!(
            heard.last().unwrap(),
            &json!({ "type": "start_session", "cmd": ["byo-session"], "env": ["A=b"] })
        );
        let (says, heard) = talk("wrong");
        assert_eq!(says, [hello, ask, Say::End(Err(String::new()))]);
        assert_eq!(heard.last().unwrap(), &json!({ "type": "cancel_session" }));
    }
}
