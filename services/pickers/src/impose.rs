//! Pages of a document, or pictures, on sheets of paper, as a new document. What is previewed, printed and saved is all made
//! here, so it is the same.

use byo_kit::tr;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::pdf::{self, Dict, Document, Object, write_number};
use crate::sheets::Sheet;
use crate::{paper, pixels};

/// Pixels of a picture in points, as they are 1/96 inch
const POINT: f64 = 0.75;

/// Of pages that can only be printed as pictures
const DETAIL: f64 = 200.0 / 72.0;

/// Pictures aren't printed sharper than that, which would only take longer.
const MOST: u32 = 5000;
const QUALITY: u8 = 92;

/// What an app wants to have printed
#[derive(Debug, Clone)]
pub enum Content {
    /// All of a file, so that nothing changes if the app writes it again
    Document(PathBuf, Arc<Vec<u8>>),
    Pictures(Vec<PathBuf>),
}

/// Read it, and say how large its pages are.
pub fn open(paths: &[PathBuf]) -> Result<(Content, Vec<(f64, f64)>), String> {
    let is_document = |path: &Path| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("pdf"))
    };
    match paths {
        [] => Err(tr!("Nothing to print").into()),
        [one] if is_document(one) => {
            let data = std::fs::read(one)
                .map_err(|e| tr!("The file can’t be opened: {error}", error = e))?;
            let sheets = Document::read(data.clone())?.sheets();
            let sizes = sheets.iter().map(|s| s.size()).collect();
            Ok((Content::Document(one.clone(), Arc::new(data)), sizes))
        }
        pictures => {
            let sizes = pictures.iter().map(|path| {
                let data = std::fs::read(path)
                    .map_err(|e| tr!("The file can’t be opened: {error}", error = e))?;
                let size = match byo_kit::icons::dimensions(&data) {
                    Some(size) => size,
                    // Another program has to read it first.
                    None => {
                        let picture = pixels::read(path, u32::MAX)?;
                        (picture.width, picture.height)
                    }
                };
                Ok((f64::from(size.0) * POINT, f64::from(size.1) * POINT))
            });
            let sizes = sizes.collect::<Result<_, String>>()?;
            Ok((Content::Pictures(pictures.to_vec()), sizes))
        }
    }
}

/// What a page is on a sheet: an object, and where the points of that are on the page as one sees it, with `y` going down
type Drawn = (u32, [f64; 6]);

/// The other way around
fn inverse([a, b, c, d, e, f]: [f64; 6]) -> [f64; 6] {
    let all = a * d - b * c;
    [
        d / all,
        -b / all,
        -c / all,
        a / all,
        (c * f - d * e) / all,
        (b * e - a * f) / all,
    ]
}

/// First `m`, then `n`
fn then(m: [f64; 6], n: [f64; 6]) -> [f64; 6] {
    let point = |x, y| pdf::apply(n, (x, y));
    let origin = point(m[4], m[5]);
    let (x, y) = (
        point(m[0] + m[4], m[1] + m[5]),
        point(m[2] + m[4], m[3] + m[5]),
    );
    [
        x.0 - origin.0,
        x.1 - origin.1,
        y.0 - origin.0,
        y.1 - origin.1,
        origin.0,
        origin.1,
    ]
}

fn draw_picture(
    document: &mut Document,
    picture: &byo_kit::icons::Picture,
    (width, height): (f64, f64),
) -> Result<Drawn, String> {
    let jpeg = pixels::jpeg(picture, QUALITY)?;
    let image = pdf::image(document, jpeg, (picture.width, picture.height));
    // Pictures are one unit wide and high, and their first row is at the top of that.
    Ok((image, [width, 0.0, 0.0, -height, 0.0, height]))
}

fn draw_page(
    document: &mut Document,
    content: &Content,
    pages: &[pdf::Sheet],
    page: usize,
) -> Result<Drawn, String> {
    match content {
        Content::Document(path, _) => {
            let sheet = pages.get(page).ok_or(tr!("This page doesn’t exist"))?;
            if let Ok(form) = document.as_form(sheet) {
                return Ok((form, inverse(sheet.to_page())));
            }
            let size = sheet.size();
            let pixels = (size.0.max(size.1) * DETAIL).min(f64::from(MOST));
            let picture = paper::page(path, pixels as u32, page as u32 + 1)?;
            draw_picture(document, &picture, size)
        }
        Content::Pictures(paths) => {
            let path = paths.get(page).ok_or(tr!("This image doesn’t exist"))?;
            let picture = pixels::read(path, MOST)?;
            // The size is that of the file, however it was made smaller.
            draw_picture(document, &picture, (1.0, 1.0))
        }
    }
}

