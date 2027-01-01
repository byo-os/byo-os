//! Fingerprint readers, with [fprintd](https://fprint.freedesktop.org/). It knows the readers and the fingers, and only says whether
//! one is right.

use byo_kit::{tr, tr_later};
use std::collections::HashMap;
use std::time::Duration;

use futures_util::StreamExt as _;
use tokio::sync::oneshot;
use zbus::message::Type;
use zbus::{Connection, MatchRule, MessageStream, OwnedObjectPath, OwnedVariant};

use crate::bus::is_from;
use crate::readers::{Read, Reader, Tell};

const FPRINTD: &str = "net.reactivated.Fprint";
const MANAGER: &str = "net.reactivated.Fprint.Manager";
const DEVICE: &str = "net.reactivated.Fprint.Device";
const PATH: &str = "/net/reactivated/Fprint/Manager";

/// Before trying again with a reader that is used by something else, or has failed
const AGAIN: Duration = Duration::from_secs(1);
/// So often in a row it may fail for other reasons than the finger.
const FAILURES: u32 = 3;

/// The names of fprintd, and ours
pub const FINGERS: [(&str, &str); 10] = [
    ("right-index-finger", tr_later!("Right Index Finger")),
    ("right-thumb", tr_later!("Right Thumb")),
    ("right-middle-finger", tr_later!("Right Middle Finger")),
    ("right-ring-finger", tr_later!("Right Ring Finger")),
    ("right-little-finger", tr_later!("Right Little Finger")),
    ("left-index-finger", tr_later!("Left Index Finger")),
    ("left-thumb", tr_later!("Left Thumb")),
    ("left-middle-finger", tr_later!("Left Middle Finger")),
    ("left-ring-finger", tr_later!("Left Ring Finger")),
    ("left-little-finger", tr_later!("Left Little Finger")),
];

pub enum Want {
    Verify,
    /// The name of a finger
    Add(String),
}

pub fn start(user: &str, want: Want, tell: Tell) -> Reader {
    let (stop, mut stopped) = oneshot::channel::<()>();
    let user = user.to_owned();
    std::thread::spawn(move || {
        let run = async {
            let connection = Connection::system().await?;
            tokio::select! {
                result = read(&connection, &user, &want, &tell) => result,
                // fprintd lets go of the reader once the connection is gone.
                _ = &mut stopped => Ok(()),
            }
        };
        if let Err(e) = on_this_thread(run) {
            tell(Read::Ended(describe(&e)));
        }
    });
    Reader::new(move || {
        let _ = stop.send(());
    })
}

fn on_this_thread<T>(run: impl Future<Output = zbus::Result<T>>) -> zbus::Result<T> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    runtime.block_on(run)
}

/// What there is for fingers
#[derive(Debug, Clone, PartialEq, Default)]
pub enum There {
    /// fprintd isn't installed.
    NoService,
    #[default]
    NoReader,
    /// The fingers that it knows of someone
    Reader(Vec<String>),
}

impl There {
    pub fn known(&self) -> &[String] {
        match self {
            Self::Reader(known) => known,
            _ => &[],
        }
    }
}

pub fn there(user: &str) -> There {
    let run = async {
        let connection = Connection::system().await?;
        let ask = enrolled(&connection, user);
        let answer = tokio::time::timeout(Duration::from_secs(5), ask).await;
        answer.unwrap_or_else(|_| Err(zbus::Error::Failure("no answer".into())))
    };
    match on_this_thread(run) {
        Ok(known) => There::Reader(known),
        Err(e) => {
            tracing::info!("no fingerprint reader: {e}");
            match &*name(&e) {
                "ServiceUnknown" => There::NoService,
                _ => There::NoReader,
            }
        }
    }
}

