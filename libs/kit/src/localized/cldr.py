#!/usr/bin/env python3
"""Make cldr.rs, with the names of months, the patterns of dates and so on, from the data of Unicode.

    npm pack cldr-dates-full@49.1.0 cldr-numbers-full@49.1.0 cldr-localenames-full@49.1.0     (and unpack each one into a folder)
    python3 libs/kit/src/localized/cldr.py <folder with all> > libs/kit/src/localized/cldr.rs

The names of languages, countries and currencies go to assets/locale/names.

To add a language, add it to LANGUAGES, and run this again.
"""
import glob
import json
import os
import sys

LANGUAGES = {
    "ar": "ar", "de": "de", "en": "en", "en-GB": "en-GB", "es": "es", "es-419": "es-419", "fa": "fa", "fr": "fr", "he": "he",
    "hi": "hi", "id": "id", "it": "it", "ja": "ja", "ko": "ko", "mn": "mn", "nl": "nl", "pl": "pl", "pt-BR": "pt", "pt-PT": "pt-PT",
    "ru": "ru", "sv": "sv", "th": "th", "tr": "tr", "uk": "uk", "vi": "vi", "zh-Hans": "zh-Hans", "zh-Hant": "zh-Hant",
}
# What programs ask for, in the form of `strftime`, and what it is called in CLDR. The longest come first.
PATTERNS = [
    ("%A, %-d %B %Y", "yMMMMEEEEd"), ("%A, %-d %B", "MMMMEEEEd"), ("%a, %-d %b %Y", "yMMMEd"), ("%a, %-d %b", "MMMEd"),
    ("%-d %B %Y", "yMMMMd"), ("%-d %b %Y", "yMMMd"), ("%-d %B", "MMMMd"), ("%-d %b", "MMMd"), ("%B %Y", "yMMMM"),
    ("%b %Y", "yMMM"), ("%a %-d", "Ed"), ("%H:%M:%S", "Hms"), ("%H:%M", "Hm"), ("%H", "H"),
    ("%-I:%M:%S %p", "hms"), ("%-I:%M %p", "hm"), ("%-I %p", "h"),
]
CURRENCIES = "AED ARS AUD BRL CAD CHF CLP CNY COP CZK DKK EGP EUR GBP HKD HUF IDR ILS INR IRR JPY KRW MNT MXN MYR NOK NZD PHP PLN RUB SAR SEK SGD THB TRY TWD UAH USD VND ZAR".split()
WEEK = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]


def text(value):
    escaped = value.replace("\\", "\\\\").replace('"', '\\"')
    return '"' + "".join(f"\\u{{{ord(c):x}}}" if ord(c) in (0xA0, 0x202F, 0x200E, 0x200F, 0x61C, 0x2009) else c for c in escaped) + '"'


def many(values):
    return "&[" + ", ".join(text(v) for v in values) + "]"


# Languages whose names without a region aren't enough
VARIANTS = ["en-GB", "en-US", "es-419", "es-ES", "fr-CA", "pt-BR", "pt-PT", "zh-Hans", "zh-Hant"]


def write_names(read):
    """`l pt Portuguese`, `c BR Brazil`, `m EUR Euro`, without what is only historic"""
    folder = f"{os.path.dirname(os.path.abspath(__file__))}/../../../../assets/locale/names"
    os.makedirs(folder, exist_ok=True)
    for code, locale in LANGUAGES.items():
        shown = read("localenames", locale, "languages")["localeDisplayNames"]["languages"]
        lines = [f"l {c} {n}" for c, n in shown.items() if len(c) in (2, 3) and c not in ("mul", "zxx", "und") or c in VARIANTS]
        lands = read("localenames", locale, "territories")["localeDisplayNames"]["territories"]
        lands.update({c[:2]: n for c, n in lands.items() if c.endswith("-alt-short") and c[:2] in ("HK", "MO", "PS", "MM")})
        skipped = ("EU", "EZ", "UN", "XA", "XB", "ZZ", "QO")
        lines += [f"c {c} {n}" for c, n in lands.items() if len(c) == 2 and c.isalpha() and c not in skipped]
        money = read("numbers", locale, "currencies")["numbers"]["currencies"]
        lines += [f"m {c} {money[c]['displayName']}" for c in CURRENCIES if c in money]
        with open(f"{folder}/{code}.txt", "w", encoding="utf-8") as file:
            file.write("# From Unicode CLDR 49.1 (Unicode License v3), made by cldr.py\n" + "\n".join(lines) + "\n")


