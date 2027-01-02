//! Dates and times in a language, in the forms that Unicode's CLDR has for it.

use std::fmt::Write;

use jiff::fmt::strtime::BrokenDownTime;

use super::cldr::{LANGUAGES, USUAL};
use super::{closest, mongolian};

/// What CLDR says about a language. Everything about months begins with January, and about days with Monday.
pub struct Language {
    pub code: &'static str,
    /// As they are in a date. Some languages have another form for that.
    pub months: &'static [&'static str],
    pub short_months: &'static [&'static str],
    /// As they are alone, such as above a calendar
    pub lone_months: &'static [&'static str],
    pub lone_short_months: &'static [&'static str],
    pub days: &'static [&'static str],
    pub short_days: &'static [&'static str],
    pub lone_days: &'static [&'static str],
    /// One letter or so, for the columns of a calendar
    pub letters: &'static [&'static str],
    /// AM and PM
    pub halves: &'static [&'static str],
    /// One for each of [`USUAL`]
    pub patterns: &'static [&'static str],
    /// Between a date (`{1}`) and a time (`{0}`)
    pub at: &'static str,
    /// Only with numbers
    pub short_date: &'static str,
    pub point: &'static str,
    pub thousands: &'static str,
    /// How many digits a number has at least if it has separators
    pub least: usize,
    pub percent: &'static str,
    pub money: &'static str,
    /// The currencies that have a sign
    pub signs: &'static [(&'static str, &'static str)],
}

fn all() -> impl Iterator<Item = &'static Language> + Clone {
    LANGUAGES.iter().chain(&mongolian::LANGUAGES)
}

/// The one that fits best, or that of English
pub fn language(code: &str) -> &'static Language {
    let found = closest(code, all().map(|l| l.code)).unwrap_or("en");
    all().find(|l| l.code == found).expect("English is there")
}

