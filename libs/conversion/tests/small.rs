//! With tiny dictionaries that are made here, as the real ones aren't always there.

use byo_conversion::chinese::layout as zh;
use byo_conversion::format::{Writer, pack, write_keys};
use byo_conversion::japanese::layout as ja;
use byo_conversion::{Candidate, Chinese, Fuzzy, Japanese, Segment, Variant};
use std::collections::BTreeMap;
use std::path::PathBuf;

const NOUN: u16 = 1;
const PARTICLE: u16 = 2;
const NUMBER: u16 = 3;
const KINDS: usize = 4;

/// Nouns and particles, which rather follow each other than others of their kind
fn japanese_bytes() -> Vec<u8> {
    let words = [
        ("きょう", NOUN, 3000, "今日"),
        ("きょう", NOUN, 4000, "京"),
        ("は", PARTICLE, 100, "は"),
        ("は", NOUN, 5000, "歯"),
        ("きしゃ", NOUN, 4000, "記者"),
        ("きしゃ", NOUN, 4300, "貴社"),
        ("きしゃ", NOUN, 4500, "汽車"),
        ("きしゃべん", NOUN, 6000, "汽車弁"),
        ("の", PARTICLE, 100, "の"),
        ("がつ", PARTICLE, 1000, "月"),
        ("ぱん", NOUN, 3000, "パン"),
    ];
    let mut readings: BTreeMap<Vec<u16>, Vec<_>> = BTreeMap::new();
    for word in words {
        let symbols = word.0.chars().map(ja::symbol).collect();
        readings.entry(symbols).or_default().push(word);
    }
    let mut sections = vec![Vec::new(); 13];
    let mut count = 0u32;
    for list in readings.values() {
        sections[ja::FIRST].extend(count.to_le_bytes());
        for (reading, kind, cost, text) in list {
            for number in [*kind, *kind, *cost] {
                sections[ja::WORDS].extend(number.to_le_bytes());
            }
            let text = match text {
                _ if text == reading => ja::SAME,
                &"パン" => ja::KATAKANA,
                _ => pack(&mut sections[ja::TEXTS], text).unwrap(),
            };
            sections[ja::WORDS].extend(text.to_le_bytes());
            count += 1;
        }
    }
    sections[ja::FIRST].extend(count.to_le_bytes());
    [sections[ja::KEY_OFFSETS], sections[ja::KEY_SYMBOLS]] =
        write_keys(readings.keys().map(Vec::as_slice), 1);
    let mut bits = 0u16;
    for right in 0..KINDS {
        for left in 0..KINDS {
            let is_particle = left == PARTICLE.into();
            let cost = if is_particle == (right == 0 || right == PARTICLE.into()) {
                5000u16
            } else {
                500
            };
            sections[ja::CONNECTIONS].extend(cost.to_le_bytes());
            bits |= u16::from(!is_particle) << (right * KINDS + left);
        }
    }
    sections[ja::BOUNDARIES] = bits.to_le_bytes().to_vec();
    for kind in 0..KINDS as u16 {
        let flags = if kind == PARTICLE { ja::FUNCTION } else { 0 };
        for number in [0, 0, flags] {
            sections[ja::KINDS].extend(number.to_le_bytes());
        }
    }
    for number in [KINDS as u16, NOUN, NUMBER] {
        sections[ja::META].extend(number.to_le_bytes());
    }
    // One sign that is only offered
    let sign: Vec<u16> = "きょう".chars().map(ja::symbol).collect();
    [sections[ja::MORE_OFFSETS], sections[ja::MORE_SYMBOLS]] =
        write_keys([sign.as_slice()].into_iter(), 1);
    pack(&mut sections[ja::MORE_TEXTS], "叫");
    pack(&mut sections[ja::MORE_TEXTS], "単漢字");
    let length = sections[ja::MORE_TEXTS].len() as u32;
    sections[ja::MORE_FIRST] = [0, length]
        .iter()
        .flat_map(|at: &u32| at.to_le_bytes())
        .collect();
    Writer {
        kind: *ja::KIND,
        stamp: 0,
        sections,
    }
    .finish()
}

