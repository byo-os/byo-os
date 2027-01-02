//! The check digits of numbers that people, companies and things have. How each of them works, and where that is from, is in `sources.toml`.
//! All get only capital letters and digits.

fn digits(text: &str) -> Vec<u32> {
    text.chars().filter_map(|c| c.to_digit(36)).collect()
}

/// Only digits, as many as that
fn is(text: &str, count: usize) -> bool {
    text.len() == count && is_digits(text)
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Each digit times its weight, added
fn sum(text: &str, weights: &[u32]) -> u32 {
    let digits = digits(text);
    digits.iter().zip(weights).map(|(d, w)| d * w).sum()
}

fn digit(text: &str, at: usize) -> u32 {
    text.as_bytes().get(at).map_or(99, |b| u32::from(b - b'0'))
}

fn number(text: &str) -> u64 {
    text.parse().unwrap_or(0)
}

/// The remainder of any long number. Letters are numbers with two digits.
fn rest(text: impl Iterator<Item = char>, by: u32) -> u32 {
    text.filter_map(|c| c.to_digit(36))
        .fold(0, |rest, d| match d > 9 {
            true => (rest * 100 + d) % by,
            false => (rest * 10 + d) % by,
        })
}

/// What is missing from a multiple of 11, where 10 and 11 are 0
fn to_eleven(sum: u32) -> u32 {
    match sum % 11 {
        0 | 1 => 0,
        rest => 11 - rest,
    }
}

fn to_ten(sum: u32) -> u32 {
    (10 - sum % 10) % 10
}

/// The digits of a product, added
fn cross(product: u32) -> u32 {
    product / 10 + product % 10
}

pub fn luhn(text: &str) -> bool {
    let digits: Vec<u32> = digits(text).into_iter().rev().collect();
    let doubled = |(i, d): (usize, &u32)| if i % 2 == 1 { cross(d * 2) } else { *d };
    is_digits(text) && digits.iter().enumerate().map(doubled).sum::<u32>() % 10 == 0
}

fn ean(text: &str) -> bool {
    let digits = digits(text);
    let all = digits.iter().rev().enumerate();
    let sum: u32 = all.map(|(i, d)| if i % 2 == 1 { d * 3 } else { *d }).sum();
    is_digits(text) && sum.is_multiple_of(10)
}

/// ISO 7064 mod 11,10
fn product(text: &str) -> bool {
    let (body, last) = text.split_at(text.len() - 1);
    let rest = digits(body).into_iter().fold(10, |p, d| {
        let sum = match (d + p) % 10 {
            0 => 10,
            sum => sum,
        };
        sum * 2 % 11
    });
    (11 - rest) % 10 == digit(last, 0)
}

fn verhoeff(text: &str) -> bool {
    const NEXT: [u32; 10] = [1, 5, 7, 6, 2, 8, 3, 0, 9, 4];
    let join = |a: u32, b: u32| match (a < 5, b < 5) {
        (true, true) => (a + b) % 5,
        (true, false) => (a + b) % 5 + 5,
        (false, true) => (a - b) % 5 + 5,
        (false, false) => (a + 5 - b) % 5,
    };
    if !is(text, 12) || digit(text, 0) < 2 {
        return false;
    }
    let digits = digits(text);
    let all = digits.iter().rev().enumerate();
    let end = all.fold(0, |c, (i, d)| {
        join(c, (0..i % 8).fold(*d, |d, _| NEXT[d as usize]))
    });
    end == 0
}

fn cpf(t: &str) -> bool {
    is(t, 11)
        && t.chars().any(|c| !t.starts_with(c))
        && to_eleven(sum(&t[..9], &[10, 9, 8, 7, 6, 5, 4, 3, 2])) == digit(t, 9)
        && to_eleven(sum(&t[..10], &[11, 10, 9, 8, 7, 6, 5, 4, 3, 2])) == digit(t, 10)
}

fn cnpj(t: &str) -> bool {
    if t.len() != 14 || !is(&t[12..], 2) || t[..12].bytes().all(|b| b == b'0') {
        return false;
    }
    const WEIGHTS: [u32; 13] = [6, 5, 4, 3, 2, 9, 8, 7, 6, 5, 4, 3, 2];
    // A letter counts as its place in ASCII after the 0.
    let value = |b: u8| u32::from(b - b'0');
    let sum = |text: &str, weights: &[u32]| -> u32 {
        let all = text.bytes().zip(weights);
        all.map(|(b, w)| value(b) * w).sum()
    };
    to_eleven(sum(&t[..12], &WEIGHTS[1..])) == digit(t, 12)
        && to_eleven(sum(&t[..13], &WEIGHTS)) == digit(t, 13)
}

fn gb_vat(t: &str) -> bool {
    let t = without(without(t, "GB"), "XI");
    if let Some(number) = t.strip_prefix("GD").filter(|n| is(n, 3)) {
        return digit(number, 0) < 5;
    }
    if let Some(number) = t.strip_prefix("HA").filter(|n| is(n, 3)) {
        return digit(number, 0) >= 5;
    }
    let is_branch = is(t, 12) && &t[9..] != "000";
    if !(is(t, 9) || is_branch) || number(&t[..9]) == 0 {
        return false;
    }
    let sum = sum(&t[..7], &[8, 7, 6, 5, 4, 3, 2]) + number(&t[7..9]) as u32;
    sum.is_multiple_of(97) || (sum + 55).is_multiple_of(97)
}

fn without<'a>(text: &'a str, start: &str) -> &'a str {
    text.strip_prefix(start).unwrap_or(text)
}

