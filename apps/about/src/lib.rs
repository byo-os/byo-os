//! What this computer is, for the window about it and for the page in the settings.

use std::fs::read_to_string;
use std::process::Command;
use std::time::Duration;

use byo_kit::programs;
use byo_kit::tr;

/// What something is called, and what it is, if anyone knows
type Fact = (&'static str, Option<String>);
pub type Facts = Vec<(&'static str, String)>;

/// The value after a name such as `MemTotal:`
fn line<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut lines = text.lines().filter_map(|l| l.split_once([':', '=']));
    let (_, value) = lines.find(|(n, _)| n.trim() == name)?;
    Some(value.trim().trim_matches('"')).filter(|v| !v.is_empty())
}

/// What there is to say. Whatever can't be found out isn't there.
pub fn facts() -> Facts {
    let all = if cfg!(target_os = "macos") {
        let names = [
            "kern.hostname",
            "hw.model",
            "machdep.cpu.brand_string",
            "hw.memsize",
            "kern.osproductversion",
            "kern.osrelease",
        ];
        // Even if it doesn't know one of them, it says the others.
        let mut sysctl = Command::new("/usr/sbin/sysctl");
        let answer = programs::run(sysctl.args(names), Duration::from_secs(5));
        mac(&answer.map_or(String::new(), |a| a.text()))
    } else {
        linux()
    };
    all.into_iter().filter_map(|(n, f)| Some((n, f?))).collect()
}

fn processor(name: &str) -> String {
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let name = name.split('@').next().unwrap_or(name);
    let name = name.replace("(R)", "").replace("(TM)", "");
    let words: Vec<_> = name.split_whitespace().filter(|w| *w != "CPU").collect();
    format!("{} × {threads}", words.join(" "))
}

fn memory(bytes: f64) -> String {
    let size = byo_kit::formats::fixed((bytes / f64::from(1 << 30)).ceil(), 0);
    tr!("{size} GB", size)
}

/// From an answer of `sysctl`
fn mac(answer: &str) -> [Fact; 6] {
    let get = |name| line(answer, name).map(str::to_owned);
    [
        (tr!("Name"), get("kern.hostname")),
        // Translators: The model of a computer or a part, such as a product name
        (tr!("Model"), get("hw.model")),
        (
            tr!("Processor"),
            get("machdep.cpu.brand_string").map(|n| processor(&n)),
        ),
        (
            tr!("Memory"),
            get("hw.memsize").and_then(|m| m.parse().ok()).map(memory),
        ),
        (
            tr!("Base system"),
            get("kern.osproductversion").map(|v| format!("macOS {v}")),
        ),
        (
            tr!("Kernel"),
            get("kern.osrelease").map(|k| format!("Darwin {k}")),
        ),
    ]
}

fn linux() -> [Fact; 6] {
    let read = |file: &str| read_to_string(file).unwrap_or_default();
    let text = |file: &str| Some(read(file).trim().to_owned()).filter(|t| !t.is_empty());
    let (cpu, all, release) = (
        read("/proc/cpuinfo"),
        read("/proc/meminfo"),
        read("/etc/os-release"),
    );
    let kib = line(&all, "MemTotal").and_then(|m| m.split(' ').next()?.parse::<f64>().ok());
    let kernel = text("/proc/sys/kernel/osrelease");
    [
        (tr!("Name"), text("/proc/sys/kernel/hostname")),
        (
            // Translators: The model of a computer or a part, such as a product name
            tr!("Model"),
            text("/sys/devices/virtual/dmi/id/product_name"),
        ),
        (tr!("Processor"), line(&cpu, "model name").map(processor)),
        (tr!("Memory"), kib.map(|k| memory(k * 1024.0))),
        (
            tr!("Base system"),
            line(&release, "PRETTY_NAME").map(str::to_owned),
        ),
        (tr!("Kernel"), kernel.map(|k| format!("Linux {k}"))),
    ]
}

/// Of BYO/OS. [`version`] is for people.
pub const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"));

pub fn version() -> String {
    tr!("Version {number}", number = env!("CARGO_PKG_VERSION"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines() {
        let text = "a\t: 1\nmodel name\t: X 2: y\nPRETTY_NAME=\"Z 1\"\n";
        assert_eq!(line(text, "model name"), Some("X 2: y"));
        assert_eq!(line(text, "PRETTY_NAME"), Some("Z 1"));
        assert_eq!(line(text, "b"), None);
        let answer =
            "hw.model: Mac14,2\nmachdep.cpu.brand_string: Apple M2\nhw.memsize: 17179869184\n";
        let facts = mac(answer);
        assert_eq!(facts[0].1, None);
        assert_eq!(facts[1].1.as_deref(), Some("Mac14,2"));
        assert!(facts[2].1.as_ref().unwrap().starts_with("Apple M2 × "));
        assert_eq!(facts[3].1.as_deref(), Some("16 GB"));
    }
}
