//! `byo-install-package <name>` has PackageKit install a package of the system. That asks for a password by itself, with
//! polkit. This is what `byo_kit::component` runs, so that nobody else needs D-Bus for it. See `services/COMPONENTS.md`.
//!
//! It writes `==> …` for each step and `percent 40` to stdout, and what went wrong to stderr. With `TERM`, it stops if that is
//! still possible.
//!
//! Only packages that the system trusts are installed. If one isn't, that is the end of it, and nothing is tried without the
//! check.

use std::collections::HashMap;
use std::process::ExitCode;

use byo_kit::{tr, trn};
use futures_util::StreamExt as _;
use tokio::signal::unix::{Signal, SignalKind, signal};
use zbus::message::Type;
use zbus::{Connection, MatchRule, Message, MessageStream, OwnedObjectPath, OwnedVariant};

const PACKAGEKIT: &str = "org.freedesktop.PackageKit";
const PATH: &str = "/org/freedesktop/PackageKit";
const TRANSACTION: &str = "org.freedesktop.PackageKit.Transaction";

/// Bits of `PkFilterEnum`: only the newest version, for this processor, and no sources
const FILTER: u64 = (1 << 16) | (1 << 18) | (1 << 21);

/// Bits of `PkTransactionFlagEnum`
const ONLY_TRUSTED: u64 = 1 << 1;
const SIMULATE: u64 = 1 << 2;

/// Some of `PkInfoEnum`, about a package
const INSTALLED: u32 = 1;
const REMOVING: u32 = 13;
const UNTRUSTED: u32 = 23;
/// What a simulation says about those that would be there afterwards, and weren't: installing, and its variants
const NEW: [u32; 2] = [11, 12];

/// Some of `PkExitEnum`
const SUCCESS: u32 = 1;
const CANCELLED: u32 = 3;
const KEY_REQUIRED: u32 = 4;
const EULA_REQUIRED: u32 = 5;
const NEED_UNTRUSTED: u32 = 8;

fn stopped() -> String {
    tr!("The installation was canceled.").to_owned()
}

fn not_signed() -> String {
    tr!("The package wasn’t installed because its signature isn’t trusted by your system.")
        .to_owned()
}

/// What one operation has said so far. PackageKit has a *transaction* for each.
#[derive(Debug, Default)]
struct Heard {
    /// What it says about each, and its ID, such as `ffmpeg;7.1;amd64;debian`
    packages: Vec<(u32, String)>,
    bytes: u64,
    error: Option<String>,
    exit: Option<u32>,
}

impl Heard {
    /// Take in a signal. Returns the line that it is worth, if any.
    fn hear(&mut self, message: &Message) -> zbus::Result<Option<String>> {
        let (header, body) = (message.header(), message.body());
        match header.member().map(|m| m.as_str()) {
            Some("Package") => {
                let (info, id, _): (u32, String, String) = body.deserialize()?;
                self.packages.push((info, id));
            }
            // Newer versions say many at once.
            Some("Packages") => {
                let all: Vec<(u32, String, String)> = body.deserialize()?;
                self.packages
                    .extend(all.into_iter().map(|(info, id, _)| (info, id)));
            }
            Some("Details") => {
                let details: HashMap<String, OwnedVariant> = body.deserialize()?;
                let size = details.get("size").and_then(|s| u64::try_from(s).ok());
                self.bytes = self.bytes.saturating_add(size.unwrap_or(0));
            }
            Some("ErrorCode") => {
                let (_, text): (u32, String) = body.deserialize()?;
                self.error = Some(text);
            }
            Some("Finished") => {
                let (exit, _): (u32, u32) = body.deserialize()?;
                self.exit = Some(exit);
            }
            Some("PropertiesChanged") => {
                let (_, changed, _): (String, HashMap<String, OwnedVariant>, Vec<String>) =
                    body.deserialize()?;
                let number = |name: &str| u32::try_from(changed.get(name)?).ok();
                if let Some(step) = number("Status").and_then(step) {
                    return Ok(Some(format!("==> {step}")));
                }
                // 101 means that it doesn't know.
                let percent = number("Percentage").filter(|p| *p <= 100);
                return Ok(percent.map(|p| format!("percent {p}")));
            }
            _ => {}
        }
        Ok(None)
    }

