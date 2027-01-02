use super::*;
use crate::styles::Content;

#[track_caller]
fn open(text: &str) -> (Content, Document) {
    let document = read(text.as_bytes()).expect("it is RTF");
    (Content::from_paragraphs(&document.paragraphs), document)
}

/// A document with that in it
#[track_caller]
fn body(text: &str) -> (Content, Document) {
    open(&format!(
        "{{\\rtf1\\ansi\\deff0{{\\fonttbl{{\\f0 Arial;}}{{\\f1\\fmodern Courier;}}}}\\f0\\fs24 {text}}}"
    ))
}

fn content(text: &str, spans: &str, paragraphs: &str) -> Content {
    Content {
        text: text.into(),
        spans: spans.into(),
        paragraphs: paragraphs.into(),
    }
}

#[track_caller]
fn round(content: &Content) -> String {
    let written = write(&content.to_paragraphs(), &Base::default(), None);
    let document = read(&written).unwrap();
    assert_eq!(Content::from_paragraphs(&document.paragraphs), *content);
    assert_eq!(document.base, Base::default());
    assert!(document.loses.is_empty(), "{:?}", document.loses);
    String::from_utf8(written).unwrap()
}

#[test]
fn what_we_write_comes_back() {
    round(&content("", "", ""));
    round(&content("\n", "", ""));
    round(&content("one\n\n  two  \n", "", ""));
    round(&content("a\\b{c}\td\u{a0}e — “é” 日本 😀 \u{2011}", "", ""));
    round(&content(
        "Title\nbold italic both code struck\nlink here",
        "6-10 bold, 11-17 italic, 18-22 bold italic, 23-27 code, 28-34 strike, \
         35-39 link=https://byo.org/a%2Cb?c={d}, 40-44 underline",
        "0 heading-1",
    ));
    round(&content(
        "one\ntwo\n\nthree\nfour\nfive\nsix\nseven\neight\n",
        "4-5 bold, 15-18 italic",
        "0 number, 1 number, 3 number, 4 bullet, 5 bullet, 6 heading-2, 7 heading-3, 8 quote, 9 code",
    ));
    // All of it is code, but that isn't its usual font.
    round(&content("let x = 1;\n}", "0-10 code, 11-12 code", ""));
    round(&content("let x = 1;\n}", "", "0 code, 1 code"));
    // Empty paragraphs keep what they are.
    round(&content("a\n\n", "", "1 bullet, 2 heading-1"));
}

#[test]
fn other_programs_understand_what_we_write() {
    let out = round(&content(
        "T\nx\ny\nz\nw",
        "2-3 bold",
        "0 heading-1, 1 bullet, 2 number, 4 number",
    ));
    for part in [
        "\\s1\\outlinelevel0\\b\\f0\\fs48 T\\par",
        "{\\listtext\\u8226 ?\\tab}{\\b x}\\par",
        "\\ls2\\ilvl0\\fi-360\\li720\\f0\\fs24 {\\listtext 1.\\tab}y",
        "\\ls3\\ilvl0\\fi-360\\li720\\f0\\fs24 {\\listtext 1.\\tab}w",
        "\\levelnfc23",
        "\\listoverridecount0\\ls3}",
    ] {
        assert!(out.contains(part), "no {part} in {out}");
    }
    assert!(out.is_ascii());
    let count = |c: char| out.matches(c).count();
    assert_eq!(count('{'), count('}'));
}

#[test]
fn fonts_and_sizes_stay() {
    let base = Base {
        font: "Times New Roman".into(),
        size: 22,
    };
    let text = content("Title\ntext\nmore", "", "0 heading-1, 2 heading-3");
    let document = read(&write(&text.to_paragraphs(), &base, None)).unwrap();
    assert_eq!(document.base, base);
    assert_eq!(Content::from_paragraphs(&document.paragraphs), text);
    let odd = Base {
        font: "A;b\\{}é".into(),
        size: -4,
    };
    let document = read(&write(&text.to_paragraphs(), &odd, None)).unwrap();
    assert_eq!(document.base.font, "Ab\\{}é");
}

