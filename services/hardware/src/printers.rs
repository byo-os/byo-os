//! Printers of CUPS, which Linux and macOS both have, and what waits to be printed. Its programs are asked, in English.
//! Those that announce themselves in the network are there without anyone adding them.

use byo::Prop;
use byo_kit::out::{clean, flag, val};

use crate::Shown;
use crate::run::ask;

#[derive(Debug, Clone, Default, PartialEq)]
struct Printer {
    /// What programs call it
    name: String,
    /// What people do
    label: String,
    place: String,
    state: &'static str,
    is_default: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Job {
    id: String,
    printer: String,
    user: String,
    size: u64,
}

/// `lpstat -e` has a name in each line, `lpstat -l -p` what they are like, and `lpstat -d` the default one.
fn read_printers(names: &str, details: &str, default: &str) -> Vec<Printer> {
    let default = default.split_once("destination:").map(|(_, n)| n.trim());
    let names = names.lines().map(str::trim).filter(|n| is_name(n));
    let mut all: Vec<Printer> = names
        .map(|name| Printer {
            name: name.to_owned(),
            label: name.replace('_', " "),
            state: "ready",
            is_default: Some(name) == default,
            ..Printer::default()
        })
        .collect();
    let mut at = None;
    for line in details.lines() {
        if let Some(rest) = line.strip_prefix("printer ") {
            let name = rest.split_whitespace().next();
            at = all.iter().position(|p| Some(&*p.name) == name);
            if let Some(i) = at {
                all[i].state = match rest {
                    _ if rest.contains(" disabled ") => "paused",
                    _ if rest.contains(" now printing ") => "printing",
                    _ => "ready",
                };
            }
        } else if let Some(i) = at {
            let of = |name: &str| {
                line.trim()
                    .strip_prefix(name)
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
            };
            if let Some(label) = of("Description:") {
                all[i].label = clean(label, 100);
            }
            if let Some(place) = of("Location:") {
                all[i].place = clean(place, 100);
            }
        }
    }
    all.sort_by_key(|p| (p.label.to_lowercase(), p.name.clone()));
    all.dedup_by(|a, b| a.name == b.name);
    all
}

/// `lpstat -o` has lines such as `Office-12   ana   1024   Mon 01 Jan 2024`.
fn read_jobs(text: &str) -> Vec<Job> {
    let one = |line: &str| {
        let mut parts = line.split_whitespace();
        let id = parts.next().filter(|id| is_name(id))?;
        let (printer, number) = id.rsplit_once('-')?;
        number.parse::<u32>().ok()?;
        Some(Job {
            id: id.to_owned(),
            printer: printer.to_owned(),
            user: clean(parts.next()?, 60),
            size: parts.next()?.parse().unwrap_or(0),
        })
    };
    text.lines().filter_map(one).collect()
}

/// CUPS allows none of these in names. So they are neither options nor several arguments.
pub fn is_name(name: &str) -> bool {
    let is_bad =
        |c: char| c.is_whitespace() || c.is_control() || matches!(c, '/' | '#' | '\\' | '"' | '\'');
    (1..=140).contains(&name.len()) && !name.starts_with('-') && !name.contains(is_bad)
}

/// As IDs have to be. Names that differ only in other characters get a number at the end.
fn id(kind: &str, name: &str, all: &[Shown]) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() { c } else { '_' };
    let id = format!("{kind}-{}", name.chars().map(plain).collect::<String>());
    let is_free = |id: &String| all.iter().all(|(_, other, _)| other != id);
    let numbered = (2..).map(|n| format!("{id}-{n}"));
    let mut ids = std::iter::once(id.clone()).chain(numbered);
    ids.find(is_free).unwrap_or_default()
}

fn show(printers: &[Printer], jobs: &[Job]) -> Vec<Shown> {
    let mut all: Vec<Shown> = vec![(
        "print-system",
        "printers".to_owned(),
        vec![val("name", "CUPS")],
    )];
    for printer in printers {
        let mut props: Vec<Prop> = vec![
            val("name", &*printer.label),
            val("printer", &*printer.name),
            val("state", printer.state),
        ];
        if !printer.place.is_empty() {
            props.push(val("place", &*printer.place));
        }
        props.extend(printer.is_default.then(|| flag("default")));
        let id = id("printer", &printer.name, &all);
        all.push(("printer", id, props));
    }
    for job in jobs {
        let props = vec![
            val("job", &*job.id),
            val("printer", &*job.printer),
            val("user", &*job.user),
            val("size", job.size.to_string()),
        ];
        let id = id("job", &job.id, &all);
        all.push(("print-job", id, props));
    }
    all
}

/// Nothing if CUPS isn't there
pub fn look() -> Vec<Shown> {
    // It fails if there are no printers, but not if the program isn't there.
    let Some(default) = ask("lpstat", &["-d"]) else {
        return Vec::new();
    };
    let names = ask("lpstat", &["-e"]).unwrap_or_default();
    let details = ask("lpstat", &["-l", "-p"]).unwrap_or_default();
    let jobs = ask("lpstat", &["-o"]).unwrap_or_default();
    show(
        &read_printers(&names, &details, &default),
        &read_jobs(&jobs),
    )
}

/// The one that apps of this person use if they don't say it. Needs no password.
pub fn choose(printer: &str) {
    if is_name(printer) && ask("lpoptions", &["-d", printer]).is_none() {
        tracing::warn!("can't change the default printer");
    }
}

pub fn cancel(job: &str) {
    if is_name(job) && ask("cancel", &[job]).is_none() {
        tracing::warn!("can't cancel a print job");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo_kit::props::{get, has};

    const DETAILS: &str = "printer Office is idle.  enabled since Mon 01 Jan 2024\n\
        \tForm mounted:\n\tDescription: Laser on the 2nd floor\n\tLocation: Hall\n\
        printer Home_Ink disabled since Mon 01 Jan 2024 -\n\treason unknown\n\tDescription:\n\
        printer Café now printing Café-3.  enabled since Mon 01 Jan 2024\n";

    #[test]
    fn which_there_are() {
        let names = "Home_Ink\nOffice\nCafé\n-x\n";
        let printers = read_printers(names, DETAILS, "system default destination: Office\n");
        let jobs = read_jobs("Home_Ink-12   ana   1024   Mon 01 Jan 2024\nnonsense\n");
        let all = show(&printers, &jobs);
        let ids: Vec<_> = all.iter().map(|(_, id, _)| id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "printers",
                "printer-Caf_",
                "printer-Home_Ink",
                "printer-Office",
                "job-Home_Ink_12"
            ]
        );
        assert_eq!(get(&all[1].2, "state"), Some("printing"));
        assert_eq!(get(&all[2].2, "name"), Some("Home Ink"));
        assert_eq!(get(&all[2].2, "state"), Some("paused"));
        assert_eq!(get(&all[3].2, "name"), Some("Laser on the 2nd floor"));
        assert_eq!(get(&all[3].2, "place"), Some("Hall"));
        assert!(has(&all[3].2, "default") && !has(&all[1].2, "default"));
        assert_eq!(get(&all[4].2, "printer"), Some("Home_Ink"));
        assert_eq!(get(&all[4].2, "size"), Some("1024"));
    }

    #[test]
    fn ids_are_only_there_once() {
        let printer = |name: &str| Printer {
            name: name.into(),
            ..Printer::default()
        };
        let all = show(&[printer("a+b"), printer("a.b")], &[]);
        assert_eq!((&*all[1].1, &*all[2].1), ("printer-a_b", "printer-a_b-2"));
        assert!(!is_name("-o") && !is_name("a b") && is_name("Home_Ink-12"));
    }
}