    /// How it has ended, or nothing if it hasn't yet
    fn result(&self) -> Option<Result<(), String>> {
        let why = match self.exit? {
            SUCCESS => return Some(Ok(())),
            CANCELLED => stopped(),
            KEY_REQUIRED | NEED_UNTRUSTED => not_signed(),
            EULA_REQUIRED => tr!(
                "This package requires you to accept a license. Install it in a terminal instead."
            )
            .to_owned(),
            _ => match &self.error {
                Some(error) => error.trim().to_owned(),
                None => tr!("PackageKit reported an unknown error.").to_owned(),
            },
        };
        Some(Err(why))
    }

    /// The package with exactly this name, and whether it is installed already
    fn find(&self, name: &str) -> Option<(&str, bool)> {
        let mut all = self.packages.iter().filter(|(_, id)| name_of(id) == name);
        let there = all.clone().find(|(info, _)| *info == INSTALLED);
        let (info, id) = there.or_else(|| all.next())?;
        Some((id, *info == INSTALLED))
    }

    /// The packages that would be new, unless something else would happen that nobody has agreed to
    fn new_ones(&self) -> Result<Vec<&str>, String> {
        let with = |wanted: u32| self.packages.iter().find(|(info, _)| *info == wanted);
        if let Some((_, id)) = with(REMOVING) {
            let name = name_of(id);
            return Err(tr!(
                "The package wasn’t installed because it would remove “{name}”.",
                name
            ));
        }
        if with(UNTRUSTED).is_some() {
            return Err(not_signed());
        }
        let new = self.packages.iter().filter(|(info, _)| NEW.contains(info));
        Ok(new.map(|(_, id)| id.as_str()).collect())
    }
}

fn name_of(id: &str) -> &str {
    id.split(';').next().unwrap_or_default()
}

/// What to say about some of `PkStatusEnum`
fn step(status: u32) -> Option<&'static str> {
    Some(match status {
        7 | 20..=25 => tr!("Reading the package sources"),
        8 => tr!("Downloading"),
        9 | 16 => tr!("Installing"),
        13 => tr!("Resolving dependencies"),
        14 => tr!("Checking signatures"),
        30 => tr!("Waiting for another installation to finish"),
        31 => tr!("Waiting for your password"),
        _ => return None,
    })
}

/// Such as `3 packages, 24 MB`
fn amount(count: usize, bytes: u64) -> String {
    match bytes {
        0 => trn!("{count} package", "{count} packages", count),
        bytes => {
            let size = byo_kit::formats::bytes(bytes);
            trn!(
                "{count} package, {size}",
                "{count} packages, {size}",
                count,
                size
            )
        }
    }
}

struct PackageKit {
    connection: Connection,
    stop: Signal,
    is_stopped: bool,
}

