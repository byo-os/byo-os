use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use byo::parser::parse;

use crate::model::Model;
use crate::predict::{Answer, Predictor, Question};
use crate::service::{Predicts, Service};

/// Says the same about everything, and how often it was asked.
struct Parrot(Arc<Mutex<Vec<Question>>>);

impl Predicts for Parrot {
    fn answer(
        &mut self,
        question: &Question,
        _: &dyn Fn() -> bool,
    ) -> Result<Option<Answer>, String> {
        self.0.lock().unwrap().push(question.clone());
        Ok(Some(Answer {
            scores: question.words.iter().map(|_| -1.5).collect(),
            next: vec![("forward".into(), -0.25)],
            phrase: question.wants_phrase.then(|| "forward to".into()),
        }))
    }
}

fn wait_for(take: impl Fn() -> String, part: &str) -> String {
    let (start, mut all) = (Instant::now(), String::new());
    while start.elapsed() < Duration::from_secs(5) {
        all += &take();
        if all.contains(part) {
            return all;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("no {part:?} in {all:?}");
}

#[test]
fn questions_are_answered_while_there_is_a_model() {
    let folder = byo_kit::folders::temporary("inference-test").unwrap();
    let path = folder.join("model.gguf");
    let asked = Arc::new(Mutex::new(Vec::new()));
    let (out, take) = byo_kit::out::test_out();
    let parrot = asked.clone();
    let load = move |_: &Path| Ok(Box::new(Parrot(parrot.clone())) as Box<dyn Predicts>);
    let mut service = Service::new(out, path.clone(), Box::new(load));
    service.start();
    assert!(take().contains("#handle language-model?predict"));
    let question = "?predict 4 typing before=\"I look \" typed=f words=\"for\nforward\" next=5";
    service.update(parse(question).unwrap());
    wait_for(&take, ".predict 4 error=unhandled");

    std::fs::write(&path, "").unwrap();
    service.look();
    assert!(take().contains("+language-model typing name="));
    service.update(parse(question).unwrap());
    let out = wait_for(&take, ".predict 4");
    assert!(out.contains("scores=\"-1.50 -1.50\" next=forward next-scores=-0.25"));
    assert!(!out.contains("phrase"));
    service.update(parse("?predict 5 typing before=\"\" phrase").unwrap());
    wait_for(&take, "phrase=\"forward to\"");
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].before, "I look ");
    assert_eq!(asked[0].words, ["for", "forward"]);

    std::fs::remove_file(&path).unwrap();
    service.look();
    assert!(take().contains("-language-model typing"));
}

#[test]
fn a_damaged_file_is_an_error() {
    let folder = byo_kit::folders::temporary("inference-test").unwrap();
    let path = folder.join("model.gguf");
    for content in [
        &b""[..],
        b"GGUF",
        b"GGUF\x03\0\0\0\xff\xff\xff\xff\xff\xff\xff\x7f",
    ] {
        std::fs::write(&path, content).unwrap();
        assert!(Model::load(&path).is_err());
    }
}

/// With a real model, as the component `language-model` has it: `BYO_TEST_MODEL=… cargo test -p byo-inference`
#[test]
fn with_a_real_model() {
    let Some(path) = std::env::var_os("BYO_TEST_MODEL").map(PathBuf::from) else {
        return;
    };
    let mut predictor = Predictor::new(Model::load(&path).unwrap());
    let mut ask = |before: &str, typed: &str, words: &[&str]| {
        let question = Question {
            before: before.into(),
            typed: typed.into(),
            words: words.iter().map(|w| (*w).into()).collect(),
            next: 5,
            wants_phrase: true,
        };
        predictor.answer(&question, &|| false).unwrap().unwrap()
    };
    let france = ask(
        "The capital of France is ",
        "",
        &["Paris", "Berlin", "pineapple"],
    );
    assert_eq!(france.next[0].0, "Paris");
    assert!(france.scores[0] > france.scores[1] && france.scores[1] > france.scores[2]);
    let thanks = ask("Thank you very ", "m", &["much", "many", "mouse"]);
    assert_eq!(thanks.next[0].0, "much");
    // What was computed before doesn't change anything, except that compressed numbers are rounded in other ways.
    let again = ask("The capital of France is ", "", &["pineapple", "Paris"]);
    assert!((again.scores[1] - france.scores[0]).abs() < 0.8);
    assert!((again.scores[0] - france.scores[2]).abs() < 0.8);
    // Words with several tokens are as likely alone as together with others.
    let alone = ask("The capital of France is ", "", &["pineapple"]);
    let (one, other) = (alone.scores[0], again.scores[0]);
    assert!((one - other).abs() < 0.8, "{one} {other}");
    let look = ask("I am really looking ", "forw", &["forward"]);
    let phrase = look.phrase.unwrap_or_default();
    assert!(
        phrase.starts_with("forward to"),
        "{phrase:?} {:?}",
        look.next
    );
    assert!(ask("", "", &[]).scores.is_empty());
}