fn gstin(t: &str) -> bool {
    let digits = digits(t);
    if digits.len() != 15 {
        return false;
    }
    let all = digits[..14].iter().zip([1, 2].iter().cycle());
    let sum: u32 = all.map(|(d, w)| d * w / 36 + d * w % 36).sum();
    (36 - sum % 36) % 36 == digits[14]
}

fn idnr(t: &str) -> bool {
    if !is(t, 11) || digit(t, 0) == 0 {
        return false;
    }
    let count = |d: char| t[..10].chars().filter(|c| *c == d).count();
    let counts: Vec<usize> = ('0'..='9').map(count).filter(|n| *n > 1).collect();
    matches!(counts[..], [2 | 3]) && product(t)
}

/// Every second digit counts twice, from the left.
fn austrian(t: &str, more: u32) -> bool {
    let (last, body) = (t.len() - 1, digits(&t[..t.len() - 1]));
    let all = body.iter().enumerate();
    let sum: u32 = all
        .map(|(i, d)| if i % 2 == 1 { cross(d * 2) } else { *d })
        .sum();
    to_ten(sum + more) == digit(t, last)
}

fn nir(t: &str) -> bool {
    if t.len() != 15 || !is(&t[13..], 2) {
        return false;
    }
    let number: String = match &t[5..7] {
        "2A" => format!("{}19{}", &t[..5], &t[7..13]),
        "2B" => format!("{}18{}", &t[..5], &t[7..13]),
        _ => t[..13].to_owned(),
    };
    is(&number, 13) && 97 - rest(number.chars(), 97) == self::number(&t[13..]) as u32
}

fn bsn(t: &str) -> bool {
    is(t, 9) && number(t) > 0 && sum(&t[..8], &[9, 8, 7, 6, 5, 4, 3, 2]) % 11 == digit(t, 8)
}

fn nif(t: &str) -> bool {
    let t = match t.len() {
        11 => without(t, "ES"),
        _ => t,
    };
    if t.len() != 9 || !is(&t[1..8], 7) {
        return false;
    }
    let (first, last) = (t.as_bytes()[0] as char, t.as_bytes()[8] as char);
    if first.is_ascii_digit() || "XYZKLM".contains(first) {
        let start = match first {
            'X' => "0",
            'Y' => "1",
            'Z' => "2",
            'K' | 'L' | 'M' => "",
            _ => &t[..1],
        };
        let number = self::number(&format!("{start}{}", &t[1..8]));
        let letter = b"TRWAGMYFPDXBNJZSQVHLCKE"[(number % 23) as usize];
        return letter as char == last;
    }
    let digits = digits(&t[1..8]);
    let all = digits.iter().enumerate();
    let sum: u32 = all
        .map(|(i, d)| if i % 2 == 0 { cross(d * 2) } else { *d })
        .sum();
    let check = to_ten(sum);
    let has_digit = !"NPQRSW".contains(first) && last.to_digit(10) == Some(check);
    let letter = b"JABCDEFGHI"[check as usize] as char;
    "ABCDEFGHJNPQRSUVW".contains(first)
        && (has_digit || (!"ABEH".contains(first) && last == letter))
}

