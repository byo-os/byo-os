//! How busy graphics cards are, as far as everyone may know it.
//!
//! Drivers on Linux have files for that, except for that of Nvidia, which comes with a program. On a
//! Mac, `ioreg` knows it. All of them can take a while, so this has a thread of its own.

use std::process::Command;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// Programs have to be started for some, so this isn't as often as for the rest.
const EVERY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gpu {
    pub name: String,
    /// In percent
    pub load: Option<f64>,
    /// In use, and how much there is
    pub memory: Option<(f64, f64)>,
    /// It has no memory of its own, so nobody knows how much of it there could be.
    pub shared: Option<f64>,
    /// In °C
    pub heat: Option<f64>,
    /// In watts
    pub power: Option<f64>,
}

impl Gpu {
    fn is_known(&self) -> bool {
        self.load.is_some() || self.memory.is_some() || self.shared.is_some()
    }
}

/// Tell what there is as long as someone wants to know it.
pub fn watch(orders: &Receiver<bool>, tell: impl Fn(Vec<Gpu>)) {
    let mut is_on = false;
    let mut programs = Programs::default();
    loop {
        let order = match is_on {
            true => orders.recv_timeout(EVERY),
            false => orders.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match order {
            Ok(new) => is_on = new,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if is_on {
            tell(programs.read());
        }
    }
}

/// Those that don't work once aren't tried again.
#[derive(Default)]
struct Programs {
    has_failed: bool,
}

impl Programs {
    fn run(&mut self, name: &str, arguments: &[&str]) -> Option<String> {
        if self.has_failed {
            return None;
        }
        let output = Command::new(name)
            .args(arguments)
            .stdin(std::process::Stdio::null())
            .output();
        match output {
            Ok(output) if output.status.success() => {
                Some(String::from_utf8_lossy(&output.stdout).into_owned())
            }
            _ => {
                self.has_failed = true;
                None
            }
        }
    }

    fn read(&mut self) -> Vec<Gpu> {
        let mut all = match cfg!(target_os = "macos") {
            true => {
                let arguments = ["-r", "-d", "1", "-w", "0", "-c", "IOAccelerator"];
                let text = self.run("ioreg", &arguments);
                parse_ioreg(&text.unwrap_or_default())
            }
            false => {
                let query = "--query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu,\
                     power.draw";
                let format = "--format=csv,noheader,nounits";
                let mut all = read_cards();
                let text = self.run("nvidia-smi", &[query, format]);
                all.extend(parse_nvidia(&text.unwrap_or_default()));
                all
            }
        };
        all.retain(Gpu::is_known);
        all
    }
}

/// The files of the drivers of AMD and some others
fn read_cards() -> Vec<Gpu> {
    let entries = std::fs::read_dir("/sys/class/drm").into_iter().flatten();
    let mut cards: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    // The others are its connectors, such as `card0-DP-1`.
    cards.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let number = name.strip_prefix("card").unwrap_or_default();
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
    });
    cards.sort();
    let cards = cards.iter().map(|card| {
        let device = card.join("device");
        let read = |name: &str| std::fs::read_to_string(device.join(name)).ok();
        let sensors = std::fs::read_dir(device.join("hwmon"))
            .into_iter()
            .flatten();
        let sensors: Vec<_> = sensors.flatten().map(|e| e.path()).collect();
        let sensor = |name: &str| {
            let mut found = sensors.iter().map(|s| s.join(name));
            found.find_map(|path| std::fs::read_to_string(path).ok())
        };
        card_of(&read, &sensor)
    });
    cards.collect()
}

/// Both read a file, of the card and of its sensors.
fn card_of(read: &dyn Fn(&str) -> Option<String>, sensor: &dyn Fn(&str) -> Option<String>) -> Gpu {
    let parse = |text: String| text.trim().parse::<f64>().ok();
    let number = |name: &str| read(name).and_then(parse);
    let measured = |name: &str| sensor(name).and_then(parse);
    let memory = number("mem_info_vram_used").zip(number("mem_info_vram_total"));
    let name = match read("vendor").unwrap_or_default().trim() {
        "0x1002" => "AMD",
        "0x8086" => "Intel",
        "0x10de" => "Nvidia",
        _ => "",
    };
    Gpu {
        name: name.to_owned(),
        load: number("gpu_busy_percent"),
        memory: memory.filter(|(_, total)| *total > 0.0),
        shared: None,
        heat: measured("temp1_input").map(|h| h / 1000.0),
        power: measured("power1_average")
            .or_else(|| measured("power1_input"))
            .map(|p| p / 1e6),
    }
}

