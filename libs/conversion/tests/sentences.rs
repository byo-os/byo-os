//! Typical sentences with the real dictionaries, if they are there: in `BYO_INPUT`, or where `fetch.sh` puts them.

use byo_conversion::{Chinese, Japanese, Segment, Variant};
use std::path::PathBuf;

fn folder(file: &str) -> Option<PathBuf> {
    let folder = match std::env::var_os("BYO_INPUT") {
        Some(folder) => PathBuf::from(folder),
        None => match std::env::var_os("XDG_DATA_HOME") {
            Some(folder) => PathBuf::from(folder),
            None => PathBuf::from(std::env::var_os("HOME")?).join(".local/share"),
        }
        .join("byo/input"),
    };
    let is_there = folder.join(file).exists();
    if !is_there {
        eprintln!("There is no {file}, so this isn't tested");
    }
    is_there.then_some(folder)
}

/// Not all of them can be right, as some have several meanings. This is so that it doesn't get worse.
fn check(sentences: &str, least: usize, convert: impl Fn(&str) -> String) {
    let mut right = 0;
    for (typed, expected) in sentences.lines().filter_map(|line| line.split_once('\t')) {
        let text = convert(typed);
        if text == expected {
            right += 1;
        } else {
            println!("{text}   {expected}");
        }
    }
    assert!(right >= least, "only {right} are right");
}

fn first(chinese: &Chinese, typed: &str) -> String {
    let first = chinese.candidates(typed, 1).pop();
    first.map_or(String::new(), |first| first.text)
}

#[test]
fn japanese() {
    let Some(folder) = folder("japanese.dict") else {
        return;
    };
    let japanese = Japanese::open(&folder).unwrap();
    check(include_str!("sentences/japanese.tsv"), 28, |typed| {
        japanese
            .convert(typed)
            .into_iter()
            .map(|segment| segment.text)
            .collect()
    });
    let segments = japanese.convert("きょうはいいてんきですね");
    assert_eq!(segments.len(), 2);
    assert_eq!(segments[0].text, "今日は");
    let segments = japanese.convert("さいとうさん");
    let list = japanese.candidates(&segments, 0);
    assert!(
        list.iter()
            .take(5)
            .any(|candidate| candidate.text == "齋藤さん")
    );
    let arrow = japanese.candidates(&japanese.convert("やじるし"), 0);
    assert!(arrow.iter().any(|candidate| candidate.text == "→"));
    assert!(
        japanese
            .predict("ありがと", 5)
            .iter()
            .any(|word| word.text.starts_with("ありがとう"))
    );
}

#[test]
fn simplified() {
    let Some(folder) = folder("chinese-simplified.dict") else {
        return;
    };
    let chinese = Chinese::open(&folder, Variant::Simplified).unwrap();
    let least = if folder.join("chinese-pairs.dict").exists() {
        35
    } else {
        34
    };
    check(include_str!("sentences/simplified.tsv"), least, |typed| {
        first(&chinese, typed)
    });
    assert_eq!(chinese.split("xianshi"), ["xian", "shi"]);
    let list = chinese.candidates("nh", 20);
    assert!(list.iter().any(|candidate| candidate.text == "你好"));
}

#[test]
fn traditional() {
    let Some(folder) = folder("chinese-traditional.dict") else {
        return;
    };
    let chinese = Chinese::open(&folder, Variant::Traditional).unwrap();
    let least = if folder.join("chinese-pairs.dict").exists() {
        38
    } else {
        34
    };
    check(include_str!("sentences/traditional.tsv"), least, |typed| {
        first(&chinese, typed)
    });
}

/// What was chosen comes first, also in other sentences, and doesn't change those that have nothing to do with it.
#[test]
fn learning() {
    let history = std::env::temp_dir().join(format!("byo-conversion-{}-real", std::process::id()));
    let _ = std::fs::remove_dir_all(&history);
    if let Some(folder) = folder("japanese.dict") {
        let japanese = Japanese::open(&folder).unwrap().with_history(&history);
        let text = |reading: &str| -> String {
            japanese
                .convert(reading)
                .into_iter()
                .map(|segment| segment.text)
                .collect()
        };
        assert_eq!(text("さいとうさんはきしゃです"), "斉藤さんは記者です");
        let chosen = [("さいとうさんは", "齋藤さんは"), ("あついです", "熱いです")];
        for (reading, text) in chosen {
            japanese.learn(&[Segment {
                reading: reading.into(),
                text: text.into(),
            }]);
        }
        assert_eq!(text("さいとうさんはきしゃです"), "齋藤さんは記者です");
        assert_eq!(text("さいとうにあいました"), "齋藤に会いました");
        assert_eq!(text("おちゃがあつい"), "お茶が熱い");
        assert_eq!(
            text("よろしくおねがいいたします"),
            "よろしくお願いいたします"
        );
    }
    if let Some(folder) = folder("chinese-simplified.dict") {
        let chinese = Chinese::open(&folder, Variant::Simplified)
            .unwrap()
            .with_history(&history);
        assert_eq!(first(&chinese, "quanli"), "权利");
        chinese.learn("quanli", "权力");
        assert_eq!(first(&chinese, "quanli"), "权力");
        assert_ne!(first(&chinese, "woshiliuxiaoguang"), "我是刘晓光");
        chinese.learn("liuxiaoguang", "刘晓光");
        assert_eq!(first(&chinese, "woshiliuxiaoguang"), "我是刘晓光");
        assert_eq!(first(&chinese, "lxg"), "刘晓光");
        assert_eq!(first(&chinese, "nihao"), "你好");
    }
    let _ = std::fs::remove_dir_all(&history);
}