async fn enrolled(connection: &Connection, user: &str) -> zbus::Result<Vec<String>> {
    let device = device(connection).await?;
    let fingers = call(connection, &device, "ListEnrolledFingers", &(user,)).await;
    match fingers {
        Ok(answer) => answer.body().deserialize(),
        Err(e) if name(&e) == "NoEnrolledPrints" => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

async fn device(connection: &Connection) -> zbus::Result<OwnedObjectPath> {
    let answer = connection
        .call_method(Some(FPRINTD), PATH, Some(MANAGER), "GetDefaultDevice", &())
        .await?;
    answer.body().deserialize()
}

async fn call<B>(
    connection: &Connection,
    device: &OwnedObjectPath,
    method: &str,
    body: &B,
) -> zbus::Result<zbus::Message>
where
    B: serde::Serialize + zbus::zvariant::DynamicType,
{
    connection
        .call_method(Some(FPRINTD), device, Some(DEVICE), method, body)
        .await
}

/// The last part of the name of an error
fn name(e: &zbus::Error) -> String {
    match e {
        zbus::Error::MethodError(name, ..) => {
            name.rsplit('.').next().unwrap_or_default().to_owned()
        }
        _ => String::new(),
    }
}

fn describe(e: &zbus::Error) -> String {
    let text = match &*name(e) {
        "NoSuchDevice" | "ServiceUnknown" => tr!("No fingerprint reader was found."),
        "NoEnrolledPrints" => tr!("The fingerprint reader doesn’t know any fingers."),
        "PermissionDenied" => tr!("You aren’t allowed to use the fingerprint reader."),
        "AlreadyInUse" => tr!("Another program is using the fingerprint reader."),
        _ => {
            tracing::warn!("the fingerprint reader doesn't work: {e}");
            tr!("The fingerprint reader doesn’t work.")
        }
    };
    text.to_owned()
}

/// What to do with the finger, for people
fn hint(result: &str) -> Option<&'static str> {
    Some(match result.split_once('-')?.1 {
        "retry-scan" => tr!("Try again."),
        "swipe-too-short" => tr!("Swipe your finger a bit longer."),
        "finger-not-centered" => tr!("Put your finger on the middle of the reader."),
        "remove-and-retry" => tr!("Lift your finger, then try again."),
        _ => return None,
    })
}

async fn read(connection: &Connection, user: &str, want: &Want, tell: &Tell) -> zbus::Result<()> {
    let device = device(connection).await?;
    let (signal, begin, end, body) = match want {
        Want::Verify => ("VerifyStatus", "VerifyStart", "VerifyStop", "any"),
        Want::Add(finger) => ("EnrollStatus", "EnrollStart", "EnrollStop", &**finger),
    };
    let rule = MatchRule::builder()
        .msg_type(Type::Signal)
        .sender(FPRINTD)
        .interface(DEVICE)
        .member(signal)
        .path(device.as_str())
        .build()?;
    // Before anything is started, so that none is missed
    let mut signals = MessageStream::for_match_rule(rule, connection, None).await?;
    while let Err(e) = call(connection, &device, "Claim", &(user,)).await {
        let is_verifying = matches!(want, Want::Verify);
        if name(&e) != "AlreadyInUse" || !is_verifying {
            return Err(e);
        }
        tokio::time::sleep(AGAIN).await;
    }
    let stages = match want {
        Want::Verify => 0,
        Want::Add(_) => stages(connection, &device).await.unwrap_or(0),
    };
    call(connection, &device, begin, &(body,)).await?;
    tell(Read::Waits);
    let (mut done, mut failures) = (0, 0);
    while let Some(signal) = signals.next().await {
        let signal = signal?;
        // Anyone on this computer can send us something that looks like it.
        if !is_from(connection, &signal, FPRINTD).await {
            tracing::warn!("someone says that they are the fingerprint reader");
            continue;
        }
        let (result, is_done): (String, bool) = signal.body().deserialize()?;
        match &*result {
            "verify-match" => {
                tell(Read::Right);
                let _ = call(connection, &device, end, &()).await;
                let _ = call(connection, &device, "Release", &()).await;
                return Ok(());
            }
            "verify-no-match" => {
                failures = 0;
                tell(Read::Wrong);
            }
            "enroll-completed" => {
                let _ = call(connection, &device, end, &()).await;
                let _ = call(connection, &device, "Release", &()).await;
                tell(Read::Fingers);
                return Ok(());
            }
            "enroll-stage-passed" => {
                done += 1;
                let percent = done * 100 / stages.max(done + 1);
                tell(Read::Step(percent.min(99) as u8));
            }
            "enroll-duplicate" => {
                let why = tr!("The fingerprint reader knows this finger already.");
                tell(Read::Ended(why.into()));
                return Ok(());
            }
            "enroll-data-full" => {
                let why = tr!("The fingerprint reader has no space for another finger.");
                tell(Read::Ended(why.into()));
                return Ok(());
            }
            "verify-disconnected" | "enroll-disconnected" => {
                tell(Read::Ended(
                    tr!("The fingerprint reader was disconnected.").into(),
                ));
                return Ok(());
            }
            result if hint(result).is_some() => {
                tell(Read::Hint(hint(result).unwrap_or_default().to_owned()));
            }
            result => {
                tracing::warn!("the fingerprint reader says {result}");
                failures += 1;
                if is_done && (failures >= FAILURES || matches!(want, Want::Add(_))) {
                    tell(Read::Ended(
                        tr!("The fingerprint reader doesn’t work.").into(),
                    ));
                    return Ok(());
                }
                tokio::time::sleep(AGAIN).await;
            }
        }
        if is_done {
            // The next finger
            call(connection, &device, end, &()).await?;
            call(connection, &device, begin, &(body,)).await?;
        }
    }
    Ok(())
}

/// How often someone has to touch it until it knows a finger
async fn stages(connection: &Connection, device: &OwnedObjectPath) -> Option<u32> {
    let answer = connection
        .call_method(
            Some(FPRINTD),
            device,
            Some("org.freedesktop.DBus.Properties"),
            "GetAll",
            &(DEVICE,),
        )
        .await
        .ok()?;
    let all: HashMap<String, OwnedVariant> = answer.body().deserialize().ok()?;
    let stages = i32::try_from(all.get("num-enroll-stages")?.try_clone().ok()?).ok()?;
    u32::try_from(stages).ok().filter(|s| *s > 0)
}

#[cfg(test)]
mod tests;
