//! The clock of the computer, its time zone and its language, from systemd's `timedated` and `localed`.

use byo::Prop;
use byo_kit::out::{clean, flag, val};
use byo_kit::props::get;
use zbus::{Connection, Variant};

use crate::bus::{Service, Source, is, text, txt};

const TIME: &str = "org.freedesktop.timedate1";
const TIME_PATH: &str = "/org/freedesktop/timedate1";
pub const CLOCK: Source = Source {
    name: TIME,
    manager: None,
    objects: &[(TIME_PATH, TIME)],
    is_lazy: true,
};

const LOCALE: &str = "org.freedesktop.locale1";
const LOCALE_PATH: &str = "/org/freedesktop/locale1";
pub const LANGUAGE: Source = Source {
    name: LOCALE,
    manager: None,
    objects: &[(LOCALE_PATH, LOCALE)],
    is_lazy: true,
};

/// The times that make sense for a clock, in seconds: from 2000 to 2100
const TIMES: std::ops::Range<i64> = 946_684_800..4_102_444_800;

/// The `system-clock` object
pub fn clock(service: &Service) -> Option<Vec<Prop>> {
    let (_, all) = service.with(TIME).next()?;
    let mut props = vec![val("zone", clean(txt(all, "Timezone"), 100))];
    props.extend(is(all, "CanNTP").then(|| flag("can-sync")));
    props.extend(is(all, "NTP").then(|| flag("sync")));
    props.push(flag("changeable"));
    Some(props)
}

/// The `system-language` object. `available` is what `locale -a` says.
pub fn language(service: &Service, available: &[String]) -> Option<Vec<Prop>> {
    let (_, all) = service.with(LOCALE).next()?;
    let Variant::Array(set) = &**all.get("Locale")? else {
        return None;
    };
    let mut set = set.iter().filter_map(text);
    let language = set.find_map(|l| l.strip_prefix("LANG=")).unwrap_or("C");
    Some(vec![
        val("language", clean(language, 60)),
        val("available", available.join("\n")),
        flag("changeable"),
    ])
}

/// Those of `locale -a` that programs can use without trouble: in UTF-8, each once
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn locales(text: &str) -> Vec<String> {
    let lines = text.lines().map(str::trim);
    let mut all: Vec<String> = lines
        .filter(|l| is_locale(l) && l.contains('_'))
        .filter(|l| l.to_lowercase().replace('-', "").contains(".utf8"))
        // Some say `en_US.utf8`, which is the same.
        .map(|l| l.replace(".utf8", ".UTF-8"))
        .collect();
    all.sort();
    all.dedup();
    all.truncate(1000);
    all
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
fn is_locale(name: &str) -> bool {
    let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '@');
    (1..=60).contains(&name.len()) && name.chars().all(is_good)
}

/// `Europe/Lisbon`. It becomes the name of a file.
pub fn is_zone(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_good = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '+');
        !part.is_empty() && part.chars().all(is_good)
    };
    name.len() <= 100 && name.split('/').all(is_part)
}

/// What to call for a change
#[derive(Debug, PartialEq)]
pub enum Change {
    Zone(String),
    Sync(bool),
    /// In microseconds since 1970
    Time(i64),
}

pub fn changes(props: &[Prop]) -> Vec<Change> {
    let zone = get(props, "zone").filter(|z| is_zone(z));
    let sync = get(props, "sync").map(|s| s == "true");
    let time = get(props, "time").and_then(|t| t.parse::<i64>().ok());
    let time = time.filter(|t| TIMES.contains(t));
    // It can only be set once nobody else does that.
    let all = [
        zone.map(|z| Change::Zone(z.to_owned())),
        sync.map(Change::Sync),
        time.map(|t| Change::Time(t * 1_000_000)),
    ];
    all.into_iter().flatten().collect()
}

/// People are asked for a password if the system wants that.
pub async fn change(connection: Connection, changes: Vec<Change>) -> zbus::Result<()> {
    for change in changes {
        let (path, name) = (TIME_PATH, Some(TIME));
        match change {
            Change::Zone(zone) => {
                let body = (zone, true);
                connection
                    .call_method(name, path, name, "SetTimezone", &body)
                    .await?;
            }
            Change::Sync(is_on) => {
                let body = (is_on, true);
                connection
                    .call_method(name, path, name, "SetNTP", &body)
                    .await?;
            }
            Change::Time(time) => {
                let body = (time, false, true);
                connection
                    .call_method(name, path, name, "SetTime", &body)
                    .await?;
            }
        }
    }
    Ok(())
}

/// The language of all programs that start after the next login. `available` are those that can be chosen.
pub async fn set_language(connection: Connection, language: String) -> zbus::Result<()> {
    let body = (vec![format!("LANG={language}")], true);
    let name = Some(LOCALE);
    connection
        .call_method(name, LOCALE_PATH, name, "SetLocale", &body)
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages() {
        let all = locales("C\nC.utf8\nde_DE.utf8\nde_DE\nen_US.UTF-8\nen_US.utf8\nPOSIX\nx y\n");
        assert_eq!(all, ["de_DE.UTF-8", "en_US.UTF-8"]);
    }

    #[test]
    fn what_can_be_changed() {
        assert!(is_zone("Europe/Lisbon") && is_zone("Etc/GMT+1") && is_zone("UTC"));
        assert!(!is_zone("../etc/passwd") && !is_zone("/etc") && !is_zone(""));
        let props = [
            val("zone", "a/../b"),
            val("sync", "false"),
            val("time", "1798000000"),
        ];
        assert_eq!(
            changes(&props),
            [Change::Sync(false), Change::Time(1_798_000_000_000_000)]
        );
        assert!(changes(&[val("time", "-5")]).is_empty());
        assert!(changes(&[val("time", "99999999999")]).is_empty());
    }
}