fn codice(t: &str) -> bool {
    if is(t, 11) {
        return number(t) > 0 && luhn(t);
    }
    // What digits and letters count at the 1st, 3rd and so on
    const ODD: [u32; 26] = [
        1, 0, 5, 7, 9, 13, 15, 17, 19, 21, 2, 4, 18, 20, 11, 3, 6, 8, 12, 14, 16, 10, 22, 25, 24,
        23,
    ];
    let place = |d: u32| if d > 9 { d - 10 } else { d };
    let digits = digits(t);
    if digits.len() != 16 || digits[15] < 10 {
        return false;
    }
    let all = digits[..15].iter().enumerate();
    let sum: u32 = all
        .map(|(i, d)| match i % 2 {
            0 => ODD[place(*d) as usize],
            _ => place(*d),
        })
        .sum();
    sum % 26 == digits[15] - 10
}

fn curp(t: &str) -> bool {
    let value = |c: char| match c {
        'Ñ' => Some(24),
        'O'..='Z' => c.to_digit(36).map(|d| d + 1),
        _ => c.to_digit(36),
    };
    let values: Vec<u32> = t.chars().filter_map(value).collect();
    if values.len() != 18 {
        return false;
    }
    let all = values[..17].iter().enumerate();
    let sum: u32 = all.map(|(i, v)| v * (18 - i as u32)).sum();
    to_ten(sum) == values[17]
}

/// Weights from the right, again and again
fn from_right(text: &str, weights: &[u32]) -> u32 {
    let digits = digits(text);
    let all = digits.iter().rev().zip(weights.iter().cycle());
    all.map(|(d, w)| d * w).sum()
}

fn nit(t: &str) -> bool {
    const WEIGHTS: [u32; 15] = [3, 7, 13, 17, 19, 23, 29, 37, 41, 43, 47, 53, 59, 67, 71];
    if !is_digits(t) || !(2..=16).contains(&t.len()) {
        return false;
    }
    let (body, last) = t.split_at(t.len() - 1);
    let check = match from_right(body, &WEIGHTS) % 11 {
        rest @ (0 | 1) => rest,
        rest => 11 - rest,
    };
    check == digit(last, 0)
}

fn rut(t: &str) -> bool {
    if !(8..=9).contains(&t.len()) || !is_digits(&t[..t.len() - 1]) {
        return false;
    }
    let (body, last) = t.split_at(t.len() - 1);
    let check = match 11 - from_right(body, &[2, 3, 4, 5, 6, 7]) % 11 {
        11 => "0".to_owned(),
        10 => "K".to_owned(),
        d => d.to_string(),
    };
    check == last
}

fn inn(t: &str) -> bool {
    const WEIGHTS: [u32; 11] = [3, 7, 2, 4, 10, 3, 5, 9, 4, 6, 8];
    let check = |at: usize| sum(&t[..at], &WEIGHTS[11 - at..]) % 11 % 10 == digit(t, at);
    (is(t, 10) && check(9)) || (is(t, 12) && check(10) && check(11))
}

fn edrpou(t: &str) -> bool {
    if !is(t, 8) {
        return false;
    }
    let weights = match (30_000_000..=60_000_000).contains(&number(t)) {
        true => [7, 1, 2, 3, 4, 5, 6],
        false => [1, 2, 3, 4, 5, 6, 7],
    };
    let rest = match sum(&t[..7], &weights) % 11 {
        10 => sum(&t[..7], &weights.map(|w| w + 2)) % 11 % 10,
        rest => rest,
    };
    rest == digit(t, 7)
}

