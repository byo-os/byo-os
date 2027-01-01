//! How busy this computer is.

use byo_kit::tr;
use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use byo::tree::ObjectTree;
use byo_kit::formats;
use byo_kit::objects::text;
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::plain;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline, drawings};

use crate::look;

const EVERY: Duration = Duration::from_secs(2);
/// How many values a chart has
const COUNT: usize = 40;
const APP: &str = "app:byo-task-manager";

/// What the system has counted so far
#[derive(Debug, Clone, Default, PartialEq)]
struct Counted {
    /// Of each processor, and of all together first: how long it was busy, and how long there was
    processors: Vec<(u64, u64)>,
    received: u64,
    sent: u64,
}

#[derive(Debug, Default)]
pub struct System {
    last: Option<(Instant, Counted)>,
    next: Option<Instant>,
    /// From 0 to 1
    busy: VecDeque<f64>,
    cores: Vec<f64>,
    memory: VecDeque<f64>,
    /// In bytes: what is used, and what there is
    used: (u64, u64),
    /// In bytes per second
    received: VecDeque<f64>,
    sent: VecDeque<f64>,
}

fn push(all: &mut VecDeque<f64>, value: f64) {
    all.push_back(value);
    if all.len() > COUNT {
        all.pop_front();
    }
}

fn processors(stat: &str) -> Vec<(u64, u64)> {
    let lines = stat.lines().filter(|l| l.starts_with("cpu"));
    let times = lines.map(|line| {
        let numbers: Vec<u64> = line
            .split_whitespace()
            .skip(1)
            .filter_map(|n| n.parse().ok())
            .collect();
        // What guests used is in the first two already.
        let all: u64 = numbers.iter().take(8).sum();
        let idle: u64 = numbers.iter().skip(3).take(2).sum();
        (all - idle, all)
    });
    times.collect()
}

/// What all networks have received and sent, without those inside of this computer
fn traffic(dev: &str) -> (u64, u64) {
    let lines = dev.lines().filter_map(|l| l.split_once(':'));
    let real = lines.filter(|(name, _)| {
        let inside = ["lo", "docker", "veth", "br-", "virbr", "tun", "tap", "wg"];
        !inside.iter().any(|i| name.trim().starts_with(i))
    });
    real.fold((0, 0), |(received, sent), (_, numbers)| {
        let numbers: Vec<u64> = numbers
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let at = |i: usize| numbers.get(i).copied().unwrap_or(0);
        (received + at(0), sent + at(8))
    })
}

fn memory(info: &str) -> (u64, u64) {
    let all: HashMap<&str, u64> = info
        .lines()
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            Some((
                name,
                rest.split_whitespace().next()?.parse::<u64>().ok()? * 1024,
            ))
        })
        .collect();
    let total = all.get("MemTotal").copied().unwrap_or(0);
    let free = all.get("MemAvailable").copied().unwrap_or(0);
    (total.saturating_sub(free), total)
}

fn share((used, total): (u64, u64)) -> f64 {
    if total == 0 {
        0.0
    } else {
        used as f64 / total as f64
    }
}

fn percent(share: f64) -> String {
    formats::percent(share)
}

impl System {
    fn learn(&mut self, now: Instant) {
        let read = |path: &str| std::fs::read_to_string(path).unwrap_or_default();
        let (received, sent) = traffic(&read("/proc/net/dev"));
        let counted = Counted {
            processors: processors(&read("/proc/stat")),
            received,
            sent,
        };
        self.used = memory(&read("/proc/meminfo"));
        push(&mut self.memory, share(self.used));
        if let Some((then, last)) = &self.last {
            let busy = |(new, old): (&(u64, u64), &(u64, u64))| {
                let all = new.1.saturating_sub(old.1).max(1);
                (new.0.saturating_sub(old.0) as f64 / all as f64).clamp(0.0, 1.0)
            };
            let all: Vec<f64> = counted
                .processors
                .iter()
                .zip(&last.processors)
                .map(busy)
                .collect();
            push(&mut self.busy, all.first().copied().unwrap_or(0.0));
            self.cores = all.into_iter().skip(1).collect();
            let seconds = now.duration_since(*then).as_secs_f64().max(0.1);
            push(
                &mut self.received,
                counted.received.saturating_sub(last.received) as f64 / seconds,
            );
            push(
                &mut self.sent,
                counted.sent.saturating_sub(last.sent) as f64 / seconds,
            );
        }
        // There is nothing to compare the first ones with, so the next ones come soon.
        let wait = if self.last.is_some() {
            EVERY
        } else {
            Duration::from_millis(500)
        };
        self.last = Some((now, counted));
        self.next = Some(now + wait);
    }

