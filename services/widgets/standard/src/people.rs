//! Mail, messages and birthdays. Without a `widget-watcher`, these don't know when someone looks.

use byo::tree::ObjectTree;
use byo_kit::dates;
use byo_kit::objects::{Object, local, text};
use byo_kit::out::{SharedOut, val};
use byo_kit::page::Page;
use byo_kit::plain;
use byo_kit::widgets::{Answers, Ask, Draw, Provider, Question, Size, Timeline};
use byo_kit::{tr, trn};
use jiff::civil::Date;

use crate::look::{self, rows};

pub struct Mail;
pub struct Messages;
pub struct Birthdays;

/// How many rows fit
fn fits(size: Size) -> usize {
    match size {
        Size::Large => 7,
        Size::Medium => 3,
        _ => 2,
    }
}

fn moment(seconds: &str, ask: &Ask) -> String {
    let seconds = seconds.parse().unwrap_or(0);
    if seconds == 0 {
        String::new()
    } else {
        dates::moment(seconds, &ask.time())
    }
}

/// A circle with letters, or an icon, on a color that is always the same for a name
fn round(page: &mut Page, id: &str, name: &str) {
    const COLORS: [&str; 6] = [
        "from-[#6aa9ff] to-[#2e6bea]",
        "from-[#ffae5c] to-[#ec6f1f]",
        "from-[#74d680] to-[#219a52]",
        "from-[#ff8fb5] to-[#d83f7c]",
        "from-[#b59bff] to-[#6b47dd]",
        "from-[#5fd6d0] to-[#178c9b]",
    ];
    let sum: usize = name.bytes().map(usize::from).sum();
    let class = format!(
        "w-8 h-8 shrink-0 rounded-full flex-row items-center justify-center bg-linear-to-b {}",
        COLORS[sum % COLORS.len()]
    );
    page.view(id, &class, |page| match byo_kit::formats::initials(name) {
        Some(letters) => page.text(
            &format!("{id}-letters"),
            &letters,
            "text-xs font-semibold text-white",
        ),
        None => page.symbol(
            &format!("{id}-person"),
            "sf:person.fill fd:user-identity",
            18,
            "text-white",
        ),
    });
}

/// A row with a title, more below it, and a time at the end
fn row(page: &mut Page, id: &str, (title, more, time): (&str, &str, &str), is_new: bool) {
    page.view(
        id,
        "w-full shrink-0 flex-row items-center gap-2 py-1",
        |page| {
            round(page, &format!("{id}-round"), title);
            page.view(&format!("{id}-words"), "flex-1 min-w-0 flex-col", |page| {
                page.view(
                    &format!("{id}-first"),
                    "w-full flex-row items-center gap-1",
                    |page| {
                        let weight = if is_new { "font-bold" } else { "font-medium" };
                        page.text(
                            &format!("{id}-title"),
                            title,
                            &format!("flex-1 min-w-0 truncate text-xs {weight} text-fg"),
                        );
                        if !time.is_empty() {
                            page.text(
                                &format!("{id}-time"),
                                time,
                                "shrink-0 text-[10px] text-fg-faint",
                            );
                        }
                    },
                );
                page.text(
                    &format!("{id}-more"),
                    more,
                    "w-full truncate text-xs text-fg-muted",
                );
            });
            if is_new {
                page.view(
                    &format!("{id}-dot"),
                    "w-2 h-2 shrink-0 rounded-full bg-accent",
                    |_| (),
                );
            }
        },
    );
}

/// How many are unread, large and on a color
fn counter(ask: &Ask, (icon, class, open): (&str, &str, &str), count: u64, what: &str) -> Timeline {
    Timeline::new().at(ask.now, class, |page| {
        page.link(
            "all",
            open,
            "w-full h-full flex-col justify-between",
            |page| {
                page.symbol("icon", icon, 30, "text-white");
                page.view("words", "w-full flex-col", |page| {
                    page.text(
                        "count",
                        &count.to_string(),
                        &format!("{} text-white", look::BIG),
                    );
                    page.text(
                        "what",
                        what,
                        "w-full mt-0.5 truncate text-xs font-medium text-white/85",
                    );
                });
            },
        );
    })
}

