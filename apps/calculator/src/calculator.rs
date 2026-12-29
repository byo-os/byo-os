//! The calculator without its window: what happens if something is pressed.

use std::hash::{BuildHasher, Hasher, RandomState};

use crate::decimal::{Decimal, Error, Result};
use crate::expression::{
    self, Constant, Function, LONGEST, Literal, MOST_DIGITS, Operator, Token, completed, evaluate,
    evaluate_bits, is_between, last_operand, last_step,
};
use crate::format::{Look, Style};
use crate::functions::Angle;
use crate::word::{Base, Word};

/// How many results are kept
pub const MOST_ENTRIES: usize = 500;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Regular,
    Scientific,
    Programmer,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Regular, Self::Scientific, Self::Programmer];

    pub fn name(self) -> &'static str {
        match self {
            Self::Regular => "regular",
            Self::Scientific => "scientific",
            Self::Programmer => "programmer",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Regular => "Basic",
            Self::Scientific => "Scientific",
            Self::Programmer => "Programmer",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.name() == name)
    }
}

/// One on the paper tape
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub id: u64,
    pub expression: String,
    /// As it was shown, such as in another base
    pub shown: String,
    pub value: Decimal,
}

/// What was calculated last. The next number begins something new.
#[derive(Debug, Clone)]
struct Done {
    expression: String,
    error: Option<Error>,
}

/// What the display has
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Display {
    pub above: String,
    pub main: String,
    pub is_error: bool,
}

pub struct Calculator {
    pub mode: Mode,
    pub angle: Angle,
    pub base: Base,
    pub word: Word,
    pub style: Style,
    /// The other functions of the keys are there.
    pub is_second: bool,
    pub memory: Option<Decimal>,
    /// The newest one is last.
    pub history: Vec<Entry>,
    next: u64,
    tokens: Vec<Token>,
    /// Letters of a name that isn't finished yet
    typed: String,
    done: Option<Done>,
    /// The operator and operand for pressing `=` again
    repeat: Vec<Token>,
    /// Where functions are that were typed without a parenthesis
    bare: Vec<usize>,
}

impl Calculator {
    pub fn new(style: Style) -> Self {
        Self {
            mode: Mode::default(),
            angle: Angle::default(),
            base: Base::default(),
            word: Word::default(),
            style,
            is_second: false,
            memory: None,
            history: Vec::new(),
            next: 0,
            tokens: Vec::new(),
            typed: String::new(),
            done: None,
            repeat: Vec::new(),
            bare: Vec::new(),
        }
    }

    fn is_programmer(&self) -> bool {
        self.mode == Mode::Programmer
    }

    pub fn look(&self) -> Look {
        Look {
            style: self.style,
            // As much as fits
            most: match self.mode {
                Mode::Regular => 16,
                _ => 32,
            },
            bits: self.is_programmer().then_some((self.base, self.word)),
        }
    }

    // What there is

    fn evaluate(&self, tokens: &[Token]) -> Result<Decimal> {
        match self.is_programmer() {
            true => {
                let bits = evaluate_bits(tokens, self.base, self.word)?;
                Ok(Decimal::from_whole(self.word.value(bits)))
            }
            false => evaluate(tokens, self.angle),
        }
    }

    /// What it is worth so far
    pub fn value(&self) -> Option<Decimal> {
        match completed(&self.tokens) {
            [] => Some(Decimal::zero()),
            tokens => self.evaluate(tokens).ok(),
        }
    }

    /// For the bits: the number that is being typed, or else what it is worth so far
    pub fn bits(&self) -> u64 {
        if let Some(Token::Number(literal)) = self.tokens.last() {
            return literal.bits(self.base, self.word).unwrap_or(0);
        }
        let tokens = completed(&self.tokens);
        evaluate_bits(tokens, self.base, self.word).unwrap_or(0)
    }

    pub fn display(&self) -> Display {
        let look = self.look();
        let above = match &self.done {
            Some(done) if done.expression.is_empty() => String::new(),
            Some(done) => format!("{} =", done.expression),
            None => match (&self.tokens[..], &*self.typed) {
                ([] | [Token::Number(_) | Token::Value(_)], "") => String::new(),
                (tokens, typed) => look.show(tokens) + typed,
            },
        };
        if let Some(error) = self.done.as_ref().and_then(|d| d.error) {
            return Display {
                above,
                main: error.text().into(),
                is_error: true,
            };
        }
        let main = match &self.tokens[..] {
            _ if self.is_programmer() => self.shown_bits(self.base),
            // Just as it is typed
            [Token::Number(literal)] => look.literal(literal),
            // It may only not be finished yet, so this isn't the time to say what is wrong.
            _ => self
                .value()
                .map_or("…".into(), |v| self.style.number(&v, look.most)),
        };
        Display {
            above,
            main,
            is_error: false,
        }
    }

    /// The number in some base
    pub fn shown_bits(&self, base: Base) -> String {
        let (is_negative, text) = base.show(self.bits(), self.word);
        self.look().bits(is_negative, &text, base)
    }

    /// What copying gives to others
    pub fn copied(&self) -> Option<String> {
        if self.done.as_ref().is_some_and(|d| d.error.is_some()) {
            return None;
        }
        if self.is_programmer() {
            let (is_negative, text) = self.base.show(self.bits(), self.word);
            return Some(format!("{}{text}", if is_negative { "-" } else { "" }));
        }
        Some(self.style.copied(&self.value()?, self.look().most))
    }

