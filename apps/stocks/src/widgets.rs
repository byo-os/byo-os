//! A widget with the first prices of the list. It is drawn by the same program, started with `--widgets`: the app without its
//! window, so it asks the same servers as often as the app would, and only if someone has allowed that.

use byo_kit::tr;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use byo::pipes::Io;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::out::SharedOut;
use byo_kit::page::Page;
use byo_kit::settings::Heard;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Size, Timeline, drawings};

use crate::item::{Item, Quote};
use crate::{App, settings, sources, web, words};

/// How often to look whether servers have answered
const SOON: Duration = Duration::from_millis(250);

pub struct Widgets {
    app: App,
    answers: Receiver<web::Answer>,
    next: Option<Instant>,
}

impl Widgets {
    pub fn new() -> Self {
        let (sender, answers) = mpsc::channel();
        let web = web::Curl(move |answer| drop(sender.send(answer)));
        // What it would say about its window is for nobody.
        let mut app = crate::app(
            SharedOut::new(std::io::sink()),
            String::new(),
            Box::new(web),
        );
        app.is_open = true;
        Self {
            app,
            answers,
            next: None,
        }
    }

    fn ask(&mut self) {
        self.app.now = crate::now();
        self.app.look();
        self.next = self.app.is_asking().then(|| Instant::now() + SOON);
    }
}

fn row(page: &mut Page, i: usize, item: &Item, quote: Option<&Quote>, gains: (&str, &str)) {
    let id = format!("item-{i}");
    page.view(
        &id,
        "w-full flex-1 min-h-0 flex-row items-center gap-2.5",
        |page| {
            page.view(&format!("{id}-words"), "flex-1 min-w-0 flex-col", |page| {
                page.text(
                    &format!("{id}-symbol"),
                    &item.short,
                    "w-full truncate text-sm font-bold text-fg",
                );
                page.text(
                    &format!("{id}-name"),
                    &item.name,
                    "w-full truncate text-[10px] text-fg-muted",
                );
            });
            let Some(quote) = quote else {
                return page.text(&format!("{id}-none"), "–", "text-sm text-fg-faint");
            };
            let is_up = quote.percent().unwrap_or(0.0) >= 0.0;
            let color = if is_up { gains.0 } else { gains.1 };
            let (least, most) = quote
                .line
                .iter()
                .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
            if quote.line.len() > 1 && most > least {
                let line: Vec<f64> = quote
                    .line
                    .iter()
                    .map(|v| (v - least) / (most - least))
                    .collect();
                page.picture(
                    &format!("{id}-line"),
                    &drawings::line(&line, color, (64.0, 26.0)),
                    (64.0, 26.0),
                    "shrink-0",
                );
            }
            page.view(
                &format!("{id}-numbers"),
                "shrink-0 flex-col items-end gap-0.5",
                |page| {
                    page.text(
                        &format!("{id}-price"),
                        &quote.unit.show(quote.price),
                        "text-xs font-semibold text-fg",
                    );
                    if let Some(percent) = quote.percent() {
                        let class = format!("px-1.5 rounded bg-[{color}] flex-row");
                        page.view(&format!("{id}-box"), &class, |page| {
                            let class = "text-[10px] font-semibold text-white";
                            page.text(&format!("{id}-change"), &words::percent(percent), class);
                        });
                    }
                },
            );
        },
    );
}

impl Provider for Widgets {
    fn start(&mut self, out: &SharedOut) {
        out.page(|page| page.put("widget-watcher", "watcher", &[]));
        self.app.settings.start(out);
        for source in sources::all() {
            let key = settings::allowed(source.name());
            self.app
                .settings
                .offer(key, [(source.host(), tr!("Allowed"))], out);
        }
    }

    fn hear(&mut self, command: &Command, _: &SharedOut) -> bool {
        let Command::Event {
            kind, id, props, ..
        } = command
        else {
            return false;
        };
        let props: &[Prop] = props;
        let nobody = SharedOut::new(std::io::sink());
        match self.app.settings.event(kind.as_str(), id, props, &nobody) {
            Heard::Changed { .. } => {
                self.ask();
                true
            }
            _ => false,
        }
    }

    fn next(&self) -> Option<Instant> {
        self.next
    }

    fn wake(&mut self, _: &SharedOut) -> bool {
        if self.next.is_none_or(|n| n > Instant::now()) {
            return false;
        }
        let mut is_new = false;
        self.app.now = crate::now();
        while let Ok(answer) = self.answers.try_recv() {
            self.app.answer(answer);
            is_new = true;
        }
        self.next = self.app.is_asking().then(|| Instant::now() + SOON);
        is_new
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, _: &Answers) -> Timeline {
        let count = match ask.size {
            Size::Large => 6,
            Size::Small => 2,
            _ => 3,
        };
        let items = self.app.lists.items().to_vec();
        let gains = match self.app.settings.get("gains") {
            "red" => ("#d93a34", "#149a4f"),
            _ => ("#149a4f", "#d93a34"),
        };
        Timeline::new()
            .at(ask.now, "", |page| {
                page.link("all", "app:byo-stocks", "w-full h-full flex-col", |page| {
                    for (i, item) in items.iter().take(count).enumerate() {
                        row(page, i, item, self.app.quote(item).as_ref(), gains);
                    }
                    if items.is_empty() {
                        page.text(
                            "nothing",
                            tr!("Add symbols in Stocks"),
                            "m-auto text-xs text-fg-muted",
                        );
                    }
                });
            })
            .reload(ask.now + 1800)
    }
}

pub fn run(io: Io) -> i32 {
    byo_kit::widgets::run(io, "stocks", Widgets::new())
}