/// A line for each, with what was asked for. What a card doesn't know is `[N/A]`.
fn parse_nvidia(text: &str) -> Vec<Gpu> {
    const MIB: f64 = 1024.0 * 1024.0;
    let cards = text.lines().filter_map(|line| {
        // The name could have a comma in it.
        let mut parts = line.rsplitn(6, ',').map(str::trim);
        let mut number = || parts.next().map(|p| p.parse::<f64>().ok());
        let power = number()?;
        let (heat, total, used, load) = (number()?, number()?, number()?, number()?);
        Some(Gpu {
            name: parts.next()?.to_owned(),
            load,
            memory: used.zip(total).map(|(u, t)| (u * MIB, t * MIB)),
            shared: None,
            heat,
            power,
        })
    });
    cards.collect()
}

/// The first number after `"name"=`
pub fn number_of(text: &str, name: &str) -> Option<f64> {
    let (_, rest) = text.split_once(&format!("\"{name}\"="))?;
    let end = rest.find(|c: char| !c.is_ascii_digit());
    rest[..end.unwrap_or(rest.len())].parse().ok()
}

/// Each object begins with `+-o`, and has a line for each of its properties.
fn parse_ioreg(text: &str) -> Vec<Gpu> {
    let objects = text.split("+-o ").skip(1);
    let cards = objects.map(|object| {
        let line = |name: &str| {
            let start = format!("\"{name}\" = ");
            let mut lines = object.lines();
            lines.find_map(|l| l.trim_start_matches([' ', '|']).strip_prefix(&start))
        };
        let statistics = line("PerformanceStatistics").unwrap_or_default();
        let model = line("model").unwrap_or_default();
        // Some have it as data in hexadecimal, which says nothing to anyone.
        let model = model.strip_prefix('"').and_then(|m| m.strip_suffix('"'));
        Gpu {
            name: model.unwrap_or_default().to_owned(),
            load: number_of(statistics, "Device Utilization %")
                .or_else(|| number_of(statistics, "GPU Activity(%)")),
            memory: None,
            shared: number_of(statistics, "In use system memory"),
            heat: None,
            power: None,
        }
    });
    cards.collect()
}

/// Without news for longer than this, nobody knows how busy it is now.
pub const FRESH: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn macs() {
        let text = "\
+-o AGXAcceleratorG13G  <class AGXAcceleratorG13G, id 0x1000003c4, registered, matched>
  | {
  |   \"model\" = \"Apple M1\"
  |   \"PerformanceStatistics\" = {\"In use system memory (driver)\"=0,\"Alloc system memory\"=6157107200,\
\"Tiler Utilization %\"=7,\"Device Utilization %\"=23,\"Renderer Utilization %\"=22,\"In use system memory\"=842006528}
  |   \"gpu-core-count\" = 8
  | }
+-o Other  <class Other>
    {
      \"model\" = <414d44>
    }
";
        let all = parse_ioreg(text);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].name, "Apple M1");
        assert_eq!(all[0].load, Some(23.0));
        assert_eq!(all[0].shared, Some(842_006_528.0));
        assert!(!all[1].is_known() && all[1].name.is_empty());
        assert!(parse_ioreg("").is_empty());
    }

    #[test]
    fn nvidia() {
        let all = parse_nvidia(
            "NVIDIA A, B, 12, 1024, 8192, 51, 30.5\nOld, [N/A], 10, 20, [N/A], [N/A]\nno\n",
        );
        assert_eq!(all.len(), 2);
        assert_eq!((&*all[0].name, all[0].load), ("NVIDIA A, B", Some(12.0)));
        assert_eq!(all[0].memory, Some((1_073_741_824.0, 8_589_934_592.0)));
        assert_eq!((all[0].heat, all[0].power), (Some(51.0), Some(30.5)));
        assert_eq!((all[1].load, all[1].heat), (None, None));
        assert!(all[1].is_known());
    }

    #[test]
    fn cards() {
        let read = |name: &str| {
            let text = match name {
                "vendor" => "0x1002\n",
                "gpu_busy_percent" => "37\n",
                "mem_info_vram_used" => "1000\n",
                "mem_info_vram_total" => "4000\n",
                _ => return None,
            };
            Some(text.to_owned())
        };
        let sensor = |name: &str| match name {
            "temp1_input" => Some("46000\n".to_owned()),
            "power1_input" => Some("12500000\n".to_owned()),
            _ => None,
        };
        let card = card_of(&read, &sensor);
        assert_eq!(
            (card.load, card.memory),
            (Some(37.0), Some((1000.0, 4000.0)))
        );
        assert_eq!((&*card.name, card.heat), ("AMD", Some(46.0)));
        assert_eq!(card.power, Some(12.5));
        assert!(!card_of(&|_| None, &|_| None).is_known());
    }
}
