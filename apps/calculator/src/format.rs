//! Numbers and calculations as text, and back.

use crate::decimal::Decimal;
use crate::expression::{
    Constant, Function, LONGEST, Literal, Operator, Token, close_bare, is_between, push,
};
use crate::functions::Angle;
use crate::word::{Base, Word};

const SUPERSCRIPTS: [char; 10] = ['⁰', '¹', '²', '³', '⁴', '⁵', '⁶', '⁷', '⁸', '⁹'];

/// Smaller numbers have an exponent.
const SMALLEST: i64 = -7;

/// How people write numbers where they are
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    pub point: char,
    /// Between thousands. There is nothing if it is `None`.
    pub group: Option<char>,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            point: '.',
            group: Some(','),
        }
    }
}

impl Style {
    /// What programs write
    pub const PLAIN: Self = Self {
        point: '.',
        group: None,
    };

    /// From the variables of the system, as other programs do it
    pub fn of_system() -> Self {
        let names = ["LC_ALL", "LC_NUMERIC", "LANG"];
        let set = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
        let place = names.into_iter().find_map(set);
        // On a Mac, apps don't get these variables.
        #[cfg(feature = "desktop")]
        let place = place.or_else(|| Some(byo_kit::formats::system().locale.clone()));
        Self::of_place(&place.unwrap_or_default())
    }

    /// For a place such as `de_CH.UTF-8`
    pub fn of_place(place: &str) -> Self {
        let place = place.split(['.', '@']).next().unwrap_or_default();
        let (language, country) = place.split_once('_').unwrap_or((place, ""));
        let of = |point, group| Self {
            point,
            group: Some(group),
        };
        match (language, country) {
            ("de" | "it" | "fr" | "rm", "CH") | ("de", "LI") => of('.', '’'),
            ("es", "MX" | "US" | "PR" | "GT" | "HN" | "NI" | "PA" | "PE" | "SV" | "DO") => {
                of('.', ',')
            }
            ("en", "ZA") => of(',', '\u{a0}'),
            (
                "de" | "es" | "it" | "nl" | "pt" | "da" | "tr" | "id" | "vi" | "el" | "ro" | "hr"
                | "sl" | "sr" | "bs" | "mk" | "ca" | "gl" | "eu" | "is" | "az",
                _,
            ) if (language, country) != ("pt", "PT") => of(',', '.'),
            (
                "fr" | "pt" | "ru" | "uk" | "be" | "pl" | "cs" | "sk" | "hu" | "bg" | "sv" | "nb"
                | "nn" | "no" | "fi" | "et" | "lv" | "lt" | "kk" | "ka" | "hy" | "sq" | "af",
                _,
            ) => of(',', '\u{a0}'),
            _ => Self::default(),
        }
    }

    /// Digits with a point as they are typed, or as they come out of a calculation
    fn dress(&self, text: &str) -> String {
        let (number, exponent) = match text.split_once('e') {
            Some((number, exponent)) => (number, Some(exponent)),
            None => (text, None),
        };
        let (whole, part) = match number.split_once('.') {
            Some((whole, part)) => (whole, Some(part)),
            None => (number, None),
        };
        let mut shown = match self.group {
            Some(group) => grouped(whole, 3, group),
            None => whole.to_owned(),
        };
        if let Some(part) = part {
            shown.push(self.point);
            shown += part;
        }
        if let Some(exponent) = exponent {
            shown.push('e');
            shown += &exponent.replace('-', "−");
        }
        shown
    }

    /// A number with at most so many digits
    pub fn number(&self, number: &Decimal, most: usize) -> String {
        let number = number.rounded(most);
        let sign = if number.is_negative() { "−" } else { "" };
        format!("{sign}{}", self.dress(&digits(&number, most)))
    }

    /// The same for other programs, which don't know our minus
    pub fn copied(&self, number: &Decimal, most: usize) -> String {
        let style = Self {
            group: None,
            ..*self
        };
        style.number(number, most).replace('−', "-")
    }
}

