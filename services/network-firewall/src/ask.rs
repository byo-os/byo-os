//! What the question about a connection looks like: a card at the top of the screen. It is above everything else, but nothing below it
//! waits for it, and it doesn't take the focus from where someone types.

use byo_kit::out::{flag, val};
use byo_kit::page::{Page, cut, flag_if, shorten};
use byo_kit::{tr, trc, trn};
use byo_network_firewall::file_name;

use crate::proto::Connection;
use crate::snitch::{Lasts, is_interpreter};

/// Nothing else can be there: the orchestrator doesn't let apps have it.
const ON_TOP: &str = "2147483647";

const SMALL: &str = "w-full text-xs text-fg-muted break-words";

/// Folders where only the system or its package manager puts programs, so that a program there is what it is called
const TRUSTED: [&str; 6] = [
    "/usr/bin/",
    "/usr/sbin/",
    "/usr/lib/",
    "/usr/libexec/",
    "/opt/",
    "/snap/",
];

/// What someone has chosen so far
#[derive(Debug, Clone, PartialEq)]
pub struct Question {
    pub connection: Connection,
    pub lasts: Lasts,
    /// Only for this server
    pub is_only_there: bool,
}

impl Question {
    pub fn new(connection: Connection) -> Self {
        Self {
            connection,
            lasts: Lasts::Always,
            is_only_there: true,
        }
    }
}

/// Everything around a question
pub struct Around {
    /// Ours, for IDs. The next question has another one.
    pub number: u32,
    /// It was there for long enough to be read.
    pub is_ready: bool,
    /// What happens if nobody answers
    pub allows_unanswered: bool,
    /// How many others wait
    pub more: usize,
}

pub fn root(number: u32) -> String {
    format!("ask-{number}")
}

pub fn lasts(name: &str) -> Lasts {
    match name {
        "once" => Lasts::Once,
        "restart" => Lasts::UntilRestart,
        _ => Lasts::Always,
    }
}

/// Names that people know for what a port is used for
fn port(connection: &Connection) -> String {
    let name = match connection.port {
        22 => "SSH",
        25 | 465 | 587 => tr!("Sending mail"),
        53 => "DNS",
        80 => "HTTP",
        123 => trc!("port", "Time"),
        443 => "HTTPS",
        143 | 993 => "IMAP",
        853 => tr!("Encrypted DNS"),
        _ => "",
    };
    let protocol = connection.protocol.to_uppercase();
    let port = tr!(
        "{protocol} port {number}",
        protocol,
        number = connection.port.to_string()
    );
    match name {
        "" => port,
        name => format!("{name} ({port})"),
    }
}

/// The names of its icon. One in a folder of someone could have any name.
fn icon(path: &str) -> String {
    let other = "sf:app.fill fd:application-x-executable";
    let name = file_name(path);
    let is_plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.');
    let is_known = TRUSTED.iter().any(|f| path.starts_with(f)) && name.chars().all(is_plain);
    match is_known {
        true => format!("fd:{name} {other}"),
        false => other.to_owned(),
    }
}

pub fn draw(of: &Question, around: &Around, page: &mut Page) {
    let number = around.number;
    let props = [
        val(
            "class",
            "absolute left-0 top-0 w-full h-full flex flex-col items-center px-4 pt-12 pointer-events-none",
        ),
        val("order", ON_TOP),
        // Nobody but the person in front of it can do anything here, or put something into it.
        flag("only-people"),
    ];
    page.put_with("view", &root(number), &props, |page| {
        let class = "w-[440px] max-w-full shrink-0 flex-col gap-3 p-4 rounded-window bg-raised border border-line \
                     shadow-2xl pointer-events-auto";
        // What is pressed here doesn't go to what is below.
        let props = [val("class", class), val("events", "pointerdown")];
        page.put_with("view", &format!("card-{number}"), &props, |page| {
            head(of, number, page);
            choices(of, around, page);
            foot(around, page);
        });
    });
}

