//! What this computer is.

use std::fs::read_to_string;

use byo_kit::icons::decode;
use byo_kit::out::{Image, flag, val};
use byo_kit::page::Page;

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
fn facts() -> Vec<(&'static str, String)> {
    let read = |file: &str| read_to_string(file).unwrap_or_default();
    let (cpu, memory, release) = (
        read("/proc/cpuinfo"),
        read("/proc/meminfo"),
        read("/etc/os-release"),
    );
    let host = read("/proc/sys/kernel/hostname");
    let model = read("/sys/devices/virtual/dmi/id/product_name");
    let kernel = read("/proc/sys/kernel/osrelease");
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let processor = line(&cpu, "model name").map(|n| {
        let name = n.split('@').next().unwrap_or(n);
        let name = name.replace("(R)", "").replace("(TM)", "");
        let words: Vec<_> = name.split_whitespace().filter(|w| *w != "CPU").collect();
        format!("{} × {threads}", words.join(" "))
    });
    let kib = line(&memory, "MemTotal").and_then(|m| m.split(' ').next()?.parse::<f64>().ok());
    let memory = kib.map(|k| format!("{:.0} GB", (k / 1024.0 / 1024.0).ceil()));
    let text = |t: String| Some(t.trim().to_owned()).filter(|t| !t.is_empty());
    let all = [
        ("Name", text(host)),
        ("Model", text(model)),
        ("Processor", processor),
        ("Memory", memory),
        ("Based on", line(&release, "PRETTY_NAME").map(str::to_owned)),
        ("Kernel", text(kernel).map(|k| format!("Linux {k}"))),
    ];
    all.into_iter().filter_map(|(n, f)| Some((n, f?))).collect()
}

pub fn draw(logo: Option<&Image>, page: &mut Page) {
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
        let version = concat!("Version ", env!("CARGO_PKG_VERSION"));
        page.text("about-version", version, "text-xs text-fg-muted");
        page.view("about-gap2", "h-3 shrink-0", |_| ());
        for (i, (name, fact)) in facts().iter().enumerate() {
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
    }
}