/// Digits without a sign, and with an exponent if there would be too many zeros
fn digits(number: &Decimal, most: usize) -> String {
    let all: String = number
        .digits()
        .iter()
        .map(|d| char::from(b'0' + d))
        .collect();
    let magnitude = number.magnitude();
    let (whole, part) = match magnitude {
        _ if number.is_zero() => return "0".into(),
        m if m >= most as i64 || m < SMALLEST => {
            let (first, rest) = all.split_at(1);
            let point = if rest.is_empty() { "" } else { "." };
            return format!("{first}{point}{rest}e{magnitude}");
        }
        m if m < 0 => {
            let zeros = "0".repeat((-m - 1) as usize);
            ("0".to_owned(), format!("{zeros}{all}"))
        }
        m => {
            let count = m as usize + 1;
            match all.len() > count {
                true => (all[..count].to_owned(), all[count..].to_owned()),
                false => (format!("{all:0<count$}"), String::new()),
            }
        }
    };
    match part.is_empty() {
        true => whole,
        false => format!("{whole}.{part}"),
    }
}

/// With something between every few characters, from the end
pub fn grouped(text: &str, every: usize, group: char) -> String {
    let count = text.chars().count();
    let mut shown = String::with_capacity(text.len() * 2);
    for (i, digit) in text.chars().enumerate() {
        if i > 0 && (count - i).is_multiple_of(every) {
            shown.push(group);
        }
        shown.push(digit);
    }
    shown
}

/// How everything in a calculation is shown, and what it is read as
#[derive(Debug, Clone, Copy)]
pub struct Look {
    pub style: Style,
    /// How many digits results have
    pub most: usize,
    /// It is about bits, with numbers in this base.
    pub bits: Option<(Base, Word)>,
}

impl Look {
    /// The digits of a number in a base, with spaces between bytes and so on
    pub fn bits(&self, is_negative: bool, text: &str, base: Base) -> String {
        let sign = if is_negative { "−" } else { "" };
        let digits = match base {
            Base::Decimal => self.style.dress(text),
            Base::Octal => grouped(text, 3, ' '),
            _ => grouped(text, 4, ' '),
        };
        format!("{sign}{digits}")
    }

    pub fn literal(&self, literal: &Literal) -> String {
        if let Some((base, _)) = self.bits {
            return self.bits(literal.is_negative, &literal.text, base);
        }
        let sign = if literal.is_negative { "−" } else { "" };
        format!("{sign}{}", self.style.dress(&literal.text))
    }

    /// Everything as one line, which [`Self::read`] understands
    pub fn show(&self, tokens: &[Token]) -> String {
        let mut shown = String::new();
        let mut at = 0;
        while let Some(token) = tokens.get(at) {
            let next = tokens.get(at + 1);
            let is_first = at
                .checked_sub(1)
                .is_none_or(|before| tokens[before].opens());
            at += 1;
            match token {
                Token::Number(literal) => {
                    let text = self.literal(literal);
                    shown += &in_brackets(text, literal.is_negative, is_first, next);
                }
                Token::Value(value) => {
                    let text = self.style.number(value, self.most);
                    shown += &in_brackets(text, value.is_negative(), is_first, next);
                }
                Token::Constant(constant) => shown += constant.name(),
                Token::Operator(Operator::Power) => match superscript(tokens, at) {
                    Some(text) => {
                        shown += &text;
                        at += 1;
                    }
                    None => shown.push('^'),
                },
                Token::Operator(Operator::Root) => shown.push('√'),
                Token::Operator(Operator::Subtract) if !is_between(tokens, at - 1) => {
                    shown.push('−');
                }
                Token::Operator(operator) => {
                    shown.push(' ');
                    shown += sign_of(*operator);
                    shown.push(' ');
                }
                Token::Function(function) => {
                    shown += function.name();
                    shown.push('(');
                }
                Token::Open => shown.push('('),
                Token::Close => shown.push(')'),
                Token::Factorial => shown.push('!'),
                Token::Percent => shown.push('%'),
            }
        }
        shown
    }

    /// What someone has pasted, or `None` if it isn't a calculation
    pub fn read(&self, text: &str) -> Option<Vec<Token>> {
        // Such as `1 + 2 = 3`, or a formula of a spreadsheet
        let text = text.trim().trim_start_matches('=');
        let text = text.split('=').next()?.trim();
        let mut lexer = Lexer {
            look: self,
            rest: text,
            tokens: Vec::new(),
            bare: Vec::new(),
        };
        while !lexer.rest.is_empty() {
            lexer.step()?;
            if lexer.tokens.len() > LONGEST {
                return None;
            }
        }
        close_bare(&mut lexer.tokens, &mut lexer.bare);
        let is_complete = !lexer.tokens.is_empty() && lexer.bare.is_empty();
        is_complete.then_some(lexer.tokens)
    }
}