    /// The same with what was calculated
    pub fn copied_all(&self) -> Option<String> {
        let display = self.display();
        if display.is_error {
            return None;
        }
        Some(
            match (display.above.trim_end_matches(" ="), &*display.main) {
                ("", main) => main.to_owned(),
                (above, main) => format!("{above} = {main}"),
            },
        )
    }

    /// Whether the key for clearing only takes the last number away
    pub fn clears_entry(&self) -> bool {
        let is_number = matches!(self.tokens.last(), Some(Token::Number(_)));
        self.done.is_none() && is_number && self.tokens.len() > 1
    }

    /// Whether a digit exists here
    pub fn has_digit(&self, digit: char) -> bool {
        match self.is_programmer() {
            true => self.base.has(digit),
            false => digit.is_ascii_digit(),
        }
    }

    // Typing

    fn push(&mut self, token: Token) {
        if self.tokens.len() < LONGEST {
            expression::push(&mut self.tokens, &mut self.bare, token);
        }
    }

    fn start_over(&mut self) {
        self.tokens.clear();
        self.bare.clear();
    }

    /// Something new begins if there is a result.
    fn begin(&mut self) {
        if self.done.take().is_some() {
            self.start_over();
        }
    }

    /// Something is done with the result.
    fn go_on(&mut self) {
        self.done = None;
    }

    fn digit(&mut self, digit: char) {
        if !self.has_digit(digit) {
            return;
        }
        self.begin();
        // A result that was put here is replaced as a whole.
        if matches!(self.tokens.last(), Some(Token::Value(_))) {
            self.tokens.pop();
        }
        let limits = self.look().bits;
        match self.tokens.last_mut() {
            Some(Token::Number(literal)) => {
                let old = literal.clone();
                // Those of a word have as many digits as there is space for.
                literal.push(
                    digit,
                    limits.map_or(MOST_DIGITS, |(_, word)| word.bits as usize),
                );
                let fits = limits.is_none_or(|(base, word)| literal.bits(base, word).is_some());
                if !fits {
                    *literal = old;
                }
            }
            // There is no `(1)2` in programs.
            Some(token) if limits.is_some() && token.ends_operand() => {}
            _ => self.push(Token::Number(Literal::new(digit))),
        }
    }

    /// Change the number at the end, or a new one.
    fn change_number(&mut self, change: impl FnOnce(&mut Literal)) {
        self.begin();
        if matches!(self.tokens.last(), Some(Token::Value(_))) {
            self.tokens.pop();
        }
        if !matches!(self.tokens.last(), Some(Token::Number(_))) {
            self.push(Token::number("0"));
        }
        if let Some(Token::Number(literal)) = self.tokens.last_mut() {
            change(literal);
        }
    }

    fn exponent(&mut self) {
        self.change_number(|literal| {
            // Nobody wants 0 with an exponent.
            if literal.text == "0" {
                literal.text = "1".into();
            }
            literal.push_exponent();
        });
    }

    fn operator(&mut self, operator: Operator) {
        self.go_on();
        let is_minus = operator == Operator::Subtract;
        match self.tokens.last() {
            None if is_minus => {}
            None => self.push(Token::number("0")),
            Some(Token::Open | Token::Function(_)) if is_minus => {}
            Some(Token::Open | Token::Function(_)) => return,
            Some(Token::Operator(Operator::Add | Operator::Subtract)) => self.drop_operators(),
            // A sign, as in `5 × −3`
            Some(Token::Operator(_)) if is_minus => {}
            Some(Token::Operator(_)) => self.drop_operators(),
            Some(_) => {}
        }
        let has_operand = self.tokens.last().is_some_and(Token::ends_operand);
        if has_operand || is_minus {
            self.push(Token::Operator(operator));
        }
    }

    fn drop_operators(&mut self) {
        while matches!(self.tokens.last(), Some(Token::Operator(_))) {
            self.tokens.pop();
        }
    }

    /// Put brackets around the last operand if it is a power, so that what follows is for all of it.
    fn enclose_power(&mut self) {
        let Some(start) = last_operand(&self.tokens) else {
            return;
        };
        let is_power = |t: &Token| matches!(t, Token::Operator(Operator::Power | Operator::Root));
        let last = &self.tokens[start..];
        let has_power = last
            .iter()
            .enumerate()
            .any(|(i, t)| is_power(t) && expression::depth(&last[..i]) == 0);
        if has_power && self.tokens.len() + 2 <= LONGEST {
            self.tokens.insert(start, Token::Open);
            self.tokens.push(Token::Close);
        }
    }

    /// Something that comes after a number, such as `!` or `²`
    fn after(&mut self, tokens: &[Token]) {
        self.go_on();
        if self.tokens.is_empty() {
            self.push(Token::number("0"));
        }
        self.drop_operators();
        if !self.tokens.last().is_some_and(Token::ends_operand) {
            return;
        }
        self.enclose_power();
        for token in tokens {
            self.push(token.clone());
        }
    }

    /// A function of the last operand, or of what comes next if there is none
    fn around(&mut self, before: &[Token]) {
        self.go_on();
        let opens = before
            .last()
            .is_some_and(|t| matches!(t, Token::Function(_)));
        if self.tokens.len() + before.len() + 2 > LONGEST {
            return;
        }
        let Some(start) = last_operand(&self.tokens) else {
            self.tokens.extend_from_slice(before);
            return;
        };
        if !opens {
            // What is raised to a power that is one itself needs no brackets, but anything longer does.
            self.enclose_power();
        }
        self.tokens.splice(start..start, before.iter().cloned());
        if opens {
            self.tokens.push(Token::Close);
        } else if is_between(&self.tokens, start) {
            // The numbers would look like one.
            self.tokens
                .insert(start, Token::Operator(Operator::Multiply));
        }
    }

