//! Downloading the dictionaries, which the script of `byo-conversion` does.

use std::io::{BufRead, BufReader, Read};
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};

use crate::service::Progress;

const SCRIPT: &str = include_str!("../../../libs/conversion/fetch.sh");

/// A download that is under way: the group of its processes, as the script starts others
pub struct Fetch(u32);

impl Fetch {
    /// `tell` hears how far it is, and `end` whether it worked.
    pub fn start(
        tell: impl Fn(Progress) + Send + 'static,
        end: impl FnOnce(Result<(), String>) + Send + 'static,
    ) -> std::io::Result<Self> {
        let mut command = Command::new("sh");
        // It is next to this program, which doesn't have to be in the `PATH`.
        let build = std::env::current_exe()?.with_file_name("byo-conversion-build");
        if build.exists() {
            command.env("BYO_CONVERSION_BUILD", build);
        }
        let mut child = command
            .args(["-c", SCRIPT])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let said = child.stdout.take();
        let errors = child.stderr.take();
        let fetch = Self(child.id());
        std::thread::spawn(move || {
            // One that isn't read would wait at some point.
            let errors = std::thread::spawn(move || {
                let mut text = Vec::new();
                if let Some(Err(e)) = errors.map(|mut e| e.read_to_end(&mut text)) {
                    tracing::warn!("can't read what went wrong: {e}");
                }
                String::from_utf8_lossy(&text).into_owned()
            });
            let lines = said.into_iter().flat_map(|s| BufReader::new(s).lines());
            lines
                .map_while(Result::ok)
                .filter_map(|l| progress(&l))
                .for_each(tell);
            let trouble = errors.join().unwrap_or_default();
            let status = child.wait();
            end(match status {
                Ok(status) if status.success() => Ok(()),
                Ok(_) => {
                    tracing::error!("can't download the dictionaries: {}", trouble.trim());
                    let last = trouble.lines().rfind(|l| !l.trim().is_empty());
                    Err(last.unwrap_or("The download has failed").to_owned())
                }
                Err(e) => Err(e.to_string()),
            });
        });
        Ok(fetch)
    }

    pub fn stop(&self) {
        // It removes what is there of it.
        let kill = format!("kill -TERM -{}", self.0);
        let killed = Command::new("sh").args(["-c", &kill]).status();
        if !killed.is_ok_and(|s| s.success()) {
            tracing::warn!("can't stop the download");
        }
    }
}

/// A line of the script such as `progress 1200 90000`, in bytes
fn progress(line: &str) -> Option<Progress> {
    let mut numbers = line.strip_prefix("progress ")?.split_whitespace();
    let mut next = || numbers.next()?.parse().ok();
    Some(Progress {
        done: next()?,
        total: next()?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_script_says() {
        let half = Progress {
            done: 50,
            total: 100,
        };
        assert_eq!(progress("progress 50 100"), Some(half));
        assert_eq!(progress("progress 50"), None);
        assert_eq!(progress("Unpacking 50 100"), None);
    }
}
