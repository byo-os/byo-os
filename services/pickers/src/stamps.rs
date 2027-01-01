//! Marks in a PDF: as annotations that other programs can show, print and remove, and that can be changed again here.

use std::collections::BTreeMap;

use byo_kit::icons::Picture;
use byo_kit::tr;

use crate::color::Color;
use crate::ink::{self, Shape, Step};
use crate::marks::{self, Kind, Mark, Rect};
use crate::paint;
use crate::pdf::{Dict, Document, Object, Sheet, apply, image, write_number};
use crate::pixels;

/// Marks are measured in 1/96 inch, documents in 1/72.
const POINT: f64 = 0.75;

/// The key with a mark as we write it. Other programs keep it, and don't know what it is.
const OWN: &str = "BYOMark";

/// To print it, too
const PRINTED: i64 = 4;

/// A page that something is hidden on is a picture afterwards. So many pixels for each 1/96 inch are 200 per inch.
const DETAIL: f64 = 200.0 / 96.0;
const MOST: f64 = 6000.0;
const QUALITY: u8 = 90;

/// How large a page is, in the units of marks
pub fn size(sheet: &Sheet) -> (f64, f64) {
    let (width, height) = sheet.size();
    (width / POINT, height / POINT)
}

fn place(sheet: &Sheet) -> impl Fn((f64, f64)) -> (f64, f64) + use<> {
    let matrix = sheet.to_page();
    move |(x, y)| apply(matrix, (x * POINT, y * POINT))
}