    fn processor(&self, ask: &Ask) -> Timeline {
        let now = self.busy.back().copied().unwrap_or(0.0);
        let values = filled(&self.busy);
        Timeline::new().at(ask.now, "", |page| {
            page.link("all", APP, "w-full h-full flex-col", |page| {
                look::title(page, "sf:cpu fd:cpu", "CPU", "text-fg-muted");
                page.text("now", &percent(now), &format!("mt-1 {} text-fg", look::BIG));
                look::space(page, "gap");
                let width = ask.width - 28.0;
                if ask.is(Size::Medium) && !self.cores.is_empty() {
                    let color = |v: &f64| (*v, if *v > 0.8 { "#ff7a3d" } else { "#2f8cff" });
                    let bars: Vec<(f64, &str)> = self.cores.iter().take(32).map(color).collect();
                    page.view("charts", "w-full flex-row justify-between", |page| {
                        let half = (width / 2.0 - 8.0).floor();
                        page.picture(
                            "line",
                            &drawings::line(&values, "#2f8cff", (half, 54.0)),
                            (half, 54.0),
                            "",
                        );
                        page.picture(
                            "cores",
                            &drawings::bars(&bars, (half, 54.0)),
                            (half, 54.0),
                            "",
                        );
                    });
                } else {
                    page.picture(
                        "line",
                        &drawings::line(&values, "#2f8cff", (width, 46.0)),
                        (width, 46.0),
                        "",
                    );
                }
            });
        })
    }

    fn memory(&self, ask: &Ask) -> Timeline {
        let share = share(self.used);
        let side = if ask.is(Size::Mini) { 42.0 } else { 66.0 };
        let (from, to) = match share {
            s if s > 0.9 => ("#ff7a6e", "#e0342c"),
            s if s > 0.75 => ("#ffc14d", "#f08c00"),
            _ => ("#c58bff", "#7a3ff0"),
        };
        let words = |page: &mut Page| {
            page.text(
                "label",
                tr!("Memory"),
                "w-full truncate text-xs font-semibold text-fg",
            );
            let text = tr!(
                "{used} of {total}",
                used = formats::bytes(self.used.0),
                total = formats::bytes(self.used.1)
            );
            page.text("used", &text, "w-full truncate text-[10px] text-fg-muted");
        };
        Timeline::new().at(ask.now, "", |page| {
            let class = match ask.is(Size::Mini) {
                true => "w-full h-full flex-row items-center gap-2.5",
                false => "w-full h-full flex-col justify-between",
            };
            page.link("all", APP, class, |page| {
                page.view(
                    "ring",
                    &format!("relative shrink-0 w-[{side}px] h-[{side}px]"),
                    |page| {
                        let svg = drawings::rings(&[(share, from, to)], side, side * 0.12);
                        page.picture("ring-in", &svg, (side, side), "absolute inset-0");
                        page.view(
                            "middle",
                            "absolute inset-0 flex-row items-center justify-center",
                            |page| {
                                let size = if ask.is(Size::Mini) {
                                    "text-[10px]"
                                } else {
                                    "text-sm"
                                };
                                page.text(
                                    "share",
                                    &percent(share),
                                    &format!("{size} font-semibold text-fg"),
                                );
                            },
                        );
                    },
                );
                page.view(
                    "words",
                    if ask.is(Size::Mini) {
                        "flex-1 min-w-0 flex-col"
                    } else {
                        "w-full flex-col"
                    },
                    words,
                );
            });
        })
    }