def main():
    def read(package, locale, name):
        path = glob.glob(f"{sys.argv[1]}/cldr-{package}-full*/package/main/{locale}/{name}.json")[0]
        return json.load(open(path, encoding="utf-8"))["main"][locale]

    write_names(read)
    print("// Made by cldr.py, from the data of Unicode CLDR 49.1 (Unicode License v3). Don't change it by hand.\n")
    print("use super::dates::Language;\n")
    print("/// The forms for `strftime` that are known, the longest first")
    print("pub const USUAL: [&str; %d] = %s;\n" % (len(PATTERNS), many(p for p, _ in PATTERNS)[1:]))
    print("pub static LANGUAGES: [Language; %d] = [" % len(LANGUAGES))
    for code, locale in LANGUAGES.items():
        gregorian = read("dates", locale, "ca-gregorian")["dates"]["calendars"]["gregorian"]
        numbers = read("numbers", locale, "numbers")["numbers"]
        # With the digits that are in most programs
        system = "arabext" if code == "fa" else "latn"
        symbols = numbers[f"symbols-numberSystem-{system}"]
        known = gregorian["dateTimeFormats"]["availableFormats"]
        full = gregorian["dateFormats"]["full"]

        def pattern(skeleton):
            if skeleton == "yMMMMEEEEd":
                return known.get(skeleton, full)
            if skeleton in known:
                return known[skeleton]
            if skeleton == "MMMMEEEEd":
                found = known.get("MMMMEd") or known["MMMEd"].replace("MMM", "MMMM")
                return found.replace("ccc", "cccc") if "ccc" in found else found.replace("E", "EEEE", 1).replace("EEEEEE", "EEEE")
            if skeleton == "yMMMMd":
                return gregorian["dateFormats"]["long"]
            raise KeyError(f"{code}: {skeleton}")

        months, days = gregorian["months"], gregorian["days"]
        periods = gregorian["dayPeriods"]["format"]["abbreviated"]
        at = gregorian.get("dateTimeFormats-atTime", {}).get("standard", {}).get("long") or gregorian["dateTimeFormats"]["long"]
        money = numbers[f"currencyFormats-numberSystem-{system}"]["standard"]
        percent = numbers[f"percentFormats-numberSystem-{system}"]["standard"]
        names = read("numbers", locale, "currencies")["numbers"]["currencies"]
        signs = [(c, names[c].get("symbol", c)) for c in CURRENCIES]
        twelve = lambda of: [of[str(i)] for i in range(1, 13)]
        seven = lambda of: [of[d] for d in WEEK]
        print("    Language {")
        fields = {
            "code": text(code),
            "months": many(twelve(months["format"]["wide"])),
            "short_months": many(twelve(months["format"]["abbreviated"])),
            "lone_months": many(twelve(months["stand-alone"]["wide"])),
            "lone_short_months": many(twelve(months["stand-alone"]["abbreviated"])),
            "days": many(seven(days["format"]["wide"])),
            "short_days": many(seven(days["format"]["abbreviated"])),
            "lone_days": many(seven(days["stand-alone"]["wide"])),
            "letters": many(seven(days["stand-alone"]["narrow"])),
            "halves": many([periods["am"], periods["pm"]]),
            "patterns": many(pattern(s) for _, s in PATTERNS),
            "at": text(at),
            "short_date": text(known["yMd"]),
            "point": text(symbols["decimal"]),
            "thousands": text(symbols["group"]),
            "least": str(3 + int(numbers["minimumGroupingDigits"])),
            "percent": text(percent),
            "money": text(money),
            "signs": "&[" + ", ".join(f"({text(c)}, {text(s)})" for c, s in signs if c != s) + "]",
        }
        for name, value in fields.items():
            print(f"        {name}: {value},")
        print("    },")
    print("];")


main()