impl PackageKit {
    /// Do one thing, and wait until it has ended. `is_shown` is whether its steps are worth saying.
    async fn run<B>(&mut self, method: &str, body: &B, is_shown: bool) -> Result<Heard, String>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        if self.is_stopped {
            return Err(stopped());
        }
        let result = self.transaction(method, body, is_shown).await;
        let heard = result.map_err(|e| tr!("PackageKit isn’t responding: {error}", error = e))?;
        match heard.result() {
            Some(Ok(())) => Ok(heard),
            Some(Err(why)) => Err(why),
            None => Err(tr!("PackageKit quit unexpectedly.").to_owned()),
        }
    }

    async fn transaction<B>(
        &mut self,
        method: &str,
        body: &B,
        is_shown: bool,
    ) -> zbus::Result<Heard>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let connection = &self.connection;
        let answer = connection
            .call_method(
                Some(PACKAGEKIT),
                PATH,
                Some(PACKAGEKIT),
                "CreateTransaction",
                &(),
            )
            .await?;
        let path: OwnedObjectPath = answer.body().deserialize()?;
        let rule = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender(PACKAGEKIT)
            .path(path.as_str())
            .build()?;
        let mut signals = MessageStream::for_match_rule(rule, connection, None).await?;
        let gone = MatchRule::builder()
            .msg_type(Type::Signal)
            .sender("org.freedesktop.DBus")
            .member("NameOwnerChanged")
            .arg(0, PACKAGEKIT)
            .build()?;
        let mut gone = MessageStream::for_match_rule(gone, connection, None).await?;
        // `interactive` lets polkit ask for a password.
        let locale = std::env::var("LANG").unwrap_or_default();
        let mut hints = vec!["interactive=true".to_owned(), "background=false".to_owned()];
        if !locale.is_empty() {
            hints.push(format!("locale={locale}"));
        }
        let interface = Some(TRANSACTION);
        connection
            .call_method(Some(PACKAGEKIT), &path, interface, "SetHints", &(hints,))
            .await?;
        connection
            .call_method(Some(PACKAGEKIT), &path, interface, method, body)
            .await?;
        let mut heard = Heard::default();
        while heard.exit.is_none() {
            tokio::select! {
                Some(signal) = signals.next() => {
                    if let Some(line) = heard.hear(&signal?)?.filter(|_| is_shown) {
                        println!("{line}");
                    }
                }
                Some(_) = gone.next() => break,
                Some(()) = self.stop.recv() => {
                    self.is_stopped = true;
                    // If it is too late for that, it goes on, and nothing is left half done.
                    let cancelled = connection
                        .call_method(Some(PACKAGEKIT), &path, interface, "Cancel", &())
                        .await;
                    if let Err(e) = cancelled {
                        println!("==> {}", tr!("It can’t be stopped now: {error}", error = e));
                    }
                }
                else => break,
            }
        }
        Ok(heard)
    }

    async fn install(&mut self, name: &str) -> Result<(), String> {
        println!("==> {}", tr!("Looking for the package “{name}”", name));
        let resolve = (FILTER, vec![name]);
        // Without any lists, as in a system that was just installed, it is an error, or finds nothing.
        let mut found = self.run("Resolve", &resolve, false).await;
        let is_known = found.as_ref().is_ok_and(|f| f.find(name).is_some());
        if !is_known && !self.is_stopped {
            println!("==> {}", tr!("Reading the package sources"));
            self.run("RefreshCache", &false, true).await?;
            found = self.run("Resolve", &resolve, false).await;
        }
        let found = found?;
        let Some((id, is_there)) = found.find(name) else {
            return Err(tr!(
                "“{name}” wasn’t found in your system’s package sources.",
                name
            ));
        };
        if is_there {
            return Ok(());
        }
        let flags = ONLY_TRUSTED | SIMULATE;
        let plan = self
            .run("InstallPackages", &(flags, vec![id]), false)
            .await?;
        let mut all = plan.new_ones()?;
        if !all.contains(&id) {
            all.push(id);
        }
        // It is only for people to know, so it doesn't matter if it isn't known.
        let details = self.run("GetDetails", &(&all,), false).await;
        let bytes = details.map_or(0, |d| d.bytes);
        println!("==> {}", amount(all.len(), bytes));
        self.run("InstallPackages", &(ONLY_TRUSTED, vec![id]), true)
            .await?;
        Ok(())
    }
}

async fn install(name: &str) -> Result<(), String> {
    let connection = Connection::system().await;
    let connection =
        connection.map_err(|e| tr!("Can’t connect to the system D-Bus: {error}", error = e))?;
    let stop = signal(SignalKind::terminate()).map_err(|e| e.to_string())?;
    let is_stopped = false;
    let mut packagekit = PackageKit {
        connection,
        stop,
        is_stopped,
    };
    packagekit.install(name).await
}