    fn open(&mut self) {
        self.begin();
        let is_after = self.tokens.last().is_some_and(Token::ends_operand);
        if self.is_programmer() && is_after {
            return;
        }
        self.push(Token::Open);
    }

    fn close(&mut self) {
        let has_operand = self.tokens.last().is_some_and(Token::ends_operand);
        if self.done.is_some() || !has_operand {
            return;
        }
        expression::close_bare(&mut self.tokens, &mut self.bare);
        if expression::depth(&self.tokens) > 0 {
            self.push(Token::Close);
        }
    }

    fn constant(&mut self, constant: Constant) {
        self.begin();
        self.push(Token::Constant(constant));
    }

    fn sign(&mut self) {
        self.go_on();
        let programmer = self.look().bits;
        let start = last_operand(&self.tokens);
        // The sign that is there already goes away.
        if let Some(sign) = start.and_then(|s| s.checked_sub(1))
            && self.tokens[sign] == Token::Operator(Operator::Subtract)
            && !is_between(&self.tokens, sign)
        {
            self.tokens.remove(sign);
            return;
        }
        match (self.tokens.last_mut(), start) {
            (Some(Token::Number(literal)), _) => match programmer {
                Some((base, word)) => {
                    let bits = literal.bits(base, word).unwrap_or(0);
                    *literal = Literal::of_bits(word.negate(bits), base, word);
                }
                None => literal.negate(),
            },
            (Some(Token::Value(value)), _) => *value = value.negated(),
            (_, Some(start)) => {
                if self.tokens.len() < LONGEST {
                    self.tokens
                        .insert(start, Token::Operator(Operator::Subtract));
                }
            }
            (_, None) if programmer.is_none() => {
                let mut literal = Literal::new("0");
                literal.negate();
                self.push(Token::Number(literal));
            }
            _ => {}
        }
    }

    fn backspace(&mut self) {
        if self.typed.pop().is_some() {
            return;
        }
        if let Some(done) = self.done.take() {
            // What was wrong can be changed, but a result isn't something that was typed.
            if done.error.is_none() {
                self.start_over();
            }
            return;
        }
        if let Some(Token::Number(literal)) = self.tokens.last_mut() {
            literal.text.pop();
            if !literal.text.is_empty() {
                return;
            }
        }
        self.tokens.pop();
        let count = self.tokens.len();
        self.bare.retain(|at| *at < count);
    }

    fn clear(&mut self) {
        let is_entry = self.clears_entry();
        self.typed.clear();
        if is_entry {
            self.tokens.pop();
            return;
        }
        self.done = None;
        self.start_over();
        self.repeat.clear();
    }

    // Results

    fn equals(&mut self) {
        match &self.done {
            Some(done) if done.error.is_some() => return,
            // The same again, as on a Mac: 2 + 3 = = is 8.
            Some(_) => {
                if self.repeat.is_empty() {
                    return;
                }
                self.tokens.extend_from_slice(&self.repeat);
            }
            None => {
                // 5 + = is 5 + 5.
                match self.value_for_step() {
                    Some(value) => self.tokens.push(value),
                    None => {
                        let count = completed(&self.tokens).len();
                        self.tokens.truncate(count);
                    }
                }
                for _ in 0..expression::depth(&self.tokens) {
                    self.tokens.push(Token::Close);
                }
            }
        }
        if self.tokens.is_empty() {
            return;
        }
        self.bare.clear();
        let step = last_step(&self.tokens).map(<[Token]>::to_vec);
        self.repeat = step.unwrap_or_default();
        let expression = self.look().show(&self.tokens);
        let result = self.evaluate(&self.tokens);
        let is_calculation = !matches!(self.tokens[..], [Token::Number(_) | Token::Value(_)]);
        let error = match result {
            Ok(value) => {
                let shown = self.shown(&value);
                self.tokens = vec![self.token_of(&value)];
                if is_calculation {
                    self.remember(expression.clone(), shown, value);
                }
                None
            }
            Err(error) => Some(error),
        };
        self.done = Some(Done {
            // A number alone was not calculated.
            expression: if is_calculation {
                expression
            } else {
                String::new()
            },
            error,
        });
    }

    /// If there is an operator at the end, what it is worth before that
    fn value_for_step(&self) -> Option<Token> {
        let at = self.tokens.len().checked_sub(1)?;
        let is_step = match self.tokens[at] {
            Token::Operator(o) => !matches!(o, Operator::Power | Operator::Root),
            _ => false,
        };
        let is_whole = expression::depth(&self.tokens) == 0;
        if !is_step || !is_whole || !is_between(&self.tokens, at) {
            return None;
        }
        Some(self.token_of(&self.value()?))
    }

    fn token_of(&self, value: &Decimal) -> Token {
        match self.is_programmer() {
            // What is too large for these is cut off, as always here.
            true => {
                let bits = self.word.keep(value.truncated().to_whole().unwrap_or(0));
                Token::Number(Literal::of_bits(bits, self.base, self.word))
            }
            false => Token::Value(value.clone()),
        }
    }

    fn shown(&self, value: &Decimal) -> String {
        match self.token_of(value) {
            Token::Number(literal) => self.look().literal(&literal),
            _ => self.style.number(value, self.look().most),
        }
    }