impl Language {
    /// A date in the usual form of `strftime`, as far as it is known, with what is between the parts as it is
    pub fn write(&self, usual: &str, time: &BrokenDownTime) -> String {
        // The menu bar has no comma there in English, but each language has an order and signs of its own.
        let usual = &*usual.replace("%a %-d %b", "%a, %-d %b");
        // A date and a time together aren't the same everywhere.
        if let Some(start) = ["%H", "%-I"].iter().filter_map(|t| usual.find(t)).min() {
            let (date, clock) = usual.split_at(start);
            let without = date
                .strip_suffix(" at ")
                .or_else(|| date.strip_suffix(", "));
            let without = without.or_else(|| date.strip_suffix(' '));
            if let Some(date) = without.filter(|d| USUAL.contains(d)) {
                let (date, clock) = (self.write(date, time), self.write(clock, time));
                let joined = self.at.replace("{1}", &date).replace("{0}", &clock);
                return joined.replace('\'', "");
            }
        }
        let mut out = String::new();
        let mut rest = usual;
        while let Some(c) = rest.chars().next() {
            let known = USUAL.iter().position(|u| rest.starts_with(u));
            let single = ["%A", "%a", "%B", "%b"]
                .into_iter()
                .find(|s| rest.starts_with(s));
            if let Some(i) = known {
                self.fill(self.patterns[i], time, &mut out);
                rest = &rest[USUAL[i].len()..];
            } else if let Some(single) = single {
                let letters = match single {
                    "%A" => "cccc",
                    "%a" => "ccc",
                    "%B" => "LLLL",
                    _ => "LLL",
                };
                self.fill(letters, time, &mut out);
                rest = &rest[single.len()..];
            } else if c == '%' {
                let end = rest
                    .char_indices()
                    .skip(1)
                    .find(|(_, c)| c.is_ascii_alphabetic() || *c == '%');
                let end = end.map_or(rest.len(), |(i, c)| i + c.len_utf8());
                // Nobody can know what a wrong one means.
                let _ = match time.to_string(&rest[..end]) {
                    Ok(text) => write!(out, "{text}"),
                    Err(_) => write!(out, "{}", &rest[..end]),
                };
                rest = &rest[end..];
            } else {
                out.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
        out
    }

    /// A pattern of CLDR, such as `d 'de' MMMM`
    pub fn fill(&self, pattern: &str, time: &BrokenDownTime, out: &mut String) {
        let mut chars = pattern.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '\'' {
                if chars.next_if_eq(&'\'').is_some() {
                    out.push('\'');
                    continue;
                }
                out.extend(chars.by_ref().take_while(|c| *c != '\''));
                continue;
            }
            if !c.is_ascii_alphabetic() {
                out.push(c);
                continue;
            }
            let mut length = 1;
            while chars.next_if_eq(&c).is_some() {
                length += 1;
            }
            let month = usize::try_from(time.month().unwrap_or(1) - 1).unwrap_or(0);
            let day = time.to_date().ok().map(|d| d.weekday()).or(time.weekday());
            let day = day.map_or(0, |d| d.to_monday_zero_offset());
            let day = usize::try_from(day).unwrap_or(0);
            let hour = i32::from(time.hour().unwrap_or(0));
            let number = match (c, length) {
                ('y', 2) => i32::from(time.year().unwrap_or(0)) % 100,
                ('y', _) => i32::from(time.year().unwrap_or(0)),
                ('M' | 'L', 1 | 2) => month as i32 + 1,
                ('d', _) => i32::from(time.day().unwrap_or(1)),
                ('H', _) => hour,
                ('h', _) => (hour + 11) % 12 + 1,
                ('K', _) => hour % 12,
                ('m', _) => i32::from(time.minute().unwrap_or(0)),
                ('s', _) => i32::from(time.second().unwrap_or(0)),
                _ => {
                    let names = match (c, length) {
                        ('M', 3) => self.short_months[month],
                        ('M', _) => self.months[month],
                        ('L', 3) => self.lone_short_months[month],
                        ('L', _) => self.lone_months[month],
                        ('E', 4) => self.days[day],
                        ('E', _) => self.short_days[day],
                        ('c', 4) => self.lone_days[day],
                        ('c', _) => self.short_days[day],
                        ('a' | 'b' | 'B', _) => self.halves[usize::from(hour >= 12)],
                        _ => "",
                    };
                    out.push_str(names);
                    continue;
                }
            };
            let _ = write!(out, "{number:0length$}");
        }
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    fn of(code: &str, usual: &str) -> String {
        let time = date(2026, 12, 27).at(14, 5, 9, 0);
        language(code).write(usual, &time.into())
    }

    #[test]
    fn dates() {
        let usual = "%-d %B %Y";
        assert_eq!(of("pt-BR", usual), "27 de dezembro de 2026");
        assert_eq!(of("de", usual), "27. Dezember 2026");
        assert_eq!(of("ja", usual), "2026年12月27日");
        assert_eq!(of("pl", usual), "27 grudnia 2026");
        assert_eq!(of("pl", "%B %Y"), "grudzień 2026");
        assert_eq!(of("he", "%A, %-d %B"), "יום ראשון, 27 בדצמבר");
        assert_eq!(of("fr", "%a, %-d %b"), "dim. 27 déc.");
        // As in the menu bar
        let bar = "%a %-d %b  %H:%M";
        assert_eq!(of("ja", bar), "12月27日(日)  14:05");
        assert_eq!(of("zh-Hans", bar), "12月27日周日  14:05");
        assert_eq!(of("ko", bar), "12월 27일 (일)  14:05");
        assert_eq!(of("de", bar), "So., 27. Dez.  14:05");
        assert_eq!(of("nl-BE", "%A"), "zondag");
        // Not those in Cyrillic
        let day = "2026 ᠣᠨ\u{180e}ᠤ 12 ᠰᠠᠷ\u{180e}ᠠ\u{180e}ᠶᠢᠨ 27";
        assert_eq!(of("mn-Mong-CN", usual), day);
        let day = "12 ᠰᠠᠷ\u{180e}ᠠ\u{180e}ᠶᠢᠨ 27᠂ ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠡᠳᠦᠷ  14:05";
        assert_eq!(of("mn-Mong", bar), day);
        assert_eq!(of("mn-Mong", "%A"), "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠡᠳᠦᠷ");
        assert_eq!(of("mn-Mong-MN", "%A"), "ᠨᠢᠮ\u{180e}ᠠ");
        assert_eq!(of("xx", "%-d %b"), "Dec 27");
    }

    #[test]
    fn with_times() {
        let usual = "%-d %B %Y at %H:%M";
        assert_eq!(of("de", usual), "27. Dezember 2026 um 14:05");
        assert_eq!(of("fr", usual), "27 décembre 2026 à 14:05");
        assert_eq!(of("ja", "%-d %b, %H:%M"), "12月27日 14:05");
        assert_eq!(of("zh-Hant", "%-I:%M %p"), "下午2:05");
        assert_eq!(of("ja", "%-I:%M:%S %p"), "午後2:05:09");
        assert_eq!(of("de", "[%H:%M] %Y-%m-%d %"), "[14:05] 2026-12-27 %");
    }

    #[test]
    fn all_are_complete() {
        for l in all() {
            for months in [l.months, l.short_months, l.lone_months, l.lone_short_months] {
                assert_eq!(months.len(), 12, "{}", l.code);
            }
            for days in [l.days, l.short_days, l.lone_days, l.letters] {
                assert_eq!(days.len(), 7, "{}", l.code);
            }
            assert_eq!(l.patterns.len(), USUAL.len(), "{}", l.code);
            for usual in USUAL {
                let text = of(l.code, usual);
                assert!(
                    !text.is_empty() && !text.contains('%'),
                    "{}: {text}",
                    l.code
                );
            }
        }
    }
}
