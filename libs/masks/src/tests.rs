use super::*;

#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Example {
    id: String,
    valid: Vec<String>,
    invalid: Vec<String>,
}

#[derive(Deserialize)]
struct Sources {
    format: Vec<Example>,
}

fn examples() -> Vec<Example> {
    let file: Sources = toml::from_str(include_str!("../sources.toml")).unwrap();
    file.format
}

fn shape(names: &str) -> Shape {
    Shape::new(names, "", "").unwrap()
}

/// What is there after each character was typed at the end
fn typed(shape: &Shape, text: &str) -> String {
    text.chars().fold(String::new(), |mut all, c| {
        all.push(c);
        shape.fit(&all, all.len()).map_or_else(
            || all.chars().take(all.chars().count() - 1).collect(),
            |s| s.text,
        )
    })
}

#[test]
fn all_examples() {
    let mut problems = Vec::new();
    for example in examples() {
        let format = get(&example.id, "").unwrap();
        for text in &example.valid {
            if let Some(problem) = format.check(text) {
                problems.push(format!("{}: {text} is {problem:?}", example.id));
            }
        }
        for text in &example.invalid {
            if format.check(text).is_none() {
                problems.push(format!("{}: {text} is fine", example.id));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_eq!(examples().len(), all().len());
}

#[test]
fn all_masks_can_be_read() {
    let file: File = toml::from_str(include_str!("../formats.toml")).unwrap();
    for (entry, format) in file.format.iter().zip(all()) {
        let count = entry.masks.len() + entry.older.len();
        assert_eq!(format.masks.len(), count, "{}", entry.id);
        let is_known = ["", "iban", "bic"].contains(&&*entry.check)
            || texts::check(&entry.check, "").is_some()
            || numbers::check(&entry.check, "").is_some();
        assert!(is_known, "{}", entry.check);
    }
    assert_eq!(everything().iban.len(), file.iban.len());
}

/// Whoever types an example without looking gets the same, with its signs.
#[test]
fn examples_can_be_typed() {
    let mut problems = Vec::new();
    for example in examples() {
        let shape = shape(&example.id);
        for text in &example.valid {
            let as_is = typed(&shape, text);
            let bare: String = text.chars().filter(|c| c.is_alphanumeric()).collect();
            if shape.finish(&as_is) != *text && plain_signs(&as_is) != plain_signs(text) {
                problems.push(format!("{}: {text} becomes {as_is}", example.id));
            }
            let finished = shape.finish(&typed(&shape, &bare));
            // Nobody could know where a number ends.
            let check = &shape.formats[0].check;
            let is_signed =
                shape.formats[0].is_free() || check.starts_with("ipv4") || check == "port-forward";
            if !is_signed && shape.problem(&finished).is_some() {
                problems.push(format!("{}: {bare} becomes {finished}", example.id));
            }
            // It stays as it is, whatever else changes.
            let again = shape.fit(&finished, finished.len()).map(|s| s.text);
            if again.as_deref() != Some(&finished) {
                problems.push(format!("{}: {finished} then {again:?}", example.id));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn plain_signs(text: &str) -> String {
    bare(text)
}

/// Any text at any place must neither crash nor take long.
#[test]
fn nothing_crashes() {
    let texts = [
        "",
        " ",
        "+",
        "0",
        "ÄÖ",
        "日本",
        "ا",
        "9999999999999999999999999999",
        "GB",
        "XI",
        "\u{301}",
        "ES",
        "2A",
        "::",
        "@",
        "a@",
        "-",
        "1e400",
        "AAAAAAAAAAAAAAAAAAAA",
        "00000000000000000000",
        "\u{1F600}",
        "DE123",
        "+5511",
        "+390",
        "+7800",
        "%",
        "http://",
        "1.2.3-",
        "T",
        "24:00",
        "é@é",
        "xn--",
        "K",
        "ÑÑÑÑ00000000000000",
        "ß",
        "ŉ",
    ];
    for format in all() {
        let shape = shape(&format.id);
        for text in texts {
            for end in text.char_indices().map(|(i, _)| i).chain([text.len()]) {
                if let Some(shaped) = shape.fit_any(text, end) {
                    assert!(shaped.text.is_char_boundary(shaped.caret));
                }
            }
            shape.finish(text);
            shape.problem(text);
            shape.plain(text);
            numbers::check(&format.check, &bare(text));
        }
    }
}

#[test]
fn several_at_once() {
    let shape = shape("br.cpf br.cnpj");
    assert_eq!(typed(&shape, "39053344705"), "390.533.447-05");
    assert_eq!(typed(&shape, "16727230000197"), "16.727.230/0001-97");
    assert_eq!(typed(&shape, "12abc34501de35"), "12.ABC.345/01DE-35");
    assert_eq!(shape.problem("390.533.447-06"), Some(Problem::Wrong));
    assert_eq!(shape.problem("390.533"), Some(Problem::Incomplete));
    assert_eq!(shape.format_of("12.ABC.345/01DE-35").unwrap().id, "br.cnpj");
    assert_eq!(shape.plain("390.533.447-05"), "39053344705");
}

#[test]
fn the_caret_stays_at_its_character() {
    let shape = shape("br.cpf");
    // One digit was typed after the first.
    let shaped = shape.fit("193.456", 2).unwrap();
    assert_eq!((shaped.text.as_str(), shaped.caret), ("193.456", 2));
    let shaped = shape.fit("1239.456", 4).unwrap();
    assert_eq!((shaped.text.as_str(), shaped.caret), ("123.945.6", 5));
    // The last of the first group was deleted.
    let shaped = shape.fit("12.456", 2).unwrap();
    assert_eq!((shaped.text.as_str(), shaped.caret), ("124.56", 2));
}

#[test]
fn pasted_text() {
    let shape = shape("br.cpf");
    assert!(shape.fit("CPF: 390.533.447-05", 0).is_none());
    let fitted = shape.fit_any("CPF: 390.533.447-05\n", 20).unwrap();
    assert_eq!(fitted.text, "390.533.447-05");
    assert_eq!(
        shape.fit_any("390533447051234", 15).unwrap().text,
        "390.533.447-05"
    );
    assert!(shape.fit_any("nothing", 7).is_none());
    // Something huge is no problem.
    let huge = "390533447051234 ".repeat(100_000);
    assert_eq!(shape.fit_any(&huge, 9).unwrap().text, "390.533.447-05");
}

#[test]
fn of_countries() {
    assert_eq!(get("phone", "BR").unwrap().id, "br.phone");
    assert_eq!(get("postal-code", "GB").unwrap().id, "gb.postcode");
    assert!(get("postal-code", "HK").is_none());
    assert!(get("phone", "").is_none());
    assert!(Shape::new("nothing", "", "BR").is_none());
    assert!(in_country("DE").count() > 4);
}

#[test]
fn phone_numbers() {
    let br = shape("br.phone");
    assert_eq!(typed(&br, "1133334444"), "(11) 3333-4444");
    assert_eq!(typed(&br, "11961234567"), "(11) 96123-4567");
    assert_eq!(br.plain("(11) 96123-4567"), "+5511961234567");
    assert_eq!(typed(&br, "+5511961234567"), "+55 (11) 96123-4567");
    assert_eq!(typed(&br, "+4915123456789"), "+49 151 23456789");
    assert_eq!(typed(&br, "+442079460000"), "+44 20 7946 0000");
    assert_eq!(typed(&br, "+78001234567"), "+7 (800) 123-45-67");
    assert_eq!(br.problem("+49 151 23456789"), None);
    assert_eq!(br.problem("(11) 9"), None);
    assert_eq!(br.problem("12"), Some(Problem::Incomplete));
    let plain = |id: &str, text: &str| get(id, "").unwrap().plain(text);
    assert_eq!(plain("de.phone", "030 123456"), "+4930123456");
    assert_eq!(plain("it.phone", "06 1234 5678"), "+390612345678");
    assert_eq!(plain("ru.phone", "8 (912) 345-67-89"), "+79123456789");
    assert_eq!(plain("ar.phone", "011 15-2345-6789"), "+5491123456789");
    assert_eq!(plain("us.phone", "(201) 555-0123"), "+12015550123");
    // Extensions stay as they are written.
    assert_eq!(
        typed(&br, "(11) 3333-4444 ext. 12"),
        "(11) 3333-4444 ext. 12"
    );
    assert_eq!(typed(&br, "+55 11 3333-4444,12"), "+55 (11) 3333-4444,12");
    assert_eq!(br.problem("(11) 3333-4444 x12"), None);
    assert_eq!(br.plain("(11) 3333-4444 x12"), "+551133334444;ext=12");
    assert!(br.fit("ext", 3).is_none() && br.fit("(11) 3333-4444 exit", 19).is_none());
}

#[test]
fn cards_and_accounts() {
    let card = shape("card");
    assert_eq!(typed(&card, "378282246310005"), "3782 822463 10005");
    assert_eq!(typed(&card, "4111111111111111"), "4111 1111 1111 1111");
    assert_eq!(card.problem("4111 1111 1111 1112"), Some(Problem::Wrong));
    assert_eq!(brand("4111"), Some("visa"));
    assert_eq!(brand("5067 70"), Some("elo"));
    assert_eq!(brand("55"), Some("mastercard"));
    assert_eq!(brand("1"), None);
    let iban = shape("iban");
    assert_eq!(
        typed(&iban, "de89370400440532013000"),
        "DE89 3704 0044 0532 0130 00"
    );
    assert_eq!(
        iban.problem("DE89 3704 0044 0532 0130 01"),
        Some(Problem::Wrong)
    );
    assert_eq!(iban.problem("DE89 3704 0044"), Some(Problem::Incomplete));
    // Letters have no place in a German one.
    assert!(iban.fit("DE89 X", 6).is_none());
}

#[test]
fn masks_and_websites() {
    let mask = shape("ipv4-mask");
    for text in ["24", "255.255.255.0", "255.255.240.0"] {
        assert_eq!(typed(&mask, text), text);
        assert_eq!(mask.finish(text), text);
        assert_eq!(mask.problem(text), None, "{text}");
    }
    assert_eq!(typed(&mask, "/24"), "24");
    assert_eq!(mask.problem("255.0.255.0"), Some(Problem::Wrong));
    let site = shape("website");
    for text in [
        "example.org",
        "https://example.org/a?b=c",
        "example.org:8080/ana",
    ] {
        assert_eq!(typed(&site, text), text);
        assert_eq!(site.problem(text), None, "{text}");
    }
    for text in ["ana", "mailto:ana@example.org", "https://", "a..b"] {
        assert!(site.problem(text).is_some(), "{text}");
    }
}

#[test]
fn forwarded_ports() {
    let port = shape("port-forward");
    for text in ["2222:22", "5353:53/udp", "8080:80/tcp"] {
        assert_eq!(typed(&port, text), text);
        assert_eq!(port.finish(text), text);
        assert_eq!(port.problem(text), None, "{text}");
    }
    assert_eq!(port.problem("2222"), Some(Problem::Incomplete));
    assert_eq!(port.problem("2222:99999"), Some(Problem::Wrong));
}

#[test]
fn addresses() {
    let ip = shape("ipv4 ipv6");
    assert_eq!(typed(&ip, "192.168.1.1"), "192.168.1.1");
    assert_eq!(typed(&ip, "2001:db8::1"), "2001:db8::1");
    assert_eq!(ip.problem("2001:db8::1"), None);
    assert_eq!(ip.problem("192.168.1.256"), Some(Problem::Wrong));
    assert_eq!(
        get("ipv6", "").unwrap().plain("2001:0DB8:0::1"),
        "2001:db8::1"
    );
    let mac = shape("mac");
    assert_eq!(typed(&mac, "00005e005301"), "00:00:5e:00:53:01");
    let email = shape("email");
    assert_eq!(
        email.fit_any(" ana@example.com ", 3).unwrap().text,
        "ana@example.com"
    );
    assert_eq!(email.problem("ana@example..com"), Some(Problem::Wrong));
    assert_eq!(email.problem("ana"), Some(Problem::Wrong));
    assert_eq!(email.problem("用户@例子.广告"), None);
}

#[test]
fn own_masks() {
    let shape = Shape::new("", "AA-000\n0000", "").unwrap();
    assert_eq!(typed(&shape, "ab123"), "AB-123");
    assert_eq!(typed(&shape, "1234"), "1234");
    assert_eq!(shape.plain("AB-123"), "AB123");
    assert_eq!(shape.problem("AB-12"), Some(Problem::Incomplete));
    assert_eq!(shape.hint().unwrap(), "AA-000");
    assert!(!shape.has_only_digits());
    assert!(Shape::new("br.cpf", "", "").unwrap().has_only_digits());
}
