//! Which pages are printed, and where on the paper each of them goes. Lengths are in points, 1/72 inch.

use byo::Prop;
use byo_kit::out::{flag, val};
use byo_kit::props::{get, has, number};
use byo_kit::{tr, tr_later, trn};

pub struct Paper {
    /// As CUPS calls it
    pub name: &'static str,
    pub label: &'static str,
    pub size: (f64, f64),
}

const fn paper(name: &'static str, label: &'static str, size: (f64, f64)) -> Paper {
    Paper { name, label, size }
}

pub static PAPERS: [Paper; 10] = [
    paper("A4", "A4", (595.28, 841.89)),
    paper("Letter", tr_later!("US Letter"), (612.0, 792.0)),
    paper("Legal", tr_later!("US Legal"), (612.0, 1008.0)),
    paper("A3", "A3", (841.89, 1190.55)),
    paper("A5", "A5", (419.53, 595.28)),
    paper("A6", "A6", (297.64, 419.53)),
    paper("B5", "B5", (498.9, 708.66)),
    // Translators: A size of paper (11 × 17 inches)
    paper("Tabloid", tr_later!("Tabloid"), (792.0, 1224.0)),
    // Translators: A paper size
    paper("Executive", tr_later!("Executive"), (522.0, 756.0)),
    paper("Env10", tr_later!("Envelope No. 10"), (297.0, 684.0)),
];

/// Most printers can't print closer to the edges than that.
const MARGIN: f64 = 18.0;

/// Between several pages on a sheet
const GAP: f64 = 9.0;

pub const PER_SHEET: [usize; 6] = [1, 2, 4, 6, 9, 16];
pub const MOST_COPIES: u32 = 999;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Sides {
    #[default]
    One,
    /// They are turned like those of a book.
    Long,
    /// Like those of a calendar
    Short,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Way {
    /// As the pages are
    #[default]
    Auto,
    Portrait,
    Landscape,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub copies: u32,
    pub is_collated: bool,
    /// Such as `1-3, 5`. All of them if it is empty
    pub range: String,
    pub sides: Sides,
    pub paper: String,
    pub way: Way,
    /// In percent. As large as fits on the paper, without one
    pub scale: Option<f64>,
    pub has_color: bool,
    pub per_sheet: usize,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            copies: 1,
            is_collated: true,
            range: String::new(),
            sides: Sides::One,
            paper: "A4".into(),
            way: Way::Auto,
            scale: None,
            has_color: true,
            per_sheet: 1,
        }
    }
}

/// The paper of a country, by what `LC_PAPER` or `LANG` say
pub fn usual_paper(locale: &str) -> &'static str {
    let country = locale.split(['_', '.', '@']).nth(1).unwrap_or_default();
    match country {
        "US" | "CA" | "MX" | "CL" | "CO" | "VE" | "PH" => "Letter",
        _ => "A4",
    }
}

impl Sides {
    pub fn name(self) -> &'static str {
        match self {
            Self::One => "one",
            Self::Long => "long",
            Self::Short => "short",
        }
    }

    pub fn parse(name: &str) -> Self {
        match name {
            "long" => Self::Long,
            "short" => Self::Short,
            _ => Self::One,
        }
    }
}

impl Way {
    pub fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Portrait => "portrait",
            Self::Landscape => "landscape",
        }
    }

    pub fn parse(name: &str) -> Self {
        match name {
            "portrait" => Self::Portrait,
            "landscape" => Self::Landscape,
            _ => Self::Auto,
        }
    }
}

impl Settings {
    pub fn props(&self) -> Vec<Prop> {
        let mut props = vec![
            val("copies", self.copies.to_string()),
            val("range", &*self.range),
            val("sides", self.sides.name()),
            val("paper", &*self.paper),
            val("way", self.way.name()),
            val("per-sheet", self.per_sheet.to_string()),
        ];
        props.extend(self.scale.map(|s| val("scale", s.to_string())));
        props.extend((!self.is_collated).then(|| flag("uncollated")));
        props.extend((!self.has_color).then(|| flag("gray")));
        props
    }

