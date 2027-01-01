//! A timer. While it runs, it is a `task` with an interface of its own: a live activity.

use byo_kit::{tr, trc, trn};
use std::time::{Duration, Instant};

use byo::Command;
use byo::tree::ObjectTree;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::props::get;
use byo_kit::widgets::{self, Answers, Ask, Draw, Press, Size, Timeline};

const TASK: &str = "timer";
const NOTE: &str = "timer-over";
const ICON: &str = "sf:timer fd:chronometer";
/// In minutes
const USUAL: [u32; 4] = [1, 5, 10, 25];

#[derive(Debug, Clone, Copy, PartialEq)]
struct Running {
    /// In seconds since 1970. While it is paused, that is as if it went on now.
    until: i64,
    seconds: i64,
    /// What was left when someone has paused it
    paused: Option<i64>,
}

#[derive(Default)]
pub struct Provider {
    running: Option<Running>,
    /// How long the last one took, in seconds
    again: i64,
}

fn now() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// How long it still takes, which goes on by itself
fn left(page: &mut Page, id: &str, running: &Running, class: &str) {
    match running.paused {
        Some(left) => page.text(
            id,
            &byo_kit::formats::clock(left.max(0).unsigned_abs()),
            class,
        ),
        None => page.time_with(id, &[val("until", running.until.to_string())], class),
    }
}

fn bar(page: &mut Page, running: &Running, class: &str, full: &str) {
    match running.paused {
        Some(left) => page.view("bar", class, |page| {
            let share = 1.0 - left as f64 / running.seconds.max(1) as f64;
            page.view(
                "bar-full",
                &format!("h-full w-[{:.1}%] rounded-full {full}", share * 100.0),
                |_| (),
            );
        }),
        None => {
            let props = [
                val("since", (running.until - running.seconds).to_string()),
                val("until", running.until.to_string()),
                val("class", class),
                val("bar", full),
            ];
            page.put("gauge", "bar", &props);
        }
    }
}

fn button(page: &mut Page, action: &str, icon: &str, class: &str) {
    let class =
        format!("w-8 h-8 shrink-0 rounded-full flex-row items-center justify-center {class}");
    page.action(action, (action, ""), &class, |page| {
        page.symbol(&format!("{action}-icon"), icon, 16, "text-white");
    });
}

fn buttons(page: &mut Page, running: &Running) {
    let (action, icon) = match running.paused {
        Some(_) => ("resume", "sf:play.fill fd:media-playback-start"),
        None => ("pause", "sf:pause.fill fd:media-playback-pause"),
    };
    button(page, action, icon, "bg-[#ff9a2e]");
    button(page, "cancel", "sf:xmark fd:window-close", "bg-[#8a8f9c]");
}

/// As text for a prop
fn drawn(f: impl FnOnce(&mut Page)) -> String {
    let mut page = Page::new(());
    f(&mut page);
    String::from_utf8_lossy(&page.commands).into_owned()
}

impl Provider {
    fn begin(&mut self, seconds: i64, out: &SharedOut) {
        self.running = Some(Running {
            until: now() + seconds,
            seconds,
            paused: None,
        });
        self.tell(out);
    }

    fn act(&mut self, action: &str, value: &str, out: &SharedOut) {
        match (action, &mut self.running) {
            ("start", _) => {
                let minutes = value.parse::<i64>().unwrap_or(5).clamp(1, 24 * 60);
                self.begin(minutes * 60, out);
            }
            ("pause", Some(running)) => {
                running.paused.get_or_insert((running.until - now()).max(0));
                self.tell(out);
            }
            ("resume", Some(running)) => {
                if let Some(left) = running.paused.take() {
                    running.until = now() + left;
                }
                self.tell(out);
            }
            ("cancel", _) => {
                self.running = None;
                self.tell(out);
            }
            _ => {}
        }
    }