/// Negative numbers in the middle of something have brackets, so that it is clear what they are.
fn in_brackets(text: String, is_negative: bool, is_first: bool, next: Option<&Token>) -> String {
    let is_clear = match next {
        None | Some(Token::Close) => true,
        Some(Token::Operator(o)) => !matches!(o, Operator::Power | Operator::Root),
        Some(_) => false,
    };
    match is_negative && !(is_first && is_clear) {
        true => format!("({text})"),
        false => text,
    }
}

/// An exponent that can be shown as one. If more is done with it, it can't: `2^3²` isn't 2³².
fn superscript(tokens: &[Token], at: usize) -> Option<String> {
    let Token::Number(literal) = tokens.get(at)? else {
        return None;
    };
    let more = [
        Token::Factorial,
        Token::Percent,
        Token::Operator(Operator::Power),
        Token::Operator(Operator::Root),
    ];
    if tokens.get(at + 1).is_some_and(|t| more.contains(t)) || literal.text.is_empty() {
        return None;
    }
    let sign = if literal.is_negative { "⁻" } else { "" };
    let digits = literal.text.chars().map(|c| {
        let digit = c.to_digit(10)?;
        Some(SUPERSCRIPTS[digit as usize])
    });
    let digits: Option<String> = digits.collect();
    Some(format!("{sign}{}", digits?))
}

pub fn sign_of(operator: Operator) -> &'static str {
    match operator {
        Operator::Add => "+",
        Operator::Subtract => "−",
        Operator::Multiply => "×",
        Operator::Divide => "÷",
        Operator::Power => "^",
        Operator::Root => "√",
        Operator::Modulo => "mod",
        Operator::And => "AND",
        Operator::Or => "OR",
        Operator::Xor => "XOR",
        Operator::Nand => "NAND",
        Operator::Nor => "NOR",
        Operator::ShiftLeft => "<<",
        Operator::ShiftRight => ">>",
    }
}

struct Lexer<'a> {
    look: &'a Look,
    rest: &'a str,
    tokens: Vec<Token>,
    /// Where functions without parentheses are, as in `sin 30`
    bare: Vec<usize>,
}

