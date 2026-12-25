//! Tests of the `byo` command-line tool.

use std::io::Write;
use std::process::{Command, Stdio};

/// Run `byo` with some input. Returns whether it succeeded, and what it printed.
fn byo(args: &[&str], input: &str) -> (bool, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_byo"))
        .args(args)
        .env_remove("BYO_EMPTY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(input.as_bytes()).unwrap();
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    (output.status.success(), printed)
}

#[test]
fn negative_values() {
    let input = r#"x=-91.4 y="a  b" down ~gone z=1 z=2"#;
    assert_eq!(byo(&["prop", "x"], input), (true, "-91.4\n".into()));
    assert_eq!(byo(&["prop", "y"], input), (true, "a  b\n".into()));
    assert_eq!(byo(&["prop", "z"], input), (true, "2\n".into()));
    assert_eq!(byo(&["prop", "down"], input), (true, "".into()));
    assert_eq!(byo(&["prop", "gone"], input), (false, "".into()));
    assert_eq!(byo(&["prop", "x"], "_"), (false, "".into()));
    let (_, props) = byo(&["props"], input);
    assert!(props.starts_with("x\t-91.4\tvalue\ny\ta  b\tvalue\ndown\t\tflag\ngone\t\tremove\n"));
}

#[test]
fn body_keeps_values() {
    let input = r#"+view a { +text t content="two  spaces, \"  quoted\"\tand a tab" +view b }"#;
    let (ok, record) = byo(&["parse", "--raw"], input);
    assert!(ok);
    assert_eq!(record.lines().count(), 1);
    let body = record.trim_end().rsplit('\t').next().unwrap();
    let (_, children) = byo(&["children"], body);
    let props = children.lines().next().unwrap().split('\t').nth(4).unwrap();
    let (_, content) = byo(&["prop", "content"], props);
    assert_eq!(content, "two  spaces, \"  quoted\"\tand a tab\n");
    assert_eq!(children.lines().count(), 2);
}

#[test]
fn bad_batches_are_skipped() {
    let input = "\x1b_B+view a\x1b\\\x1b_B+view }\x1b\\\x1b_B+view b\x1b\\";
    let (ok, records) = byo(&["parse"], input);
    assert!(ok);
    assert_eq!(records, "+\tview\t_\ta\t_\t_\n+\tview\t_\tb\t_\t_\n");
}
