//! Printers of CUPS, which Linux and macOS both have. Its programs are asked, in English.

use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use byo_kit::programs;
use byo_kit::tr;

use crate::sheets::{PAPERS, Settings, Sides};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Printer {
    /// What programs call it
    pub name: String,
    /// What people do
    pub label: String,
    pub is_default: bool,
}

/// What a printer can do. Without knowing, everything can be chosen.
#[derive(Debug, Clone, PartialEq)]
pub struct Abilities {
    /// The names of those papers that we know, too
    pub papers: Vec<&'static str>,
    pub paper: Option<&'static str>,
    pub has_sides: bool,
    pub has_color: bool,
}

impl Default for Abilities {
    fn default() -> Self {
        Self {
            papers: PAPERS.iter().map(|p| p.name).collect(),
            paper: None,
            has_sides: true,
            has_color: true,
        }
    }
}

/// `lpstat -e` has a name in each line, `lpstat -l -p` what they are called, and `lpstat -d` the usual one.
pub fn parse_printers(names: &str, details: &str, default: &str) -> Vec<Printer> {
    let default = default
        .split_once("destination:")
        .map(|(_, name)| name.trim());
    let label = |name: &str| {
        let mut is_it = false;
        for line in details.lines() {
            if let Some(rest) = line.strip_prefix("printer ") {
                is_it = rest.split_whitespace().next() == Some(name);
            } else if is_it && let Some(label) = line.trim().strip_prefix("Description:") {
                return Some(label.trim().to_owned()).filter(|l| !l.is_empty());
            }
        }
        None
    };
    let names = names.lines().map(str::trim).filter(|n| !n.is_empty());
    let mut all: Vec<Printer> = names
        .map(|name| Printer {
            name: name.to_owned(),
            label: label(name).unwrap_or_else(|| name.replace('_', " ")),
            is_default: Some(name) == default,
        })
        .collect();
    all.sort_by_key(|p| (!p.is_default, p.label.to_lowercase()));
    all.dedup_by(|a, b| a.name == b.name);
    all
}

/// `lpoptions -l` has lines such as `PageSize/Media Size: Letter *A4`, with a star at what it does by itself.
pub fn parse_abilities(text: &str) -> Abilities {
    let mut abilities = Abilities::default();
    for line in text.lines() {
        let Some((name, choices)) = line.split_once(':') else {
            continue;
        };
        let choices = choices.split_whitespace();
        let choices: Vec<(&str, bool)> = choices
            .map(|c| (c.trim_start_matches('*'), c.starts_with('*')))
            .collect();
        match name.split('/').next().unwrap_or_default() {
            "PageSize" => {
                let known = |name: &str| {
                    // `A4.Borderless` and the like are other ways to use the same paper.
                    PAPERS.iter().find(|p| p.name == name).map(|p| p.name)
                };
                let papers: Vec<_> = choices.iter().filter_map(|c| known(c.0)).collect();
                if !papers.is_empty() {
                    abilities.papers = papers;
                }
                abilities.paper = choices.iter().find(|c| c.1).and_then(|c| known(c.0));
            }
            "Duplex" => abilities.has_sides = choices.iter().any(|c| c.0 != "None"),
            "ColorModel" => {
                let is_gray = |name: &str| {
                    let name = name.to_lowercase();
                    ["gray", "grey", "black", "mono"]
                        .iter()
                        .any(|g| name.contains(g))
                };
                abilities.has_color = choices.iter().any(|c| !is_gray(c.0));
            }
            _ => {}
        }
    }
    abilities
}

/// `request id is Office-12 (1 file(s))`
pub fn parse_request(text: &str) -> Option<String> {
    let rest = text.split_once("request id is ")?.1;
    rest.split_whitespace().next().map(str::to_owned)
}

/// Whether a job is in what `lpstat -o` says
pub fn is_waiting(text: &str, job: &str) -> bool {
    text.lines()
        .any(|l| l.split_whitespace().next() == Some(job))
}

/// What a printer should do. The pages are laid out already, so it must not do that again.
pub fn options(settings: &Settings, printer: &str, title: &str) -> Vec<String> {
    let sides = match settings.sides {
        Sides::One => "one-sided",
        Sides::Long => "two-sided-long-edge",
        Sides::Short => "two-sided-short-edge",
    };
    let color = if settings.has_color {
        "color"
    } else {
        "monochrome"
    };
    let mut all = vec![
        "-d".to_owned(),
        printer.to_owned(),
        "-n".to_owned(),
        settings.copies.to_string(),
        "-t".to_owned(),
        title.to_owned(),
    ];
    let options = [
        format!("media={}", settings.paper),
        format!("sides={sides}"),
        format!("print-color-mode={color}"),
        format!("collate={}", settings.is_collated),
        "print-scaling=none".to_owned(),
    ];
    all.extend(options.into_iter().flat_map(|o| ["-o".to_owned(), o]));
    all
}