impl Lexer<'_> {
    fn step(&mut self) -> Option<()> {
        self.rest = self.rest.trim_start();
        let Some(first) = self.rest.chars().next() else {
            return Some(());
        };
        if let Some((base, word)) = self.look.bits {
            if first.is_ascii_alphanumeric() {
                return self.bits(base, word);
            }
        } else if first.is_ascii_digit() || self.starts_with_point() {
            return self.number();
        } else if first.is_alphabetic() || "√³∛".contains(first) {
            return self.word();
        }
        let is_bits = self.look.bits.is_some();
        if !is_bits && (SUPERSCRIPTS.contains(&first) || first == '⁻') {
            return self.exponent();
        }
        let after_operand = self.tokens.last().is_some_and(Token::ends_operand);
        let two = |rest: &str, sign: &str| rest.starts_with(sign);
        let (token, count) = match first {
            '*' if !is_bits && two(self.rest, "**") => (Token::Operator(Operator::Power), 2),
            '<' if is_bits && two(self.rest, "<<") => (Token::Operator(Operator::ShiftLeft), 2),
            '>' if is_bits && two(self.rest, ">>") => (Token::Operator(Operator::ShiftRight), 2),
            // A sign that changes nothing
            '+' if !after_operand => return self.skip(1),
            '+' => (Token::Operator(Operator::Add), 1),
            '-' | '−' | '–' => (Token::Operator(Operator::Subtract), 1),
            '*' | '×' | '·' | '∙' | '⋅' => (Token::Operator(Operator::Multiply), 1),
            '/' | '÷' | ':' | '∕' | '⁄' => (Token::Operator(Operator::Divide), 1),
            '^' if is_bits => (Token::Operator(Operator::Xor), 1),
            '^' => (Token::Operator(Operator::Power), 1),
            '&' if is_bits => (Token::Operator(Operator::And), 1),
            '|' if is_bits => (Token::Operator(Operator::Or), 1),
            '%' if is_bits => (Token::Operator(Operator::Modulo), 1),
            '%' => (Token::Percent, 1),
            '!' if !is_bits => (Token::Factorial, 1),
            '~' if is_bits => {
                self.skip(1)?;
                return self.function(Function::Not);
            }
            '(' => (Token::Open, 1),
            ')' => (Token::Close, 1),
            _ => return None,
        };
        self.push(token);
        self.skip(count)
    }

    fn skip(&mut self, count: usize) -> Option<()> {
        let rest = self.rest;
        let end = rest.char_indices().nth(count);
        self.rest = end.map_or("", |(at, _)| &rest[at..]);
        Some(())
    }

    fn starts_with_point(&self) -> bool {
        let mut chars = self.rest.chars();
        let is_point = matches!(chars.next(), Some(c) if c == '.' || c == self.look.style.point);
        is_point && chars.next().is_some_and(|c| c.is_ascii_digit())
    }

    fn push(&mut self, token: Token) {
        push(&mut self.tokens, &mut self.bare, token);
    }

    fn function(&mut self, function: Function) -> Option<()> {
        self.push(Token::Function(function));
        match self.rest.trim_start().strip_prefix('(') {
            Some(rest) => self.rest = rest,
            None => self.bare.push(self.tokens.len() - 1),
        }
        Some(())
    }

    fn number(&mut self) -> Option<()> {
        let count = number_length(self.rest);
        let (number, rest) = self.rest.split_at(count);
        self.rest = rest;
        let mut text = without_groups(number, self.look.style.point)?;
        let after = self.rest.strip_prefix(['e', 'E']);
        let sign = after.map(|a| (a, a.strip_prefix(['-', '−'])));
        let (digits, sign) = match sign {
            Some((_, Some(rest))) => (rest, "-"),
            Some((rest, None)) => (rest.strip_prefix('+').unwrap_or(rest), ""),
            None => ("", ""),
        };
        let count = digits.bytes().take_while(u8::is_ascii_digit).count();
        if count > 0 {
            text += &format!("e{sign}{}", &digits[..count]);
            self.rest = &digits[count..];
        }
        let literal = Literal::new(text);
        literal.value().ok()?;
        self.push(Token::Number(literal));
        Some(())
    }

    /// A name of a function or constant
    fn word(&mut self) -> Option<()> {
        let is_after = self.tokens.last().is_some_and(Token::ends_operand);
        let is_multiplied = self.rest.starts_with(['x', 'X']) && is_after;
        if is_multiplied {
            self.push(Token::Operator(Operator::Multiply));
            return self.skip(1);
        }
        // `√2√3` is a product, and `3√8` a cube root.
        if self.rest.starts_with('√') && is_after {
            if self.bare.is_empty() {
                self.push(Token::Operator(Operator::Root));
                return self.skip(1);
            }
            // With both in parentheses, it would look like a root.
            self.push(Token::Operator(Operator::Multiply));
        }
        if let Some(rest) = self.rest.strip_prefix("³√")
            && !is_after
        {
            self.rest = rest;
            return self.function(Function::Cbrt);
        }
        if self.rest.starts_with('³') {
            return self.exponent();
        }
        if self.rest.starts_with(['√', '∛']) {
            let function = Function::by_name(&self.rest[..'√'.len_utf8()])?;
            self.skip(1)?;
            return self.function(function);
        }
        let is_part = |c: char| (c.is_alphabetic() && c != 'π') || "₀₁₂".contains(c);
        let end = self
            .rest
            .find(|c: char| !is_part(c))
            .unwrap_or(self.rest.len());
        let (mut name, mut rest) = self.rest.split_at(end);
        for more in ["⁻¹", "10", "2"] {
            let Some(after) = rest.strip_prefix(more) else {
                continue;
            };
            // `log2(8)` is one name, but `log 2` is not, and neither is `log2`.
            let is_name = more == "⁻¹" || after.starts_with('(');
            let whole = &self.rest[..end + more.len()];
            if is_name && Function::by_name(whole).is_some() {
                (name, rest) = (whole, after);
                break;
            }
        }
        if name.is_empty() && self.rest.starts_with('π') {
            self.skip(1)?;
            self.push(Token::Constant(Constant::Pi));
            return Some(());
        }
        let function = Function::by_name(name).filter(|f| !f.is_logic());
        self.rest = rest;
        match (name, function) {
            ("e", _) => self.push(Token::Constant(Constant::E)),
            (_, Some(function)) => return self.function(function),
            _ if name.eq_ignore_ascii_case("pi") => {
                self.push(Token::Constant(Constant::Pi));
            }
            _ => return None,
        }
        Some(())
    }

    /// A number in superscript
    fn exponent(&mut self) -> Option<()> {
        if !self.tokens.last().is_some_and(Token::ends_operand) {
            return None;
        }
        let mut literal = Literal::new("");
        if let Some(rest) = self.rest.strip_prefix('⁻') {
            self.rest = rest;
            literal.is_negative = true;
        }
        while let Some(first) = self.rest.chars().next()
            && let Some(digit) = SUPERSCRIPTS.iter().position(|s| *s == first)
        {
            literal.text += &digit.to_string();
            self.skip(1)?;
        }
        literal.value().ok()?;
        // It would be for the exponent alone, but doesn't look like that.
        if self.rest.trim_start().starts_with(['!', '%', '^', '√']) {
            return None;
        }
        self.push(Token::Operator(Operator::Power));
        self.push(Token::Number(literal));
        Some(())
    }

    /// A number in some base, or the name of an operator
    fn bits(&mut self, base: Base, word: Word) -> Option<()> {
        let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let end = self
            .rest
            .find(|c: char| !is_part(c))
            .unwrap_or(self.rest.len());
        let (text, rest) = self.rest.split_at(end);
        let small = text.to_ascii_lowercase();
        let operator = match &*small {
            "and" => Some(Operator::And),
            "or" => Some(Operator::Or),
            "xor" => Some(Operator::Xor),
            "nand" => Some(Operator::Nand),
            "nor" => Some(Operator::Nor),
            "mod" => Some(Operator::Modulo),
            _ => None,
        };
        self.rest = rest;
        if let Some(operator) = operator {
            self.push(Token::Operator(operator));
            return Some(());
        }
        if let Some(function) = Function::by_name(&small).filter(|f| f.is_logic()) {
            return self.function(function);
        }
        let prefixes = [
            ("0x", Base::Hexadecimal),
            ("0o", Base::Octal),
            ("0b", Base::Binary),
        ];
        // In hexadecimal numbers, `0b1` is a number without a prefix, too, but nobody means that.
        let prefix = prefixes
            .iter()
            .find_map(|(p, b)| Some((small.strip_prefix(*p)?, *b)));
        let (digits, from) = prefix.unwrap_or((&*small, base));
        let mut digits = digits.replace('_', "");
        // Those that are shown have spaces in them, and points if they are decimal.
        while let Some((more, count)) = more_digits(self.rest, from, self.look.style) {
            digits += more;
            self.rest = &self.rest[count..];
        }
        let bits = from.read(false, &digits, word).or_else(|| {
            // The smallest number has no positive one.
            from.read(true, &digits, word).filter(|_| {
                matches!(
                    self.tokens.last(),
                    Some(Token::Operator(Operator::Subtract))
                )
            })
        })?;
        self.push(Token::Number(Literal::of_bits(bits, base, word)));
        Some(())
    }
}

