//! Fields that only take what has some form: numbers, and whatever there is a mask for, see `FIELDS.md`

use std::ops::Range;

use byo::protocol::Prop;
use byo_kit::formats;
use byo_masks::{Problem, Shape, Shaped};

use crate::amount::Amount;
use crate::prop;

#[derive(Debug, Clone)]
pub enum Form {
    Amount(Amount),
    Mask(Shape),
}

impl Form {
    /// What a field says with `format` and `mask`. Nothing if anything can be in it.
    pub fn new(props: &[Prop]) -> Option<Self> {
        let of = |name| prop(props, name).unwrap_or_default();
        let (format, mask) = (of("format"), of("mask"));
        if format.is_empty() && mask.is_empty() {
            return None;
        }
        if let Some(amount) = Amount::new(format, props) {
            return Some(Self::Amount(amount));
        }
        let country = match of("country") {
            "" => formats::country(),
            country => country.to_ascii_uppercase(),
        };
        let shape = Shape::new(format, mask, &country);
        if shape.is_none() {
            tracing::warn!("there is no format {format:?}, or the mask {mask:?} is wrong");
        }
        Some(Self::Mask(shape?))
    }

    pub fn amount(&self) -> Option<&Amount> {
        match self {
            Self::Amount(amount) => Some(amount),
            Self::Mask(_) => None,
        }
    }

    /// What a text becomes if something in it is replaced. Nothing if that can't be.
    pub fn edit(&self, text: &str, range: Range<usize>, inserted: &str) -> Option<Shaped> {
        let shape = match self {
            Self::Amount(amount) => return amount.edit(text, range, inserted),
            Self::Mask(shape) => shape,
        };
        let caret = range.start + inserted.len();
        let new = format!("{}{inserted}{}", &text[..range.start], &text[range.end..]);
        // Something can always be deleted.
        let as_is = || Shaped {
            text: new.clone(),
            caret,
        };
        match inserted.chars().count() {
            0 => Some(shape.fit(&new, caret).unwrap_or_else(as_is)),
            1 => shape.fit(&new, caret),
            _ => shape.fit_any(&new, caret),
        }
    }

    /// What a field shows for the value that an app gives it. If that has no place in a mask, it stays as it is, so that
    /// nothing is lost.
    pub fn show(&self, value: &str) -> String {
        match self {
            Self::Amount(amount) => amount.show(value).unwrap_or_default(),
            Self::Mask(shape) => {
                let fitted = shape.fit(value.trim(), value.trim().len());
                fitted.map_or_else(|| value.to_owned(), |s| shape.finish(&s.text))
            }
        }
    }

    /// What someone has typed, once they are done
    pub fn finish(&self, text: &str) -> String {
        match self {
            _ if text.trim().is_empty() => String::new(),
            Self::Amount(amount) => amount.finish(text),
            Self::Mask(shape) => shape.finish(text),
        }
    }

    /// As programs keep it
    pub fn plain(&self, text: &str) -> String {
        match self {
            _ if text.is_empty() => String::new(),
            Self::Amount(amount) => amount.plain(text),
            Self::Mask(shape) => shape.plain(text),
        }
    }

    pub fn problem(&self, text: &str) -> Option<&'static str> {
        match self {
            _ if text.trim().is_empty() => None,
            Self::Amount(amount) => amount.problem(text),
            Self::Mask(shape) => shape.problem(text).map(|p| match p {
                Problem::Incomplete => "incomplete",
                Problem::Wrong => "wrong",
            }),
        }
    }

    /// What an app gets about a text, besides that
    pub fn details(&self, text: &str) -> Vec<Prop> {
        let Self::Mask(shape) = self else {
            return vec![Prop::val("text", text)];
        };
        let mut props = vec![Prop::val("plain", self.plain(text))];
        let format = shape.format_of(text).filter(|_| !text.is_empty());
        if let Some(format) = format {
            props.push(Prop::val("format", format.id.as_str()));
            let brand = byo_masks::brand(text).filter(|_| format.id == "card");
            props.extend(brand.map(|b| Prop::val("brand", b)));
        }
        props
    }

    /// For an empty field
    pub fn hint(&self) -> Option<String> {
        match self {
            Self::Amount(amount) => Some(amount.hint()),
            Self::Mask(shape) => shape.hint(),
        }
    }

    /// Which keys someone needs for it
    pub fn purpose(&self) -> &'static str {
        let shape = match self {
            Self::Amount(amount) if amount.can_have_point() => return "number",
            Self::Amount(_) => return "digits",
            Self::Mask(shape) => shape,
        };
        let format = shape.formats().first();
        match format.map(|f| (&*f.id, &*f.kind)) {
            Some((_, "phone")) => "phone",
            Some(("email", _)) => "email",
            Some(("url" | "hostname", _)) => "url",
            _ if shape.has_only_digits() => "digits",
            _ => "text",
        }
    }
}