fn silent() -> String {
    tr!("The print service isn’t responding").to_owned()
}

fn run(program: &str, arguments: &[&str]) -> Result<String, String> {
    let mut command = Command::new(program);
    command.args(arguments).env("LC_ALL", "C");
    // Large documents take a while to be handed over.
    let patience = Duration::from_secs(if program == "lp" { 600 } else { 30 });
    let done = programs::run(&mut command, patience).map_err(|e| match e.kind() {
        ErrorKind::TimedOut => silent(),
        _ => format!("{program}: {e}"),
    })?;
    if done.is_right() {
        return Ok(done.text());
    }
    let error = done
        .errors
        .trim()
        .trim_start_matches(&format!("{program}: "));
    Err(match error {
        "" => silent(),
        error => error.to_owned(),
    })
}

/// There are none if CUPS isn't there.
pub fn all() -> Vec<Printer> {
    let names = run("lpstat", &["-e"]).unwrap_or_default();
    if names.trim().is_empty() {
        return Vec::new();
    }
    let details = run("lpstat", &["-l", "-p"]).unwrap_or_default();
    let default = run("lpstat", &["-d"]).unwrap_or_default();
    parse_printers(&names, &details, &default)
}

pub fn abilities(printer: &str) -> Abilities {
    let text = run("lpoptions", &["-p", printer, "-l"]).unwrap_or_default();
    parse_abilities(&text)
}

/// Returns the number that the job has.
pub fn print(
    file: &Path,
    settings: &Settings,
    printer: &str,
    title: &str,
) -> Result<String, String> {
    let options = options(settings, printer, title);
    let file = file.to_string_lossy();
    let mut arguments: Vec<&str> = options.iter().map(String::as_str).collect();
    // It is a whole path, so it can't be taken for an option.
    arguments.push(&file);
    let answer = run("lp", &arguments)?;
    parse_request(&answer).ok_or_else(|| tr!("The print service didn’t accept the job").into())
}

/// Whether it isn't printed yet. If nobody knows, it isn't waited for.
pub fn is_printing(job: &str) -> bool {
    run("lpstat", &["-o"]).is_ok_and(|text| is_waiting(&text, job))
}

pub fn cancel(job: &str) {
    if let Err(e) = run("cancel", &[job]) {
        tracing::warn!("can't cancel a print job: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_there_are() {
        let details = "printer Office is idle.  enabled since Mon 01 Jan 2024\n\
                       \tForm mounted:\n\tDescription: Laser on the 2nd floor\n\tLocation: Hall\n\
                       printer Home_Ink disabled since Mon 01 Jan 2024 -\n\tDescription:\n";
        let all = parse_printers(
            "Home_Ink\nOffice\n",
            details,
            "system default destination: Office\n",
        );
        assert_eq!(all[0].label, "Laser on the 2nd floor");
        assert!(all[0].is_default && !all[1].is_default);
        assert_eq!(all[1].label, "Home Ink");
        assert!(parse_printers("", "", "no system default destination").is_empty());
    }

    #[test]
    fn what_they_can_do() {
        let text = "PageSize/Media Size: Letter *A4 A4.Borderless w288h432 Custom.WIDTHxHEIGHT\n\
                    Duplex/2-Sided Printing: *None DuplexNoTumble DuplexTumble\n\
                    ColorModel/Color Mode: *Gray Black\n";
        let abilities = parse_abilities(text);
        assert_eq!(abilities.papers, ["Letter", "A4"]);
        assert_eq!(abilities.paper, Some("A4"));
        assert!(abilities.has_sides && !abilities.has_color);
        assert!(!parse_abilities("Duplex/Duplex: *None").has_sides);
        assert_eq!(parse_abilities(""), Abilities::default());
    }

    #[test]
    fn jobs() {
        let job = parse_request("request id is Home_Ink-12 (1 file(s))\n").unwrap();
        assert_eq!(job, "Home_Ink-12");
        let waiting = "Home_Ink-12   ana   1024   Mon 01 Jan 2024\n";
        assert!(is_waiting(waiting, &job));
        assert!(!is_waiting(waiting, "Home_Ink-1"));
        assert_eq!(parse_request("lp: error"), None);
    }

    #[test]
    fn what_is_said_to_them() {
        let settings = Settings {
            copies: 3,
            sides: Sides::Long,
            has_color: false,
            paper: "A5".into(),
            ..Settings::default()
        };
        let all = options(&settings, "Office", "-t it's a \"name\"").join("|");
        assert!(all.starts_with("-d|Office|-n|3|-t|-t it's a \"name\"|-o|media=A5|"));
        assert!(all.contains("sides=two-sided-long-edge"));
        assert!(all.contains("print-color-mode=monochrome"));
    }
}