/// The next group of digits, and how much of the text it is with what is before it
fn more_digits(rest: &str, base: Base, style: Style) -> Option<(&str, usize)> {
    let first = rest.chars().next()?;
    let (is_group, every) = match base {
        Base::Decimal => (Some(first) == style.group, 3),
        Base::Octal => (first == ' ', 3),
        _ => (first == ' ', 4),
    };
    let start = first.len_utf8();
    let count = rest[start..].chars().take_while(|c| base.has(*c)).count();
    let after = rest[start + count..].chars().next();
    let ends = after.is_none_or(|c| !c.is_ascii_alphanumeric());
    (is_group && ends && count == every).then(|| (&rest[start..start + count], start + count))
}

/// How much of a text is a number with points and groups, as people write them
fn number_length(text: &str) -> usize {
    let mut end = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let is_digit = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
        let is_separator = match c {
            '.' | ',' | '’' | '\'' | '\u{a0}' | '\u{202f}' => true,
            // Three digits have to follow, and no more.
            ' ' => {
                let after = &text[at + 1..];
                let count = after.bytes().take_while(u8::is_ascii_digit).count();
                count == 3
            }
            _ => false,
        };
        if c.is_ascii_digit() {
            end = at + 1;
        } else if !is_separator {
            break;
        } else if !is_digit(chars.peek().map(|(_, c)| *c)) {
            // `5.` is a number, too.
            if matches!(c, '.' | ',') && !text[..at].contains(c) {
                end = at + 1;
            }
            break;
        }
    }
    end
}