fn unread(tree: &ObjectTree, kind: &str) -> u64 {
    let object = tree.objects_of_type(kind).into_iter().next();
    object
        .and_then(|o| text(o, "unread").parse().ok())
        .unwrap_or(0)
}

impl Provider for Mail {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["mail", "mail-account"]));
    }

    fn questions(&mut self, ask: &Ask, tree: &ObjectTree) -> Vec<Question> {
        let has_any = !tree.objects_of_type("mail-account").is_empty();
        if !has_any || ask.is(Size::Small) {
            return Vec::new();
        }
        // The IDs are only needed for a second question, which a search answers as well.
        let props = vec![
            val("view", "inbox"),
            val("limit", "7"),
            val("summaries", "true"),
        ];
        vec![Question::new("list", "mail:all", props)]
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, answers: &Answers) -> Timeline {
        const ICON: &str = "sf:envelope.fill fd:mail-unread";
        const APP: &str = "app:byo-mailbox";
        if tree.objects_of_type("mail-account").is_empty() {
            return look::nothing(ask.now, ICON, tr!("Add an account in Mail"), APP);
        }
        let count = unread(tree, "mail");
        if ask.is(Size::Small) {
            let class = "bg-linear-to-br from-[#49b2ff] to-[#1c62e8]";
            let what = tr!(
                "{count, plural, one {Unread email} other {Unread emails}}",
                count
            );
            return counter(ask, (ICON, class, APP), count, &what);
        }
        let names = ["froms", "subjects", "snippets", "dates", "marks"];
        let all = rows(answers.first().map_or(&[], |a| a), names);
        Timeline::new().at(ask.now, "", |page| {
            page.link("all", APP, "w-full h-full flex-col", |page| {
                let title = if count == 0 {
                    tr!("Inbox").to_owned()
                } else {
                    tr!("Inbox · {count, number} unread", count)
                };
                look::title(page, ICON, &title, "text-accent");
                for (i, [from, subject, snippet, date, marks]) in all
                    .iter()
                    .take(fits(ask.size) - usize::from(ask.is(Size::Medium)))
                    .enumerate()
                {
                    let subject = if subject.is_empty() { snippet } else { subject };
                    let is_new = marks.contains("unread");
                    row(
                        page,
                        &format!("row-{i}"),
                        (from, subject, &moment(date, ask)),
                        is_new,
                    );
                }
                if all.is_empty() {
                    look::space(page, "gap");
                    page.text(
                        "nothing",
                        tr!("No Mail"),
                        "w-full text-center text-sm text-fg-muted",
                    );
                    look::space(page, "gap2");
                }
            });
        })
    }
}

impl Provider for Messages {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["messages", "conversation"]));
    }

    fn draw(&mut self, ask: &Ask, tree: &ObjectTree, _: &Answers) -> Timeline {
        const ICON: &str = "sf:bubble.left.and.bubble.right.fill fd:chat";
        const APP: &str = "app:byo-chat";
        let time = |c: &Object| text(c, "time").parse::<i64>().unwrap_or(0);
        let mut all = tree.objects_of_type("conversation");
        all.retain(|c| time(c) > 0);
        all.sort_by_key(|c| std::cmp::Reverse(time(c)));
        let count = unread(tree, "messages");
        if ask.is(Size::Small) {
            let class = "bg-linear-to-br from-[#63de7a] to-[#149a4f]";
            let what = tr!(
                "{count, plural, one {Unread message} other {Unread messages}}",
                count
            );
            return counter(ask, (ICON, class, APP), count, &what);
        }
        if all.is_empty() {
            return look::nothing(ask.now, ICON, tr!("No Messages"), APP);
        }
        Timeline::new().at(ask.now, "", |page| {
            page.link(
                "all",
                APP,
                "w-full h-full flex-col justify-center",
                |page| {
                    for conversation in all.iter().take(fits(ask.size)) {
                        let title = plain::line(text(conversation, "title"), 80);
                        let last = plain::line(text(conversation, "last"), 120);
                        let is_new = !matches!(text(conversation, "unread"), "" | "0");
                        let id = format!("row-{}", local(&conversation.id));
                        row(
                            page,
                            &id,
                            (&title, &last, &moment(text(conversation, "time"), ask)),
                            is_new,
                        );
                    }
                },
            );
        })
    }
}