#[test]
fn directions_stay() {
    let text = content("a", "", "").to_paragraphs();
    for writing in [
        None,
        Some(Writing::Horizontal),
        Some(Writing::VerticalLr),
        Some(Writing::VerticalRl),
    ] {
        let bytes = write(&text, &Base::default(), writing);
        assert_eq!(read(&bytes).unwrap().writing, writing);
    }
    // From others
    let bytes = b"{\\rtf1\\ansi\\stextflow1 a}";
    assert_eq!(read(bytes).unwrap().writing, Some(Writing::VerticalRl));
}

#[test]
fn text_edit() {
    let (content, document) = open(concat!(
        "{\\rtf1\\ansi\\ansicpg1252\\cocoartf2822\n",
        "\\cocoatextscaling0\\cocoaplatform0{\\fonttbl\\f0\\fswiss\\fcharset0 Helvetica-Bold;",
        "\\f1\\fswiss\\fcharset0 Helvetica;\\f2\\fswiss\\fcharset0 Helvetica-Oblique;}\n",
        "{\\colortbl;\\red255\\green255\\blue255;\\red0\\green0\\blue233;}\n",
        "{\\*\\expandedcolortbl;;\\cssrgb\\c0\\c0\\c93333;}\n",
        "{\\*\\listtable{\\list\\listtemplateid1\\listhybrid{\\listlevel\\levelnfc23\\levelnfcn23",
        "\\leveljc0\\leveljcn0\\levelfollow0\\levelstartat1\\levelspace360\\levelindent0",
        "{\\*\\levelmarker \\{disc\\}}{\\leveltext\\leveltemplateid1\\'01\\uc0\\u8226 ;}",
        "{\\levelnumbers;}\\fi-360\\li720\\lin720 }{\\listname ;}\\listid1}}\n",
        "{\\*\\listoverridetable{\\listoverride\\listid1\\listoverridecount0\\ls1}}\n",
        "\\paperw11900\\paperh16840\\margl1440\\margr1440\\vieww11520\\viewh8400\\viewkind0\n",
        "\\pard\\tx720\\tx1440\\pardirnatural\\partightenfactor0\n\n",
        "\\f0\\b\\fs48 \\cf0 Shopping\\\n",
        "\\f1\\b0\\fs24 Some milk \\'96 or \\uc0\\u26085 \\u26412 .\\\n",
        "\\pard\\tx220\\tx720\\pardirnatural\\li720\\fi-720\n",
        "\\ls1\\ilvl0\\cf0 {\\listtext\t\\uc0\\u8226 \t}eggs\\\n",
        "{\\listtext\t\\uc0\\u8226 \t}{\\field{\\*\\fldinst{HYPERLINK \"https://byo.org/\"}}",
        "{\\fldrslt \\cf2 \\ul \\ulc2 a link}}\\\n",
        "\\pard\\pardirnatural\\cf0 \\\n",
        "}",
    ));
    assert_eq!(
        content.text,
        "Shopping\nSome milk – or 日本.\neggs\na link\n\n"
    );
    assert_eq!(content.paragraphs, "0 heading-1, 2 bullet, 3 bullet");
    assert_eq!(content.spans, "33-39 link=https://byo.org/");
    assert_eq!(document.base.font, "Helvetica");
    // The bold one is a font of its own there.
    assert_eq!(document.loses, Vec::<String>::new());
}

#[test]
fn word_pad() {
    let (content, document) = open(concat!(
        "{\\rtf1\\ansi\\ansicpg1252\\deff0\\nouicompat\\deflang1033{\\fonttbl{\\f0\\fnil\\fcharset0 Calibri;}",
        "{\\f1\\fnil\\fcharset2 Symbol;}}\r\n",
        "{\\*\\generator Riched20 10.0.19041}\\viewkind4\\uc1 \r\n",
        "\\pard\\sa200\\sl276\\slmult1\\b\\f0\\fs22\\lang7 Gr\\'fc\\'dfe\\b0  an \\i alle\\i0\\par\r\n",
        "\r\n\\pard{\\pntext\\f1\\'B7\\tab}{\\*\\pn\\pnlvlblt\\pnf1\\pnindent0{\\pntxtb\\'B7}}",
        "\\fi-360\\li720\\sa200 eins\\par\r\n",
        "{\\pntext\\f1\\'B7\\tab}zwei\\par\r\n",
        "\r\n\\pard{\\pntext\\f0 1.\\tab}{\\*\\pn\\pnlvlbody\\pnf0\\pnindent0\\pnstart1\\pndec{\\pntxta.}}",
        "\\fi-360\\li720 drei\\par\r\n",
        "\r\n\\pard\\sa200 Ende\\par\r\n}\r\n\0",
    ));
    assert_eq!(content.text, "Grüße an alle\neins\nzwei\ndrei\nEnde");
    assert_eq!(content.spans, "0-5 bold, 9-13 italic");
    assert_eq!(content.paragraphs, "1 bullet, 2 bullet, 3 number");
    assert_eq!((&*document.base.font, document.base.size), ("Calibri", 22));
    assert!(document.loses.is_empty(), "{:?}", document.loses);
}