    /// The live activity, and what is there again if this crashes
    fn tell(&self, out: &SharedOut) {
        out.page(|page| {
            let Some(running) = &self.running else {
                page.remove("task", TASK);
                return page.remove("state", TASK);
            };
            page.remove("notification", NOTE);
            let ui = drawn(|page| {
                page.view("all", "w-full flex-row items-center gap-3", |page| {
                    let round = "w-9 h-9 shrink-0 rounded-full flex-row items-center justify-center bg-linear-to-b from-[#ffb14a] to-[#f0761b]";
                    page.view("round", round, |page| page.symbol("icon", ICON, 20, "text-white"));
                    page.view("words", "flex-1 min-w-0 flex-col gap-1.5", |page| {
                        left(page, "left", running, "text-2xl font-semibold leading-none text-fg");
                        bar(page, running, "w-full h-1.5 rounded-full bg-fg/15 overflow-hidden", "bg-[#ff9a2e]");
                    });
                    buttons(page, running);
                });
            });
            let leading = drawn(|page| page.symbol("icon", ICON, 16, "text-[#ff9a2e]"));
            let trailing = drawn(|page| left(page, "left", running, "text-xs font-semibold text-[#ff9a2e]"));
            let props = [
                // Translators: Counts down a time and then rings
                val("title", tr!("Timer")),
                val("icon", ICON),
                val("state", if running.paused.is_some() { "paused" } else { "running" }),
                val("ui", ui),
                val("ui-leading", leading),
                val("ui-trailing", trailing),
            ];
            page.put("task", TASK, &props);
            let mut state = vec![
                val("until", running.until.to_string()),
                val("seconds", running.seconds.to_string()),
            ];
            state.extend(running.paused.map(|p| val("paused", p.to_string())));
            page.put("state", TASK, &state);
        });
    }

    fn over(&mut self, out: &SharedOut) {
        let Some(running) = self.running.take() else {
            return;
        };
        self.tell(out);
        out.page(|page| {
            let text = trn!(
                "The timer for {count} minute has ended.",
                "The timer for {count} minutes has ended.",
                running.seconds / 60
            );
            let props = [
                val("app", tr!("Timer")),
                val("icon", ICON),
                val("summary", tr!("Time’s Up")),
                val("body", text),
                val("timeout", "0"),
                val("urgency", "critical"),
            ];
            page.put_with("notification", NOTE, &props, |page| {
                page.put("action", "again", &[val("label", tr!("Start Again"))]);
            });
        });
        self.again = running.seconds;
    }
}

impl widgets::Provider for Provider {
    fn hear(&mut self, command: &Command, out: &SharedOut) -> bool {
        match command {
            Command::Upsert { kind, props, .. } if kind == "state" => {
                let number = |name| get(props, name).and_then(|n| n.parse::<i64>().ok());
                if let (Some(until), Some(seconds)) = (number("until"), number("seconds")) {
                    let paused = number("paused");
                    self.running = Some(Running {
                        until,
                        seconds,
                        paused,
                    });
                    self.tell(out);
                }
            }
            Command::Event {
                kind, id, props, ..
            } => {
                let text = |name| get(props, name).unwrap_or_default();
                match (kind.as_str(), &**id) {
                    ("press", TASK) => self.act(text("action"), text("value"), out),
                    ("pause" | "resume" | "cancel", TASK) => self.act(kind.as_str(), "", out),
                    ("activate", "again") => {
                        out.page(|page| page.remove("notification", NOTE));
                        self.begin(self.again, out);
                    }
                    ("close" | "activate", NOTE) => {
                        out.page(|page| page.remove("notification", NOTE))
                    }
                    _ => return false,
                }
            }
            _ => return false,
        }
        true
    }

    fn next(&self) -> Option<Instant> {
        let running = self.running.filter(|r| r.paused.is_none())?;
        let left = running.until * 1000 - jiff::Timestamp::now().as_millisecond();
        Some(Instant::now() + Duration::from_millis(left.max(0) as u64))
    }

    fn wake(&mut self, out: &SharedOut) -> bool {
        let is_over = self
            .running
            .is_some_and(|r| r.paused.is_none() && r.until <= now());
        if is_over {
            self.over(out);
        }
        is_over
    }

