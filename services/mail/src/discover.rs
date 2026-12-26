//! Finds the servers for an address: in our own list, in what the provider says, or else with a guess.
//!
//! The address itself isn't sent to anyone, only its domain. What was found is shown to people before the
//! password goes there.

use std::io::Read;
use std::process::{Command, Stdio};

use crate::dns;
use crate::net::{Security, Server};

/// How much such a file can have
const LARGEST: u64 = 256 << 10;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Found {
    pub imap: Server,
    pub smtp: Server,
    /// What to log in with
    pub name: String,
    /// Who it is, if we know that
    pub provider: String,
    /// What people have to do there first
    pub note: String,
    /// A page about that
    pub help: String,
    /// `list`, `provider`, `dns` or `guess`
    pub source: &'static str,
    /// It can't work, and `note` says why.
    pub is_impossible: bool,
}

struct Provider {
    name: &'static str,
    /// The domains of addresses, and the ends of the hosts that take mail for others
    domains: &'static [&'static str],
    exchanges: &'static [&'static str],
    imap: &'static str,
    smtp: (&'static str, u16),
    note: &'static str,
    help: &'static str,
    is_impossible: bool,
}

const NONE: Provider = Provider {
    name: "",
    domains: &[],
    exchanges: &[],
    imap: "",
    smtp: ("", 465),
    note: "",
    help: "",
    is_impossible: false,
};

const TURN_ON: &str =
    "Other programs only get in once you have allowed IMAP in the settings on its website.";

const PROVIDERS: [Provider; 14] = [
    Provider {
        name: "Gmail",
        domains: &["gmail.com", "googlemail.com"],
        exchanges: &["google.com", "googlemail.com"],
        imap: "imap.gmail.com",
        smtp: ("smtp.gmail.com", 465),
        note: "Google doesn’t take your usual password here. Make an app password for it, which needs \
               2-Step Verification.",
        help: "https://myaccount.google.com/apppasswords",
        ..NONE
    },
    Provider {
        name: "iCloud",
        domains: &["icloud.com", "me.com", "mac.com"],
        exchanges: &["icloud.com"],
        imap: "imap.mail.me.com",
        smtp: ("smtp.mail.me.com", 587),
        note: "Apple doesn’t take your usual password here. Make an app-specific password for it.",
        help: "https://support.apple.com/102654",
        ..NONE
    },
    Provider {
        name: "Outlook",
        domains: &[
            "outlook.com",
            "hotmail.com",
            "live.com",
            "msn.com",
            "outlook.de",
            "hotmail.de",
            "live.de",
        ],
        exchanges: &["outlook.com"],
        imap: "outlook.office365.com",
        smtp: ("smtp.office365.com", 587),
        note: "Microsoft only lets in programs that are registered there, and doesn’t take passwords from \
               others. This one isn’t registered.",
        is_impossible: true,
        ..NONE
    },
    Provider {
        name: "Yahoo",
        domains: &[
            "yahoo.com",
            "ymail.com",
            "rocketmail.com",
            "yahoo.de",
            "yahoo.fr",
            "yahoo.co.uk",
            "yahoo.es",
            "yahoo.it",
        ],
        exchanges: &["yahoodns.net"],
        imap: "imap.mail.yahoo.com",
        smtp: ("smtp.mail.yahoo.com", 465),
        note: "Yahoo doesn’t take your usual password here. Make an app password for it in the settings of \
               your account.",
        help: "https://help.yahoo.com/kb/SLN15241.html",
        ..NONE
    },
    Provider {
        name: "AOL",
        domains: &["aol.com"],
        imap: "imap.aol.com",
        smtp: ("smtp.aol.com", 465),
        note: "AOL doesn’t take your usual password here. Make an app password for it in the settings of \
               your account.",
        ..NONE
    },
    Provider {
        name: "Fastmail",
        domains: &["fastmail.com", "fastmail.fm"],
        exchanges: &["messagingengine.com"],
        imap: "imap.fastmail.com",
        smtp: ("smtp.fastmail.com", 465),
        note: "Fastmail doesn’t take your usual password here. Make an app password for it in its settings.",
        ..NONE
    },
    Provider {
        name: "GMX",
        domains: &["gmx.de", "gmx.net", "gmx.at", "gmx.ch"],
        imap: "imap.gmx.net",
        smtp: ("mail.gmx.net", 465),
        note: TURN_ON,
        ..NONE
    },
    Provider {
        name: "GMX",
        domains: &["gmx.com"],
        imap: "imap.gmx.com",
        smtp: ("mail.gmx.com", 465),
        note: TURN_ON,
        ..NONE
    },
    Provider {
        name: "WEB.DE",
        domains: &["web.de"],
        imap: "imap.web.de",
        smtp: ("smtp.web.de", 587),
        note: TURN_ON,
        ..NONE
    },
    Provider {
        name: "Posteo",
        domains: &["posteo.de", "posteo.net"],
        exchanges: &["posteo.de"],
        imap: "posteo.de",
        smtp: ("posteo.de", 465),
        ..NONE
    },
    Provider {
        name: "mailbox.org",
        domains: &["mailbox.org"],
        exchanges: &["mailbox.org"],
        imap: "imap.mailbox.org",
        smtp: ("smtp.mailbox.org", 465),
        ..NONE
    },
    Provider {
        name: "T-Online",
        domains: &["t-online.de", "magenta.de"],
        imap: "secureimap.t-online.de",
        smtp: ("securesmtp.t-online.de", 465),
        note: "This needs the password for e-mail programs, which you can choose in the customer centre.",
        ..NONE
    },
    Provider {
        name: "Zoho",
        domains: &["zoho.com", "zohomail.com"],
        imap: "imap.zoho.com",
        smtp: ("smtp.zoho.com", 465),
        note: TURN_ON,
        ..NONE
    },
    Provider {
        name: "Proton Mail",
        domains: &["proton.me", "protonmail.com", "pm.me"],
        exchanges: &["protonmail.ch"],
        note: "Other programs can only use Proton Mail through its own program, Proton Mail Bridge. If that \
               runs here, enter the servers and the password that it shows.",
        ..NONE
    },
];