    pub fn remember(&mut self, expression: String, shown: String, value: Decimal) {
        self.next += 1;
        self.history.push(Entry {
            id: self.next,
            expression,
            shown,
            value,
        });
        let more = self.history.len().saturating_sub(MOST_ENTRIES);
        self.history.drain(..more);
    }

    /// Put a result here, in the place of the number that is at the end.
    pub fn insert(&mut self, value: &Decimal) {
        self.finish_word(None);
        self.begin();
        if matches!(self.tokens.last(), Some(Token::Number(_) | Token::Value(_))) {
            self.tokens.pop();
        }
        self.push(self.token_of(value));
    }

    fn add_to_memory(&mut self, is_less: bool) {
        let Some(value) = self.value() else {
            return;
        };
        let value = if is_less { value.negated() } else { value };
        let old = self.memory.clone().unwrap_or_else(Decimal::zero);
        if let Ok(sum) = old.plus(&value) {
            self.memory = Some(sum);
        }
        // The next number is a new one.
        if self.done.is_none() && matches!(self.tokens[..], [Token::Number(_) | Token::Value(_)]) {
            self.done = Some(Done {
                expression: String::new(),
                error: None,
            });
            self.repeat.clear();
        }
    }

    fn random(&mut self) {
        // Each of these states has other keys, from the system.
        let number = RandomState::new().build_hasher().finish() % 1_000_000_000_000_000;
        let number = Decimal::from_whole(number.into()).scaled(-15);
        if let Ok(number) = number {
            self.insert(&number);
        }
    }

    // Modes

    pub fn set_mode(&mut self, mode: Mode) {
        if mode == self.mode {
            return;
        }
        self.finish_word(None);
        let was_programmer = self.is_programmer();
        let value = self.value();
        self.mode = mode;
        // Otherwise, everything means the same.
        if was_programmer || self.is_programmer() {
            self.repeat.clear();
            self.done = None;
            self.start_over();
            if let Some(value) = value.filter(|v| !v.is_zero()) {
                self.tokens.push(self.token_of(&value));
                self.done = Some(Done {
                    expression: String::new(),
                    error: None,
                });
            }
        }
    }

    pub fn set_base(&mut self, base: Base) {
        self.convert(base, self.word);
    }

    pub fn set_word(&mut self, word: Word) {
        self.convert(self.base, word);
    }

    /// Write all numbers in another way.
    fn convert(&mut self, base: Base, word: Word) {
        let (old_base, old_word) = (self.base, self.word);
        if self.is_programmer() {
            for token in self.tokens.iter_mut().chain(&mut self.repeat) {
                if let Token::Number(literal) = token {
                    let bits = literal.bits(old_base, old_word).unwrap_or(0);
                    let bits = word.keep(old_word.value(bits));
                    *literal = Literal::of_bits(bits, base, word);
                }
            }
        }
        (self.base, self.word) = (base, word);
    }

    pub fn toggle_bit(&mut self, bit: u32) {
        if !self.is_programmer() || bit >= self.word.bits {
            return;
        }
        let bits = self.bits() ^ (1 << bit);
        self.begin_with_number();
        self.push(Token::Number(Literal::of_bits(bits, self.base, self.word)));
    }

    /// Take away what a new number replaces.
    fn begin_with_number(&mut self) {
        self.begin();
        match self.tokens.last() {
            Some(Token::Number(_)) => {
                self.tokens.pop();
            }
            // Its value has another bit now, so what it was calculated from doesn't count any more.
            Some(token) if token.ends_operand() => self.start_over(),
            _ => {}
        }
    }

    // Names

    /// A letter was typed. `Enter` and so on finish a name.
    fn letter(&mut self, letter: char) {
        self.begin();
        self.typed.push(letter);
        if self.typed.eq_ignore_ascii_case("pi") {
            self.finish_word(None);
        }
        // Nothing is called anything that long.
        if self.typed.len() > 8 {
            self.typed.clear();
        }
    }

    /// `next` is what was typed after it. Returns whether it belongs to the name.
    fn finish_word(&mut self, next: Option<char>) -> bool {
        let typed = std::mem::take(&mut self.typed);
        if typed.is_empty() {
            return false;
        }
        if typed.eq_ignore_ascii_case("e") {
            let is_digit = next.is_some_and(|c| c.is_ascii_digit() || c == '-');
            // 2e5 is 200000, but 2e is two times e.
            if let Some(Token::Number(literal)) = self.tokens.last_mut()
                && is_digit
                && !literal.has_exponent()
            {
                literal.push_exponent();
                if next == Some('-') {
                    literal.negate();
                }
                return next == Some('-');
            }
            self.push(Token::Constant(Constant::E));
        } else if typed.eq_ignore_ascii_case("pi") {
            self.push(Token::Constant(Constant::Pi));
        } else if let Some(function) = Function::by_name(&typed).filter(|f| !f.is_logic()) {
            let count = self.tokens.len();
            self.push(Token::Function(function));
            let is_open = next == Some('(');
            if !is_open && self.tokens.len() > count {
                self.bare.push(self.tokens.len() - 1);
            }
            return is_open;
        }
        false
    }

