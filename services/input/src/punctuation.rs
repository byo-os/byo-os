//! Punctuation as it is in Chinese, where it is as wide as other characters

/// Which quotation marks come next depends on those before.
#[derive(Debug, Default)]
pub struct Punctuation {
    pub is_traditional: bool,
    /// A dot after a digit belongs to the number.
    pub is_after_digit: bool,
    pub is_quoting: bool,
    pub is_quoting_inside: bool,
}

impl Punctuation {
    /// What a key types, unless it stays as it is
    pub fn of(&mut self, typed: char) -> Option<&'static str> {
        let is_in_number = std::mem::take(&mut self.is_after_digit);
        let quote = |is_open: &mut bool, marks: [&'static str; 2]| {
            *is_open = !*is_open;
            if *is_open { marks[0] } else { marks[1] }
        };
        Some(match typed {
            '.' | ',' | ':' if is_in_number => return None,
            '"' => quote(&mut self.is_quoting, ["“", "”"]),
            '\'' => quote(&mut self.is_quoting_inside, ["‘", "’"]),
            '[' if self.is_traditional => "「",
            ']' if self.is_traditional => "」",
            '{' if self.is_traditional => "『",
            '}' if self.is_traditional => "』",
            '[' => "【",
            ']' => "】",
            '{' => "｛",
            '}' => "｝",
            ',' => "，",
            '.' => "。",
            '?' => "？",
            '!' => "！",
            ':' => "：",
            ';' => "；",
            '(' => "（",
            ')' => "）",
            '<' => "《",
            '>' => "》",
            '\\' => "、",
            '^' => "……",
            '_' => "——",
            '~' => "～",
            '$' => "￥",
            _ => return None,
        })
    }
}

/// The same for a keyboard with zhuyin, where the usual keys have letters on them
pub fn on_zhuyin(typed: char) -> Option<&'static str> {
    Some(match typed {
        '<' => "，",
        '>' => "。",
        '?' => "？",
        ':' => "：",
        '"' => "；",
        '\'' | '\\' => "、",
        '!' => "！",
        '(' => "（",
        ')' => "）",
        '[' => "「",
        ']' => "」",
        '{' => "『",
        '}' => "』",
        '_' => "——",
        '^' => "……",
        '~' => "～",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks() {
        let mut all = Punctuation::default();
        assert_eq!(all.of(','), Some("，"));
        assert_eq!((all.of('"'), all.of('"')), (Some("“"), Some("”")));
        assert_eq!(all.of('@'), None);
        all.is_after_digit = true;
        assert_eq!((all.of('.'), all.of('.')), (None, Some("。")));
        assert_eq!(all.of('['), Some("【"));
        all.is_traditional = true;
        assert_eq!(all.of('['), Some("「"));
    }
}
