//! Which keys there are in each mode, and where.

use crate::calculator::{Calculator, Mode};
use crate::format::angle_name;
use crate::word::Base;

/// How a key looks
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Digits, and what is as large
    Digit,
    /// What stands between numbers, in the accent color
    Operator,
    /// Functions, with smaller text
    Function,
    /// Those of the memory, without a background
    Quiet,
}

/// A name, as [`Calculator::press`] knows it, and what is on the key
pub type Key = (&'static str, &'static str, Kind);

const fn digit(name: &'static str) -> Key {
    (name, name, Kind::Digit)
}

const fn large(name: &'static str, label: &'static str) -> Key {
    (name, label, Kind::Digit)
}

const fn operator(name: &'static str, label: &'static str) -> Key {
    (name, label, Kind::Operator)
}

const fn function(name: &'static str, label: &'static str) -> Key {
    (name, label, Kind::Function)
}

const fn quiet(name: &'static str, label: &'static str) -> Key {
    (name, label, Kind::Quiet)
}

const REGULAR: &[&[Key]] = &[
    &[
        quiet("memory-clear", "MC"),
        quiet("memory-recall", "MR"),
        quiet("memory-add", "M+"),
        quiet("memory-subtract", "M−"),
    ],
    &[
        large("clear", "AC"),
        large("backspace", "⌫"),
        large("percent", "%"),
        operator("divide", "÷"),
    ],
    &[
        digit("7"),
        digit("8"),
        digit("9"),
        operator("multiply", "×"),
    ],
    &[
        digit("4"),
        digit("5"),
        digit("6"),
        operator("subtract", "−"),
    ],
    &[digit("1"), digit("2"), digit("3"), operator("add", "+")],
    &[
        large("sign", "±"),
        digit("0"),
        large("point", "."),
        operator("equals", "="),
    ],
];

const SCIENTIFIC: &[&[Key]] = &[
    &[
        function("open", "("),
        function("close", ")"),
        quiet("memory-clear", "MC"),
        quiet("memory-add", "M+"),
        quiet("memory-subtract", "M−"),
        quiet("memory-recall", "MR"),
        large("clear", "AC"),
        large("backspace", "⌫"),
        large("percent", "%"),
        operator("divide", "÷"),
    ],
    &[
        function("second", "2nd"),
        function("square", "x²"),
        function("cube", "x³"),
        function("power", "xʸ"),
        function("exp", "eˣ"),
        function("tens", "10ˣ"),
        digit("7"),
        digit("8"),
        digit("9"),
        operator("multiply", "×"),
    ],
    &[
        function("reciprocal", "1/x"),
        function("sqrt", "√x"),
        function("cbrt", "³√x"),
        function("root", "ʸ√x"),
        function("ln", "ln"),
        function("log", "log"),
        digit("4"),
        digit("5"),
        digit("6"),
        operator("subtract", "−"),
    ],
    &[
        function("factorial", "x!"),
        function("sin", "sin"),
        function("cos", "cos"),
        function("tan", "tan"),
        function("e", "e"),
        function("exponent", "EE"),
        digit("1"),
        digit("2"),
        digit("3"),
        operator("add", "+"),
    ],
    &[
        function("random", "Rand"),
        function("sinh", "sinh"),
        function("cosh", "cosh"),
        function("tanh", "tanh"),
        function("pi", "π"),
        function("angle", "Deg"),
        large("sign", "±"),
        digit("0"),
        large("point", "."),
        operator("equals", "="),
    ],
];

const PROGRAMMER: &[&[Key]] = &[
    &[
        function("and", "AND"),
        function("or", "OR"),
        function("xor", "XOR"),
        function("open", "("),
        function("close", ")"),
        large("clear", "AC"),
        large("backspace", "⌫"),
    ],
    &[
        function("nand", "NAND"),
        function("nor", "NOR"),
        function("not", "NOT"),
        quiet("memory-clear", "MC"),
        quiet("memory-recall", "MR"),
        quiet("memory-add", "M+"),
        quiet("memory-subtract", "M−"),
    ],
    &[
        function("shift-left", "<<"),
        function("shift-right", ">>"),
        digit("A"),
        digit("7"),
        digit("8"),
        digit("9"),
        operator("divide", "÷"),
    ],
    &[
        function("rotate-left", "RoL"),
        function("rotate-right", "RoR"),
        digit("B"),
        digit("4"),
        digit("5"),
        digit("6"),
        operator("multiply", "×"),
    ],
    &[
        function("modulo", "mod"),
        function("sign", "±"),
        digit("C"),
        digit("1"),
        digit("2"),
        digit("3"),
        operator("subtract", "−"),
    ],
    &[
        digit("D"),
        digit("E"),
        digit("F"),
        digit("0"),
        digit("00"),
        operator("equals", "="),
        operator("add", "+"),
    ],
];

pub fn of(mode: Mode) -> &'static [&'static [Key]] {
    match mode {
        Mode::Regular => REGULAR,
        Mode::Scientific => SCIENTIFIC,
        Mode::Programmer => PROGRAMMER,
    }
}

/// What is on a key right now
pub fn label(calculator: &Calculator, key: Key) -> String {
    let (name, label, _) = key;
    match name {
        "clear" if calculator.clears_entry() => "C".into(),
        "point" => calculator.style.point.into(),
        "angle" => angle_name(calculator.angle).into(),
        "sin" | "cos" | "tan" | "sinh" | "cosh" | "tanh" if calculator.is_second => {
            format!("{label}⁻¹")
        }
        "log" if calculator.is_second => "log₂".into(),
        "tens" if calculator.is_second => "2ˣ".into(),
        _ => label.into(),
    }
}

pub fn is_disabled(calculator: &Calculator, key: Key) -> bool {
    match key.0 {
        "memory-clear" | "memory-recall" => calculator.memory.is_none(),
        name if key.2 == Kind::Digit && calculator.mode == Mode::Programmer => {
            let is_digit = name.chars().all(|c| Base::Hexadecimal.has(c));
            is_digit && !name.chars().all(|c| calculator.has_digit(c))
        }
        _ => false,
    }
}