fn secure(host: &str, port: u16) -> Server {
    let security = match port {
        587 | 143 | 25 => Security::StartTls,
        _ => Security::Tls,
    };
    Server::new(host, port, security)
}

impl Provider {
    fn found(&self, address: &str) -> Found {
        Found {
            imap: secure(self.imap, 993),
            smtp: secure(self.smtp.0, self.smtp.1),
            name: address.to_owned(),
            provider: self.name.into(),
            note: self.note.into(),
            help: self.help.into(),
            source: "list",
            is_impossible: self.is_impossible,
        }
    }

    fn takes(&self, exchange: &str) -> bool {
        self.exchanges.iter().any(|end| {
            let rest = exchange.strip_suffix(end);
            rest.is_some_and(|r| r.is_empty() || r.ends_with('.'))
        })
    }
}

/// Where to look. Tests have their own.
pub trait Look {
    fn fetch(&self, url: &str) -> Option<Vec<u8>>;
    fn service(&self, service: &str, domain: &str) -> Option<(String, u16)>;
    fn exchanges(&self, domain: &str) -> Vec<String>;
}

pub struct Net;

impl Look for Net {
    fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        // `-q` comes first, so that nobody's settings count.
        let mut curl = Command::new("curl")
            .args(["-q", "--silent", "--fail", "--globoff", "--location"])
            .args([
                "--max-redirs",
                "3",
                "--connect-timeout",
                "5",
                "--max-time",
                "10",
            ])
            .args(["--proto", "=https", "--proto-redir", "=https"])
            .args(["--max-filesize", &LARGEST.to_string()])
            .args(["--url", url])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let mut data = Vec::new();
        let read = curl.stdout.take()?.take(LARGEST).read_to_end(&mut data);
        let status = curl.wait().ok()?;
        (read.is_ok() && status.success()).then_some(data)
    }

    fn service(&self, service: &str, domain: &str) -> Option<(String, u16)> {
        dns::service(service, domain)
    }

    fn exchanges(&self, domain: &str) -> Vec<String> {
        dns::exchanges(domain)
    }
}

