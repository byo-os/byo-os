//! Turning displays off and on, and sleep, with the programs that there are for it.

use std::process::{Command, Stdio};
use std::time::Duration;

use byo_kit::programs;

const PATIENCE: Duration = Duration::from_secs(5);

/// Who does it. Tests have another one.
pub trait Power {
    fn display(&self, is_on: bool);
    fn sleep(&self);
}

pub struct Real;

fn has(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// Returns whether one of them has done it.
fn try_all(all: &[&[&str]]) -> bool {
    all.iter().any(|words| {
        let mut command = Command::new(words[0]);
        command.args(&words[1..]).stdin(Stdio::null());
        match programs::run(&mut command, PATIENCE) {
            Ok(done) if done.is_right() => true,
            Ok(done) => {
                tracing::info!("{} says {:?}", words[0], done.text());
                false
            }
            // It isn't installed.
            Err(_) => false,
        }
    })
}

/// How a display is turned off depends on what shows our compositor. If nobody can, it stays black.
fn displays(is_on: bool) -> Vec<&'static [&'static str]> {
    let mut all: Vec<&[&str]> = Vec::new();
    if cfg!(target_os = "macos") {
        all.push(match is_on {
            true => &["caffeinate", "-u", "-t", "1"],
            false => &["pmset", "displaysleepnow"],
        });
        return all;
    }
    if has("WAYLAND_DISPLAY") {
        all.push(match is_on {
            true => &["wlopm", "--on", "*"],
            false => &["wlopm", "--off", "*"],
        });
    }
    if has("DISPLAY") {
        all.push(match is_on {
            true => &["xset", "dpms", "force", "on"],
            false => &["xset", "dpms", "force", "off"],
        });
    }
    all
}

impl Power for Real {
    fn display(&self, is_on: bool) {
        std::thread::spawn(move || {
            if !try_all(&displays(is_on)) && !is_on {
                tracing::info!("the display stays black, as nobody can turn it off");
            }
        });
    }

    fn sleep(&self) {
        std::thread::spawn(|| {
            let sleep: &[&str] = match cfg!(target_os = "macos") {
                true => &["pmset", "sleepnow"],
                // `byo-lock` hears about it, and locks the screen before.
                false => &["systemctl", "suspend"],
            };
            if !try_all(&[sleep]) {
                tracing::warn!("the computer can't sleep");
            }
        });
    }
}