    /// Whatever is pressed, by the name of the key. Returns whether there is one.
    pub fn press(&mut self, name: &str) -> bool {
        let next = match name {
            "open" => Some('('),
            "subtract" => Some('-'),
            _ => name.chars().next().filter(|c| c.is_ascii_digit()),
        };
        if name != "backspace" && self.finish_word(next) {
            return true;
        }
        let is_second = self.is_second;
        let function = |normal, second| if is_second { second } else { normal };
        let power = Token::Operator(Operator::Power);
        match name {
            "point" if !self.is_programmer() => self.change_number(Literal::push_point),
            "exponent" => self.exponent(),
            "sign" => self.sign(),
            "backspace" => self.backspace(),
            "clear" => self.clear(),
            "equals" => self.equals(),
            "open" => self.open(),
            "close" => self.close(),
            "add" => self.operator(Operator::Add),
            "subtract" => self.operator(Operator::Subtract),
            "multiply" => self.operator(Operator::Multiply),
            "divide" => self.operator(Operator::Divide),
            "power" => self.operator(Operator::Power),
            "root" => self.operator(Operator::Root),
            "modulo" => self.operator(Operator::Modulo),
            "and" => self.operator(Operator::And),
            "or" => self.operator(Operator::Or),
            "xor" => self.operator(Operator::Xor),
            "nand" => self.operator(Operator::Nand),
            "nor" => self.operator(Operator::Nor),
            "shift-left" => self.operator(Operator::ShiftLeft),
            "shift-right" => self.operator(Operator::ShiftRight),
            "percent" => self.after(&[Token::Percent]),
            "factorial" => self.after(&[Token::Factorial]),
            "square" => self.after(&[power, Token::number("2")]),
            "cube" => self.after(&[power, Token::number("3")]),
            "reciprocal" => {
                let mut literal = Literal::new("1");
                literal.negate();
                self.after(&[power, Token::Number(literal)]);
            }
            "exp" => self.around(&[Token::Constant(Constant::E), power]),
            "tens" => {
                let base = if is_second { "2" } else { "10" };
                self.around(&[Token::number(base), power]);
            }
            "sin" => self.around(&[Token::Function(function(Function::Sin, Function::Asin))]),
            "cos" => self.around(&[Token::Function(function(Function::Cos, Function::Acos))]),
            "tan" => self.around(&[Token::Function(function(Function::Tan, Function::Atan))]),
            "sinh" => self.around(&[Token::Function(function(Function::Sinh, Function::Asinh))]),
            "cosh" => self.around(&[Token::Function(function(Function::Cosh, Function::Acosh))]),
            "tanh" => self.around(&[Token::Function(function(Function::Tanh, Function::Atanh))]),
            "ln" => self.around(&[Token::Function(Function::Ln)]),
            "log" => self.around(&[Token::Function(function(Function::Log, Function::Log2))]),
            "sqrt" => self.around(&[Token::Function(Function::Sqrt)]),
            "cbrt" => self.around(&[Token::Function(Function::Cbrt)]),
            "not" => self.around(&[Token::Function(Function::Not)]),
            "rotate-left" => self.around(&[Token::Function(Function::RotateLeft)]),
            "rotate-right" => self.around(&[Token::Function(Function::RotateRight)]),
            "pi" => self.constant(Constant::Pi),
            "e" => self.constant(Constant::E),
            "random" => self.random(),
            "second" => self.is_second = !self.is_second,
            "angle" => {
                self.angle = match self.angle {
                    Angle::Degrees => Angle::Radians,
                    Angle::Radians => Angle::Degrees,
                };
            }
            "memory-clear" => self.memory = None,
            "memory-recall" => {
                if let Some(value) = self.memory.clone() {
                    self.insert(&value);
                }
            }
            "memory-add" => self.add_to_memory(false),
            "memory-subtract" => self.add_to_memory(true),
            _ => return self.digits(name),
        }
        true
    }

    fn digits(&mut self, name: &str) -> bool {
        let is_digits = !name.is_empty() && name.chars().all(|c| self.has_digit(c));
        for digit in name.chars().filter(|_| is_digits) {
            self.digit(digit.to_ascii_uppercase());
        }
        is_digits
    }

    /// The name of the key that a keyboard has for something, if there is one here
    pub fn key_for(&self, key: &str) -> Option<String> {
        let is_programmer = self.is_programmer();
        let mut chars = key.chars();
        let single = chars.next().filter(|_| chars.next().is_none());
        if let Some(digit) = single.filter(|c| self.has_digit(*c)) {
            return Some(digit.to_ascii_uppercase().to_string());
        }
        let name = match key {
            "Enter" | "=" => "equals",
            "Escape" | "Clear" => "clear",
            "Backspace" => "backspace",
            "Delete" => "clear",
            "+" => "add",
            "-" | "−" => "subtract",
            "*" | "×" => "multiply",
            "/" | "÷" => "divide",
            "(" => "open",
            ")" => "close",
            "%" if is_programmer => "modulo",
            "^" if is_programmer => "xor",
            "&" if is_programmer => "and",
            "|" if is_programmer => "or",
            "~" if is_programmer => "not",
            "<" if is_programmer => "shift-left",
            ">" if is_programmer => "shift-right",
            _ if is_programmer => return None,
            "." | "," if key == "." || self.style.point == ',' => "point",
            "%" => "percent",
            "^" => "power",
            "!" => "factorial",
            "²" => "square",
            "³" => "cube",
            "√" => "sqrt",
            "π" => "pi",
            // After a number, as in 1.5E10. A name begins with a small one.
            "E" if self.typed.is_empty()
                && self.done.is_none()
                && matches!(self.tokens.last(), Some(Token::Number(_))) =>
            {
                "exponent"
            }
            _ => return None,
        };
        Some(name.into())
    }

    /// Something was typed on a keyboard that has no key here. Returns whether it means something.
    pub fn type_letter(&mut self, key: &str) -> bool {
        let mut chars = key.chars();
        let (Some(letter), None) = (chars.next(), chars.next()) else {
            return false;
        };
        let is_name = letter.is_ascii_alphabetic() && !self.is_programmer();
        if is_name {
            self.letter(letter);
        }
        is_name
    }