fn head(of: &Question, number: u32, page: &mut Page) {
    let connection = &of.connection;
    let name = match file_name(&connection.path) {
        "" => None,
        name => Some(shorten(name, 40)),
    };
    let to = shorten(connection.to(), 80);
    page.view(
        &format!("head-{number}"),
        "w-full flex-row items-start gap-3",
        |page| {
            let props = [
                val("name", icon(&connection.path)),
                val("size", "40"),
                val("class", "shrink-0"),
            ];
            page.put("icon", &format!("icon-{number}"), &props);
            let class = "flex-1 min-w-0 flex-col gap-1";
            page.view(&format!("words-{number}"), class, |page| {
                let title = match &name {
                    None => tr!("Allow an unknown program to connect to {to}?", to),
                    Some(name) => tr!("Allow “{name}” to connect to {to}?", name, to),
                };
                let class = "w-full text-base font-semibold text-fg break-words";
                page.text(&format!("title-{number}"), &title, class);
                let mut lines = vec![port(connection), shorten(&connection.path, 200)];
                if !connection.host.is_empty() {
                    lines[0] = format!("{} · {}", lines[0], connection.ip);
                }
                if is_interpreter(&connection.path) {
                    lines.push(cut(&connection.arguments.join(" "), 300));
                }
                lines.retain(|l| !l.is_empty());
                for (i, line) in lines.iter().enumerate() {
                    page.text(&format!("line-{number}-{i}"), line, SMALL);
                }
            });
        },
    );
}

fn choices(of: &Question, around: &Around, page: &mut Page) {
    let number = around.number;
    let lasts = match of.lasts {
        Lasts::Once => "once",
        Lasts::UntilRestart => "restart",
        Lasts::Always => "always",
    };
    let props = [
        val(
            "options",
            format!(
                "once={}\nrestart={}\nalways={}",
                // Translators: How long an answer counts: only this time
                tr!("Once"),
                tr!("Until restart"),
                tr!("Always")
            ),
        ),
        val("value", lasts),
        val("class", "w-full"),
    ];
    page.put("segmented", &format!("lasts-{number}"), &props);
    // Once is for this connection anyway.
    if of.lasts != Lasts::Once {
        let to = shorten(of.connection.to(), 40);
        let props = [
            val("label", tr!("Only connections to {to}", to)),
            val("checked", of.is_only_there.to_string()),
        ];
        page.put("checkbox", &format!("only-{number}"), &props);
    }
}

fn foot(around: &Around, page: &mut Page) {
    let number = around.number;
    let class = "w-full flex-row items-center gap-2";
    page.view(&format!("foot-{number}"), class, |page| {
        let what = match around.allows_unanswered {
            true => tr!("Allowed if you don’t answer"),
            false => tr!("Denied if you don’t answer"),
        };
        let more = match around.more {
            0 => String::new(),
            n => format!(
                " · {}",
                trn!("{count} more request", "{count} more requests", n)
            ),
        };
        let class = "flex-1 min-w-0 text-xs text-fg-muted";
        page.text(&format!("hint-{number}"), &format!("{what}{more}"), class);
        // None of them is the one that Enter means, as someone may be writing just now.
        for (name, label) in [("deny", tr!("Deny")), ("allow", tr!("Allow"))] {
            let mut props = vec![val("label", label), val("class", "min-w-20 shrink-0")];
            flag_if(&mut props, "disabled", !around.is_ready);
            page.put("button", &format!("{name}-{number}"), &props);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icons() {
        assert!(icon("/usr/bin/firefox").starts_with("fd:firefox "));
        for path in ["/home/a/firefox", "/usr/bin/a b", "/tmp/usr/bin/x", ""] {
            assert!(icon(path).starts_with("sf:app"), "{path}");
        }
    }

    #[test]
    fn ports() {
        let mut connection = Connection {
            protocol: "tcp".into(),
            port: 443,
            ..Connection::default()
        };
        assert_eq!(port(&connection), "HTTPS (TCP port 443)");
        connection.port = 4711;
        assert_eq!(port(&connection), "TCP port 4711");
    }
}