/// Names of packages have nothing else in them. PackageKit takes some other characters for something special.
fn is_name(name: &str) -> bool {
    let is_known = |c: char| c.is_ascii_alphanumeric() || "+._-".contains(c);
    name.starts_with(|c: char| c.is_ascii_alphanumeric()) && name.chars().all(is_known)
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    byo_kit::formats::begin();
    let (Some(name), None) = (arguments.next(), arguments.next()) else {
        eprintln!("byo-install-package <name>");
        return ExitCode::from(2);
    };
    if !is_name(&name) {
        eprintln!("{}", tr!("“{name}” isn’t the name of a package.", name));
        return ExitCode::from(2);
    }
    match install(&name).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use zbus::Variant;

    use super::*;

    /// A signal, as PackageKit sends it
    fn says<B>(heard: &mut Heard, member: &str, body: &B) -> Option<String>
    where
        B: serde::Serialize + zbus::DynamicType,
    {
        let message = Message::signal("/1_abc", TRANSACTION, member).build(body);
        heard.hear(&message.unwrap()).unwrap()
    }

    fn package(heard: &mut Heard, info: u32, id: &str) {
        says(heard, "Package", &(info, id, "What it is"));
    }

    #[test]
    fn finding_a_package() {
        let mut heard = Heard::default();
        package(&mut heard, 2, "ffmpeg-free;7;x86_64;fedora");
        assert_eq!(heard.find("ffmpeg"), None);
        let more = vec![
            (2u32, "ffmpeg;7;x86_64;other", ""),
            (1, "ffmpeg;6;x86_64;installed", ""),
        ];
        says(&mut heard, "Packages", &(more,));
        assert_eq!(
            heard.find("ffmpeg"),
            Some(("ffmpeg;6;x86_64;installed", true))
        );
        let id = "ffmpeg-free;7;x86_64;fedora";
        assert_eq!(heard.find("ffmpeg-free"), Some((id, false)));
        assert!(heard.result().is_none());
    }

    #[test]
    fn nothing_else_happens() {
        let mut heard = Heard::default();
        package(&mut heard, 12, "a;1;all;x");
        package(&mut heard, 12, "b;1;all;x");
        assert_eq!(heard.new_ones().unwrap(), ["a;1;all;x", "b;1;all;x"]);
        package(&mut heard, REMOVING, "desktop;1;all;x");
        assert!(heard.new_ones().unwrap_err().contains("“desktop”"));
        let mut heard = Heard::default();
        package(&mut heard, UNTRUSTED, "a;1;all;x");
        assert_eq!(heard.new_ones().unwrap_err(), not_signed());
    }

    #[test]
    fn how_far_it_is() {
        let mut heard = Heard::default();
        let mut changed = |name: &str, value: u32| {
            let changed = HashMap::from([(name.to_owned(), Variant::from(value))]);
            let body = (TRANSACTION, changed, Vec::<String>::new());
            says(&mut heard, "PropertiesChanged", &body)
        };
        assert_eq!(changed("Percentage", 40).as_deref(), Some("percent 40"));
        assert_eq!(changed("Percentage", 101), None);
        assert_eq!(changed("Status", 8).as_deref(), Some("==> Downloading"));
        assert_eq!(changed("Status", 18), None);
        for bytes in [1_500_000u64, 500_000] {
            let details = HashMap::from([("size", Variant::from(bytes))]);
            says(&mut heard, "Details", &(details,));
        }
        assert_eq!(amount(3, heard.bytes), "3 packages, 2.0 MB");
        assert_eq!(amount(1, 0), "1 package");
    }

    #[test]
    fn how_it_ends() {
        let ends = |exit: u32, error: Option<&str>| {
            let mut heard = Heard::default();
            if let Some(error) = error {
                says(&mut heard, "ErrorCode", &(8u32, error));
            }
            says(&mut heard, "Finished", &(exit, 120u32));
            heard.result().unwrap()
        };
        assert_eq!(ends(SUCCESS, None), Ok(()));
        assert_eq!(ends(CANCELLED, Some("x")), Err(stopped()));
        assert_eq!(ends(NEED_UNTRUSTED, None), Err(not_signed()));
        assert_eq!(ends(2, Some("No network\n")), Err("No network".to_owned()));
        assert!(ends(2, None).is_err());
    }

    #[test]
    fn names() {
        assert!(is_name("transmission-daemon") && is_name("libstdc++6"));
        for bad in ["", "-y", "a b", "a;b", "/tmp/a.deb", "*"] {
            assert!(!is_name(bad), "{bad}");
        }
    }
}
