//! Properties that must hold for any input, since it comes from other processes.

use byo::emitter::Emitter;
use byo::lexer::ParseErrorKind;
use byo::parser::{MAX_DEPTH, parse};
use byo::protocol::{Command, Prop};
use byo::scanner::{Handler, Scanner};

const NASTY: &[&str] = &[
    "",
    "-",
    "--",
    "-1",
    "-x",
    "-+",
    "Hello!",
    "a!b",
    "a?b",
    "//x",
    "/",
    "/* x",
    "a/b",
    "a//b",
    ".5",
    "+",
    "_",
    "::x",
    "\\",
    "a\\",
    "\\\"",
    "\"'\\",
    "it's",
    "say \"hi\"",
    "a\nb\r\t\0",
    "\x1b",
    "\x1b\\",
    "\x1b_B+view x\x1b\\",
    "\" +view evil \"",
    "' } -view root '\"",
    "\x07\x7f\u{85}\u{a0}é😀",
];

#[derive(Default)]
struct Out {
    byo: Vec<Vec<u8>>,
    pass: Vec<u8>,
}

impl Handler for Out {
    fn on_byo(&mut self, p: &[u8]) {
        self.byo.push(p.to_vec());
    }
    fn on_passthrough(&mut self, d: &[u8]) {
        self.pass.extend_from_slice(d);
    }
}

fn scan(chunks: &[&[u8]]) -> Out {
    let mut out = Out::default();
    let mut scanner = Scanner::new();
    for c in chunks {
        scanner.feed(c, &mut out);
    }
    out
}

fn assert_round_trips(value: &str) {
    let props = [Prop::val("a", value.to_owned()), Prop::flag("end")];
    let mut buf = Vec::new();
    Emitter::new(&mut buf)
        .frame(|em| em.upsert("view", "x", &props))
        .unwrap();
    let out = scan(&[&buf]);
    assert_eq!(out.byo.len(), 1, "{value:?} broke framing");
    assert!(out.pass.is_empty(), "{value:?} leaked");
    let text = std::str::from_utf8(&out.byo[0]).unwrap();
    let cmds = parse(text).unwrap_or_else(|e| panic!("{value:?} -> {text:?}: {e}"));
    assert!(
        matches!(&cmds[..], [Command::Upsert { props: p, .. }] if p[..] == props),
        "{value:?} -> {text:?} -> {cmds:?}"
    );
}

#[test]
fn values_round_trip() {
    for a in NASTY {
        assert_round_trips(a);
        for b in NASTY {
            assert_round_trips(&format!("{a}{b}"));
        }
    }
    // Every short string over the characters the lexer treats specially.
    let special: Vec<char> = "+-@!?.{}~=,#\"'\\/*: a_\n\x1b".chars().collect();
    for &a in &special {
        for &b in &special {
            for &c in &special {
                assert_round_trips(&String::from_iter([a, b, c]));
            }
        }
    }
}

#[test]
fn macro_literals_are_decoded() {
    let cmds =
        parse(byo::byo_str! { +text t a="say \"hi\"\n\\ \x1b" b=r"c:\d" c="//" d="a!" }).unwrap();
    let Command::Upsert { props, .. } = &cmds[0] else {
        panic!("{cmds:?}")
    };
    assert_eq!(
        props[..],
        [
            Prop::val("a", "say \"hi\"\n\\ \x1b"),
            Prop::val("b", r"c:\d"),
            Prop::val("c", "//"),
            Prop::val("d", "a!"),
        ]
    );
}

#[test]
fn macro_slot_blocks_parse() {
    let cmds = parse(byo::byo_str! { +dialog d { ::header { +text t } } }).unwrap();
    assert!(matches!(&cmds[2], Command::Push { slot: Some(s) } if s == "header"));
}

#[test]
fn slot_block_may_follow_childless_sibling() {
    let cmds = parse("+dialog d { +view a ::header { +text t } }").unwrap();
    assert!(matches!(&cmds[3], Command::Push { slot: Some(s) } if s == "header"));
}

#[test]
fn deep_nesting_is_an_error() {
    let nest = |n: usize| "+v a {".repeat(n) + &"}".repeat(n);
    parse(&nest(MAX_DEPTH)).unwrap();
    for text in [
        nest(MAX_DEPTH + 1),
        nest(200_000),
        "+v a {".to_owned() + &"::s {".repeat(200_000),
    ] {
        assert_eq!(parse(&text).unwrap_err().kind, ParseErrorKind::TooDeep);
    }
}

#[test]
fn scanning_does_not_depend_on_read_boundaries() {
    let input = b"a\x1b\x1b_B+view x\x1b\\\x1b[1mb\x1b\x1b\x1b[0m\x1b_Bx\x1b\x1b\\c\x1b_Btrunc\x1b_B+view y\x1b\\d";
    let whole = scan(&[input]);
    assert_eq!(whole.byo.len(), 3);
    assert_eq!(whole.byo[2], b"+view y");
    assert_eq!(whole.pass, b"a\x1b\x1b[1mb\x1b\x1b\x1b[0mcd");
    for i in 0..input.len() {
        for j in i..input.len() {
            let split = scan(&[&input[..i], &input[i..j], &input[j..]]);
            assert_eq!(split.byo, whole.byo, "{i} {j}");
            assert_eq!(split.pass, whole.pass, "{i} {j}");
        }
    }
}

#[test]
fn escape_sequences_are_not_split_across_reads() {
    let mut calls = Vec::new();
    struct Calls<'a>(&'a mut Vec<Vec<u8>>);
    impl Handler for Calls<'_> {
        fn on_passthrough(&mut self, d: &[u8]) {
            self.0.push(d.to_vec());
        }
    }
    let mut scanner = Scanner::new();
    scanner.feed(b"\x1b", &mut Calls(&mut calls));
    scanner.feed(b"[31m", &mut Calls(&mut calls));
    assert_eq!(calls[0], b"\x1b[");
}

#[test]
fn kitty_ids_with_spaces_are_rewritten() {
    let out = byo::kitty_gfx::rewrite_ids(b"a=t, i=7 ,I=2;AA", |i| i + 100, |i| i + 200).unwrap();
    assert_eq!(out, b"a=t,i=107,I=202;AA");
}
