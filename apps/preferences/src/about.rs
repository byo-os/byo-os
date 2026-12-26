//! What this computer is.

use std::fs::read_to_string;
use std::process::Command;

use byo_kit::icons::decode;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::Page;

use crate::parts::{Rows, button, card, row};

/// What something is called, and what it is, if anyone knows
type Fact = (&'static str, Option<String>);
pub type Facts = Vec<(&'static str, String)>;

const LOGO: &[u8] = include_bytes!("logo.png");

pub fn logo(out: &byo_kit::out::SharedOut) -> Option<Image> {
    let picture = decode(LOGO, 512)?;
    Some(out.lock().upload(&picture))
}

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
        let answer = Command::new("/usr/sbin/sysctl").args(names).output();
        mac(&answer.map_or_else(
            |_| String::new(),
            |a| String::from_utf8_lossy(&a.stdout).into(),
        ))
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
    format!("{:.0} GB", (bytes / f64::from(1 << 30)).ceil())
}

/// From an answer of `sysctl`
fn mac(answer: &str) -> [Fact; 6] {
    let get = |name| line(answer, name).map(str::to_owned);
    [
        ("Name", get("kern.hostname")),
        ("Model", get("hw.model")),
        (
            "Processor",
            get("machdep.cpu.brand_string").map(|n| processor(&n)),
        ),
        (
            "Memory",
            get("hw.memsize").and_then(|m| m.parse().ok()).map(memory),
        ),
        (
            "Based on",
            get("kern.osproductversion").map(|v| format!("macOS {v}")),
        ),
        (
            "Kernel",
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
        ("Name", text("/proc/sys/kernel/hostname")),
        ("Model", text("/sys/devices/virtual/dmi/id/product_name")),
        ("Processor", line(&cpu, "model name").map(processor)),
        ("Memory", kib.map(|k| memory(k * 1024.0))),
        ("Based on", line(&release, "PRETTY_NAME").map(str::to_owned)),
        ("Kernel", kernel.map(|k| format!("Linux {k}"))),
    ]
}

const VERSION: &str = concat!("Version ", env!("CARGO_PKG_VERSION"));

/// The page of the settings
pub fn draw_page(facts: &Facts, page: &mut Page) {
    card("computer", "This computer", page, |page| {
        let mut rows = Rows::new("computer");
        for (name, fact) in facts.iter().chain(&[("BYO/OS", VERSION.to_owned())]) {
            rows.next(page);
            let id = format!("about-fact-{}", rows.count());
            let class = "w-full flex flex-row items-center gap-4 py-2";
            page.view(&id, class, |page| {
                page.text(&format!("{id}-n"), name, "text-sm text-fg shrink-0");
                let class = "flex-1 min-w-0 flex flex-row justify-end";
                page.view(&format!("{id}-f"), class, |page| {
                    page.text(&format!("{id}-v"), fact, "text-sm text-fg-muted");
                });
            });
        }
    });
    let links = [
        ("device", "Everything that is in it", "Device Info"),
        ("licenses", "Who made what is in BYO/OS", "Licenses"),
        (
            "config",
            "All settings, also those without a page",
            "Config Editor",
        ),
    ];
    card("more", "More", page, |page| {
        let mut rows = Rows::new("more");
        for (id, label, app) in links {
            rows.next(page);
            row(&format!("more-{id}"), label, "", page, |page| {
                button(&format!("launch-{id}"), app, "default", page);
            });
        }
    });
}

/// The window about this computer
pub fn draw(logo: Option<&Image>, facts: &Facts, page: &mut Page) {
    let class =
        "w-full h-full flex flex-col items-center p-6 gap-1 bg-surface rounded-b-concentric";
    let props = [
        val("class", class),
        val("events", "keydown"),
        flag("focusable"),
        flag("autofocus"),
    ];
    page.put_with("view", "about-body", &props, |page| {
        if let Some(logo) = logo {
            let class = "w-[186px] h-[80px] rounded-lg shrink-0";
            page.put(
                "view",
                "about-logo",
                &[val("class", class), logo.prop("background-image")],
            );
        }
        page.view("about-gap", "h-2 shrink-0", |_| ());
        page.text("about-name", "BYO/OS", "text-xl font-bold text-fg");
        page.text("about-version", VERSION, "text-xs text-fg-muted");
        page.view("about-gap2", "h-3 shrink-0", |_| ());
        for (i, (name, fact)) in facts.iter().enumerate() {
            let row = "w-full flex flex-row gap-3 shrink-0";
            page.view(&format!("fact{i}"), row, |page| {
                page.view(
                    &format!("fact{i}-l"),
                    "w-[88px] shrink-0 flex justify-end",
                    |page| {
                        page.text(&format!("fact{i}-n"), name, "text-xs font-semibold text-fg");
                    },
                );
                let class = "flex-1 min-w-0 text-xs text-fg-muted";
                page.text(&format!("fact{i}-v"), fact, class);
            });
        }
        page.view("about-gap3", "h-3 shrink-0", |_| ());
        let props = [val("label", "More info…"), val("size", "sm")];
        page.put("button", "about-more", &props);
    });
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