    pub fn parse(props: &[Prop]) -> Self {
        let text = |name| get(props, name).unwrap_or_default();
        let paper = PAPERS.iter().find(|p| p.name == text("paper"));
        let per_sheet = number(props, "per-sheet").map(|n| n as usize);
        let or = Self::default();
        Self {
            copies: number(props, "copies").map_or(1, |c| (c as u32).clamp(1, MOST_COPIES)),
            is_collated: !has(props, "uncollated"),
            range: text("range").to_owned(),
            sides: Sides::parse(text("sides")),
            paper: paper.map_or(or.paper, |p| p.name.to_owned()),
            way: Way::parse(text("way")),
            scale: number(props, "scale").map(|s| s.clamp(10.0, 400.0)),
            has_color: !has(props, "gray"),
            per_sheet: per_sheet
                .filter(|n| PER_SHEET.contains(n))
                .unwrap_or(or.per_sheet),
        }
    }

    fn paper_size(&self) -> (f64, f64) {
        let paper = PAPERS.iter().find(|p| p.name == self.paper);
        paper.unwrap_or(&PAPERS[0]).size
    }
}

/// `1-3, 5, 8-` as numbers of pages, in this order
pub fn pages(range: &str, count: usize) -> Result<Vec<usize>, String> {
    if range.trim().is_empty() {
        return Ok((1..=count).collect());
    }
    let mut all = Vec::new();
    for part in range.split([',', ';', ' ']).filter(|p| !p.is_empty()) {
        let wrong = || tr!("“{part}” isn’t a page or a range of pages", part);
        let page = |text: &str, or: usize| match text {
            "" => Ok(or),
            text => text.parse::<usize>().map_err(|_| wrong()),
        };
        let part = part.replace(['–', '—'], "-");
        let (first, last) = match part.split_once('-') {
            Some(("", "")) => return Err(wrong()),
            Some((first, last)) => (page(first, 1)?, page(last, count)?),
            None => {
                let one = page(&part, 0)?;
                (one, one)
            }
        };
        if first == 0 || last < first {
            return Err(wrong());
        }
        if last > count {
            return Err(trn!(
                "There is only {count} page",
                "There are only {count} pages",
                count
            ));
        }
        all.extend(first..=last);
        if all.len() > 100_000 {
            return Err(tr!("The range has too many pages").into());
        }
    }
    match all.is_empty() {
        true => Err(tr!("The range has no pages").into()),
        false => Ok(all),
    }
}

/// Where a page is on a sheet: its left and top, and how large it is there
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    /// From 0
    pub page: usize,
    pub x: f64,
    pub y: f64,
    pub scale: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Sheet {
    pub size: (f64, f64),
    pub places: Vec<Place>,
}

/// Columns and rows that so many pages can be in
fn grids(count: usize) -> Vec<(usize, usize)> {
    (1..=count)
        .filter(|c| count.is_multiple_of(*c))
        .map(|c| (c, count / c))
        .collect()
}

/// How large a page can be in one of the cells
fn fit(page: (f64, f64), paper: (f64, f64), (columns, rows): (usize, usize)) -> f64 {
    let cell = cell(paper, (columns, rows));
    (cell.0 / page.0).min(cell.1 / page.1)
}

fn cell(paper: (f64, f64), (columns, rows): (usize, usize)) -> (f64, f64) {
    let side = |length: f64, count: usize| {
        (length - 2.0 * MARGIN - GAP * (count - 1) as f64) / count as f64
    };
    (side(paper.0, columns), side(paper.1, rows))
}