    fn press(&mut self, _: &Ask, press: &Press, _: &ObjectTree, out: &SharedOut) {
        self.act(&press.action, &press.value, out);
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let class = "bg-linear-to-b from-[#3b3f4c] to-[#1b1d25]";
        let Some(running) = self.running else {
            return self.choice(ask, class);
        };
        let running_one = |page: &mut Page| {
            page.view("all", "w-full h-full flex-col justify-between", |page| {
                page.text("title", tr!("Timer"), "text-xs font-semibold text-white/70");
                left(
                    page,
                    "left",
                    &running,
                    "text-3xl font-semibold leading-none text-white",
                );
                bar(
                    page,
                    &running,
                    "w-full h-1.5 rounded-full bg-white/20 overflow-hidden",
                    "bg-[#ff9a2e]",
                );
                page.view("buttons", "w-full flex-row gap-2", |page| {
                    buttons(page, &running)
                });
            });
        };
        let all = Timeline::new().at(ask.now, class, running_one);
        match running.paused {
            Some(_) => all,
            None => all.reload(running.until + 1),
        }
    }

    fn settings(&mut self, ask: &Ask, _: &ObjectTree, page: &mut Page) {
        byo_kit::form::card("card", "", page, |page| {
            for (i, usual) in USUAL.iter().enumerate() {
                let id = format!("time{i}");
                let label = tr!("Button {number, number}", number = i + 1);
                byo_kit::form::row(&format!("{id}-row"), &label, "", page, |page| {
                    let usual = usual.to_string();
                    let props = [
                        val("value", ask.config.or(&id, &usual)),
                        val("min", "1"),
                        val("max", "1440"),
                        val("unit", format!(" {}", trc!("minutes", "min"))),
                    ];
                    page.put("stepper", &id, &props);
                });
            }
        });
    }
}

impl Provider {
    fn choice(&self, ask: &Ask, class: &str) -> Timeline {
        let columns = if ask.is(Size::Medium) { 4 } else { 2 };
        Timeline::new().at(ask.now, class, |page| {
            page.view("all", "w-full h-full flex-col justify-between gap-2", |page| {
                page.view("head", "w-full flex-row items-center gap-1.5", |page| {
                    page.symbol("head-icon", ICON, 14, "text-[#ff9a2e]");
                    page.text("head-title", tr!("Timer"), "text-xs font-semibold text-white/80");
                });
                for row in 0..4 / columns {
                    page.view(&format!("row-{row}"), "w-full flex-1 min-h-0 flex-row gap-2", |page| {
                        for i in row * columns..(row + 1) * columns {
                            let minutes = USUAL[i].to_string();
                            let minutes = ask.config.or(&format!("time{i}"), &minutes).to_owned();
                            let class = "flex-1 h-full rounded-xl bg-white/15 flex-col items-center justify-center";
                            page.action(&format!("start-{i}"), ("start", &minutes), class, |page| {
                                page.text(&format!("start-{i}-number"), &minutes, "text-base font-semibold leading-none text-white");
                                page.text(&format!("start-{i}-unit"), "min", "text-[10px] text-white/70");
                            });
                        }
                    });
                }
            });
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Said(Arc<Mutex<Vec<u8>>>);

    impl std::io::Write for Said {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend(data);
            Ok(data.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn it_runs() {
        let said = Said::default();
        let out = SharedOut::new(said.clone());
        let take = || String::from_utf8(std::mem::take(&mut *said.0.lock().unwrap())).unwrap();
        let mut timer = Provider::default();
        crate::tests::all_sizes(&mut timer, &Vec::new());
        timer.act("start", "5", &out);
        let text = take();
        assert!(
            text.contains("+task timer") && text.contains("ui-trailing="),
            "{text}"
        );
        assert!(text.contains("+state timer"), "{text}");
        crate::tests::all_sizes(&mut timer, &Vec::new());
        timer.act("pause", "", &out);
        assert!(take().contains("state=paused"));
        assert_eq!(widgets::Provider::next(&timer), None);
        crate::tests::all_sizes(&mut timer, &Vec::new());
        timer.act("resume", "", &out);
        assert!(widgets::Provider::next(&timer).is_some());
        if let Some(running) = &mut timer.running {
            running.until = now() - 1;
        }
        take();
        assert!(widgets::Provider::wake(&mut timer, &out));
        let text = take();
        assert!(
            text.contains("-task timer") && text.contains("+notification timer-over"),
            "{text}"
        );
        timer.act("cancel", "", &out);
        assert!(!widgets::Provider::wake(&mut timer, &out));
    }
}