#[test]
fn libre_office() {
    let (content, document) = open(concat!(
        "{\\rtf1\\ansi\\deff3\\adeflang1025\n",
        "{\\fonttbl{\\f0\\froman\\fprq2\\fcharset0 Times New Roman;}{\\f1\\froman\\fprq2\\fcharset2 Symbol;}",
        "{\\f3\\froman\\fprq2\\fcharset0 Liberation Serif{\\*\\falt Times New Roman};}}\n",
        "{\\colortbl;\\red0\\green0\\blue0;\\red0\\green0\\blue128;}\n",
        "{\\stylesheet{\\s0\\snext0\\widctlpar\\f3\\fs24 Normal;}\n",
        "{\\s1\\sbasedon15\\snext16\\ilvl0\\outlinelevel0\\sb240\\sa120\\fs36\\b Heading 1;}\n",
        "{\\*\\cs17\\snext17\\cf2\\ul Internet Link;}\n",
        "{\\s18\\sbasedon0\\li567 Quotations;}}",
        "{\\*\\listtable{\\list\\listtemplateid1{\\listlevel\\levelnfc0\\leveljc0\\levelstartat1",
        "{\\leveltext \\'02\\'00.;}{\\levelnumbers\\'01;}\\fi-360\\li720}\\listid1}}",
        "{\\listoverridetable{\\listoverride\\listid1\\listoverridecount0\\ls1}}",
        "{\\*\\generator LibreOffice/24.2 Linux}{\\info{\\author Someone}{\\creatim\\yr2026}}",
        "{\\*\\userprops}\\deftab709\\sectd\\sbknone\n",
        "{\\*\\ftnsep\\chftnsep}\\pgndec\\pard\\plain \\s1\\ql\\ilvl0\\outlinelevel0\\sb240\\fs36\\b{\\rtlch \\ltrch\\loch\n",
        "Kapitel}\n",
        "\\par \\pard\\plain \\s0\\widctlpar\\f3\\fs24{\\rtlch \\ltrch\\loch\n",
        "Siehe }{\\field{\\*\\fldinst HYPERLINK \"https://byo.org/\" }{\\fldrslt {\\rtlch \\ltrch\\cf2\\ul\\loch\n",
        "hier}{}}}\n",
        "\\par \\pard\\plain \\s0{\\listtext\\pard\\plain  1.\\tab}\\ilvl0\\ls1 \\li720\\fi-360{\\loch\n",
        "erstens}\n",
        "\\par \\pard\\plain \\s18\\li567{\\loch\nZitat}\n",
        "\\par }",
    ));
    assert_eq!(content.text, "Kapitel\nSiehe hier\nerstens\nZitat");
    assert_eq!(content.paragraphs, "0 heading-1, 2 number, 3 quote");
    assert_eq!(content.spans, "14-18 link=https://byo.org/");
    assert_eq!(document.base.font, "Liberation Serif");
    assert!(document.loses.is_empty(), "{:?}", document.loses);
}