fn tckn(t: &str) -> bool {
    let odd = || sum(t, &[1, 0, 1, 0, 1, 0, 1, 0, 1]);
    let even = || sum(t, &[0, 1, 0, 1, 0, 1, 0, 1]);
    is(t, 11)
        && digit(t, 0) != 0
        && (7 * odd() + 90 - even()) % 10 == digit(t, 9)
        && digits(&t[..10]).iter().sum::<u32>() % 10 == digit(t, 10)
}

fn vkn(t: &str) -> bool {
    if !is(t, 10) {
        return false;
    }
    let all = digits(&t[..9]).into_iter().zip((1..=9).rev());
    let sum: u32 = all
        .map(|(d, left)| match (d + left) % 10 {
            0 => 0,
            a => match a * (1 << left) % 9 {
                0 => 9,
                rest => rest,
            },
        })
        .sum();
    to_ten(sum) == digit(t, 9)
}

fn iranian(t: &str) -> bool {
    if !is(t, 10) || t.chars().all(|c| t.starts_with(c)) {
        return false;
    }
    let check = match sum(&t[..9], &[10, 9, 8, 7, 6, 5, 4, 3, 2]) % 11 {
        rest @ (0 | 1) => rest,
        rest => 11 - rest,
    };
    check == digit(t, 9)
}

fn iranian_company(t: &str) -> bool {
    if !is(t, 11) {
        return false;
    }
    let more = digit(t, 9) + 2;
    let weights = [29, 27, 23, 19, 17].into_iter().cycle();
    let all = digits(&t[..10]).into_iter().zip(weights);
    all.map(|(d, w)| (d + more) * w).sum::<u32>() % 11 % 10 == digit(t, 10)
}

fn chinese(t: &str) -> bool {
    if t.len() != 18 || !is(&t[..17], 17) {
        return false;
    }
    let weights = [7, 9, 10, 5, 8, 4, 2, 1, 6, 3, 7, 9, 10, 5, 8, 4, 2];
    b"10X98765432"[(sum(&t[..17], &weights) % 11) as usize] == t.as_bytes()[17]
}

fn chinese_company(t: &str) -> bool {
    let place = |c: char| "0123456789ABCDEFGHJKLMNPQRTUWXY".find(c);
    let values: Vec<u32> = t.chars().filter_map(place).map(|v| v as u32).collect();
    if values.len() != 18 || t.len() != 18 {
        return false;
    }
    let (sum, _) = values[..17].iter().fold((0, 1), |(sum, weight), v| {
        ((sum + v * weight) % 31, weight * 3 % 31)
    });
    (31 - sum) % 31 == values[17]
}

fn taiwanese(t: &str) -> bool {
    let value = |c: char| {
        let place = "ABCDEFGHJKLMNPQRSTUVXYWZIO".find(c)?;
        Some(place as u32 + 10)
    };
    if t.len() != 10 || !is(&t[2..], 8) {
        return false;
    }
    let (first, second) = (t.as_bytes()[0] as char, t.as_bytes()[1] as char);
    let second = match second {
        'A'..='D' => value(second).map(|v| v % 10),
        _ => second.to_digit(10),
    };
    let (Some(first), Some(second)) = (value(first), second) else {
        return false;
    };
    let rest = sum(&t[2..], &[7, 6, 5, 4, 3, 2, 1, 1]);
    (first / 10 + first % 10 * 9 + second * 8 + rest).is_multiple_of(10)
}

fn taiwanese_company(t: &str) -> bool {
    let all = digits(t).into_iter().zip([1, 2, 1, 2, 1, 2, 4, 1]);
    let sum: u32 = all.map(|(d, w)| cross(d * w)).sum();
    is(t, 8) && (sum.is_multiple_of(5) || (digit(t, 6) == 7 && (sum + 1).is_multiple_of(5)))
}

fn hkid(t: &str) -> bool {
    let letters = t.bytes().take_while(u8::is_ascii_uppercase).count();
    if !(1..=2).contains(&letters) || t.len() != letters + 7 || !is(&t[letters..letters + 6], 6) {
        return false;
    }
    let mut values = digits(t);
    if letters == 1 {
        values.insert(0, 36);
    }
    let all = values.iter().zip((1..=9).rev());
    all.map(|(v, w)| v * w).sum::<u32>().is_multiple_of(11) && values[8] <= 10
}

