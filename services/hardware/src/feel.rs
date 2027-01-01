//! What keys on a screen feel and sound like, for the keyboard: a short click, and the motor of a phone. That is asked through
//! feedbackd, as it knows which motor there is, and whether someone has turned all of that off.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use byo::Prop;
use byo_kit::component;
use byo_kit::folders;
use byo_kit::out::flag;
use byo_kit::page::flag_if;
use tokio::sync::mpsc::UnboundedSender;
use zbus::Connection;
use zbus::Variant;
use zbus::fdo::DBusProxy;

use crate::{Input, Shown};

pub const KIND: &str = "key-feedback";
const FEEDBACK: &str = "org.sigxcpu.Feedback";

/// If someone types faster than these end, some are left out.
const MOST: usize = 4;

const RATE: u32 = 48_000;

/// A click, as a WAV file: a low knock that ends right away, with a bit of the noise that plastic makes
fn click() -> Vec<u8> {
    let count = RATE / 100;
    let mut noise: u32 = 0x1234_5678;
    let samples = (0..count).flat_map(|i| {
        noise ^= noise << 13;
        noise ^= noise >> 17;
        noise ^= noise << 5;
        let time = f64::from(i) / f64::from(RATE);
        let rough = f64::from(noise) / f64::from(u32::MAX) * 2.0 - 1.0;
        let knock = (time * 1_150.0 * std::f64::consts::TAU).sin() * (-time * 700.0).exp();
        let loud = 0.16 * knock + 0.05 * rough * (-time * 1_800.0).exp();
        ((loud * f64::from(i16::MAX)) as i16).to_le_bytes()
    });
    let samples: Vec<u8> = samples.collect();
    let size = samples.len() as u32;
    let mut file = b"RIFF".to_vec();
    file.extend((size + 36).to_le_bytes());
    file.extend(b"WAVEfmt ");
    file.extend(16u32.to_le_bytes());
    // Whole numbers, one channel
    file.extend(1u16.to_le_bytes());
    file.extend(1u16.to_le_bytes());
    file.extend(RATE.to_le_bytes());
    file.extend((RATE * 2).to_le_bytes());
    file.extend(2u16.to_le_bytes());
    file.extend(16u16.to_le_bytes());
    file.extend(b"data");
    file.extend(size.to_le_bytes());
    file.extend(samples);
    file
}

fn player() -> Option<PathBuf> {
    ["pw-play", "paplay", "afplay"]
        .into_iter()
        .find_map(component::program)
}

fn play(player: &Path, file: &Path) -> io::Result<Child> {
    Command::new(player)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

#[derive(Default)]
pub struct Feel {
    player: Option<PathBuf>,
    /// The click, which is written once it is needed
    file: Option<PathBuf>,
    playing: Vec<Child>,
    /// Who vibrates
    motor: Option<Connection>,
}

impl Feel {
    /// Find out what this computer can do. `sender` gets whoever vibrates, if there is somebody.
    pub fn start(sender: UnboundedSender<Input>) -> Self {
        tokio::spawn(async move {
            if let Some(connection) = find_motor().await {
                let _ = sender.send(Input::Motor(connection));
            }
        });
        Self {
            player: player(),
            ..Self::default()
        }
    }

    pub fn set_motor(&mut self, motor: Connection) {
        self.motor = Some(motor);
    }

    /// What others can see of it
    pub fn show(&self) -> Option<Shown> {
        let mut props = Vec::new();
        flag_if(&mut props, "sound", self.player.is_some());
        flag_if(&mut props, "haptics", self.motor.is_some());
        (!props.is_empty()).then(|| (KIND, KIND.to_owned(), props))
    }

    /// Someone has pressed a key.
    pub fn tap(&mut self, props: &[Prop]) {
        if props.contains(&flag("sound")) {
            self.click();
        }
        if let Some(motor) = self
            .motor
            .clone()
            .filter(|_| props.contains(&flag("haptics")))
        {
            tokio::spawn(async move {
                if let Err(e) = vibrate(&motor).await {
                    tracing::debug!("can't vibrate: {e}");
                }
            });
        }
    }

    fn click(&mut self) {
        self.playing
            .retain_mut(|p| matches!(p.try_wait(), Ok(None)));
        let Some(player) = self.player.clone().filter(|_| self.playing.len() < MOST) else {
            return;
        };
        if self.file.is_none() {
            let file = folders::runtime("byo-hardware").map(|f| f.join("key.wav"));
            self.file = file
                .and_then(|f| std::fs::write(&f, click()).map(|()| f))
                .inspect_err(|e| tracing::warn!("can't write the sound of keys: {e}"))
                .ok();
        }
        let Some(file) = &self.file else {
            return;
        };
        match play(&player, file) {
            Ok(child) => self.playing.push(child),
            Err(e) => tracing::debug!("can't play the sound of keys: {e}"),
        }
    }
}

async fn find_motor() -> Option<Connection> {
    let connection = Connection::session().await.ok()?;
    let bus = DBusProxy::new(&connection).await.ok()?;
    let names = bus.list_activatable_names().await.ok()?;
    let is_there = names.iter().any(|n| n.as_str() == FEEDBACK)
        || bus.name_has_owner(FEEDBACK.try_into().ok()?).await.ok()?;
    is_there.then_some(connection)
}

async fn vibrate(motor: &Connection) -> zbus::Result<()> {
    // The sound is ours, and has a setting of its own.
    let hints = HashMap::from([("profile", Variant::from("quiet"))]);
    let arguments = ("byo-keyboard", "button-pressed", hints, -1i32);
    let path = "/org/sigxcpu/Feedback";
    motor
        .call_method(
            Some(FEEDBACK),
            path,
            Some(FEEDBACK),
            "TriggerFeedback",
            &arguments,
        )
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_sound_that_is_not_loud() {
        let file = click();
        let size = u32::from_le_bytes(file[4..8].try_into().unwrap());
        assert_eq!(size as usize + 8, file.len());
        let samples = file[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| i16::from_le_bytes(*b));
        let samples: Vec<i32> = samples.map(i32::from).collect();
        assert!(samples.len() < RATE as usize / 50);
        let most = samples.iter().map(|s| s.abs()).max().unwrap();
        assert!((2_000..8_000).contains(&most), "{most}");
        // It doesn't end with a crack.
        assert!(samples.last().unwrap().abs() < 50);
    }

    #[test]
    fn computers_without_any_of_it() {
        let mut feel = Feel::default();
        assert!(feel.show().is_none());
        feel.tap(&[flag("sound"), flag("haptics")]);
        assert!(feel.playing.is_empty() && feel.file.is_none());
    }
}