/// Left, bottom, right and top on the page
fn area(sheet: &Sheet, [left, top, width, height]: Rect) -> [f64; 4] {
    let to = place(sheet);
    let ((ax, ay), (bx, by)) = (to((left, top)), to((left + width, top + height)));
    [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
}

/// What draws the shapes, and how much one sees through each of them
fn content(shapes: &[Shape], sheet: &Sheet) -> (Vec<u8>, Dict) {
    let to = place(sheet);
    let point = |p: (f64, f64)| {
        let (x, y) = to(p);
        format!("{} {}", write_number(x), write_number(y))
    };
    let mut out = "1 J 1 j\n".to_owned();
    let mut states = Dict::default();
    for shape in shapes {
        let Color { r, g, b, a } = shape.color;
        let name = format!("A{}", (a * 100.0).round());
        let state = [("ca", Object::Real(a)), ("CA", Object::Real(a))];
        states.set(&name, Object::Dict(Dict::new(state)));
        let color = [r, g, b].map(write_number).join(" ");
        out += &format!("/{name} gs {color} rg {color} RG\n");
        if let Some(width) = shape.line {
            out += &format!("{} w\n", write_number(width * POINT));
        }
        for step in &shape.steps {
            out += &match *step {
                Step::Move(p) => format!("{} m\n", point(p)),
                Step::Line(p) => format!("{} l\n", point(p)),
                Step::Curve(p, q, r) => format!("{} {} {} c\n", point(p), point(q), point(r)),
                Step::Close => "h\n".to_owned(),
            };
        }
        out += match (shape.steps.is_empty(), shape.line) {
            (true, _) => "",
            (_, Some(_)) => "S\n",
            (_, None) => "f\n",
        };
    }
    (
        out.into_bytes(),
        Dict::new([("ExtGState", Object::Dict(states))]),
    )
}

fn annotation(document: &mut Document, sheet: &Sheet, mark: &Mark) -> Object {
    let to = place(sheet);
    let area = Object::numbers(&area(sheet, mark.bounds()));
    let (content, resources) = content(&ink::shapes(mark), sheet);
    let form = Dict::new([
        ("Type", Object::name("XObject")),
        ("Subtype", Object::name("Form")),
        ("BBox", area.clone()),
        ("Resources", Object::Dict(resources)),
    ]);
    let look = document.add_stream(form, content);
    let Color { r, g, b, a } = mark.color;
    let color = Object::numbers(&[r, g, b]);
    let kind = match mark.kind {
        Kind::Pen | Kind::Marker => "Ink",
        Kind::Line | Kind::Arrow => "Line",
        Kind::Rect => "Square",
        Kind::Oval => "Circle",
        Kind::Text | Kind::Note => "FreeText",
        _ => "Stamp",
    };
    let alpha = if mark.kind == Kind::Marker {
        a * ink::MARKER
    } else {
        a
    };
    let width = Dict::new([("W", Object::Real(mark.width * POINT))]);
    let mut dict = Dict::new([
        ("Type", Object::name("Annot")),
        ("Subtype", Object::name(kind)),
        ("Rect", area),
        ("P", Object::Ref(sheet.number)),
        ("F", Object::Int(PRINTED)),
        ("C", color.clone()),
        ("CA", Object::Real(alpha)),
        ("AP", Object::Dict(Dict::new([("N", Object::Ref(look))]))),
        (OWN, Object::text(&marks::write_one(mark))),
    ]);
    if !mark.text.is_empty() {
        dict.set("Contents", Object::text(&mark.text));
    }
    let flat = |spots: &[marks::Spot]| {
        let points = spots.iter().map(|s| to((s.x, s.y)));
        let numbers: Vec<f64> = points.flat_map(|(x, y)| [x, y]).collect();
        Object::numbers(&numbers)
    };
    match kind {
        "Ink" => {
            let strokes = mark.strokes.iter().map(|s| flat(s)).collect();
            dict.set("InkList", Object::Array(strokes));
            dict.set("BS", Object::Dict(width));
        }
        "Line" => {
            dict.set("L", flat(&[mark.first(), mark.last()]));
            dict.set("BS", Object::Dict(width));
            if mark.kind == Kind::Arrow {
                let ends = ["None", "ClosedArrow"].map(Object::name);
                dict.set("LE", Object::Array(ends.into()));
            }
        }
        "Square" | "Circle" => {
            dict.set("BS", Object::Dict(width));
            if mark.is_filled {
                dict.set("IC", color);
            }
        }
        "FreeText" => {
            let size = write_number(mark.width * POINT);
            let color = [r, g, b].map(write_number).join(" ");
            let look = format!("/Helv {size} Tf {color} rg");
            dict.set("DA", Object::text(&look));
        }
        _ => {}
    }
    Object::Dict(dict)
}

/// A mark of ours, unless another program has made something else of it
fn own(document: &Document, sheet: &Sheet, annotation: &Object) -> Option<Mark> {
    let annotation = document.resolve(annotation);
    let dict = annotation.dict()?;
    let Some(Object::Text(text)) = document.entry(dict, OWN) else {
        return None;
    };
    let text = match text.strip_prefix(&[0xfe, 0xff]) {
        Some(units) => {
            let units = units.as_chunks::<2>().0.iter();
            let units: Vec<u16> = units.map(|u| u16::from_be_bytes(*u)).collect();
            String::from_utf16_lossy(&units)
        }
        None => String::from_utf8_lossy(&text).into_owned(),
    };
    let mark = marks::read(&text).into_values().flatten().next()?;
    let expected = area(sheet, mark.bounds());
    let found: [f64; 4] = document.numbers(dict, "Rect")?;
    let is_same = expected.iter().zip(found).all(|(a, b)| (a - b).abs() < 0.5);
    is_same.then_some(mark)
}

/// The marks that we have made on a page
pub fn read(document: &Document, sheet: &Sheet) -> Vec<Mark> {
    let all = document.annotations(sheet.number);
    all.iter().filter_map(|a| own(document, sheet, a)).collect()
}

fn remove_own(document: &mut Document, sheet: &Sheet) {
    let kept: Vec<Object> = document
        .annotations(sheet.number)
        .into_iter()
        .filter(|a| own(document, sheet, a).is_none())
        .collect();
    set_annotations(document, sheet, kept);
}

fn set_annotations(document: &mut Document, sheet: &Sheet, all: Vec<Object>) {
    if let Object::Dict(mut page) = document.get(sheet.number) {
        match all.is_empty() {
            true => page.remove("Annots"),
            false => page.set("Annots", Object::Array(all)),
        }
        document.change(sheet.number, Object::Dict(page));
    }
}

/// A document with only one page, on which everything is drawn that others have written on it, but none of our marks
pub fn single(data: &[u8], number: u32) -> Result<Vec<u8>, String> {
    let mut document = Document::read(data.to_vec())?;
    let sheet = sheet(&document, number)?;
    remove_own(&mut document, &sheet);
    let form = document.as_form(&sheet)?;
    let resources = Dict::new([("Page", Object::Ref(form))]);
    let content = document.add_stream(Dict::default(), b"/Page Do".to_vec());
    let page = document.add(Object::Dict(Dict::new([
        ("Type", Object::name("Page")),
        ("MediaBox", Object::numbers(&sheet.area)),
        ("Rotate", Object::Int(sheet.angle.into())),
        (
            "Resources",
            Object::Dict(Dict::new([("XObject", Object::Dict(resources))])),
        ),
        ("Contents", Object::Ref(content)),
    ])));
    document.set_pages(&[page]);
    Ok(document.write())
}

pub fn sheet(document: &Document, number: u32) -> Result<Sheet, String> {
    let index = (number as usize).checked_sub(1);
    let found = index.and_then(|i| document.sheets().into_iter().nth(i));
    found.ok_or_else(|| tr!("This document has no page {number}", number))
}

/// Make a page a picture of itself, so that nothing is left of what was hidden on it.
fn replace(document: &mut Document, sheet: &Sheet, picture: &Picture) -> Result<(), String> {
    let jpeg = pixels::jpeg(picture, QUALITY)?;
    let picture = image(document, jpeg, (picture.width, picture.height));
    let (width, height) = sheet.size();
    // It is as one saw it, so the page isn't turned any more.
    let draw = [write_number(width), write_number(height)].join(" 0 0 ");
    let content = format!("{draw} 0 0 cm /Picture Do");
    let content = document.add_stream(Dict::default(), content.into_bytes());
    let pictures = Dict::new([("Picture", Object::Ref(picture))]);
    let page = Dict::new([
        ("Type", Object::name("Page")),
        ("MediaBox", Object::numbers(&[0.0, 0.0, width, height])),
        ("CropBox", Object::numbers(&[0.0, 0.0, width, height])),
        ("Rotate", Object::Int(0)),
        (
            "Resources",
            Object::Dict(Dict::new([("XObject", Object::Dict(pictures))])),
        ),
        ("Contents", Object::Ref(content)),
    ]);
    // The pages above it stay as they are.
    let old = document.get(sheet.number);
    let parent = old.dict().and_then(|d| d.get("Parent")).cloned();
    let mut page = page;
    page.set("Parent", parent.unwrap_or(Object::Null));
    document.change(sheet.number, Object::Dict(page));
    Ok(())
}

/// The document with these marks on its pages, in place of those that we have made before. Pages that aren't mentioned stay as
/// they are. `draw` makes a picture of a document's first page, whose longer side has so many pixels. Returns whether pages
/// were made pictures.
pub fn save(
    data: &[u8],
    pages: &BTreeMap<u32, Vec<Mark>>,
    draw: impl Fn(&[u8], u32) -> Result<Picture, String>,
) -> Result<(Vec<u8>, bool), String> {
    let mut document = Document::read(data.to_vec())?;
    let sheets = document.sheets();
    let mut is_flattened = false;
    for (number, marks) in pages {
        let index = (*number as usize).checked_sub(1);
        let sheet = index.and_then(|i| sheets.get(i));
        let sheet = sheet.ok_or_else(|| tr!("This document has no page {number}", number))?;
        if marks.iter().any(|m| m.kind.hides()) {
            let (width, height) = size(sheet);
            let longer = width.max(height);
            let pixels = (longer * DETAIL).min(MOST).round().max(1.0);
            let mut picture = draw(&single(data, *number)?, pixels as u32)?;
            let scale = f64::from(picture.width.max(picture.height)) / longer;
            paint::flatten(&mut picture, marks, scale);
            replace(&mut document, sheet, &picture)?;
            is_flattened = true;
            continue;
        }
        remove_own(&mut document, sheet);
        let mut all = document.annotations(sheet.number);
        for mark in marks {
            let new = annotation(&mut document, sheet, mark);
            all.push(Object::Ref(document.add(new)));
        }
        set_annotations(&mut document, sheet, all);
    }
    if is_flattened {
        document.strip();
    }
    Ok((document.write(), is_flattened))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::marks::Spot;
    use crate::pdf::sample;

    fn mark(kind: Kind) -> Mark {
        let spots = vec![Spot::new(10.0, 20.0), Spot::new(50.0, 60.0)];
        let mut mark = Mark::new(kind, vec![spots], Color::new(1.0, 0.0, 0.0), 4.0);
        if kind.has_text() {
            mark.strokes[0].truncate(1);
            mark.text = "Grüße (a)\n\\".into();
        }
        mark
    }

    fn white(_: &[u8], size: u32) -> Result<Picture, String> {
        Ok(Picture {
            width: size,
            height: size / 2,
            rgba: vec![255; (size * (size / 2) * 4) as usize],
        })
    }

    #[test]
    fn marks_come_back() {
        let all: Vec<Mark> = [
            Kind::Pen,
            Kind::Marker,
            Kind::Arrow,
            Kind::Oval,
            Kind::Text,
            Kind::Note,
            Kind::Signature,
        ]
        .map(mark)
        .into();
        // The second page is turned.
        let pages = BTreeMap::from([(1, all.clone()), (2, all.clone())]);
        let (data, is_flattened) = save(&sample(), &pages, white).unwrap();
        assert!(!is_flattened);
        let document = Document::read(data.clone()).unwrap();
        let sheets = document.sheets();
        assert_eq!(read(&document, &sheets[0]), all);
        assert_eq!(read(&document, &sheets[1]), all);
        assert!(read(&document, &sheets[2]).is_empty());
        // Saving again replaces them.
        let pages = BTreeMap::from([(1, all[..1].to_vec())]);
        let (data, _) = save(&data, &pages, white).unwrap();
        let document = Document::read(data).unwrap();
        assert_eq!(document.annotations(sheets_of(&document, 0)).len(), 1);
        assert_eq!(
            document.annotations(sheets_of(&document, 1)).len(),
            all.len()
        );
    }

    fn sheets_of(document: &Document, index: usize) -> u32 {
        document.sheets()[index].number
    }

    fn contains(data: &[u8], what: &str) -> bool {
        data.windows(what.len()).any(|w| w == what.as_bytes())
    }

    #[test]
    fn what_was_hidden_is_gone() {
        assert!(contains(&sample(), "secret0"));
        let pages = BTreeMap::from([(1, vec![mark(Kind::Cover)])]);
        let (data, is_flattened) = save(&sample(), &pages, white).unwrap();
        assert!(is_flattened);
        assert!(!contains(&data, "secret0"));
        assert!(contains(&data, "secret1"));
        let document = Document::read(data).unwrap();
        assert_eq!(document.sheets().len(), 3);
        assert_eq!(document.sheets()[0].size(), (200.0, 100.0));
    }

    #[test]
    fn where_they_are() {
        let document = Document::read(sample()).unwrap();
        let sheets = document.sheets();
        // 10 and 20 of 1/96 inch from the top left are 7.5 and 15 points.
        assert_eq!(place(&sheets[0])((10.0, 20.0)), (7.5, 85.0));
        assert_eq!(place(&sheets[1])((10.0, 20.0)), (15.0, 7.5));
        let rect = area(&sheets[0], [0.0, 0.0, 40.0, 40.0]);
        assert_eq!(rect, [0.0, 70.0, 30.0, 100.0]);
    }

    #[test]
    fn one_page() {
        let one = Document::read(single(&sample(), 2).unwrap()).unwrap();
        assert_eq!(one.sheets().len(), 1);
        assert_eq!(one.sheets()[0].size(), (100.0, 200.0));
        assert!(single(&sample(), 4).is_err());
        assert!(single(&sample(), 0).is_err());
    }
}