/// Only digits and `.`. People paste numbers from everywhere, so `1.234,5` and `1,234.5` are the same.
fn without_groups(text: &str, point: char) -> Option<String> {
    let is_mark = |c: &char| matches!(c, '.' | ',');
    let last = text.chars().rev().find(is_mark);
    let kinds = [text.contains('.'), text.contains(',')];
    let is_point = |mark: char| {
        let count = text.matches(mark).count();
        if kinds == [true, true] {
            return count == 1;
        }
        let (before, after) = text.split_once(mark).unwrap_or((text, ""));
        let digits = before.chars().filter(char::is_ascii_digit).count();
        // What isn't the point here is one if it can't be between thousands.
        count == 1
            && (mark == point || after.len() != 3 || digits > 3 || matches!(before, "" | "0"))
    };
    let point = last.filter(|mark| is_point(*mark));
    if kinds == [true, true] && point.is_none() {
        return None;
    }
    let (whole, part) = match point {
        Some(point) => text.split_once(point)?,
        None => (text, ""),
    };
    let groups: Vec<&str> = whole.split(|c: char| !c.is_ascii_digit()).collect();
    // In India, there are some with two digits.
    let is_grouped = match &groups[..] {
        [_] => true,
        [first, middle @ .., last] => {
            (1..=3).contains(&first.len())
                && middle.iter().all(|g| (2..=3).contains(&g.len()))
                && last.len() == 3
        }
        [] => false,
    };
    if !is_grouped || !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let whole = groups.concat();
    Some(match point {
        Some(_) => format!("{whole}.{part}"),
        None => whole,
    })
}

