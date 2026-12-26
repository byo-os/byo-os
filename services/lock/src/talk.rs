//! Finding out whether someone is who they say, which is a conversation: PAM asks for something, usually a
//! password, and can ask for more or tell something in between.

use std::sync::mpsc::{Receiver, Sender, channel};

use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;

/// What someone is asked or told
#[derive(Debug, Clone, PartialEq)]
pub enum Say {
    /// It waits for an answer.
    Ask {
        text: String,
        is_secret: bool,
    },
    Tell {
        text: String,
        is_wrong: bool,
    },
    /// Nothing follows it. With what is wrong, unless it is them
    End(Result<(), String>),
}

/// The side of whoever asks, on a thread of its own
pub struct Asker {
    say: Box<dyn Fn(Say) + Send>,
    answers: Receiver<Secret>,
}

impl Asker {
    pub fn say(&self, say: Say) {
        (self.say)(say);
    }

    /// `None` if nobody will answer any more.
    pub fn ask(&self, text: &str, is_secret: bool) -> Option<Secret> {
        self.say(Say::Ask {
            text: text.to_owned(),
            is_secret,
        });
        self.answers.recv().ok()
    }

    pub fn tell(&self, text: &str, is_wrong: bool) {
        self.say(Say::Tell {
            text: text.to_owned(),
            is_wrong,
        });
    }
}

/// The other side. It ends if this is dropped.
pub struct Talk(Sender<Secret>);

impl Talk {
    /// `run` is one of those that ask, and `say` gets what they say.
    pub fn start(
        run: impl FnOnce(&Asker) -> Result<(), String> + Send + 'static,
        say: impl Fn(Say) + Send + 'static,
    ) -> Self {
        let (sender, answers) = channel();
        let asker = Asker {
            say: Box::new(say),
            answers,
        };
        std::thread::spawn(move || {
            let result = run(&asker);
            asker.say(Say::End(result));
        });
        Self(sender)
    }

    pub fn answer(&self, text: Secret) {
        let _ = self.0.send(text);
    }
}