fn when(day: Date, today: Date) -> String {
    match dates::days_between(today, day) {
        0 => tr!("Today").into(),
        1 => tr!("Tomorrow").into(),
        n if n < 7 => trn!("In {count} day", "In {count} days", n),
        _ => {
            let day = day.to_zoned(jiff::tz::TimeZone::system());
            day.map(|d| look::format(&d, "%-d %B")).unwrap_or_default()
        }
    }
}

impl Provider for Birthdays {
    fn start(&mut self, out: &SharedOut) {
        out.batch(|em| em.observe_many(&["contacts"]));
    }

    fn questions(&mut self, ask: &Ask, _: &ObjectTree) -> Vec<Question> {
        let today = ask.time().date();
        let props = vec![
            val("from", today.to_string()),
            val("to", dates::plus(today, 120).to_string()),
        ];
        vec![Question::new("birthdays", "contacts:all", props)]
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, answers: &Answers) -> Timeline {
        const ICON: &str = "sf:gift.fill fd:x-office-calendar";
        const APP: &str = "app:byo-address-book";
        let all = rows(
            answers.first().map_or(&[], |a| a),
            ["names", "dates", "ages"],
        );
        let mut all: Vec<(String, Date, String)> = all
            .into_iter()
            .filter_map(|[name, date, age]| Some((name, date.parse().ok()?, age)))
            .collect();
        all.sort_by_key(|b| b.1);
        if all.is_empty() {
            return look::nothing(ask.now, ICON, tr!("No birthdays soon"), APP);
        }
        let today = ask.time().date();
        let mut timeline = Timeline::new();
        for i in 0..7 {
            let day = dates::plus(today, i);
            let at = if i == 0 { ask.now } else { look::midnight(day) };
            let next: Vec<_> = all.iter().filter(|b| b.1 >= day).collect();
            let Some(first) = next.first() else { break };
            let class = match ask.size {
                Size::Small => "bg-linear-to-br from-[#ff8ac2] to-[#b13ad8]",
                _ => "",
            };
            timeline = timeline.at(at, class, |page| {
                page.link("all", APP, "w-full h-full flex-col", |page| {
                    if ask.is(Size::Small) {
                        page.symbol("icon", ICON, 30, "text-white");
                        look::space(page, "gap");
                        page.text(
                            "name",
                            &first.0,
                            "w-full truncate text-sm font-semibold text-white",
                        );
                        let mut more = when(first.1, day);
                        if !first.2.is_empty() {
                            more = tr!("{day} · turns {age}", day = more, age = first.2);
                        }
                        return page.text("more", &more, "w-full truncate text-xs text-white/85");
                    }
                    look::title(page, ICON, tr!("Birthdays"), "text-[#d83f9c]");
                    for (i, (name, date, age)) in next.iter().take(2).enumerate() {
                        let more = if age.is_empty() {
                            String::new()
                        } else {
                            tr!("Turns {age}", age)
                        };
                        row(
                            page,
                            &format!("row-{i}"),
                            (name, &more, &when(*date, day)),
                            false,
                        );
                    }
                });
            });
        }
        timeline
    }
}