    /// Replace the draft without losing memory, history or mode settings.
    pub(crate) fn replace_expression(&mut self, text: &str) -> bool {
        let Some(tokens) = self.look().read(text) else {
            return false;
        };
        if tokens.is_empty() || tokens.len() > LONGEST {
            return false;
        }
        self.typed.clear();
        self.bare.clear();
        self.done = None;
        self.repeat.clear();
        self.tokens = tokens;
        true
    }

    /// Returns whether it was something to calculate.
    pub fn paste(&mut self, text: &str) -> bool {
        let Some(tokens) = self.look().read(text) else {
            return false;
        };
        self.finish_word(None);
        self.begin();
        // A number takes the place of the one that is there, as one can't be typed after another.
        let is_after = self.tokens.last().is_some_and(Token::ends_operand);
        if is_after && matches!(tokens[0], Token::Number(_)) {
            let start = last_operand(&self.tokens).unwrap_or(0);
            self.tokens.truncate(start);
        }
        if self.tokens.len() + tokens.len() <= LONGEST {
            expression::close_bare(&mut self.tokens, &mut self.bare);
            self.tokens.extend(tokens);
        }
        true
    }

    // What is kept

    /// What is typed, so that it can be read again
    pub fn draft(&self) -> String {
        let look = Look {
            style: Style::PLAIN,
            most: crate::decimal::DIGITS,
            ..self.look()
        };
        look.show(&self.tokens)
    }