/// Put pages, of which the sizes are given, onto sheets.
pub fn lay_out(sizes: &[(f64, f64)], pages: &[usize], settings: &Settings) -> Vec<Sheet> {
    let (width, height) = settings.paper_size();
    let papers = match settings.way {
        Way::Auto => vec![(width, height), (height, width)],
        Way::Portrait => vec![(width, height)],
        Way::Landscape => vec![(height, width)],
    };
    let mut sheets = Vec::new();
    for group in pages.chunks(settings.per_sheet.max(1)) {
        let size = |page: usize| {
            let size = sizes.get(page - 1).copied().unwrap_or((width, height));
            (size.0.max(1.0), size.1.max(1.0))
        };
        // The way that makes the first page the largest. If several do, the first one is taken.
        let first = size(group[0]);
        let ways = papers.iter().flat_map(|p| {
            grids(settings.per_sheet.max(1))
                .into_iter()
                .map(|g| (*p, g))
        });
        let mut best = ((width, height), (1, settings.per_sheet.max(1)), 0.0);
        for (paper, grid) in ways {
            let scale = fit(first, paper, grid);
            if scale > best.2 + 1e-6 {
                best = (paper, grid, scale);
            }
        }
        let (paper, grid, _) = best;
        let (across, down) = cell(paper, grid);
        let place = |(i, page): (usize, &usize)| {
            let (w, h) = size(*page);
            let fitting = fit((w, h), paper, grid);
            let scale = match (settings.scale, group.len()) {
                (Some(percent), _) if settings.per_sheet == 1 => percent / 100.0,
                (Some(percent), _) => fitting * (percent / 100.0).min(1.0),
                _ => fitting,
            };
            let (column, row) = (i % grid.0, i / grid.0);
            let middle = |at: usize, cell: f64| MARGIN + at as f64 * (cell + GAP) + cell / 2.0;
            Place {
                page: page - 1,
                x: middle(column, across) - w * scale / 2.0,
                y: middle(row, down) - h * scale / 2.0,
                scale,
            }
        };
        sheets.push(Sheet {
            size: paper,
            places: group.iter().enumerate().map(place).collect(),
        });
    }
    sheets
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_pages() {
        assert_eq!(pages("", 3), Ok(vec![1, 2, 3]));
        assert_eq!(pages("1-3, 5 8-", 9), Ok(vec![1, 2, 3, 5, 8, 9]));
        assert_eq!(pages("-2;4–5", 9), Ok(vec![1, 2, 4, 5]));
        assert_eq!(pages("3,1", 3), Ok(vec![3, 1]));
        for wrong in ["0", "4-2", "a", "-", "10", ",", "1-10", "1-2-3"] {
            assert!(pages(wrong, 9).is_err(), "{wrong}");
        }
    }

    #[test]
    fn settings_can_be_saved() {
        let settings = Settings {
            copies: 2,
            is_collated: false,
            range: "1-3".into(),
            sides: Sides::Short,
            paper: "A5".into(),
            way: Way::Landscape,
            scale: Some(80.0),
            has_color: false,
            per_sheet: 4,
        };
        assert_eq!(Settings::parse(&settings.props()), settings);
        assert_eq!(Settings::parse(&[]), Settings::default());
        let odd = [
            val("per-sheet", "5"),
            val("copies", "-3"),
            val("paper", "x"),
        ];
        assert_eq!(Settings::parse(&odd), Settings::default());
        assert_eq!(usual_paper("en_US.UTF-8"), "Letter");
        assert_eq!(usual_paper("de_DE.UTF-8"), "A4");
        assert_eq!(usual_paper("C"), "A4");
    }

    const A4: (f64, f64) = (595.28, 841.89);

    /// Everything is on the paper.
    fn check(sheets: &[Sheet], sizes: &[(f64, f64)]) {
        for sheet in sheets {
            for place in &sheet.places {
                let (w, h) = sizes[place.page];
                assert!(place.x >= 17.9 && place.y >= 17.9, "{place:?}");
                assert!(place.x + w * place.scale <= sheet.size.0 - 17.9);
                assert!(place.y + h * place.scale <= sheet.size.1 - 17.9);
            }
        }
    }

    #[test]
    fn one_on_each() {
        // The paper is turned for the second one.
        let sizes = [A4, (841.89, 595.28), (100.0, 100.0)];
        let sheets = lay_out(&sizes, &[1, 2, 3], &Settings::default());
        assert_eq!(sheets.len(), 3);
        assert!(sheets[0].size.0 < sheets[0].size.1);
        assert!(sheets[1].size.0 > sheets[1].size.1);
        check(&sheets, &sizes);
        let settings = Settings {
            scale: Some(100.0),
            way: Way::Portrait,
            ..Settings::default()
        };
        let sheets = lay_out(&sizes, &[1], &settings);
        let place = sheets[0].places[0];
        assert!(place.x.abs() < 0.01 && place.y.abs() < 0.01);
        assert_eq!(place.scale, 1.0);
    }

    #[test]
    fn several_on_each() {
        let sizes = [A4; 5];
        for (count, sheets, is_wide) in [(2, 3, true), (4, 2, false), (6, 1, true), (9, 1, false)] {
            let settings = Settings {
                per_sheet: count,
                ..Settings::default()
            };
            let all = lay_out(&sizes, &[1, 2, 3, 4, 5], &settings);
            assert_eq!(all.len(), sheets);
            assert_eq!(all[0].size.0 > all[0].size.1, is_wide, "{count}");
            check(&all, &sizes);
        }
        let settings = Settings {
            per_sheet: 2,
            ..Settings::default()
        };
        let all = lay_out(&sizes, &[1, 2], &settings);
        assert!(all[0].places[1].x > all[0].places[0].x, "from the left");
    }
}