/// Read a file as Thunderbird has them:
/// <https://wiki.mozilla.org/Thunderbird:Autoconfiguration:ConfigFileFormat>
fn read_config(data: &[u8], address: &str) -> Option<Found> {
    let text = std::str::from_utf8(data).ok()?;
    let document = roxmltree::Document::parse(text).ok()?;
    let server = |tag: &str, kind: &str| {
        let is_it = |n: &roxmltree::Node| n.has_tag_name(tag) && n.attribute("type") == Some(kind);
        document.descendants().filter(is_it).find_map(|node| {
            let get = |name: &str| {
                let child = node.children().find(|c| c.has_tag_name(name));
                child.and_then(|c| c.text()).unwrap_or_default().trim()
            };
            let security = match get("socketType") {
                "SSL" => Security::Tls,
                "STARTTLS" => Security::StartTls,
                // Everyone could read the password there.
                _ => return None,
            };
            let server = Server::new(get("hostname"), get("port").parse().ok()?, security);
            if server.problem().is_some() {
                return None;
            }
            let mut ways = node.children().filter(|c| c.has_tag_name("authentication"));
            let is_password =
                |c: &str| c.starts_with("password") || matches!(c, "plain" | "secure");
            let takes = ways.any(|w| is_password(w.text().unwrap_or_default().trim()));
            Some((server, fill(get("username"), address), takes))
        })
    };
    let (imap, name, takes) = server("incomingServer", "imap")?;
    let (smtp, ..) = server("outgoingServer", "smtp")?;
    let label = document
        .descendants()
        .find(|n| n.has_tag_name("displayName"));
    let label = label.and_then(|n| n.text()).unwrap_or_default();
    Some(Found {
        imap,
        smtp,
        name,
        provider: crate::codec::line(label, 60),
        note: match takes {
            true => String::new(),
            false => "This provider may not take passwords from programs like this one.".into(),
        },
        source: "provider",
        ..Found::default()
    })
}

/// `%EMAILADDRESS%` and so on
fn fill(name: &str, address: &str) -> String {
    let (local, domain) = address.rsplit_once('@').unwrap_or((address, ""));
    let name = name
        .replace("%EMAILADDRESS%", address)
        .replace("%EMAILLOCALPART%", local)
        .replace("%EMAILDOMAIN%", domain);
    match crate::codec::line(&name, 200) {
        name if name.is_empty() || name.contains('%') => address.to_owned(),
        name => name,
    }
}

pub fn find(address: &str, look: &dyn Look) -> Option<Found> {
    let (_, domain) = address.rsplit_once('@')?;
    let domain = domain.to_ascii_lowercase();
    let is_fine = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-');
    if domain.is_empty() || !domain.chars().all(is_fine) || domain.starts_with(['-', '.']) {
        return None;
    }
    if let Some(known) = PROVIDERS.iter().find(|p| p.domains.contains(&&*domain)) {
        return Some(known.found(address));
    }
    let urls = [
        format!("https://autoconfig.{domain}/mail/config-v1.1.xml"),
        format!("https://{domain}/.well-known/autoconfig/mail/config-v1.1.xml"),
        format!("https://autoconfig.thunderbird.net/v1.1/{domain}"),
    ];
    let mut files = urls.iter().filter_map(|url| look.fetch(url));
    if let Some(found) = files.find_map(|data| read_config(&data, address)) {
        return Some(found);
    }
    drop(files);
    if let Some(found) = from_dns(address, &domain, look) {
        return Some(found);
    }
    let exchanges = look.exchanges(&domain);
    let known = exchanges
        .iter()
        .find_map(|e| PROVIDERS.iter().find(|p| p.takes(e)));
    if let Some(known) = known {
        return Some(known.found(address));
    }
    Some(Found {
        imap: secure(&format!("imap.{domain}"), 993),
        smtp: secure(&format!("smtp.{domain}"), 465),
        name: address.to_owned(),
        source: "guess",
        ..Found::default()
    })
}