    pub fn restore(&mut self, draft: &str) {
        let look = Look {
            style: Style::PLAIN,
            ..self.look()
        };
        let Some(tokens) = look.read(draft) else {
            return;
        };
        let is_result = |l: &Literal| !self.is_programmer() && l.text.len() > MOST_DIGITS + 8;
        let tokens = tokens.into_iter().map(|token| match token {
            // Nobody can have typed that many digits.
            Token::Number(literal) if is_result(&literal) => {
                Token::Value(literal.value().unwrap_or_else(|_| Decimal::zero()))
            }
            token => token,
        });
        self.tokens = tokens.collect();
        self.bare.clear();
        self.done = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A calculator in some mode after pressing keys, with spaces between them
    fn after(mode: Mode, keys: &str) -> Calculator {
        let mut calculator = Calculator::new(Style::default());
        calculator.set_mode(mode);
        press(&mut calculator, keys);
        calculator
    }

    /// Keys of a keyboard, or names of ours
    fn press(calculator: &mut Calculator, keys: &str) {
        for key in keys.split(' ').filter(|k| !k.is_empty()) {
            let is_known = match calculator.key_for(key) {
                Some(name) => calculator.press(&name),
                None if key.len() == 1 => calculator.type_letter(key),
                None => calculator.press(key),
            };
            assert!(is_known, "{key}");
        }
    }

    #[track_caller]
    fn shows(calculator: &Calculator, above: &str, main: &str) {
        let display = calculator.display();
        assert_eq!((&*display.above, &*display.main), (above, main));
    }

    #[track_caller]
    fn regular(keys: &str, above: &str, main: &str) {
        shows(&after(Mode::Regular, keys), above, main);
    }

    #[track_caller]
    fn scientific(keys: &str, above: &str, main: &str) {
        shows(&after(Mode::Scientific, keys), above, main);
    }

    #[test]
    fn typing() {
        regular("", "", "0");
        regular("0 0 7", "", "7");
        regular("1 2 3 4 . 5 0", "", "1,234.50");
        regular(". 5", "", "0.5");
        regular("1 . 2 . 3", "", "1.23");
        regular("5 +", "5 + ", "5");
        regular("5 + 3", "5 + 3", "8");
        regular("5 + 3 * 2", "5 + 3 × 2", "11");
        regular("5 + * 3", "5 × 3", "15");
        regular("5 * - 3", "5 × −3", "−15");
        regular("5 * - + 3", "5 + 3", "8");
        regular("- 5", "−5", "−5");
        regular("* 5", "0 × 5", "0");
        regular("5 / 0", "5 ÷ 0", "…");
        regular("( 1 + 2 ) * 3", "(1 + 2) × 3", "9");
        regular(") 5", "", "5");
        regular("0 0", "", "0");
    }

    #[test]
    fn results() {
        regular("0 . 1 + 0 . 2 =", "0.1 + 0.2 =", "0.3");
        regular("1 / 3 =", "1 ÷ 3 =", "0.3333333333333333");
        regular("1 / 3 = * 3 =", "0.3333333333333333 × 3 =", "1");
        regular("2 + 3 = = =", "8 + 3 =", "11");
        regular("2 * 3 = 4", "", "4");
        regular("2 * 3 = + 4", "6 + 4", "10");
        regular("5 + =", "5 + 5 =", "10");
        regular("5 * - =", "", "5");
        regular("7 =", "", "7");
        regular("7 = 8", "", "8");
        regular("( 2 + 3 =", "(2 + 3) =", "5");
        regular("= =", "", "0");
        let calculator = after(Mode::Regular, "2 + 3 = =");
        let history: Vec<_> = calculator
            .history
            .iter()
            .map(|e| (&*e.expression, &*e.shown))
            .collect();
        assert_eq!(history, [("2 + 3", "5"), ("5 + 3", "8")]);
    }

    #[test]
    fn errors() {
        let mut calculator = after(Mode::Regular, "5 / 0 =");
        shows(&calculator, "5 ÷ 0 =", "Can’t divide by zero");
        assert!(calculator.display().is_error && calculator.history.is_empty());
        assert_eq!(calculator.copied(), None);
        press(&mut calculator, "=");
        shows(&calculator, "5 ÷ 0 =", "Can’t divide by zero");
        press(&mut calculator, "backspace 2 =");
        shows(&calculator, "5 ÷ 2 =", "2.5");
        press(&mut calculator, "/ 0 = 7");
        shows(&calculator, "", "7");
    }

    #[test]
    fn signs_and_percent() {
        regular("5 sign", "", "−5");
        regular("5 sign sign", "", "5");
        regular("sign 5", "", "−5");
        regular("5 + 3 sign", "5 + (−3)", "2");
        regular("- 5 sign", "", "5");
        regular("1 + 2 = sign", "", "−3");
        regular("100 + 1 0 %", "100 + 10%", "110");
        scientific(
            "5 + pi sign =",
            "5 + −π =",
            "1.8584073464102067615373566167205",
        );
        scientific("5 E 3 sign", "", "5e−3");
        scientific("5 E 3 sign sign", "", "5e3");
    }

    #[test]
    fn taking_back() {
        regular("1 2 3 Backspace", "", "12");
        regular("1 Backspace", "", "0");
        regular("1 2 + Backspace", "", "12");
        regular("1 + 2 = Backspace", "", "0");
        scientific("3 0 sin Backspace", "sin(30", "0.5");
        let mut calculator = after(Mode::Regular, "1 2 + 3 4");
        assert!(calculator.clears_entry());
        press(&mut calculator, "Escape");
        shows(&calculator, "12 + ", "12");
        assert!(!calculator.clears_entry());
        press(&mut calculator, "Escape");
        shows(&calculator, "", "0");
    }

    #[test]
    fn functions() {
        scientific("3 0 sin", "sin(30)", "0.5");
        scientific("sin 3 0 )", "sin(30)", "0.5");
        scientific("5 + 3 0 sin =", "5 + sin(30) =", "5.5");
        scientific("1 8 0 sin", "sin(180)", "0");
        scientific("angle pi sin", "sin(π)", "0");
        scientific("9 0 tan =", "tan(90) =", "Undefined");
        scientific("second 0 . 5 sin", "sin⁻¹(0.5)", "30");
        scientific("2 sqrt square", "√(2)²", "2");
        scientific("5 square", "5²", "25");
        scientific("5 square square", "(5²)²", "625");
        scientific(
            "5 square factorial",
            "(5²)!",
            "15,511,210,043,330,985,984,000,000",
        );
        scientific("3 tens", "10³", "1,000");
        scientific("1 0 tens 3", "10¹⁰³", "1e103");
        scientific("second 8 tens", "2⁸", "256");
        scientific("exp 0", "e⁰", "1");
        scientific("4 reciprocal", "4⁻¹", "0.25");
        scientific("0 reciprocal =", "0⁻¹ =", "Can’t divide by zero");
        scientific("3 root 8", "3√8", "2");
        scientific("5 !", "5!", "120");
        scientific("4 0 0 0 ! =", "4,000! =", "Too large");
        scientific("1 sign sqrt =", "√(−1) =", "Not a real number");
        scientific("2 ^ 3 ^ 2", "2^3²", "512");
        scientific(
            "2 pi 3 tens",
            "2π × 10³",
            "6,283.185307179586476925286766559",
        );
    }

    #[test]
    fn names() {
        scientific("s i n ( 3 0 )", "sin(30)", "0.5");
        scientific("s i n 3 0 =", "sin(30) =", "0.5");
        scientific("c o", "co", "0");
        // Only the next factor belongs to it, unless there is a parenthesis.
        scientific("s i n 3 0 + 2 ^ 1 0", "sin(30) + 2¹⁰", "1,024.5");
        scientific("s i n ( 3 0 + 6 0", "sin(30 + 60", "1");
        scientific("sin 3 0 + 6 0", "sin(30 + 60", "1");
        scientific("s q r t 4 ^ 2 * 3", "√(4²) × 3", "12");
        scientific("angle s i n 2 p i + 1", "sin(2π) + 1", "1");
        scientific("s i n 9 0 c o s 0 =", "sin(90)cos(0) =", "1");
        scientific("( s i n 3 0 ) * 2", "(sin(30)) × 2", "1");
        scientific("s q r t - ( 3 - 7 ) + 1", "√(−(3 − 7)) + 1", "3");
        scientific("s i n Backspace 3 0 sin + 1", "sin(30) + 1", "1.5");
        scientific("2 p i", "2π", "6.283185307179586476925286766559");
        scientific("2 e 5", "", "2e5");
        scientific("2 e - 5", "", "2e−5");
        scientific("2 e + 1", "2e + 1", "6.4365636569180904707205749427053");
        scientific("x y z 5", "", "5");
        scientific("s q r t 1 6", "√(16", "4");
        scientific("s i Backspace Backspace 5", "", "5");
    }

    #[test]
    fn memory() {
        let mut calculator = after(Mode::Regular, "5 memory-add 3 memory-add");
        shows(&calculator, "", "3");
        assert_eq!(calculator.memory, Some(8.into()));
        press(&mut calculator, "2 * memory-recall =");
        shows(&calculator, "2 × 8 =", "16");
        press(&mut calculator, "memory-subtract");
        assert_eq!(calculator.memory, Some((-8).into()));
        press(&mut calculator, "memory-clear");
        assert_eq!(calculator.memory, None);
    }

    #[test]
    fn random_numbers() {
        let one = after(Mode::Scientific, "random").value().unwrap();
        let other = after(Mode::Scientific, "random").value().unwrap();
        assert!(one != other && one.is_less(&Decimal::one()) && !one.is_negative());
    }

    #[test]
    fn programs() {
        let mut calculator = after(Mode::Programmer, "2 5 5");
        assert_eq!(calculator.bits(), 255);
        calculator.set_base(Base::Hexadecimal);
        shows(&calculator, "", "FF");
        press(&mut calculator, "& 0 f =");
        shows(&calculator, "FF AND F =", "F");
        press(&mut calculator, "~");
        shows(&calculator, "not(F)", "FFFF FFFF FFFF FFF0");
        press(&mut calculator, "=");
        calculator.set_word(Word {
            bits: 8,
            is_signed: true,
        });
        shows(&calculator, "not(F) =", "F0");
        calculator.set_base(Base::Decimal);
        shows(&calculator, "not(F) =", "−16");
        press(&mut calculator, "1 2 8");
        shows(&calculator, "", "12");
        press(&mut calculator, "sign 8");
        shows(&calculator, "", "−128");
        assert!(calculator.key_for("a").is_none() && !calculator.press("A"));
        press(&mut calculator, "Escape Escape 1 < 3 =");
        shows(&calculator, "1 << 3 =", "8");
        press(&mut calculator, "/ 0 =");
        shows(&calculator, "8 ÷ 0 =", "Can’t divide by zero");
    }

    #[test]
    fn whole_words() {
        let mut calculator = after(Mode::Programmer, "");
        calculator.set_base(Base::Binary);
        for _ in 0..70 {
            calculator.press("1");
        }
        assert_eq!(calculator.bits(), u64::MAX);
        calculator.set_base(Base::Decimal);
        shows(&calculator, "", "−1");
    }

    #[test]
    fn single_bits() {
        let mut calculator = after(Mode::Programmer, "5 + 1");
        calculator.toggle_bit(1);
        shows(&calculator, "5 + 3", "3");
        press(&mut calculator, "=");
        calculator.toggle_bit(63);
        assert_eq!(calculator.bits(), (1 << 63) | 8);
        shows(&calculator, "", "−9,223,372,036,854,775,800");
        calculator.set_word(Word {
            bits: 8,
            is_signed: false,
        });
        shows(&calculator, "", "8");
        calculator.toggle_bit(8);
        shows(&calculator, "", "8");
        press(&mut calculator, "* 2 +");
        calculator.toggle_bit(0);
        shows(&calculator, "8 × 2 + 17", "17");
    }

    #[test]
    fn other_modes() {
        let mut calculator = after(Mode::Regular, "1 0 0 . 7 + 1");
        calculator.set_mode(Mode::Scientific);
        shows(&calculator, "100.7 + 1", "101.7");
        calculator.set_mode(Mode::Programmer);
        shows(&calculator, "", "101");
        calculator.set_base(Base::Hexadecimal);
        shows(&calculator, "", "65");
        calculator.set_mode(Mode::Regular);
        shows(&calculator, "", "101");
        press(&mut calculator, "5");
        shows(&calculator, "", "5");
    }

    #[test]
    fn pasting() {
        let mut calculator = after(Mode::Regular, "2 *");
        assert!(calculator.paste("1,000.5"));
        shows(&calculator, "2 × 1,000.5", "2,001");
        assert!(calculator.paste("7"));
        shows(&calculator, "2 × 7", "14");
        assert!(!calculator.paste("nothing"));
        shows(&calculator, "2 × 7", "14");
        press(&mut calculator, "=");
        assert!(calculator.paste("(1 + 2) * 3 = 9"));
        shows(&calculator, "(1 + 2) × 3", "9");
        assert_eq!(calculator.copied_all().as_deref(), Some("(1 + 2) × 3 = 9"));
        let calculator = after(Mode::Regular, "1 2 3 4 sign");
        assert_eq!(calculator.copied().as_deref(), Some("-1234"));
    }

    #[test]
    fn from_the_tape() {
        let mut calculator = after(Mode::Regular, "1 / 3 = 5 + 1");
        let value = calculator.history[0].value.clone();
        calculator.insert(&value);
        press(&mut calculator, "* 3 =");
        shows(&calculator, "5 + 0.3333333333333333 × 3 =", "6");
        for i in 0..MOST_ENTRIES + 5 {
            calculator.remember(i.to_string(), i.to_string(), Decimal::zero());
        }
        assert_eq!(calculator.history.len(), MOST_ENTRIES);
        assert_eq!(calculator.history[0].expression, "5");
    }

    #[test]
    fn after_a_crash() {
        for (mode, keys) in [
            (Mode::Regular, "1 / 3 = + 2 . 5"),
            (Mode::Scientific, "2 * 3 0 sin + 4 !"),
            (Mode::Programmer, "2 5 5 & ( 7 + 1"),
        ] {
            let old = after(mode, keys);
            let mut new = after(mode, "");
            new.restore(&old.draft());
            let (old, new) = (old.display(), new.display());
            assert_eq!((old.above, old.main), (new.above, new.main));
        }
    }

    /// One can hold a key for as long as one wants.
    #[test]
    fn too_much() {
        let mut calculator = after(Mode::Scientific, "2");
        for _ in 0..1000 {
            press(&mut calculator, "sin ( + 9 ^ !");
        }
        press(&mut calculator, "=");
        assert!(calculator.tokens.len() <= LONGEST * 2);
    }
}
