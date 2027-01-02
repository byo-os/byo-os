//! Dates, numbers and money in Mongolian in its own script.
//!
//! CLDR has nothing for Inner Mongolia, and for Mongolia what was typed by what letters look like, with mistakes. So these are ours: for Inner Mongolia as
//! in openKylin, with months and days as numbers, and for Mongolia the days as in CLDR, with their spelling corrected. Nobody who reads the script has checked them
//! yet. Endings come after U+180E, see `assets/locale/glossary/mn-Mong.toml`.

use super::dates::Language;

const MONTHS: &[&str] = &[
    "1 ᠰᠠᠷ\u{180e}ᠠ",
    "2 ᠰᠠᠷ\u{180e}ᠠ",
    "3 ᠰᠠᠷ\u{180e}ᠠ",
    "4 ᠰᠠᠷ\u{180e}ᠠ",
    "5 ᠰᠠᠷ\u{180e}ᠠ",
    "6 ᠰᠠᠷ\u{180e}ᠠ",
    "7 ᠰᠠᠷ\u{180e}ᠠ",
    "8 ᠰᠠᠷ\u{180e}ᠠ",
    "9 ᠰᠠᠷ\u{180e}ᠠ",
    "10 ᠰᠠᠷ\u{180e}ᠠ",
    "11 ᠰᠠᠷ\u{180e}ᠠ",
    "12 ᠰᠠᠷ\u{180e}ᠠ",
];

const USUAL: Language = Language {
    code: "mn-Mong",
    months: MONTHS,
    short_months: MONTHS,
    lone_months: MONTHS,
    lone_short_months: MONTHS,
    days: DAYS,
    short_days: DAYS,
    lone_days: DAYS,
    letters: &["1", "2", "3", "4", "5", "6", "ᠡᠳᠦᠷ"],
    halves: &[
        "ᠦᠳᠡ\u{180e}ᠶᠢᠨ ᠡᠮᠦᠨ\u{180e}ᠡ",
        "ᠦᠳᠡ\u{180e}ᠶᠢᠨ ᠬᠣᠢᠨ\u{180e}ᠠ",
    ],
    patterns: &[
        "y 'ᠣᠨ\u{180e}ᠤ' MMMM'\u{180e}ᠶᠢᠨ' d᠂ EEEE",
        "MMMM'\u{180e}ᠶᠢᠨ' d᠂ EEEE",
        "y 'ᠣᠨ\u{180e}ᠤ' MMM'\u{180e}ᠶᠢᠨ' d᠂ E",
        "MMM'\u{180e}ᠶᠢᠨ' d᠂ E",
        "y 'ᠣᠨ\u{180e}ᠤ' MMMM'\u{180e}ᠶᠢᠨ' d",
        "y 'ᠣᠨ\u{180e}ᠤ' MMM'\u{180e}ᠶᠢᠨ' d",
        "MMMM'\u{180e}ᠶᠢᠨ' d",
        "MMM'\u{180e}ᠶᠢᠨ' d",
        "y 'ᠣᠨ\u{180e}ᠤ' MMMM",
        "y 'ᠣᠨ\u{180e}ᠤ' MMM",
        "d᠂ E",
        "HH:mm:ss",
        "HH:mm",
        "HH 'ᠴᠠᠭ'",
        "h:mm:ss a",
        "h:mm a",
        "h 'ᠴᠠᠭ' a",
    ],
    at: "{1} {0}",
    short_date: "y.MM.dd",
    point: ".",
    thousands: ",",
    least: 4,
    percent: "#,##0%",
    money: "¤#,##0.00",
    signs: &[
        ("AUD", "A$"),
        ("BRL", "R$"),
        ("CAD", "CA$"),
        ("CNY", "¥"),
        ("EUR", "€"),
        ("GBP", "£"),
        ("HKD", "HK$"),
        ("ILS", "₪"),
        ("INR", "₹"),
        ("JPY", "JP¥"),
        ("KRW", "₩"),
        ("MNT", "₮"),
        ("MXN", "MX$"),
        ("NZD", "NZ$"),
        ("THB", "฿"),
        ("TWD", "NT$"),
        ("USD", "US$"),
        ("VND", "₫"),
    ],
};

/// The days of the week are numbers, and Sunday is only “day”.
const DAYS: &[&str] = &[
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠨᠢᠭᠡᠨ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠬᠣᠶᠠᠷ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠭᠤᠷᠪᠠᠨ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠳᠥᠷᠪᠡᠨ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠲᠠᠪᠤᠨ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠵᠢᠷᠭᠤᠭᠠᠨ",
    "ᠭᠠᠷᠠᠭ\u{180e}ᠤᠨ ᠡᠳᠦᠷ",
];

const DAYS_IN_MONGOLIA: &[&str] = &[
    "ᠳᠠᠸᠠ",
    "ᠮᠢᠭᠮᠠᠷ",
    "ᡀᠠᠭᠪᠠ",
    "ᠫᠦᠷᠪᠦ",
    "ᠪᠠᠰᠠᠩ",
    "ᠪᠢᠮᠪᠠ",
    "ᠨᠢᠮ\u{180e}ᠠ",
];

const SHORT_DAYS_IN_MONGOLIA: &[&str] = &["ᠳᠠ", "ᠮᠢᠭ", "ᡀᠠ", "ᠫᠦᠷ", "ᠪᠠ", "ᠪᠢᠮ", "ᠨᠢ"];

pub static LANGUAGES: [Language; 2] = [
    USUAL,
    Language {
        code: "mn-Mong-MN",
        days: DAYS_IN_MONGOLIA,
        short_days: SHORT_DAYS_IN_MONGOLIA,
        lone_days: DAYS_IN_MONGOLIA,
        letters: SHORT_DAYS_IN_MONGOLIA,
        ..USUAL
    },
];
