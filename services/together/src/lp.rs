//! Giving a finished PDF to CUPS, which Linux and macOS both have. What another device wants is one of a few words here, and
//! never becomes an option as it is.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::programs;
use byo_kit::props::{get, has, number};
use byo_kit::tr;

use crate::cx::line;

/// The same as `PAPERS` in `services/pickers/src/sheets.rs`
const PAPERS: [&str; 10] = [
    "A4",
    "Letter",
    "Legal",
    "A3",
    "A5",
    "A6",
    "B5",
    "Tabloid",
    "Executive",
    "Env10",
];

const MOST_COPIES: u32 = 999;

const PATIENCE: Duration = Duration::from_secs(600);

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Sides {
    #[default]
    One,
    Long,
    Short,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub title: String,
    pub copies: u32,
    pub sides: Sides,
    pub is_gray: bool,
    pub is_collated: bool,
    pub paper: &'static str,
}

/// What `lp` has to do with a file of ours
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    pub id: String,
    /// What programs call the printer
    pub queue: String,
    pub options: Options,
}

/// The same rule as in `byo-hardware`, so it is never an option
pub fn is_queue(name: &str) -> bool {
    let is_bad =
        |c: char| c.is_whitespace() || c.is_control() || matches!(c, '/' | '#' | '\\' | '"' | '\'');
    (1..=140).contains(&name.len()) && !name.starts_with('-') && !name.contains(is_bad)
}

impl Options {
    /// `None` if something in it isn't known. It would be printed in another way than someone wants.
    pub fn read(props: &[Prop]) -> Option<Self> {
        let title = line(get(props, "title").unwrap_or_default(), 200);
        let copies = match has(props, "copies") {
            true => number(props, "copies").filter(|c| c.fract() == 0.0)?,
            false => 1.0,
        };
        let paper = get(props, "paper").unwrap_or("A4");
        Some(Self {
            title: if title.is_empty() {
                // Translators: What is printed, if it has no title
                tr!("Document").into()
            } else {
                title
            },
            copies: (1.0..=f64::from(MOST_COPIES))
                .contains(&copies)
                .then_some(copies as u32)?,
            sides: match get(props, "sides").unwrap_or("one") {
                "one" => Sides::One,
                "long" => Sides::Long,
                "short" => Sides::Short,
                _ => return None,
            },
            is_gray: has(props, "gray"),
            is_collated: has(props, "collated"),
            paper: PAPERS.iter().find(|p| **p == paper)?,
        })
    }

    pub fn props(&self) -> Vec<Prop> {
        let sides = match self.sides {
            Sides::One => "one",
            Sides::Long => "long",
            Sides::Short => "short",
        };
        let mut props = vec![
            val("title", self.title.as_str()),
            val("copies", self.copies.to_string()),
            val("sides", sides),
            val("paper", self.paper),
        ];
        props.extend(self.is_gray.then(|| flag("gray")));
        props.extend(self.is_collated.then(|| flag("collated")));
        props
    }
}

/// All but the file
pub fn arguments(job: &Job) -> Vec<String> {
    let options = &job.options;
    let sides = match options.sides {
        Sides::One => "one-sided",
        Sides::Long => "two-sided-long-edge",
        Sides::Short => "two-sided-short-edge",
    };
    let color = if options.is_gray {
        "monochrome"
    } else {
        "color"
    };
    let mut all = [
        "-d",
        &job.queue,
        "-n",
        &options.copies.to_string(),
        "-t",
        &options.title,
    ]
    .map(str::to_owned)
    .to_vec();
    let more = [
        format!("media={}", options.paper),
        format!("sides={sides}"),
        format!("print-color-mode={color}"),
        format!("collate={}", options.is_collated),
        "print-scaling=none".to_owned(),
    ];
    all.extend(more.into_iter().flat_map(|o| ["-o".to_owned(), o]));
    all
}

/// `file` has to be a whole path. Returns once CUPS has a copy of it.
pub fn print(job: &Job, file: &Path) -> Result<(), &'static str> {
    if !is_queue(&job.queue) || !file.is_absolute() {
        return Err("printer");
    }
    let mut command = Command::new("lp");
    command.args(arguments(job)).arg(file).env("LC_ALL", "C");
    match programs::run(&mut command, PATIENCE) {
        Ok(done) if done.is_right() => Ok(()),
        Ok(done) => {
            tracing::warn!(
                "lp doesn't print for another device: {}",
                done.errors.trim()
            );
            Err("failed")
        }
        Err(e) => {
            tracing::warn!("can't run lp: {e}");
            Err("failed")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_known() {
        let wish = [
            val("title", "-o raw\nlaser"),
            val("copies", "2"),
            val("sides", "long"),
            val("paper", "A5"),
            flag("gray"),
        ];
        let options = Options::read(&wish).unwrap();
        assert_eq!(options.title, "-o raw laser");
        assert_eq!(Options::read(&options.props()).as_ref(), Some(&options));
        let job = Job {
            id: "1".into(),
            queue: "Office".into(),
            options,
        };
        let all = arguments(&job).join("|");
        assert!(all.starts_with(
            "-d|Office|-n|2|-t|-o raw laser|-o|media=A5|-o|sides=two-sided-long-edge|"
        ));
        for bad in [
            val("copies", "0"),
            val("copies", "1000"),
            val("copies", "1.5"),
            val("copies", "NaN"),
            val("copies", "x"),
            val("sides", "x -o raw"),
            val("paper", "A4,raw"),
        ] {
            assert_eq!(Options::read(&[bad.clone()]), None, "{bad:?}");
        }
        assert!(is_queue("Home_Ink") && !is_queue("-d") && !is_queue("a b") && !is_queue(""));
    }
}