    fn network(&self, ask: &Ask) -> Timeline {
        let most = self
            .received
            .iter()
            .chain(&self.sent)
            .copied()
            .fold(10_000.0, f64::max);
        let of = |all: &VecDeque<f64>| filled(all).iter().map(|v| v / most).collect::<Vec<_>>();
        let (width, height) = (
            ask.width - 28.0,
            if ask.is(Size::Medium) { 62.0 } else { 40.0 },
        );
        let speed = |all: &VecDeque<f64>| {
            let now = all.back().copied().unwrap_or(0.0);
            tr!("{size}/s", size = formats::bytes(now as u64))
        };
        Timeline::new().at(ask.now, "", |page| {
            page.view(
                "numbers",
                if ask.is(Size::Medium) {
                    "w-full flex-row gap-6"
                } else {
                    "w-full flex-col gap-1"
                },
                |page| {
                    for (name, icon, color, all) in [
                        (
                            "received",
                            "sf:arrow.down.circle.fill fd:go-down",
                            "text-[#17a86b]",
                            &self.received,
                        ),
                        (
                            "sent",
                            "sf:arrow.up.circle.fill fd:go-up",
                            "text-[#f0761b]",
                            &self.sent,
                        ),
                    ] {
                        page.view(name, "flex-row items-center gap-1.5", |page| {
                            page.symbol(&format!("{name}-icon"), icon, 16, color);
                            page.text(
                                &format!("{name}-speed"),
                                &speed(all),
                                "truncate text-sm font-semibold text-fg",
                            );
                        });
                    }
                },
            );
            look::space(page, "gap");
            page.view(
                "charts",
                &format!("relative w-full h-[{height}px]"),
                |page| {
                    let up = drawings::line(&of(&self.sent), "#f0761b", (width, height));
                    let down = drawings::line(&of(&self.received), "#17a86b", (width, height));
                    page.picture("up", &up, (width, height), "absolute inset-0");
                    page.picture("down", &down, (width, height), "absolute inset-0");
                },
            );
        })
    }

    fn storage(ask: &Ask, tree: &ObjectTree) -> Timeline {
        let mut all = tree.objects_of_type("storage");
        all.sort_by_key(|s| !byo_kit::objects::is(s, "system"));
        let number = |s: &byo_kit::objects::Object, n: &str| text(s, n).parse::<u64>().unwrap_or(0);
        all.retain(|s| number(s, "size") > 0);
        if all.is_empty() {
            let icon = "sf:internaldrive.fill fd:drive-harddisk";
            return look::nothing(ask.now, icon, tr!("No disks found"), "");
        }
        let count = if ask.is(Size::Small) { 1 } else { 3 };
        let all_of_it = Timeline::new().at(ask.now, "", |page| {
            page.link(
                "all",
                "app:byo-disk-usage",
                "w-full h-full flex-col",
                |page| {
                    look::title(
                        page,
                        "sf:internaldrive.fill fd:drive-harddisk",
                        tr!("Storage"),
                        "text-fg-muted",
                    );
                    look::space(page, "gap");
                    for (i, disk) in all.iter().take(count).enumerate() {
                        let (size, free) = (number(disk, "size"), number(disk, "free"));
                        let full = share((size.saturating_sub(free), size));
                        let color = match full {
                            f if f > 0.95 => "from-[#ff7a6e] to-[#e0342c]",
                            f if f > 0.85 => "from-[#ffc14d] to-[#f08c00]",
                            _ => "from-[#4fd1c5] to-[#1b8fd6]",
                        };
                        page.view(&format!("disk-{i}"), "w-full flex-col mt-2", |page| {
                            let name = plain::line(text(disk, "name"), 60);
                            if ask.is(Size::Small) {
                                page.text(
                                    "free",
                                    &formats::bytes(free),
                                    "text-xl font-semibold leading-none text-fg",
                                );
                                page.text(
                                    "free-words",
                                    &tr!("free on {name}", name),
                                    "w-full mt-0.5 truncate text-xs text-fg-muted",
                                );
                            } else {
                                page.view(
                                    &format!("disk-{i}-words"),
                                    "w-full flex-row gap-2",
                                    |page| {
                                        page.text(
                                            &format!("disk-{i}-name"),
                                            &name,
                                            "flex-1 min-w-0 truncate text-xs font-semibold text-fg",
                                        );
                                        page.text(
                                            &format!("disk-{i}-free"),
                                            // Translators: Free space on a disk, such as “20 GB free”
                                            &tr!("{size} free", size = formats::bytes(free)),
                                            "text-xs text-fg-muted",
                                        );
                                    },
                                );
                            }
                            page.view(
                                &format!("disk-{i}-bar"),
                                "w-full h-2 mt-1.5 rounded-full bg-fg/15 overflow-hidden",
                                |page| {
                                    let class = format!(
                                        "h-full w-[{:.1}%] rounded-full bg-linear-to-r {color}",
                                        full * 100.0
                                    );
                                    page.view(&format!("disk-{i}-full"), &class, |_| ());
                                },
                            );
                        });
                    }
                },
            );
        });
        all_of_it.reload(ask.now + 600)
    }

