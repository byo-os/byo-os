//! What is still there the next time: the paper tape, the memory, and how it was set.

#[cfg(feature = "desktop")]
use std::path::PathBuf;

use crate::calculator::{Calculator, Mode};
use crate::decimal::Decimal;
use crate::functions::Angle;
use crate::word::{Base, Word};

#[cfg(feature = "desktop")]
pub fn path() -> PathBuf {
    byo_kit::folders::data().join("byo-os/calculator/calculator.txt")
}

/// One setting or result per line
pub fn write(calculator: &Calculator, has_tape: bool) -> String {
    let word = calculator.word;
    let mut text = format!(
        "mode {}\nangle {}\nbase {}\nbits {}\nsigned {}\ntape {has_tape}\n",
        calculator.mode.name(),
        match calculator.angle {
            Angle::Degrees => "degrees",
            Angle::Radians => "radians",
        },
        calculator.base.name(),
        word.bits,
        word.is_signed,
    );
    if let Some(memory) = &calculator.memory {
        text += &format!("memory {}\n", memory.plain());
    }
    for entry in &calculator.history {
        let value = entry.value.plain();
        text += &format!("result {value}\t{}\t{}\n", entry.shown, entry.expression);
    }
    text
}

/// Lines that can't be read are left out. Returns whether to show the tape.
pub fn read(text: &str, calculator: &mut Calculator) -> bool {
    let mut has_tape = false;
    for (name, value) in text.lines().filter_map(|l| l.split_once(' ')) {
        match name {
            "mode" => {
                if let Some(mode) = Mode::by_name(value) {
                    calculator.set_mode(mode);
                }
            }
            "angle" => {
                calculator.angle = match value {
                    "radians" => Angle::Radians,
                    _ => Angle::Degrees,
                };
            }
            "base" => calculator.set_base(Base::by_name(value).unwrap_or_default()),
            "bits" => {
                if let Some(bits) = value.parse().ok().filter(|b| [8, 16, 32, 64].contains(b)) {
                    let word = calculator.word;
                    calculator.set_word(Word { bits, ..word });
                }
            }
            "signed" => {
                let word = calculator.word;
                let is_signed = value == "true";
                calculator.set_word(Word { is_signed, ..word });
            }
            "tape" => has_tape = value == "true",
            "memory" => calculator.memory = Decimal::parse(value).ok(),
            "result" => {
                let mut parts = value.splitn(3, '\t');
                if let (Some(value), Some(shown), Some(expression)) =
                    (parts.next(), parts.next(), parts.next())
                    && let Ok(value) = Decimal::parse(value)
                {
                    calculator.remember(expression.into(), shown.into(), value);
                }
            }
            _ => {}
        }
    }
    has_tape
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format::Style;

    #[test]
    fn there_and_back() {
        let mut old = Calculator::new(Style::default());
        old.set_mode(Mode::Programmer);
        old.angle = Angle::Radians;
        old.set_base(Base::Octal);
        old.set_word(Word {
            bits: 16,
            is_signed: false,
        });
        old.memory = Some(Decimal::parse("-1.5").unwrap());
        old.remember("1 + 2".into(), "3".into(), 3.into());
        let text = write(&old, true);

        let mut new = Calculator::new(Style::default());
        assert!(read(&text, &mut new));
        assert_eq!(write(&new, true), text);
        assert_eq!(new.history, old.history);

        assert!(!read("bits 7\nresult x\nwhat\nmode none\n", &mut new));
        assert_eq!((new.word.bits, new.mode), (16, Mode::Programmer));
    }
}