pub fn angle_name(angle: Angle) -> &'static str {
    match angle {
        Angle::Degrees => "Deg",
        Angle::Radians => "Rad",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expression::{evaluate, evaluate_bits};

    const GERMAN: Style = Style {
        point: ',',
        group: Some('.'),
    };

    fn look(style: Style) -> Look {
        Look {
            style,
            most: 16,
            bits: None,
        }
    }

    fn number(text: &str, most: usize) -> String {
        Style::default().number(&Decimal::parse(text).unwrap(), most)
    }

    #[test]
    fn numbers() {
        assert_eq!(number("1234567.891", 16), "1,234,567.891");
        assert_eq!(number("-1234", 16), "−1,234");
        assert_eq!(number("0", 16), "0");
        assert_eq!(number("0.05", 16), "0.05");
        assert_eq!(number("0.0000001", 16), "0.0000001");
        assert_eq!(number("0.00000001", 16), "1e−8");
        assert_eq!(number("1234567890123456", 16), "1,234,567,890,123,456");
        assert_eq!(number("12345678901234567", 16), "1.234567890123457e16");
        assert_eq!(number("1e16", 16), "1e16");
        assert_eq!(number("1e15", 16), "1,000,000,000,000,000");
        assert_eq!(number("0.99999999999999999", 16), "1");
        assert_eq!(number("2.5e-300", 16), "2.5e−300");
        assert_eq!(
            GERMAN.number(&Decimal::parse("1234.5").unwrap(), 16),
            "1.234,5"
        );
        assert_eq!(
            GERMAN.copied(&Decimal::parse("-1234.5").unwrap(), 16),
            "-1234,5"
        );
    }

    #[test]
    fn places() {
        assert_eq!(Style::of_place("de_DE.UTF-8"), GERMAN);
        assert_eq!(Style::of_place("de_CH.UTF-8").group, Some('’'));
        assert_eq!(Style::of_place("fr_FR").group, Some('\u{a0}'));
        assert_eq!(Style::of_place("pt_BR").group, Some('.'));
        assert_eq!(Style::of_place("pt_PT").group, Some('\u{a0}'));
        for place in ["C", "", "en_US.UTF-8", "ja_JP", "es_MX", "POSIX"] {
            assert_eq!(Style::of_place(place), Style::default(), "{place}");
        }
    }

    #[test]
    fn pasted_numbers() {
        let read = |text, style| {
            let tokens = look(style).read(text)?;
            Some(evaluate(&tokens, Angle::Degrees).ok()?.plain())
        };
        let english = |text| read(text, Style::default());
        let german = |text| read(text, GERMAN);
        for (text, value) in [
            ("1,234.5", "12345e-1"),
            ("1.234,5", "12345e-1"),
            ("1,234,567", "1234567"),
            ("12,34,567", "1234567"),
            ("1,5", "15e-1"),
            ("1,234", "1234"),
            ("0,125", "125e-3"),
            (" 1 234 567 ", "1234567"),
            ("1\u{a0}234,5", "12345e-1"),
            ("1’234.5", "12345e-1"),
            (".5", "5e-1"),
            ("5.", "5"),
            ("1.5e3", "15e2"),
            ("1.5E+3", "15e2"),
            ("2e−3", "2e-3"),
            ("-5", "-5"),
            ("+5", "5"),
        ] {
            assert_eq!(english(text).as_deref(), Some(value), "{text}");
        }
        assert_eq!(german("1.234").as_deref(), Some("1234"));
        assert_eq!(german("1,234").as_deref(), Some("1234e-3"));
        assert_eq!(german("1.23").as_deref(), Some("123e-2"));
        for text in [
            "",
            "=",
            "1.2.3",
            "1,23,4",
            "hello",
            "1,234.567.8",
            "5 $",
            "🦆",
            "²",
            "2²!",
        ] {
            assert_eq!(english(text), None, "{text}");
        }
    }

    #[track_caller]
    fn worth(text: &str, value: &str) {
        let tokens = look(Style::default()).read(text).expect("it can be read");
        let result = evaluate(&tokens, Angle::Degrees).unwrap();
        let value = Decimal::parse(value).unwrap();
        assert_eq!(result.rounded(40), value.rounded(40), "{text}");
        // What is shown means the same.
        let mut look = look(Style::default());
        look.most = 60;
        let shown = look.show(&tokens);
        let again = look.read(&shown).unwrap_or_else(|| panic!("{shown}"));
        let result = evaluate(&again, Angle::Degrees).unwrap();
        assert_eq!(result.rounded(40), value.rounded(40), "{shown}");
    }

    #[test]
    fn calculations() {
        worth("0.1 + 0.2", "0.3");
        worth("2+3*4", "14");
        worth("(2+3)*4", "20");
        worth("2 + 3 * (4", "14");
        worth("10 - 4 - 3", "3");
        worth("100/10/2", "5");
        worth("2^3^2", "512");
        worth("2**3", "8");
        worth("-2^2", "-4");
        worth("(-2)^2", "4");
        worth("2^-1", "0.5");
        worth("2²+3³", "31");
        worth("2x3", "6");
        worth("5!", "120");
        worth("3!!", "720");
        worth("-3!", "-6");
        worth("2^3!", "64");
        worth("100 + 10%", "110");
        worth("100 - 10%", "90");
        worth("200 × 10%", "20");
        worth("50%", "0.5");
        worth("50 + 50 + 10%", "110");
        worth("100 + 5 × 10%", "100.5");
        worth("2(3+4)", "14");
        worth("(1+1)(2+2)", "8");
        worth("5 − −3", "8");
        worth("5 * -3", "-15");
        worth("1 + 1 = 2", "2");
        worth("=1+1", "2");
        worth("sin 30", "0.5");
        worth("sin(30)²", "0.25");
        worth("sin -90", "-1");
        // What has no parenthesis is only for the next factor, with its power.
        worth("sin 30 + 2^10", "1024.5");
        worth("√16 × 2", "8");
        worth("sqrt 4^2 + 1", "5");
        worth("√2^(1+3)-1", "3");
        worth(
            "sin 3!^2",
            "0.587785252292473129168705954639072768597652437643145991072272",
        );
        worth("cos 0 sin 90", "1");
        worth("(sin 30) × 2", "1");
        worth("√-(3-7) + 1", "3");
        worth("√(9)+√16", "7");
        worth("√sin(90) + 1", "2");
        worth("2 sin 30 (1+1)", "2");
        worth("asin 1", "90");
        worth("sin⁻¹(1)", "90");
        worth("arctan(1)", "45");
        worth("√16 + 1", "5");
        worth("√√16", "2");
        worth("√4√9", "6");
        worth("3√8", "2");
        worth("³√(27)", "3");
        worth("∛27", "3");
        worth("ln(e)", "1");
        worth("2e", "5.436563656918090470720574942705324995514494187399");
        worth("2pi", "6.283185307179586476925286766559005768394338798750");
        worth("π²", "9.869604401089358618834490999876151135313699407240");
        worth("log2(8)", "3");
        worth("log₂(8)", "3");
        worth("log(1000)", "3");
        worth("abs(-3)", "3");
    }

    #[test]
    fn not_calculations() {
        let look = look(Style::default());
        for text in ["2+", "()", "2)", "*2", "sin()", "!", "(2+3))"] {
            let result = look.read(text).map(|t| evaluate(&t, Angle::Degrees));
            assert!(result.is_none_or(|r| r.is_err()), "{text}");
        }
        assert_eq!(look.read(&"1+".repeat(500)), None, "too long");
    }

    #[test]
    fn as_it_is_shown() {
        let look = look(Style::default());
        let show = |text| look.show(&look.read(text).unwrap());
        assert_eq!(show("1234*-5"), "1,234 × −5");
        assert_eq!(show("2^10+2^-1"), "2¹⁰ + 2^−1");
        assert_eq!(show("2^3^2"), "2^3²");
        assert_eq!(show("2^2!"), "2^2!");
        assert_eq!(show("sqrt(9)/4"), "√(9) ÷ 4");
        let negative = Token::Number(Literal {
            is_negative: true,
            text: "3".into(),
        });
        let plus = Token::Operator(Operator::Add);
        let power = Token::Operator(Operator::Power);
        assert_eq!(look.show(std::slice::from_ref(&negative)), "−3");
        assert_eq!(look.show(&[negative.clone(), plus.clone()]), "−3 + ");
        let all = [
            negative.clone(),
            power.clone(),
            Token::number("2"),
            plus,
            negative.clone(),
        ];
        assert_eq!(look.show(&all), "(−3)² + (−3)");
        assert_eq!(look.show(&[Token::number("5"), power, negative]), "5⁻³");
    }

    #[test]
    fn bits() {
        let word = Word {
            bits: 16,
            is_signed: true,
        };
        let look = |base| Look {
            style: Style::default(),
            most: 16,
            bits: Some((base, word)),
        };
        let worth = |text: &str, base| {
            let tokens = look(base).read(text).unwrap_or_else(|| panic!("{text}"));
            let shown = look(base).show(&tokens);
            let again = look(base).read(&shown).unwrap_or_else(|| panic!("{shown}"));
            let result = evaluate_bits(&tokens, base, word);
            assert_eq!(result, evaluate_bits(&again, base, word), "{shown}");
            result.map(|bits| word.value(bits))
        };
        assert_eq!(worth("FF AND 0f", Base::Hexadecimal), Ok(0x0f));
        assert_eq!(worth("add", Base::Hexadecimal), Ok(0xadd));
        assert_eq!(worth("0xff & 0b11", Base::Decimal), Ok(3));
        assert_eq!(worth("1 | 2 ^ 3 & 1", Base::Decimal), Ok(3));
        assert_eq!(worth("1 << 2 + 1", Base::Decimal), Ok(8));
        assert_eq!(worth("~0", Base::Hexadecimal), Ok(-1));
        assert_eq!(worth("not(1010 1010)", Base::Binary), Ok(!0xaa));
        assert_eq!(worth("-32768", Base::Decimal), Ok(-32768));
        assert_eq!(worth("7 mod 4", Base::Decimal), Ok(3));
        assert_eq!(worth("12,345 - 1", Base::Decimal), Ok(12344));
        assert_eq!(worth("(1 nor 2) nand 5", Base::Decimal), Ok(!4));
        assert_eq!(worth("rol(8000)", Base::Hexadecimal), Ok(1));
        assert_eq!(look(Base::Octal).read("8"), None);
        assert_eq!(look(Base::Decimal).read("70000"), None);
        assert_eq!(look(Base::Decimal).read("sin(1)"), None);
        assert_eq!(
            look(Base::Hexadecimal).bits(false, "DEADBEEF", Base::Hexadecimal),
            "DEAD BEEF"
        );
    }
}