#[test]
fn letters() {
    let of = |text: &str| body(text).0.text;
    assert_eq!(
        of("a\\'e4\\'80\\ldblquote x\\rdblquote\\emdash y"),
        "aä€“x”—y"
    );
    // What follows `\u` is for others, however it is written.
    assert_eq!(of("\\u228?b\\u228\\'e4b"), "äbäb");
    assert_eq!(of("{\\uc2\\u26085\\'93\\'fax}\\u26085?y"), "日x日y");
    assert_eq!(of("\\uc0\\u-10179\\u-8704 z\\u-4 "), "😀z\u{fffc}");
    assert_eq!(of("\\u-10179?x"), "x", "only a half");
    assert_eq!(of("\\u-8704?"), "\u{fffd}");
    assert_eq!(of("{\\uc3\\u228 a}bc"), "äbc", "not beyond the group");
    assert_eq!(of("a\\~b\\_c\\-d\\\\\\{\\}"), "a\u{a0}b\u{2011}cd\\{}");
    assert_eq!(of("a\\tab b\\line c\\\nd\\\r\ne"), "a\tb\nc\nd\ne");
    assert_eq!(of("a{\\v secret}b\\bin5 {{{\\'x"), "abx");
    let russian =
        "{\\rtf1\\ansi\\ansicpg1251{\\fonttbl{\\f0 A;}{\\f1\\fcharset161 B;}}\\'cf{\\f1 \\'e1}}";
    assert_eq!(open(russian).0.text, "Пα");
    let mac = "{\\rtf1\\mac \\'a5\\'8a}";
    assert_eq!(open(mac).0.text, "•ä");
}

#[test]
fn styles_go_with_groups() {
    let (content, _) = body("{\\b a{\\i b\\b0 c}d}e\\ul f\\ulnone g{\\strike h}{\\f1 i}\\plain j");
    assert_eq!(content.text, "abcdefghij");
    assert_eq!(
        content.spans,
        "0-1 bold, 1-2 bold italic, 2-3 italic, 3-4 bold, 5-6 underline, 7-8 strike, 8-9 code"
    );
}

#[test]
fn headings_by_size() {
    let filler = "Some text that is longer than all of these headings together\\par ";
    let text = format!(
        "{filler}{{\\b\\fs48 One}}\\par {{\\fs34 Two}}\\par {{\\b\\fs28 Three}}\\par {{\\fs28 No}}\\par"
    );
    let (content, document) = body(&text);
    assert_eq!(content.paragraphs, "1 heading-1, 2 heading-2, 3 heading-3");
    assert_eq!(content.spans, "");
    assert_eq!(document.loses, ["fonts and sizes"]);
    // If all of it is large, none of it is a heading.
    assert_eq!(body("\\fs60 Large\\par and more").0.paragraphs, "");
}

#[test]
fn what_is_lost_is_known() {
    let of = |text: &str| body(text).1.loses.join(", ");
    assert_eq!(of("a{\\pict\\wmetafile8 0102ff}b"), "pictures");
    assert_eq!(body("a{\\pict\\wmetafile8 0102ff}b").0.text, "ab");
    assert_eq!(body("{{\\NeXTGraphic a.png \\width64}\\'ac}b").0.text, "b");
    assert_eq!(of("\\qc a"), "alignment");
    assert_eq!(of("\\qc\\pard a"), "");
    assert_eq!(of("\\li720 a"), "indents");
    assert_eq!(of("{\\super 2}"), "superscript and subscript");
    assert_eq!(of("{\\header x}{\\footer y}a"), "headers and footers");
    let (content, document) = body("\\trowd\\intbl a\\cell b\\cell\\row c");
    assert_eq!(content.text, "a\tb\t\nc");
    assert_eq!(document.loses, ["tables"]);
    let colors = |text: &str| {
        let start = "{\\rtf1{\\colortbl;\\red255\\green0\\blue0;\\red9\\green9\\blue9;\\red255\\green255\\blue255;}";
        open(&format!("{start}{text}}}")).1.loses.join(", ")
    };
    assert_eq!(colors("{\\cf1 a}"), "colors");
    assert_eq!(colors("{\\cf2\\cb3 a}{\\cf1  }{\\cf99 b}{\\cf-1 c}"), "");
    assert_eq!(colors("{\\highlight1 a}"), "colors");
}

