//! A word for each day, from the dictionaries on this computer.

use byo::tree::ObjectTree;
use byo_kit::dictionary;
use byo_kit::out::val;
use byo_kit::tr;
use byo_kit::widgets::{self, Answers, Ask, Draw, Question, Size, Timeline};

/// Words that are worth knowing, and in each dictionary of English
const WORDS: &str = "aurora balm cadence dapple ebullient fathom gossamer halcyon idyll jubilant kindle lagoon mellifluous nimble \
    opulent petrichor quaint ripple serendipity tranquil umbrella verdant whimsical zephyr ephemeral luminous labyrinth nostalgia \
    solitude wanderlust resilience eloquent sonder effervescent panacea quintessential reverie sanguine talisman ubiquitous \
    vellichor winsome zenith alchemy bucolic chiaroscuro diaphanous elixir felicity gregarious harbinger incandescent juxtapose \
    kaleidoscope lilt murmur nebula oblique palimpsest quixotic ramble susurrus tessellate undulate vestige wistful yonder \
    acumen brevity candor deft esoteric fortitude gallant hearth inkling jovial keen lucid meander nascent ornate placid \
    quell rustic steadfast tenacious uncanny vivid wily zest";

#[derive(Default)]
pub struct Provider;

fn word(ask: &Ask) -> &'static str {
    let all: Vec<&str> = WORDS.split_whitespace().collect();
    let day = ask.time().date().since(jiff::civil::date(2020, 1, 1));
    let day = day.map_or(0, |d| d.get_days().unsigned_abs() as usize);
    // The number of words has no factor of this one, so each comes once before any is there again.
    all[day.wrapping_mul(37) % all.len()]
}

impl widgets::Provider for Provider {
    fn questions(&mut self, ask: &Ask, _: &ObjectTree) -> Vec<Question> {
        vec![Question::new(
            "define",
            "dictionary:all",
            vec![val("text", word(ask))],
        )]
    }

    fn draw(&mut self, ask: &Ask, _: &ObjectTree, answers: &Answers) -> Timeline {
        let text = answers
            .first()
            .and_then(|a| byo_kit::props::get(a, "articles"));
        let articles = dictionary::read(text.unwrap_or_default());
        let groups = articles
            .iter()
            .flat_map(|a| &a.entries)
            .flat_map(|e| &e.groups);
        let found =
            groups.filter_map(|g| Some((&g.class, g.senses.iter().find(|s| !s.text.is_empty())?)));
        let found = found.into_iter().next();
        let class = "bg-linear-to-br from-[#f4ead7] to-[#e2cfae]";
        let midnight = ask.time().tomorrow().and_then(|t| t.start_of_day());
        Timeline::new()
            .at(ask.now, class, |page| {
                page.link("all", "app:byo-lexicon", "w-full h-full flex-col", |page| {
                    let class = "text-[10px] font-bold text-[#a0703a]";
                    page.text("title", tr!("WORD OF THE DAY"), class);
                    let size = if ask.is(Size::Small) {
                        "text-lg"
                    } else {
                        "text-2xl"
                    };
                    page.text(
                        "word",
                        word(ask),
                        &format!(
                            "w-full mt-1 truncate {size} leading-tight font-bold text-[#3b2a17]"
                        ),
                    );
                    let (kind, meaning) = match found {
                        Some((class, sense)) => (class.as_str(), sense.text.as_str()),
                        None => (
                            "",
                            tr!("Get a dictionary in the app Dictionary to see what it means."),
                        ),
                    };
                    if !kind.is_empty() {
                        page.text("class", kind, "text-xs italic text-[#8a6a45]");
                    }
                    let most = if ask.is(Size::Large) { 500 } else { 110 };
                    page.text(
                        "meaning",
                        &byo_kit::plain::line(meaning, most),
                        "w-full mt-1 text-xs text-[#5a452b]",
                    );
                });
            })
            .reload(midnight.map_or(ask.now + 86_400, |t| t.timestamp().as_second()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn another_word_each_day() {
        let all = WORDS.split_whitespace().count();
        let on = |day: i64| {
            word(&Ask {
                now: 1_798_711_200 + day * 86_400,
                ..Ask::default()
            })
        };
        let words: HashSet<&str> = (0..all as i64).map(on).collect();
        assert_eq!(words.len(), all);
        let articles =
            "dictionary\twn\tWordNet\nword\tbalm\t\nclass\tnoun\nsense\ta soothing thing";
        let text = crate::tests::all_sizes(&mut Provider, &vec![vec![val("articles", articles)]]);
        assert!(text.contains("a soothing thing"), "{text}");
        crate::tests::all_sizes(&mut Provider, &Vec::new());
    }
}
