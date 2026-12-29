//! Asks other devices of the same person, and answers them. The question goes to where the files are, never the index. Only
//! what is found in files, by one's own devices: mail and so on are never told to others.

use std::net::Shutdown;
use std::path::{Component, Path};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use byo::Prop;
use byo_peers::{Class, Error, Incoming, Pass, Server, read_message, write_message};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::extract::clean;
use crate::find::FileHit;
use crate::kinds::Kind;
use crate::results::Hit;

pub const SERVICE: &str = "find";
pub const FEATURE: &str = "search";
/// Later answers don't count.
pub const PATIENCE: Duration = Duration::from_millis(1500);
/// More results than that aren't wanted from afar.
pub const MOST: usize = 20;
/// Questions that are answered at once
const AT_ONCE: usize = 4;
const LONGEST_TEXT: usize = 1000;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Question {
    pub text: String,
    pub limit: usize,
    /// Without them, the answer is much smaller, for slow or expensive networks.
    pub snippets: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Found {
    path: String,
    kind: String,
    snippet: String,
    changed: i64,
    score: f64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Answer {
    results: Vec<Found>,
}

/// Ask a device, with what `.pass` has said. This takes at most [`PATIENCE`].
pub fn ask(
    props: &[Prop],
    question: &Question,
    device: &str,
    name: &str,
) -> Result<Vec<Hit>, Error> {
    let end = Instant::now() + PATIENCE;
    let pass = Pass::parse(props)?
        .class(Class::Normal)
        .args(json!(question));
    // Whole seconds count there.
    let mut stream = pass.wait(Duration::from_secs(1)).open()?;
    let left = end.saturating_duration_since(Instant::now());
    if left.is_zero() {
        return Err(Error::Lost);
    }
    // One that sends a byte from time to time would never be too late otherwise.
    if let Ok(other) = stream.try_clone() {
        std::thread::spawn(move || {
            std::thread::sleep(left);
            let _ = other.shutdown(Shutdown::Both);
        });
    }
    let answer = read_message::<Answer>(&mut stream, byo_peers::wire::LONGEST);
    let _ = stream.shutdown(Shutdown::Both);
    let answer = answer.map_err(|_| Error::Lost)?.ok_or(Error::Lost)?;
    let found = answer.results.into_iter().take(question.limit.min(MOST));
    Ok(found.filter_map(|f| f.hit(device, name)).collect())
}

/// Whether it is a path that can't lead anywhere else
fn is_plain(path: &str) -> bool {
    let is_fine = |c: Component| matches!(c, Component::RootDir | Component::Normal(_));
    path.starts_with('/')
        && path.len() <= 4096
        && !path.contains(char::is_control)
        && Path::new(path).components().all(is_fine)
}

impl Found {
    /// Whatever the other device says is only text.
    fn hit(self, device: &str, name: &str) -> Option<Hit> {
        if !is_plain(&self.path) {
            return None;
        }
        let path = Path::new(&self.path);
        let title = path.file_name()?.to_str()?.to_owned();
        // It can't have mails or settings for us.
        let kind = Some(Kind::of_file(&title)).filter(|_| self.kind != Kind::Folder.name());
        Some(Hit {
            kind: kind.unwrap_or(Kind::Folder).name().into(),
            title,
            detail: path.parent()?.to_str()?.to_owned(),
            snippet: clean(&self.snippet, 300).replace('\n', " "),
            place: format!("remote://{device}{}", self.path),
            device: device.to_owned(),
            label: name.to_owned(),
            date: Some(self.changed).filter(|c| (0..=100_000_000_000).contains(c)),
            score: if self.score.is_finite() {
                self.score
            } else {
                0.0
            },
            ..Hit::default()
        })
    }
}

/// Counts as long as it is there.
struct Turn(Arc<AtomicUsize>);

impl Turn {
    fn take(count: &Arc<AtomicUsize>) -> Option<Self> {
        let turn = Self(count.clone());
        (count.fetch_add(1, Ordering::Relaxed) < AT_ONCE).then_some(turn)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Answer others until `byo-devices` ends. `find` may only return what is in files.
pub fn serve<F>(mut server: Server, find: F)
where
    F: Fn(&Question) -> Vec<FileHit> + Send + Sync + 'static,
{
    let find = Arc::new(find);
    let count = Arc::default();
    while let Some(incoming) = server.next_stream() {
        let peer = incoming.peer();
        if !peer.own || peer.feature != FEATURE {
            incoming.refuse(Error::Denied);
            continue;
        }
        let Ok(question) = serde_json::from_value::<Question>(incoming.args().clone()) else {
            incoming.refuse(Error::Unknown);
            continue;
        };
        let Some(turn) = Turn::take(&count) else {
            incoming.refuse(Error::Busy);
            continue;
        };
        let find = find.clone();
        std::thread::spawn(move || {
            let _turn = turn;
            answer(incoming, question, &*find);
        });
    }
}

fn answer(incoming: Incoming, mut question: Question, find: &dyn Fn(&Question) -> Vec<FileHit>) {
    // Before anything else, as the other side can only stop waiting for an answer once the stream is open
    let Ok(mut stream) = incoming.accept() else {
        return;
    };
    question.limit = question.limit.clamp(1, MOST);
    question
        .text
        .truncate(question.text.floor_char_boundary(LONGEST_TEXT));
    let mut results: Vec<Found> = Vec::new();
    // For what has to fit into one message, with some space for what is around it
    let mut left = byo_peers::wire::LONGEST - 1024;
    for hit in find(&question).into_iter().take(question.limit) {
        // The other side couldn't open one whose name can't be written down.
        let Some(path) = hit.path.to_str().filter(|p| is_plain(p)) else {
            continue;
        };
        let found = Found {
            path: path.to_owned(),
            kind: hit.kind.name().into(),
            snippet: if question.snippets {
                hit.snippet
            } else {
                String::new()
            },
            changed: hit.changed,
            score: hit.score,
        };
        let length = serde_json::to_vec(&found).map_or(usize::MAX, |t| t.len() + 1);
        if length > left {
            break;
        }
        left -= length;
        results.push(found);
    }
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    if write_message(&mut stream, &Answer { results }).is_ok() {
        let _ = stream.shutdown(Shutdown::Write);
    }
}

#[cfg(test)]
mod tests {
    use byo_peers::Peer;
    use byo_peers::testing::{Daemon, own_peer};

    use super::*;

    fn hit(path: &str) -> FileHit {
        FileHit {
            path: path.into(),
            kind: Kind::of_file(path),
            snippet: "a snippet".into(),
            score: 1.0,
            changed: 5,
        }
    }

    fn question(text: &str) -> Question {
        Question {
            text: text.into(),
            limit: 100,
            snippets: false,
        }
    }

    #[test]
    fn asks_and_answers() {
        let daemon = Daemon::new();
        let server = daemon.server(SERVICE);
        std::thread::spawn(move || {
            serve(server, |question| {
                if question.text == "slow" {
                    std::thread::sleep(PATIENCE * 2);
                }
                (0..5000)
                    .map(|n| hit(&format!("/home/ana/{n}.txt")))
                    .chain([hit("/a\nb")])
                    .collect()
            });
        });
        let ask = |text: &str, peer: &Peer| {
            ask(
                &daemon.pass(SERVICE, peer),
                &question(text),
                "laptop",
                "Laptop",
            )
        };
        let peer = Peer {
            feature: FEATURE.into(),
            ..own_peer("Desk")
        };
        let found = ask("report", &peer).unwrap();
        assert_eq!(found.len(), MOST);
        assert_eq!(found[0].place, "remote://laptop/home/ana/0.txt");
        assert_eq!(
            (found[0].snippet.as_str(), found[0].label.as_str()),
            ("", "Laptop")
        );
        let start = Instant::now();
        assert!(ask("slow", &peer).is_err());
        assert!(start.elapsed() < PATIENCE * 2);
        // Others get nothing, and neither does one that was allowed something else.
        assert!(
            ask(
                "report",
                &Peer {
                    own: false,
                    ..peer.clone()
                }
            )
            .is_err()
        );
        assert!(
            ask(
                "report",
                &Peer {
                    feature: "send".into(),
                    ..peer
                }
            )
            .is_err()
        );
    }

    #[test]
    fn paths_from_others() {
        for path in ["a", "", "/a/../b", "/a\nb", "remote://x/a"] {
            assert!(!is_plain(path), "{path}");
        }
        assert!(is_plain("/home/ana/Ä b.txt"));
        let found = Found {
            path: "/a/b.txt".into(),
            kind: "setting".into(),
            score: f64::NAN,
            ..Found::default()
        };
        let hit = found.hit("x", "X").unwrap();
        assert_eq!((hit.kind.as_str(), hit.score), ("text", 0.0));
    }
}