/// Two fields of digits that are put together in another order, see the text in `sources.toml`
fn boleto(t: &str) -> bool {
    if !is(t, 47) {
        return false;
    }
    let fields = [&t[..10], &t[10..21], &t[21..32]];
    let code = [&t[..4], &t[33..], &t[4..9], &t[10..20], &t[21..31]].concat();
    let check = match 11 - from_right(&code, &[2, 3, 4, 5, 6, 7, 8, 9]) % 11 {
        10 | 11 => 1,
        rest => rest,
    };
    fields.iter().all(|f| luhn(f)) && check == digit(t, 32)
}

fn collection(t: &str) -> bool {
    if !is(t, 48) || digit(t, 0) != 8 {
        return false;
    }
    let by_ten = |body: &str| (0..10).find(|d| luhn(&format!("{body}{d}")));
    let by_eleven = |body: &str| match from_right(body, &[2, 3, 4, 5, 6, 7, 8, 9]) % 11 {
        0 | 1 => Some(0),
        10 => Some(1),
        rest => Some(11 - rest),
    };
    let check = |body: &str| match digit(t, 2) {
        6 | 7 => by_ten(body),
        8 | 9 => by_eleven(body),
        _ => None,
    };
    let blocks = [0, 12, 24, 36].map(|i| &t[i..i + 12]);
    let code = blocks.map(|b| &b[..11]).concat();
    blocks.iter().all(|b| check(&b[..11]) == Some(digit(b, 11)))
        && check(&format!("{}{}", &code[..3], &code[4..])) == Some(digit(&code, 3))
}

/// The last one can be an X, which is 10.
fn with_x(t: &str, length: usize) -> bool {
    if t.len() != length || !is(&t[..length - 1], length - 1) {
        return false;
    }
    let last = match &t[length - 1..] {
        "X" => 10,
        last if is(last, 1) => digit(last, 0),
        _ => return false,
    };
    let weights: Vec<u32> = (2..=length as u32).rev().collect();
    (sum(&t[..length - 1], &weights) + last).is_multiple_of(11)
}

fn vin(t: &str) -> bool {
    const LETTERS: &[u8; 23] = b"ABCDEFGHJKLMNPRSTUVWXYZ";
    const VALUES: [u32; 23] = [
        1, 2, 3, 4, 5, 6, 7, 8, 1, 2, 3, 4, 5, 7, 9, 2, 3, 4, 5, 6, 7, 8, 9,
    ];
    const WEIGHTS: [u32; 17] = [8, 7, 6, 5, 4, 3, 2, 10, 0, 9, 8, 7, 6, 5, 4, 3, 2];
    let value = |b: u8| match b.is_ascii_digit() {
        true => Some(u32::from(b - b'0')),
        false => Some(VALUES[LETTERS.iter().position(|l| *l == b)?]),
    };
    let values: Vec<u32> = t.bytes().filter_map(value).collect();
    if values.len() != 17 || t.len() != 17 {
        return false;
    }
    let sum: u32 = values.iter().zip(WEIGHTS).map(|(v, w)| v * w).sum();
    match sum % 11 {
        10 => t.as_bytes()[8] == b'X',
        rest => t.as_bytes()[8] == b'0' + rest as u8,
    }
}

/// The remainder by 97 of an IBAN and so on, with its start at the end
pub fn by_97(body: &str, start: &str) -> bool {
    rest(body.chars().chain(start.chars()), 97) == 1
}