    /// The icon of the app, while it runs
    fn icon(&self) -> Timeline {
        let class =
            "bg-linear-to-b from-[#2b3144] to-[#10131c] flex-col items-center justify-center";
        let values = filled(&self.busy);
        Timeline::new().at(0, class, |page| {
            let line = drawings::line(&values[values.len() - 20..], "#4fe08f", (104.0, 72.0));
            page.view("grid", "absolute inset-[12px] flex-col justify-between", |page| {
                for i in 0..4 {
                    page.view(&format!("line-{i}"), "w-full h-[1px] bg-white/10", |_| ());
                }
            });
            page.picture("chart", &line, (104.0, 72.0), "");
            page.text("now", &percent(self.busy.back().copied().unwrap_or(0.0)), "absolute right-[14px] top-[12px] text-[20px] leading-none font-semibold text-white");
        })
    }
}

/// As many as a chart has, so that it grows from the right
fn filled(all: &VecDeque<f64>) -> Vec<f64> {
    let missing = COUNT - all.len().min(COUNT);
    std::iter::repeat_n(0.0, missing)
        .chain(all.iter().copied())
        .collect()
}

impl Provider for System {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        out.batch(|em| em.observe_many(&["storage"]));
        self.learn(Instant::now());
    }

    fn next(&self) -> Option<Instant> {
        self.next
    }

    fn wake(&mut self, _: &SharedOut) -> bool {
        let now = Instant::now();
        let is_time = self.next.is_some_and(|n| n <= now);
        if is_time {
            self.learn(now);
        }
        is_time
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        match &*ask.kind {
            "memory" => self.memory(ask),
            "network-speed" => self.network(ask),
            "storage" => Self::storage(ask, tree),
            "icon" => self.icon(),
            _ => self.processor(ask),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_system_says() {
        let stat = "cpu  10 0 10 70 10 0 0 0 5 0\ncpu0 1 0 1 8 0 0 0 0 0 0\nintr 5\n";
        assert_eq!(processors(stat), [(20, 100), (2, 10)]);
        let dev = "Inter-|\n face |bytes\n    lo: 9 0 0 0 0 0 0 0 9\n  eth0: 5 0 0 0 0 0 0 0 7 0\n wlan0: 1 0 0 0 0 0 0 0 2\n";
        assert_eq!(traffic(dev), (6, 9));
        assert_eq!(
            memory("MemTotal: 10 kB\nMemAvailable: 4 kB\n"),
            (6144, 10240)
        );
    }
}