fn japanese() -> Japanese {
    Japanese::from_bytes(japanese_bytes()).unwrap()
}

fn joined(segments: &[Segment]) -> String {
    let texts: Vec<&str> = segments
        .iter()
        .map(|segment| segment.text.as_str())
        .collect();
    texts.join("|")
}

fn texts(candidates: &[Candidate]) -> Vec<&str> {
    candidates
        .iter()
        .map(|candidate| candidate.text.as_str())
        .collect()
}

fn folder(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("byo-conversion-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

#[test]
fn sentences_in_segments() {
    let japanese = japanese();
    let segments = japanese.convert("きょうはきしゃのぱん");
    assert_eq!(joined(&segments), "今日は|記者の|パン");
    assert_eq!(segments[0].reading, "きょうは");
    assert_eq!(joined(&japanese.convert("")), "");
    // What is unknown stays, and numbers belong to what is counted.
    assert_eq!(
        joined(&japanese.convert("ぬきょうは")).replace('|', ""),
        "ぬ今日は"
    );
    assert_eq!(joined(&japanese.convert("12がつ")), "12月");
    assert_eq!(
        joined(&japanese.convert("ABCは漢")).replace('|', ""),
        "ABCは漢"
    );
}

#[test]
fn segments_that_somebody_has_set() {
    let japanese = japanese();
    assert_eq!(
        joined(&japanese.convert_with("きょうはきしゃの", &[3])),
        "今日|は|記者の"
    );
    let segments = japanese.convert_with("きょうはきしゃの", &[8]);
    assert_eq!(joined(&segments), "今日は記者の");
    assert_eq!(segments.len(), 1);
    // More than there is
    assert_eq!(japanese.convert_with("きょう", &[2, 9, 4]).len(), 2);
    let readings: String = japanese
        .convert_with("きょうはきしゃの", &[1, 0, 3])
        .iter()
        .map(|segment| segment.reading.as_str())
        .collect();
    assert_eq!(readings, "きょうはきしゃの");
}

#[test]
fn very_long_text_is_converted_in_parts() {
    let long = "きょうは".repeat(300);
    let segments = japanese().convert(&long);
    assert_eq!(segments.len(), 300);
    assert_eq!(joined(&segments).replace('|', ""), "今日は".repeat(300));
    assert_eq!(japanese().convert_with(&long, &[4; 300]), segments);
}

#[test]
fn candidates_of_a_segment() {
    let japanese = japanese();
    let segments = japanese.convert("きしゃのきょう");
    let list = japanese.candidates(&segments, 0);
    assert_eq!(texts(&list)[..3], ["記者の", "貴社の", "汽車の"]);
    assert!(list.iter().all(|candidate| candidate.length == 4));
    let katakana = list
        .iter()
        .find(|candidate| candidate.text == "キシャノ")
        .unwrap();
    assert_eq!(katakana.note.as_deref(), Some("カタカナ"));
    let list = japanese.candidates(&segments, 1);
    let list = texts(&list);
    assert!(
        ["今日", "京", "きょう", "キョウ", "ｷｮｳ", "叫"]
            .iter()
            .all(|text| list.contains(text)),
        "{list:?}"
    );
    assert!(japanese.candidates(&segments, 2).is_empty());
}

#[test]
fn words_that_go_on() {
    let japanese = japanese();
    assert_eq!(texts(&japanese.predict("きし", 2)), ["記者", "貴社"]);
    assert_eq!(texts(&japanese.predict("きしゃ", 5)), ["汽車弁"]);
    assert!(japanese.predict("ぬ", 5).is_empty());
    assert!(japanese.predict("", 5).is_empty());
}

#[test]
fn what_was_chosen_comes_first() {
    let folder = folder("japanese");
    let japanese = japanese().with_history(&folder);
    let chosen = Segment {
        reading: "きしゃの".into(),
        text: "汽車の".into(),
    };
    japanese.learn(std::slice::from_ref(&chosen));
    assert_eq!(joined(&japanese.convert("きしゃの")), "汽車の");
    // Also with something else after it
    assert_eq!(
        joined(&japanese.convert("きょうはきしゃは")),
        "今日は|汽車は"
    );
    assert_eq!(texts(&japanese.predict("きし", 3))[..2], ["汽車の", "汽車"]);
    drop(japanese);
    let japanese = self::japanese().with_history(&folder);
    assert_eq!(joined(&japanese.convert("きしゃの")), "汽車の");
    // Something that isn't in the dictionary
    japanese.learn(&[Segment {
        reading: "きょうの".into(),
        text: "恭野".into(),
    }]);
    assert_eq!(joined(&japanese.convert("きょうの")), "恭野");
    japanese.forget(&chosen);
    japanese.forget(&Segment {
        reading: "きしゃ".into(),
        text: "汽車".into(),
    });
    assert_eq!(joined(&japanese.convert("きしゃの")), "記者の");
    drop(japanese);
    std::fs::remove_dir_all(folder).unwrap();
}

/// Characters with their readings, which are the names of syllables and tones, and costs
fn chinese_bytes() -> (Vec<u8>, Vec<u8>) {
    let words = [
        ("ni3", 3000, "你"),
        ("ni2", 5000, "泥"),
        ("hao3", 3000, "好"),
        ("hao4", 5000, "号"),
        ("ni3 hao3", 3500, "你好"),
        ("ni3 hao3 ma5", 5000, "你好吗"),
        ("xian1", 3000, "先"),
        ("xi1", 4000, "西"),
        ("an1", 4000, "安"),
        ("xi1 an1", 3800, "西安"),
        ("shi4", 2500, "是"),
        ("shi4", 2600, "事"),
        ("ma5", 3500, "吗"),
        ("zhong1", 3500, "中"),
        ("zhong1 guo2", 3000, "中国"),
        ("guo2", 4000, "国"),
        ("zong3", 3600, "总"),
    ];
    let mut names: Vec<&str> = words
        .iter()
        .flat_map(|word| word.0.split(' '))
        .map(|name| &name[..name.len() - 1])
        .collect();
    names.sort_unstable();
    names.dedup();
    let mut readings: BTreeMap<Vec<u16>, Vec<_>> = BTreeMap::new();
    for (number, (reading, cost, text)) in (1u32..).zip(words) {
        let key = reading
            .split(' ')
            .map(|name| names.binary_search(&&name[..name.len() - 1]).unwrap() as u16 + 1)
            .collect();
        let tones: Vec<u8> = reading
            .split(' ')
            .map(|name| name.as_bytes()[name.len() - 1] - b'0')
            .map(|tone| tone | 1 << (tone + 2))
            .collect();
        readings
            .entry(key)
            .or_default()
            .push((number, cost, text, tones));
    }
    let mut sections = vec![Vec::new(); 6];
    let mut count = 0u32;
    for list in readings.values() {
        sections[zh::FIRST].extend(count.to_le_bytes());
        for (number, cost, text, tones) in list {
            sections[zh::WORDS].extend((*cost as u16).to_le_bytes());
            sections[zh::WORDS].extend(0u16.to_le_bytes());
            let place = pack(&mut sections[zh::TEXTS], text).unwrap();
            sections[zh::TEXTS].extend(tones);
            sections[zh::WORDS].extend(place.to_le_bytes());
            sections[zh::WORDS].extend(number.to_le_bytes());
            count += 1;
        }
    }
    sections[zh::FIRST].extend(count.to_le_bytes());
    [sections[zh::KEY_OFFSETS], sections[zh::KEY_SYMBOLS]] =
        write_keys(readings.keys().map(Vec::as_slice), 2);
    sections[zh::SYLLABLES] = names.join("\n").into_bytes();
    let words_file = Writer {
        kind: *zh::KIND,
        stamp: 5,
        sections,
    };
    // Only that 事 often follows 好
    let mut pairs = vec![Vec::new(); 4];
    let index = |number: u32| number;
    for number in 0..=words.len() as u32 {
        pairs[zh::INDEX].extend(index(number).to_le_bytes());
        let cost = number
            .checked_sub(1)
            .map_or(9000, |word| words[word as usize].1);
        pairs[zh::SINGLE].extend((cost as u16).to_le_bytes());
        pairs[zh::SINGLE].extend(100i16.to_le_bytes());
        pairs[zh::PAIR_FIRST].extend(u32::from(number > 3).to_le_bytes());
    }
    pairs[zh::PAIR_FIRST].extend(1u32.to_le_bytes());
    pairs[zh::PAIR].extend(&(12u32 << zh::PAIR_COST_BITS | 3).to_le_bytes()[..3]);
    let pairs_file = Writer {
        kind: *zh::PAIRS_KIND,
        stamp: 5,
        sections: pairs,
    };
    (words_file.finish(), pairs_file.finish())
}

fn chinese(pairs: bool) -> Chinese {
    let (words, file) = chinese_bytes();
    Chinese::from_bytes(words, pairs.then_some(file), Variant::Simplified).unwrap()
}

fn best(chinese: &Chinese, typed: &str) -> String {
    let list = chinese.candidates(typed, 1);
    assert_eq!(
        list.first().map_or(0, |first| first.length),
        typed.chars().count()
    );
    list.into_iter()
        .next()
        .map_or(String::new(), |first| first.text)
}

#[test]
fn pinyin() {
    let chinese = chinese(false);
    let list = chinese.candidates("nihaoma", 50);
    let shown: Vec<(&str, usize)> = list
        .iter()
        .map(|one| (one.text.as_str(), one.length))
        .collect();
    assert_eq!(shown, [("你好吗", 7), ("你好", 5), ("你", 2), ("泥", 2)]);
    assert_eq!(chinese.candidates("nihaoma", 2).len(), 2);
    assert_eq!(best(&chinese, "NiHao"), "你好");
    assert!(chinese.candidates("", 5).is_empty());
    assert!(chinese.candidates("''", 5).is_empty());
}

/// Keys with several letters, as ② to ⑨
#[test]
fn nine_keys() {
    let chinese = chinese(false);
    assert_eq!(best(&chinese, "⑥④④②⑥"), "你好");
    let list = chinese.candidates("⑥④④②⑥⑥②", 50);
    assert_eq!((list[0].text.as_str(), list[0].length), ("你好吗", 7));
    assert_eq!(best(&chinese, "⑨④'②⑥"), "西安");
}

#[test]
fn dividing() {
    let chinese = chinese(false);
    assert_eq!(chinese.split("nihaoma"), ["ni", "hao", "ma"]);
    assert_eq!(chinese.split("xian"), ["xian"]);
    assert_eq!(chinese.split("xi'an"), ["xi", "an"]);
    assert_eq!(best(&chinese, "xian"), "先");
    assert_eq!(best(&chinese, "xi'an"), "西安");
    // The apostrophe belongs to what is before it.
    let list = chinese.candidates("xi'an", 9);
    assert_eq!(list.iter().find(|one| one.text == "西").unwrap().length, 3);
    assert_eq!(chinese.split("nh"), ["n", "h"]);
    assert!(chinese.split("").is_empty());
}

#[test]
fn abbreviations() {
    let chinese = chinese(false);
    for typed in ["nh", "nih", "nihao", "niha", "nhao"] {
        assert_eq!(best(&chinese, typed), "你好", "{typed}");
    }
    assert_eq!(best(&chinese, "zhg"), "中国");
    assert_eq!(best(&chinese, "zg"), "中国");
    assert_eq!(best(&chinese, "nhm"), "你好吗");
    assert_eq!(best(&chinese, "ni号1"), "你号1");
}

#[test]
fn tones_and_zhuyin() {
    let chinese = chinese(false);
    assert_eq!(best(&chinese, "ni2"), "泥");
    assert_eq!(best(&chinese, "hao4"), "号");
    assert_eq!(best(&chinese, "ㄋㄧˇㄏㄠˇ"), "你好");
    assert_eq!(best(&chinese, "ㄋㄧˊ"), "泥");
    assert_eq!(best(&chinese, "ㄋㄏ"), "你好");
    assert_eq!(best(&chinese, "ㄒㄧㄢ"), "先");
    assert_eq!(chinese.split("ㄋㄧˇㄏㄠˇ"), ["ㄋㄧˇ", "ㄏㄠˇ"]);
    // A wrong tone isn't the end.
    assert_eq!(best(&chinese, "ni4hao4"), "你好");
}

#[test]
fn similar_sounds() {
    assert_eq!(best(&chinese(false), "zongguo"), "总国");
    let chinese = chinese(false).with_fuzzy(Fuzzy {
        retroflex: true,
        ..Fuzzy::default()
    });
    assert_eq!(best(&chinese, "zongguo"), "中国");
    assert_eq!(best(&chinese, "zong"), "总");
}

#[test]
fn words_after_others() {
    assert_eq!(best(&chinese(false), "haoshi"), "好是");
    assert_eq!(best(&chinese(true), "haoshi"), "好事");
    assert_eq!(best(&chinese(true), "shi"), "是");
    // Pairs that were made for other words aren't used.
    let (words, mut pairs) = chinese_bytes();
    pairs[16] = 6;
    let other = Chinese::from_bytes(words, Some(pairs), Variant::Simplified).unwrap();
    assert_eq!(best(&other, "haoshi"), "好是");
}

#[test]
fn own_words() {
    let folder = folder("chinese");
    let chinese = chinese(true).with_history(&folder);
    chinese.learn("ni", "泥");
    assert_eq!(best(&chinese, "ni"), "泥");
    assert_eq!(best(&chinese, "nihao"), "你好");
    // Put together out of characters
    chinese.learn("zhongan", "中安");
    chinese.learn("nihao", "hello");
    drop(chinese);
    let chinese = self::chinese(true).with_history(&folder);
    assert_eq!(best(&chinese, "zhongan"), "中安");
    assert_eq!(best(&chinese, "zha"), "中安");
    assert_eq!(best(&chinese, "zhonganshi"), "中安是");
    chinese.forget("zhongan", "中安");
    assert_ne!(chinese.candidates("zha", 1)[0].text, "中安");
    drop(chinese);
    let text = std::fs::read_to_string(folder.join("chinese-simplified.txt")).unwrap();
    assert!(text.contains("ni\t泥\t1") && !text.contains("hello"));
    std::fs::remove_dir_all(folder).unwrap();
}

/// Whatever is in the files, it may only give wrong words.
#[test]
fn damaged_files_do_not_end_it() {
    let mut random = 1u32;
    let mut next = move || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random as usize
    };
    let mut damage = |bytes: &[u8]| {
        let mut bytes = bytes.to_vec();
        for _ in 0..next() % 8 + 1 {
            let at = next() % bytes.len();
            bytes[at] = next() as u8;
        }
        if next() % 8 == 0 {
            bytes.truncate(next() % bytes.len());
        }
        bytes
    };
    let japanese = japanese_bytes();
    let (words, pairs) = chinese_bytes();
    for _ in 0..3000 {
        if let Ok(japanese) = Japanese::from_bytes(damage(&japanese)) {
            let segments = japanese.convert("きょうはきしゃの12がつ");
            japanese.candidates(&segments, 0);
            japanese.predict("き", 5);
            japanese.learn(&segments);
            japanese.convert("きょうは");
        }
        if let Ok(chinese) =
            Chinese::from_bytes(damage(&words), Some(damage(&pairs)), Variant::Simplified)
        {
            chinese.candidates("nihaoxi'anzhg", 50);
            chinese.split("ㄋㄧˇㄏㄠˇ");
            chinese.learn("nihao", "你好");
        }
    }
}

/// They are opened in one thread, and used in another.
#[test]
fn can_go_to_other_threads() {
    fn check<T: Send + Sync>() {}
    check::<Japanese>();
    check::<Chinese>();
}