/// Nothing if there is no such check here. The text only has capital letters and digits.
pub fn check(name: &str, t: &str) -> Option<bool> {
    // All others count bytes.
    if !matches!(name, "mx-curp" | "de-plate") && !t.is_ascii() {
        return Some(false);
    }
    let last = |count: usize, check: u32| is(t, count) && check == digit(t, count - 1);
    let bare = |start: &str| without(t, start).to_owned();
    Some(match name {
        "luhn" => luhn(t),
        "ca-sin" | "fr-siren" => is(t, 9) && luhn(t),
        "br-cpf" => cpf(t),
        "br-cnpj" => cnpj(t),
        "pt-nif" => {
            let t = bare("PT");
            let check = is(&t, 9) && digit(&t, 0) != 0;
            check && to_eleven(sum(&t[..8], &[9, 8, 7, 6, 5, 4, 3, 2])) == digit(&t, 8)
        }
        "gb-vat" => gb_vat(t),
        "gb-utr" => {
            is(t, 10)
                && b"21987654321"[(sum(&t[1..], &[6, 7, 8, 9, 10, 5, 4, 3, 2]) % 11) as usize]
                    == t.as_bytes()[0]
        }
        "ca-bn" => t.len() >= 9 && is(&t[..9], 9) && luhn(&t[..9]),
        "au-tfn" => {
            is(t, 8) || is(t, 9) && sum(t, &[1, 4, 3, 7, 5, 8, 6, 9, 10]).is_multiple_of(11)
        }
        "au-abn" => {
            let weights = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
            is(t, 11) && digit(t, 0) != 0 && sum(t, &weights) % 89 == 10
        }
        "au-acn" => last(9, to_ten(sum(t, &[8, 7, 6, 5, 4, 3, 2, 1]))),
        "in-aadhaar" => verhoeff(t),
        "in-gstin" => gstin(t),
        "de-idnr" => idnr(t),
        "de-ustid" => {
            let t = bare("DE");
            is(&t, 9) && digit(&t, 0) != 0 && product(&t)
        }
        "at-svnr" => {
            let weights = [3, 7, 9, 0, 5, 8, 4, 2, 1, 6];
            is(t, 10) && digit(t, 0) != 0 && sum(t, &weights) % 11 == digit(t, 3)
        }
        "at-steuernummer" => is(t, 9) && austrian(t, 0),
        "at-uid" => {
            let t = without(t, "AT").to_owned();
            let t = t.strip_prefix('U').unwrap_or_default();
            is(t, 8) && austrian(t, 4)
        }
        "ch-ahv" => is(t, 13) && t.starts_with("756") && ean(t),
        "ch-uid" => {
            let t = bare("CHE");
            let t = ["MWST", "TVA", "IVA"]
                .iter()
                .find_map(|end| t.strip_suffix(end))
                .unwrap_or(&t);
            let check = || (11 - sum(&t[..8], &[5, 4, 3, 2, 7, 6, 5, 4]) % 11) % 11;
            is(t, 9) && check() == digit(t, 8)
        }
        "fr-nir" => nir(t),
        "fr-spi" => is(t, 13) && digit(t, 0) < 4 && number(&t[..10]) % 511 == number(&t[10..]),
        "fr-siret" => {
            let is_post = || t.starts_with("356000000");
            let sum = || digits(t).iter().sum::<u32>();
            is(t, 14) && luhn(&t[..9]) && (luhn(t) || is_post() && sum().is_multiple_of(5))
        }
        "fr-tva" => {
            let t = bare("FR");
            if t.len() != 11 || !is(&t[2..], 9) {
                return Some(false);
            }
            let check = || (12 + 3 * (number(&t[2..]) % 97)) % 97;
            !is(&t[..2], 2) || luhn(&t[2..]) && number(&t[..2]) == check()
        }
        "be-nrn" => {
            let fits = |body: u64| 97 - body % 97 == number(&t[9..]);
            is(t, 11) && (fits(number(&t[..9])) || fits(2_000_000_000 + number(&t[..9])))
        }
        "be-kbo" => {
            let t = bare("BE");
            is(&t, 10) && digit(&t, 0) < 2 && 97 - number(&t[..8]) % 97 == number(&t[8..])
        }
        "nl-bsn" => bsn(t),
        "nl-btw" => {
            let t = bare("NL");
            let fits = t.len() == 12 && &t[9..10] == "B" && is(&t[10..], 2);
            fits && (bsn(&t[..9]) && &t[10..] != "00" || by_97(&format!("NL{t}"), ""))
        }
        "es-nif" => nif(t),
        "it-piva" => {
            let t = bare("IT");
            is(&t, 11) && number(&t) > 0 && luhn(&t)
        }
        "it-cf" => codice(t),
        "mx-curp" => curp(t),
        "ar-cuit" => {
            let rest = is(t, 11).then(|| sum(&t[..10], &[5, 4, 3, 2, 7, 6, 5, 4, 3, 2]) % 11);
            rest.is_some_and(|r| r != 1 && to_eleven(r) == digit(t, 10))
        }
        "co-nit" => nit(t),
        "cl-rut" => rut(t),
        "pl-pesel" => last(11, to_ten(sum(t, &[1, 3, 7, 9, 1, 3, 7, 9, 1, 3]))),
        "pl-nip" => {
            let t = bare("PL");
            is(&t, 10) && sum(&t[..9], &[6, 5, 7, 2, 3, 4, 5, 6, 7]) % 11 == digit(&t, 9)
        }
        "se-personnummer" => is(t, 10) && luhn(t) || is(t, 12) && luhn(&t[2..]),
        "se-vat" => {
            let t = bare("SE");
            is(&t, 12) && luhn(&t[..10]) && (1..=94).contains(&number(&t[10..]))
        }
        "ru-inn" => inn(t),
        "ru-snils" => {
            let check = || sum(&t[..9], &[9, 8, 7, 6, 5, 4, 3, 2, 1]) % 101 % 100;
            is(t, 11) && (number(&t[..9]) <= 1_001_998 || u64::from(check()) == number(&t[9..]))
        }
        // The first one counts -1, which is the same as 10.
        "ua-rnokpp" => last(10, sum(t, &[10, 5, 7, 9, 4, 6, 10, 5, 7]) % 11 % 10),
        "ua-edrpou" => edrpou(t),
        "tr-tckn" => tckn(t),
        "tr-vkn" => vkn(t),
        "il-id" => is_digits(t) && (5..=9).contains(&t.len()) && number(t) > 0 && luhn(t),
        "sa-id" => is(t, 10) && matches!(digit(t, 0), 1 | 2) && luhn(t),
        "ir-national" => iranian(t),
        "ir-legal" => iranian_company(t),
        "jp-mynumber" => last(12, to_eleven(sum(t, &[6, 5, 4, 3, 2, 7, 6, 5, 4, 3, 2]))),
        "jp-corporate" => {
            let weights = [2, 1, 2, 1, 2, 1, 2, 1, 2, 1, 2, 1];
            is(t, 13) && 9 - sum(&t[1..], &weights) % 9 == digit(t, 0)
        }
        "kr-brn" => {
            let sum = sum(t, &[1, 3, 7, 1, 3, 7, 1, 3, 5]);
            is(t, 10) && to_ten(sum + digit(t, 8) * 5 / 10) == digit(t, 9)
        }
        "cn-id" => chinese(t),
        "cn-uscc" => chinese_company(t),
        "tw-id" => taiwanese(t),
        "tw-ubn" => taiwanese_company(t),
        "hk-hkid" => hkid(t),
        "th-id" => {
            let weights = [13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2];
            last(13, (11 - sum(t, &weights) % 11) % 10)
        }
        "vn-mst" => {
            let sum = sum(t, &[31, 29, 23, 19, 17, 13, 7, 5, 3]);
            (is(t, 10) || is(t, 13)) && 10 - sum % 11 == digit(t, 9)
        }
        "gs1" => ean(t),
        "isbn-13" => is(t, 13) && (t.starts_with("978") || t.starts_with("979")) && ean(t),
        "isbn-10" => with_x(t, 10),
        "issn" => with_x(t, 8),
        "vin" => vin(t),
        "lei" => t.len() == 20 && by_97(t, ""),
        // What comes before the national part isn't a part of the check.
        "sepa-creditor" => t.len() > 7 && by_97(&t[7..], &t[..4]),
        "boleto" => boleto(t),
        "boleto-collection" => collection(t),
        "de-plate" => t.chars().count() <= 8,
        _ => return None,
    })
}
