//! Opening a stream to another device.

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use byo::Prop;
use serde_json::Value;

use crate::error::Error;
use crate::stream::Stream;
use crate::wire::{Answer, Class, Hello, LONGEST, read_message, write_message};

/// What `?pass` and `?serve` are sent to
pub const LINK: &str = "devices:link";

/// How long to try to reach a device if nobody says otherwise
const WAIT: Duration = Duration::from_secs(15);

/// How much longer than that `byo-devices` may take to answer
const EXTRA: Duration = Duration::from_secs(20);

/// How long someone has to answer a question, which `byo-devices` there ends by itself
const ASKING: Duration = Duration::from_secs(150);

/// The props of `?pass`, for [`LINK`]
pub fn pass_props(device: &str, feature: &str, service: &str) -> Vec<Prop> {
    let val = |key: &'static str, value: &str| Prop::val(key, value.to_owned());
    vec![
        val("device", device),
        val("feature", feature),
        val("service", service),
    ]
}

/// The props of `?serve`, for [`LINK`]. Only streams with one of these features get to it.
pub fn serve_props(service: &str, features: &[&str]) -> Vec<Prop> {
    vec![
        Prop::val("service", service.to_owned()),
        Prop::val("features", features.join(" ")),
    ]
}

pub(crate) fn get<'a>(props: &'a [Prop], name: &str) -> Option<&'a str> {
    props.iter().find_map(|p| match p {
        Prop::Value { key, value } if key == name => Some(value.as_ref()),
        _ => None,
    })
}

/// Where to connect to, and with what
pub(crate) fn door(props: &[Prop]) -> Result<(PathBuf, String), Error> {
    if let Some(error) = get(props, "error") {
        return Err(Error::of(error));
    }
    match (get(props, "socket"), get(props, "token")) {
        (Some(socket), Some(token)) if socket.starts_with('/') => {
            Ok((socket.into(), token.to_owned()))
        }
        _ => Err(Error::Failed("there is no socket".into())),
    }
}

/// What opens one stream. It has to be used within a minute.
#[derive(Debug)]
#[must_use]
pub struct Pass {
    socket: PathBuf,
    token: String,
    wait: Duration,
    class: Class,
    args: Value,
    datagrams: bool,
}

impl Pass {
    /// From the props of the answer to `?pass`
    pub fn parse(props: &[Prop]) -> Result<Self, Error> {
        let (socket, token) = door(props)?;
        Ok(Self {
            socket,
            token,
            wait: WAIT,
            class: Class::default(),
            args: Value::Null,
            datagrams: false,
        })
    }

    pub fn class(mut self, class: Class) -> Self {
        self.class = class;
        self
    }

    /// What the service there gets to know before it answers, of at most 32 KB
    pub fn args(mut self, args: Value) -> Self {
        self.args = args;
        self
    }

    /// The stream is made of frames, see [`Stream::framed`].
    pub fn datagrams(mut self) -> Self {
        self.datagrams = true;
        self
    }

    /// How long to try to reach the device, at most 5 minutes. Without this, it is 15 seconds.
    pub fn wait(mut self, wait: Duration) -> Self {
        self.wait = wait.min(Duration::from_secs(300));
        self
    }

    /// Open the stream. This takes until the other device has answered, so do it in a thread.
    pub fn open(self) -> Result<Stream, Error> {
        self.open_asking(|| {})
    }

    /// The same. `asking` is called once someone is being asked there, which can take two minutes.
    pub fn open_asking(self, asking: impl FnOnce()) -> Result<Stream, Error> {
        let mut socket = UnixStream::connect(&self.socket)?;
        let hello = Hello {
            token: self.token,
            class: self.class,
            args: self.args,
            datagrams: self.datagrams,
            wait: self.wait.as_secs().max(1) as u32,
            ..Hello::default()
        };
        socket.set_write_timeout(Some(EXTRA))?;
        write_message(&mut socket, &hello)?;
        let mut end = Instant::now() + self.wait + EXTRA;
        let mut asking = Some(asking);
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(Error::Lost);
            }
            socket.set_read_timeout(Some(left))?;
            let answer = match read_message::<Answer>(&mut socket, LONGEST) {
                Ok(Some(answer)) => answer,
                Ok(None) => return Err(Error::Lost),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                    ) =>
                {
                    return Err(Error::Lost);
                }
                Err(e) => return Err(e.into()),
            };
            if let Some(error) = answer.error {
                return Err(Error::of(&error));
            }
            if answer.ok {
                return Ok(Stream::new(socket, answer.peer.unwrap_or_default())?);
            }
            if answer.asking
                && let Some(asking) = asking.take()
            {
                end = Instant::now() + ASKING;
                asking();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_to_the_request() {
        let val = |key: &'static str, value: &'static str| Prop::val(key, value);
        let fine = [val("socket", "/run/door"), val("token", "abc")];
        assert!(Pass::parse(&fine).is_ok());
        assert_eq!(
            Pass::parse(&[val("error", "offline")]).unwrap_err(),
            Error::Offline
        );
        assert_eq!(
            Pass::parse(&[val("error", "unhandled")]).unwrap_err(),
            Error::NotReady
        );
        assert!(Pass::parse(&[val("socket", "door"), val("token", "abc")]).is_err());
        assert!(Pass::parse(&[]).is_err());
    }
}