fn from_dns(address: &str, domain: &str, look: &dyn Look) -> Option<Found> {
    let first = |all: [(&str, Security); 2]| {
        all.into_iter().find_map(|(service, security)| {
            let (host, port) = look.service(service, domain)?;
            let server = Server::new(&host, port, security);
            server.problem().is_none().then_some(server)
        })
    };
    Some(Found {
        imap: first([
            ("_imaps._tcp", Security::Tls),
            ("_imap._tcp", Security::StartTls),
        ])?,
        smtp: first([
            ("_submissions._tcp", Security::Tls),
            ("_submission._tcp", Security::StartTls),
        ])?,
        name: address.to_owned(),
        source: "dns",
        ..Found::default()
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    #[derive(Default)]
    struct Fake {
        file: Option<(&'static str, String)>,
        services: Vec<(&'static str, &'static str, u16)>,
        exchanges: Vec<String>,
        asked: RefCell<Vec<String>>,
    }

    impl Look for Fake {
        fn fetch(&self, url: &str) -> Option<Vec<u8>> {
            self.asked.borrow_mut().push(url.to_owned());
            let (at, text) = self.file.as_ref()?;
            url.contains(at).then(|| text.clone().into_bytes())
        }

        fn service(&self, service: &str, domain: &str) -> Option<(String, u16)> {
            assert_eq!(domain, "x.org");
            let found = self.services.iter().find(|s| s.0 == service)?;
            Some((found.1.into(), found.2))
        }

        fn exchanges(&self, _: &str) -> Vec<String> {
            self.exchanges.clone()
        }
    }

    const CONFIG: &str = r#"<?xml version="1.0"?>
        <clientConfig version="1.1"><emailProvider id="x.org"><displayName>X &amp; Co</displayName>
        <incomingServer type="pop3"><hostname>pop.x.org</hostname><port>995</port>
          <socketType>SSL</socketType></incomingServer>
        <incomingServer type="imap"><hostname>old.x.org</hostname><port>143</port>
          <socketType>plain</socketType></incomingServer>
        <incomingServer type="imap"><hostname>Mail.x.org</hostname><port>993</port>
          <socketType>SSL</socketType><username>%EMAILLOCALPART%</username>
          <authentication>OAuth2</authentication><authentication>password-cleartext</authentication>
        </incomingServer>
        <outgoingServer type="smtp"><hostname>out.x.org</hostname><port>587</port>
          <socketType>STARTTLS</socketType></outgoingServer>
        </emailProvider></clientConfig>"#;

    #[test]
    fn known_ones() {
        let look = Fake::default();
        let found = find("ana@Gmail.com", &look).unwrap();
        assert_eq!(
            (&*found.imap.host, found.imap.port),
            ("imap.gmail.com", 993)
        );
        assert!(found.note.contains("app password") && !found.is_impossible);
        let found = find("ana@icloud.com", &look).unwrap();
        assert_eq!(found.smtp.security, Security::StartTls);
        assert!(find("ana@outlook.com", &look).unwrap().is_impossible);
        // Nobody else has to know.
        assert!(look.asked.borrow().is_empty());
        for known in &PROVIDERS {
            assert!(known.exchanges.iter().all(|e| !e.starts_with('.')));
            assert!(!known.domains.is_empty());
        }
    }

    #[test]
    fn what_the_provider_says() {
        let look = Fake {
            file: Some(("thunderbird.net", CONFIG.into())),
            ..Fake::default()
        };
        let found = find("ana@x.org", &look).unwrap();
        assert_eq!(found.imap, Server::new("mail.x.org", 993, Security::Tls));
        assert_eq!(
            found.smtp,
            Server::new("out.x.org", 587, Security::StartTls)
        );
        assert_eq!((&*found.name, &*found.provider), ("ana", "X & Co"));
        assert_eq!((found.source, &*found.note), ("provider", ""));
        // Only the domain was told.
        assert!(look.asked.borrow().iter().all(|u| !u.contains("ana")));
        // Without encryption, it is as if there was nothing.
        let look = Fake {
            file: Some(("x.org", CONFIG.replace("SSL", "plain"))),
            ..Fake::default()
        };
        assert_eq!(find("ana@x.org", &look).unwrap().source, "guess");
    }

    #[test]
    fn names_and_guesses() {
        let look = Fake {
            services: vec![
                ("_imaps._tcp", "m.x.org", 993),
                ("_submission._tcp", "m.x.org", 587),
            ],
            ..Fake::default()
        };
        let found = find("ana@x.org", &look).unwrap();
        assert_eq!(
            (found.source, found.smtp.security),
            ("dns", Security::StartTls)
        );
        let look = Fake {
            exchanges: vec!["aspmx.l.google.com".into()],
            ..Fake::default()
        };
        assert_eq!(find("ana@x.org", &look).unwrap().provider, "Gmail");
        let look = Fake {
            exchanges: vec!["mx.notgoogle.com".into()],
            ..Fake::default()
        };
        let found = find("ana@x.org", &look).unwrap();
        assert_eq!((found.source, &*found.imap.host), ("guess", "imap.x.org"));
    }

    #[test]
    fn strange_addresses() {
        let look = Fake::default();
        for bad in [
            "ana",
            "ana@",
            "ana@x.org/../y",
            "ana@-x.org",
            "ana@x org",
            "ana@x.org?a",
        ] {
            let found = find(bad, &look);
            assert!(found.is_none(), "{bad}");
        }
        assert_eq!(fill("%UNKNOWN%", "a@b"), "a@b");
    }
}