#[test]
fn links() {
    let link = |inst: &str| {
        let (content, _) = body(&format!(
            "{{\\field{{\\*\\fldinst{{{inst}}}}}{{\\fldrslt{{\\ul x}}}}}}y"
        ));
        assert_eq!(content.text, "xy");
        content.spans
    };
    assert_eq!(
        link("HYPERLINK \"https://a.org/b c\""),
        "0-1 link=https://a.org/b%20c"
    );
    assert_eq!(
        link(" HYPERLINK https://a.org/ "),
        "0-1 link=https://a.org/"
    );
    assert_eq!(link("HYPERLINK \\\\l \"here\""), "0-1 underline");
    assert_eq!(link("HYPERLINK \"javascript:x\""), "0-1 underline");
    assert_eq!(link("PAGE"), "0-1 underline");
    // Both versions of the same text
    assert_eq!(body("a{\\upr{old}{\\*\\ud{n\\u228 ?w}}}b").0.text, "anäwb");
}

#[test]
fn broken_files() {
    assert_eq!(read(b"plain"), None);
    for text in [
        "{\\rtf",
        "{\\rtf1",
        "{\\rtf1 a",
        "{\\rtf1 a}}}}{{ b",
        "{\\rtf1 \\",
        "{\\rtf1 \\'",
        "{\\rtf1 \\'4",
        "{\\rtf1 \\bin99999999999 a}",
        "{\\rtf1 \\bin-5 a}",
        "{\\rtf1 \\u}",
        "{\\rtf1 \\u99999999999 \\uc-1\\u5}",
        "{\\rtf1\\ansicpg-7\\fs-5\\f-1\\cf-3\\ls-1\\s-9 a\\'ff}",
        "{\\rtf1{\\fonttbl{\\f0",
        "{\\rtf1{\\field{\\fldrslt a}}}",
        "{\\rtf1{\\fldinst a}\\fldrslt b}",
        "{\\rtf1\\fs1 a\\fs2147483647 b}",
        "{\\rtf1\\outlinelevel99 a}",
    ] {
        let document = read(text.as_bytes()).unwrap();
        assert!(!document.paragraphs.is_empty(), "{text}");
        write(&document.paragraphs, &document.base, document.writing);
    }
    assert_eq!(open("{\\rtf1 a}}}}{{ b").0.text, "a");
}

#[test]
fn large_and_deep_files() {
    let deep = format!(
        "{{\\rtf1 a{}b{}c}}",
        "{".repeat(200_000),
        "}".repeat(200_000)
    );
    let (content, document) = open(&deep);
    assert_eq!(content.text, "ac");
    assert_eq!(document.loses.len(), 1);
    // This would take minutes if anything was looked at again and again.
    let many = "{\\b a}{\\i b}\\par ".repeat(50_000);
    assert_eq!(body(&many).0.text.len(), 150_000 - 1);
    let endless = "\\par ".repeat(300_000);
    let (_, document) = body(&endless);
    assert!(document.paragraphs.len() <= PARAGRAPHS + 1);
    assert_eq!(document.loses, ["everything after the size limit"]);
}

/// Whatever is in a file, nothing panics, and what we write of it is what we read.
#[test]
fn random_files() {
    let parts = [
        "{",
        "}",
        "\\",
        "\\b ",
        "\\par ",
        "\\u8226 ?",
        "\\'e4",
        "x y",
        "\\*",
        "\\fldinst ",
        "\\field",
        "\\fldrslt ",
        "\\ls1",
        "{\\listtext 1.}",
        "\\pard",
        "\\uc3",
        "\\fs40 ",
        "\\line ",
        "\\bin3 ",
        "\\fonttbl",
        "\\f1 Courier;",
        "\\stylesheet",
        "\\s1 heading 1;",
        ";",
        "\\upr",
        "\\ud",
        "é",
        "\\cell",
        "\\u-10179 ",
        "\\i0",
        "HYPERLINK \"a:b\"",
        "\n",
    ];
    let mut seed = 7u32;
    let mut random = move |n: usize| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        (seed >> 16) as usize % n
    };
    for _ in 0..3000 {
        let mut text = "{\\rtf1".to_owned();
        for _ in 0..random(60) {
            text.push_str(parts[random(parts.len())]);
        }
        let (first, document) = open(&text);
        let again = read(&write(
            &document.paragraphs,
            &document.base,
            document.writing,
        ))
        .unwrap();
        assert_eq!(
            Content::from_paragraphs(&again.paragraphs).text,
            first.text,
            "{text}"
        );
        assert_eq!(first.to_paragraphs().len(), document.paragraphs.len());
    }
}