/// `tell` hears how many sheets are done, and says whether to go on.
pub fn make(
    content: &Content,
    sizes: &[(f64, f64)],
    sheets: &[Sheet],
    mut tell: impl FnMut(usize) -> bool,
) -> Result<Vec<u8>, String> {
    let mut document = match content {
        Content::Document(_, data) => Document::read(data.to_vec())?,
        Content::Pictures(_) => Document::empty(),
    };
    let pages = document.sheets();
    let mut known: HashMap<usize, Drawn> = HashMap::new();
    let mut made = Vec::new();
    for (i, sheet) in sheets.iter().enumerate() {
        if !tell(i) {
            return Err(tr!("Canceled").into());
        }
        let mut text = String::new();
        let mut objects = Dict::default();
        for place in &sheet.places {
            let drawn = match known.get(&place.page) {
                Some(drawn) => *drawn,
                None => {
                    let drawn = draw_page(&mut document, content, &pages, place.page)?;
                    known.insert(place.page, drawn);
                    drawn
                }
            };
            let (object, mut matrix) = drawn;
            if matches!(content, Content::Pictures(_)) {
                let (width, height) = sizes.get(place.page).copied().unwrap_or((1.0, 1.0));
                matrix = then(matrix, [width, 0.0, 0.0, height, 0.0, 0.0]);
            }
            // On paper, `y` goes up.
            let bottom = sheet.size.1 - place.y;
            let on_paper = [place.scale, 0.0, 0.0, -place.scale, place.x, bottom];
            let matrix = then(matrix, on_paper).map(write_number).join(" ");
            let name = format!("Page{}", place.page + 1);
            text += &format!("q {matrix} cm /{name} Do Q\n");
            objects.set(&name, Object::Ref(object));
        }
        let content = document.add_stream(Dict::default(), text.into_bytes());
        let resources = Dict::new([("XObject", Object::Dict(objects))]);
        let page = Dict::new([
            ("Type", Object::name("Page")),
            (
                "MediaBox",
                Object::numbers(&[0.0, 0.0, sheet.size.0, sheet.size.1]),
            ),
            ("Resources", Object::Dict(resources)),
            ("Contents", Object::Ref(content)),
        ]);
        made.push(document.add(Object::Dict(page)));
    }
    document.set_pages(&made);
    Ok(document.write())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheets::{Settings, lay_out};

    #[test]
    fn matrices() {
        let m = [0.0, 2.0, -3.0, 0.0, 5.0, 7.0];
        let at = (4.0, 9.0);
        let there = pdf::apply(m, at);
        let back = pdf::apply(inverse(m), there);
        assert!((back.0 - at.0).abs() < 1e-9 && (back.1 - at.1).abs() < 1e-9);
        let n = [1.0, 0.0, 0.0, -1.0, 10.0, 20.0];
        assert_eq!(pdf::apply(then(m, n), at), pdf::apply(n, there));
    }

    #[test]
    fn several_pages_on_one() {
        let data = pdf::sample();
        let sizes: Vec<_> = Document::read(data.clone())
            .unwrap()
            .sheets()
            .iter()
            .map(|s| s.size())
            .collect();
        let content = Content::Document("/a.pdf".into(), Arc::new(data));
        let settings = Settings {
            per_sheet: 4,
            ..Settings::default()
        };
        let sheets = lay_out(&sizes, &[1, 2, 3, 1, 2], &settings);
        let mut told = 0;
        let made = make(&content, &sizes, &sheets, |_| {
            told += 1;
            true
        });
        let document = Document::read(made.unwrap()).unwrap();
        assert_eq!((document.sheets().len(), told), (2, 2));
        assert_eq!(document.sheets()[0].size(), sheets[0].size);
        assert!(make(&content, &sizes, &sheets, |_| false).is_err());
    }

    #[test]
    fn pictures() {
        let path = std::env::temp_dir().join(format!("byo-print-{}.png", std::process::id()));
        let picture = byo_kit::icons::Picture {
            width: 40,
            height: 20,
            rgba: vec![255; 40 * 20 * 4],
        };
        let data = pixels::encode(&picture, pixels::Format::Png, None).unwrap();
        std::fs::write(&path, data).unwrap();
        let (content, sizes) = open(&[path.clone(), path.clone()]).unwrap();
        assert_eq!(sizes, [(30.0, 15.0); 2]);
        let sheets = lay_out(&sizes, &[1, 2], &Settings::default());
        let made = make(&content, &sizes, &sheets, |_| true).unwrap();
        assert_eq!(Document::read(made).unwrap().sheets().len(), 2);
        assert!(open(&[]).is_err());
        std::fs::remove_file(path).unwrap();
    }
}
