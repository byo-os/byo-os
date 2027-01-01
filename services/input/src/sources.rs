//! What there is to type with

use crate::engine::Engine;
use crate::international::International;
use crate::japanese::Japanese;
use crate::korean::Korean;
use crate::pinyin::Pinyin;
use crate::words::Words;
use crate::zhuyin::Zhuyin;
use byo_kit::{tr, tr_later};

/// A dictionary that has to be downloaded
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Needs {
    Japanese,
    Chinese,
}

impl Needs {
    pub fn name(self) -> &'static str {
        match self {
            // Translators: Shown as “The Japanese dictionary isn’t installed”, and in lists
            Self::Japanese => tr!("Japanese"),
            Self::Chinese => tr!("Chinese"),
        }
    }

    pub fn is_met(self, words: &Words) -> bool {
        match self {
            Self::Japanese => words.japanese.is_some(),
            Self::Chinese => words.simplified.is_some() && words.traditional.is_some(),
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    pub id: &'static str,
    pub name: &'static str,
    /// The language as HTML has it. The same characters look different in some of them.
    pub lang: &'static str,
    pub needs: Option<Needs>,
}

/// No input method at all: keys type what is on them.
pub const PLAIN: &str = "abc";

pub static SOURCES: [Source; 8] = [
    Source {
        id: PLAIN,
        name: "ABC",
        lang: "",
        needs: None,
    },
    Source {
        id: "us-international",
        name: tr_later!("U.S. International"),
        lang: "",
        needs: None,
    },
    Source {
        id: "korean",
        name: tr_later!("Korean (2-Set)"),
        lang: "ko",
        needs: None,
    },
    Source {
        id: "korean-3",
        name: tr_later!("Korean (3-Set)"),
        lang: "ko",
        needs: None,
    },
    Source {
        id: "japanese",
        name: tr_later!("Japanese"),
        lang: "ja",
        needs: Some(Needs::Japanese),
    },
    Source {
        id: "pinyin",
        name: tr_later!("Chinese, Simplified (Pinyin)"),
        lang: "zh-Hans",
        needs: Some(Needs::Chinese),
    },
    Source {
        id: "pinyin-traditional",
        name: tr_later!("Chinese, Traditional (Pinyin)"),
        lang: "zh-Hant",
        needs: Some(Needs::Chinese),
    },
    Source {
        id: "zhuyin",
        name: tr_later!("Chinese, Traditional (Zhuyin)"),
        lang: "zh-Hant",
        needs: Some(Needs::Chinese),
    },
];

pub fn find(id: &str) -> Option<&'static Source> {
    SOURCES.iter().find(|s| s.id == id)
}

/// Those of a setting, which has one in each line. There always is at least one.
pub fn parse(setting: &str) -> Vec<&'static Source> {
    let mut sources: Vec<&'static Source> = Vec::new();
    for source in setting.lines().filter_map(|l| find(l.trim())) {
        if !sources.contains(&source) {
            sources.push(source);
        }
    }
    if sources.is_empty() {
        sources.push(&SOURCES[0]);
    }
    sources
}

impl Source {
    pub fn is_plain(&self) -> bool {
        self.id == PLAIN
    }

    /// It types letters like ours.
    pub fn is_latin(&self) -> bool {
        self.lang.is_empty()
    }

    pub fn is_korean(&self) -> bool {
        self.lang == "ko"
    }

    pub fn is_japanese(&self) -> bool {
        self.lang == "ja"
    }

    /// A new engine for it, unless it needs none
    pub fn engine(&self) -> Option<Box<dyn Engine>> {
        Some(match self.id {
            "us-international" => Box::new(International::default()),
            "korean" => Box::new(Korean::new(false)),
            "korean-3" => Box::new(Korean::new(true)),
            "japanese" => Box::new(Japanese::new()),
            "pinyin" => Box::new(Pinyin::new(false)),
            "pinyin-traditional" => Box::new(Pinyin::new(true)),
            "zhuyin" => Box::new(Zhuyin::new()),
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings() {
        let ids = |setting: &str| -> Vec<_> { parse(setting).iter().map(|s| s.id).collect() };
        assert_eq!(ids("abc\njapanese\nklingon\njapanese"), ["abc", "japanese"]);
        assert_eq!(ids("korean"), ["korean"]);
        assert_eq!(ids(""), ["abc"]);
    }

    #[test]
    fn all_but_one_have_an_engine() {
        for source in &SOURCES {
            assert_eq!(
                source.engine().is_none(),
                source.is_plain(),
                "{}",
                source.id
            );
        }
    }
}
