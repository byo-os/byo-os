//! What is typed, in parts, and what it is worth.

use crate::decimal::{Decimal, Error, Result};
use crate::functions::{self, Angle};
use crate::word::{Base, Word};

/// More than this isn't taken, so that nothing takes long.
pub const LONGEST: usize = 200;

/// How many digits one can type
pub const MOST_DIGITS: usize = 32;
/// The same for an exponent
const MOST_EXPONENT: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operator {
    Add,
    Subtract,
    Multiply,
    Divide,
    Power,
    /// `3√8`, with the index first
    Root,
    Modulo,
    And,
    Or,
    Xor,
    Nand,
    Nor,
    ShiftLeft,
    ShiftRight,
}

impl Operator {
    /// What programs do first has a higher one, as in C.
    fn level(self) -> u8 {
        match self {
            Self::Or | Self::Nor => 1,
            Self::Xor => 2,
            Self::And | Self::Nand => 3,
            Self::ShiftLeft | Self::ShiftRight => 4,
            Self::Add | Self::Subtract => 5,
            Self::Multiply | Self::Divide | Self::Modulo => 6,
            Self::Power | Self::Root => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    Sin,
    Cos,
    Tan,
    Asin,
    Acos,
    Atan,
    Sinh,
    Cosh,
    Tanh,
    Asinh,
    Acosh,
    Atanh,
    Ln,
    Log,
    Log2,
    Exp,
    Sqrt,
    Cbrt,
    Abs,
    Not,
    RotateLeft,
    RotateRight,
}

impl Function {
    /// How they are shown, and what else people call them
    const NAMES: [(Self, &'static str, &'static [&'static str]); 22] = [
        (Self::Sin, "sin", &[]),
        (Self::Cos, "cos", &[]),
        (Self::Tan, "tan", &["tg"]),
        (Self::Asin, "sin⁻¹", &["asin", "arcsin"]),
        (Self::Acos, "cos⁻¹", &["acos", "arccos"]),
        (Self::Atan, "tan⁻¹", &["atan", "arctan"]),
        (Self::Sinh, "sinh", &[]),
        (Self::Cosh, "cosh", &[]),
        (Self::Tanh, "tanh", &[]),
        (Self::Asinh, "sinh⁻¹", &["asinh", "arsinh", "arcsinh"]),
        (Self::Acosh, "cosh⁻¹", &["acosh", "arcosh", "arccosh"]),
        (Self::Atanh, "tanh⁻¹", &["atanh", "artanh", "arctanh"]),
        (Self::Ln, "ln", &[]),
        (Self::Log, "log", &["lg", "log10", "log₁₀"]),
        (Self::Log2, "log₂", &["log2", "ld", "lb"]),
        (Self::Exp, "exp", &[]),
        (Self::Sqrt, "√", &["sqrt"]),
        (Self::Cbrt, "³√", &["cbrt", "∛"]),
        (Self::Abs, "abs", &[]),
        (Self::Not, "not", &["~"]),
        (Self::RotateLeft, "RoL", &["rol"]),
        (Self::RotateRight, "RoR", &["ror"]),
    ];

    pub fn name(self) -> &'static str {
        let found = Self::NAMES.iter().find(|(f, ..)| *f == self);
        found.map_or("", |(_, name, _)| name)
    }

    pub fn by_name(text: &str) -> Option<Self> {
        let is_it = |name: &str| name.eq_ignore_ascii_case(text);
        let mut all = Self::NAMES.iter();
        let found = all.find(|(_, name, more)| is_it(name) || more.iter().any(|m| is_it(m)));
        found.map(|(function, ..)| *function)
    }

    /// Whether it is for bits, and not for any number
    pub fn is_logic(self) -> bool {
        matches!(self, Self::Not | Self::RotateLeft | Self::RotateRight)
    }

    fn of(self, x: &Decimal, angle: Angle) -> Result<Decimal> {
        match self {
            Self::Sin => functions::sin(x, angle),
            Self::Cos => functions::cos(x, angle),
            Self::Tan => functions::tan(x, angle),
            Self::Asin => functions::asin(x, angle),
            Self::Acos => functions::acos(x, angle),
            Self::Atan => functions::atan(x, angle),
            Self::Sinh => functions::sinh(x),
            Self::Cosh => functions::cosh(x),
            Self::Tanh => functions::tanh(x),
            Self::Asinh => functions::asinh(x),
            Self::Acosh => functions::acosh(x),
            Self::Atanh => functions::atanh(x),
            Self::Ln => functions::ln(x),
            Self::Log => functions::log10(x),
            Self::Log2 => functions::log2(x),
            Self::Exp => functions::exp(x),
            Self::Sqrt => functions::sqrt(x),
            Self::Cbrt => functions::root(&Decimal::from(3), x),
            Self::Abs => Ok(x.abs()),
            Self::Not | Self::RotateLeft | Self::RotateRight => Err(Error::Unreadable),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Constant {
    Pi,
    E,
}

impl Constant {
    pub fn name(self) -> &'static str {
        match self {
            Self::Pi => "π",
            Self::E => "e",
        }
    }

    fn value(self) -> Result<Decimal> {
        match self {
            Self::Pi => functions::pi(),
            Self::E => functions::e(),
        }
    }
}

/// A number as someone types it, with `.` and `e`, or in another base. It keeps zeros at the end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Literal {
    pub is_negative: bool,
    pub text: String,
}

impl Literal {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            is_negative: false,
            text: text.into(),
        }
    }

    pub fn of_bits(bits: u64, base: Base, word: Word) -> Self {
        let (is_negative, text) = base.show(bits, word);
        Self { is_negative, text }
    }

    pub fn bits(&self, base: Base, word: Word) -> Option<u64> {
        base.read(self.is_negative, &self.text, word)
    }

    pub fn value(&self) -> Result<Decimal> {
        let value = Decimal::parse(&self.text)?;
        Ok(if self.is_negative {
            value.negated()
        } else {
            value
        })
    }

    pub fn has_exponent(&self) -> bool {
        self.text.contains('e')
    }

    /// Add a digit, if there aren't as many as there may be.
    pub fn push(&mut self, digit: char, most: usize) {
        let is_full = match self.text.split_once('e') {
            Some((_, exponent)) => exponent.trim_start_matches('-').len() >= MOST_EXPONENT,
            None => self.text.chars().filter(|c| *c != '.').count() >= most,
        };
        if is_full {
            return;
        }
        if self.text == "0" {
            self.text.clear();
        }
        self.text.push(digit);
    }

    pub fn push_point(&mut self) {
        if !self.text.contains(['.', 'e']) {
            self.text.push('.');
        }
    }

    pub fn push_exponent(&mut self) {
        if !self.has_exponent() {
            self.text.push('e');
        }
    }

    /// The other sign, of the exponent if there is one
    pub fn negate(&mut self) {
        match self.text.split_once('e') {
            Some((number, exponent)) => {
                self.text = match exponent.strip_prefix('-') {
                    Some(exponent) => format!("{number}e{exponent}"),
                    None => format!("{number}e-{exponent}"),
                };
            }
            None => self.is_negative = !self.is_negative,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    Number(Literal),
    /// A result, with all of its digits
    Value(Decimal),
    Constant(Constant),
    Operator(Operator),
    /// With the parenthesis after it
    Function(Function),
    Open,
    Close,
    Factorial,
    Percent,
}

impl Token {
    pub fn number(text: &str) -> Self {
        Self::Number(Literal::new(text))
    }

    /// Whether there is something complete before what comes after it
    pub fn ends_operand(&self) -> bool {
        match self {
            Self::Number(_) | Self::Value(_) | Self::Constant(_) => true,
            Self::Close | Self::Factorial | Self::Percent => true,
            Self::Operator(_) | Self::Function(_) | Self::Open => false,
        }
    }

    fn starts_operand(&self) -> bool {
        match self {
            Self::Number(_) | Self::Value(_) | Self::Constant(_) => true,
            Self::Function(_) | Self::Open => true,
            Self::Operator(_) | Self::Close | Self::Factorial | Self::Percent => false,
        }
    }

    /// Whether there has to be a `)` for it
    pub fn opens(&self) -> bool {
        matches!(self, Self::Function(_) | Self::Open)
    }
}

/// Whether the operator there has something before it, and isn't a sign
pub fn is_between(tokens: &[Token], at: usize) -> bool {
    let before = at.checked_sub(1).and_then(|i| tokens.get(i));
    before.is_some_and(Token::ends_operand)
}

/// How many parentheses are open at the end
pub fn depth(tokens: &[Token]) -> usize {
    tokens.iter().fold(0, |depth, token| match token {
        Token::Close => depth.saturating_sub(1),
        token if token.opens() => depth + 1,
        _ => depth,
    })
}

/// The last parenthesis that isn't closed yet
fn innermost(tokens: &[Token]) -> Option<usize> {
    let mut closed = 0;
    (0..tokens.len()).rev().find(|at| match &tokens[*at] {
        Token::Close => {
            closed += 1;
            false
        }
        token if token.opens() && closed == 0 => true,
        token => {
            closed -= usize::from(token.opens());
            false
        }
    })
}

/// Add something. `bare` has the places of functions without a parenthesis, which are only for the next
/// factor: `sin 30 + 1` is `sin(30) + 1`, but `sin 2^3` and `sin 2π` are for all of it.
pub fn push(tokens: &mut Vec<Token>, bare: &mut Vec<usize>, token: Token) {
    let is_factor = match &token {
        Token::Operator(Operator::Power | Operator::Root) => true,
        Token::Factorial | Token::Percent => true,
        Token::Constant(_) => matches!(tokens.last(), Some(Token::Number(_))),
        _ => false,
    };
    if !is_factor {
        close_bare(tokens, bare);
    }
    tokens.push(token);
}

/// End the functions without a parenthesis, if they have got their factor.
pub fn close_bare(tokens: &mut Vec<Token>, bare: &mut Vec<usize>) {
    while tokens.last().is_some_and(Token::ends_operand)
        && !bare.is_empty()
        && bare.last().copied() == innermost(tokens)
    {
        tokens.push(Token::Close);
        bare.pop();
    }
}

/// Where the last operand begins, if there is one: `sin(30)²` is one, and so is a number.
pub fn last_operand(tokens: &[Token]) -> Option<usize> {
    let mut at = tokens.len();
    loop {
        at = at.checked_sub(1)?;
        match &tokens[at] {
            Token::Factorial | Token::Percent => continue,
            Token::Close => {
                let mut depth = 1;
                while depth > 0 {
                    at = at.checked_sub(1)?;
                    match &tokens[at] {
                        Token::Close => depth += 1,
                        token if token.opens() => depth -= 1,
                        _ => {}
                    }
                }
            }
            token if token.ends_operand() => {}
            _ => return None,
        }
        let is_exponent = at > 0
            && matches!(
                tokens[at - 1],
                Token::Operator(Operator::Power | Operator::Root)
            );
        if !is_exponent {
            return Some(at);
        }
        at -= 1;
    }
}

/// The last operator that isn't in parentheses, with what is after it
pub fn last_step(tokens: &[Token]) -> Option<&[Token]> {
    let mut depth = 0;
    let at = (0..tokens.len()).rev().find(|at| {
        match &tokens[*at] {
            Token::Close => depth += 1,
            token if token.opens() => depth -= 1,
            Token::Operator(_) => return depth == 0 && is_between(tokens, *at),
            _ => {}
        }
        false
    })?;
    Some(&tokens[at..])
}

/// Without what is missing something at the end, for what it is worth while someone types
pub fn completed(tokens: &[Token]) -> &[Token] {
    let count = tokens.iter().rposition(Token::ends_operand);
    &tokens[..count.map_or(0, |at| at + 1)]
}

/// Something in a calculation
struct Part {
    value: Decimal,
    /// It is only a percentage, so that `100 + 10 %` is 110. The value is divided by 100 already.
    is_percent: bool,
}

struct Reader<'a> {
    tokens: &'a [Token],
    at: usize,
    angle: Angle,
}

/// Missing parentheses at the end don't matter.
pub fn evaluate(tokens: &[Token], angle: Angle) -> Result<Decimal> {
    let mut reader = Reader {
        tokens,
        at: 0,
        angle,
    };
    let part = reader.sum()?;
    match reader.at == tokens.len() {
        true => Ok(part.value),
        false => Err(Error::Unreadable),
    }
}

impl Reader<'_> {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    /// Take the next one if it is this operator.
    fn takes(&mut self, operator: Operator) -> bool {
        let is_it = matches!(self.peek(), Some(Token::Operator(o)) if *o == operator);
        self.at += usize::from(is_it);
        is_it
    }

    fn sum(&mut self) -> Result<Part> {
        let mut left = self.product()?;
        loop {
            let is_less = match self.peek() {
                Some(Token::Operator(Operator::Add)) => false,
                Some(Token::Operator(Operator::Subtract)) => true,
                _ => return Ok(left),
            };
            self.at += 1;
            let right = self.product()?;
            let amount = match right.is_percent {
                true => left.value.times(&right.value)?,
                false => right.value,
            };
            let value = match is_less {
                true => left.value.minus(&amount)?,
                false => left.value.plus(&amount)?,
            };
            left = Part {
                value,
                is_percent: false,
            };
        }
    }

    fn product(&mut self) -> Result<Part> {
        let mut left = self.signed()?;
        loop {
            let is_division = self.takes(Operator::Divide);
            // As in `2π`
            let goes_on = is_division
                || self.takes(Operator::Multiply)
                || self.peek().is_some_and(Token::starts_operand);
            if !goes_on {
                return Ok(left);
            }
            let right = self.signed()?.value;
            let value = match is_division {
                true => left.value.over(&right)?,
                false => left.value.times(&right)?,
            };
            left = Part {
                value,
                is_percent: false,
            };
        }
    }

    /// A sign is for the whole power: `−2²` is −4.
    fn signed(&mut self) -> Result<Part> {
        let mut is_negative = false;
        while self.takes(Operator::Subtract) {
            is_negative = !is_negative;
        }
        let part = self.power()?;
        Ok(match is_negative {
            true => Part {
                value: part.value.negated(),
                ..part
            },
            false => part,
        })
    }

    fn power(&mut self) -> Result<Part> {
        let left = self.postfix()?;
        let is_root = self.takes(Operator::Root);
        if !is_root && !self.takes(Operator::Power) {
            return Ok(left);
        }
        // `2^3^2` is 2^9.
        let right = self.signed()?.value;
        let value = match is_root {
            true => functions::root(&left.value, &right)?,
            false => functions::power(&left.value, &right)?,
        };
        Ok(Part {
            value,
            is_percent: false,
        })
    }

    fn postfix(&mut self) -> Result<Part> {
        let mut value = self.operand()?;
        let mut is_percent = false;
        loop {
            match self.peek() {
                Some(Token::Factorial) => {
                    value = functions::factorial(&value)?;
                    is_percent = false;
                }
                Some(Token::Percent) => {
                    value = value.scaled(-2)?;
                    is_percent = true;
                }
                _ => return Ok(Part { value, is_percent }),
            }
            self.at += 1;
        }
    }

    fn operand(&mut self) -> Result<Decimal> {
        let token = self.tokens.get(self.at).ok_or(Error::Unreadable)?;
        self.at += 1;
        match token {
            Token::Number(literal) => literal.value(),
            Token::Value(value) => Ok(value.clone()),
            Token::Constant(constant) => constant.value(),
            Token::Open => self.inside(),
            Token::Function(function) => {
                let value = self.inside()?;
                function.of(&value, self.angle)
            }
            _ => Err(Error::Unreadable),
        }
    }

    fn inside(&mut self) -> Result<Decimal> {
        let value = self.sum()?.value;
        match self.peek() {
            Some(Token::Close) => self.at += 1,
            None => {}
            Some(_) => return Err(Error::Unreadable),
        }
        Ok(value)
    }
}

struct Bits<'a> {
    tokens: &'a [Token],
    at: usize,
    base: Base,
    word: Word,
}

/// The same for whole numbers with a limited size, and with the operators of programs
pub fn evaluate_bits(tokens: &[Token], base: Base, word: Word) -> Result<u64> {
    let mut reader = Bits {
        tokens,
        at: 0,
        base,
        word,
    };
    let bits = reader.level(1)?;
    match reader.at == tokens.len() {
        true => Ok(bits),
        false => Err(Error::Unreadable),
    }
}

impl Bits<'_> {
    /// Everything with operators of at least this level
    fn level(&mut self, least: u8) -> Result<u64> {
        let mut left = self.operand()?;
        while let Some(Token::Operator(operator)) = self.tokens.get(self.at)
            && operator.level() >= least
        {
            self.at += 1;
            let right = self.level(operator.level() + 1)?;
            left = self.word.apply(*operator, left, right)?;
        }
        Ok(left)
    }

    fn operand(&mut self) -> Result<u64> {
        let token = self.tokens.get(self.at).ok_or(Error::Unreadable)?;
        self.at += 1;
        let word = self.word;
        match token {
            Token::Number(literal) => literal.bits(self.base, word).ok_or(Error::Overflow),
            Token::Operator(Operator::Subtract) => Ok(word.negate(self.operand()?)),
            Token::Open => self.inside(),
            Token::Function(function) => {
                let bits = self.inside()?;
                match function {
                    Function::Not => Ok(word.invert(bits)),
                    Function::RotateLeft => Ok(word.rotate_left(bits, 1)),
                    Function::RotateRight => Ok(word.rotate_right(bits, 1)),
                    _ => Err(Error::Unreadable),
                }
            }
            _ => Err(Error::Unreadable),
        }
    }

    fn inside(&mut self) -> Result<u64> {
        let bits = self.level(1)?;
        match self.tokens.get(self.at) {
            Some(Token::Close) => self.at += 1,
            None => {}
            Some(_) => return Err(Error::Unreadable),
        }
        Ok(bits)
    }
}
