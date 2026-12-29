//! What the rest of this needs from the computer and the network, so that tests can do without.

use std::collections::HashMap;
use std::io;
use std::sync::Arc;

use byo::Prop;
use byo_kit::page::Page;
use serde_json::Value;

use crate::peers::{self, LINK, News, Service, pass_props};
use crate::sound::conf::Config;
use crate::sound::run::{self, Program, Running, Tell};

pub trait Outside {
    /// Open the stream with this number, with the answer to `?pass`.
    fn open(&mut self, number: u64, service: Service, answer: Vec<Prop>, args: Value);
    fn serve(&mut self, service: Service, answer: Vec<Prop>);
    fn start(&mut self, config: &Config) -> io::Result<Box<dyn Program>>;
    /// Why there can't be any sound, for people
    fn sound_problem(&self) -> Option<&'static str>;
}

pub struct Real {
    pub news: Arc<dyn Fn(News) + Send + Sync>,
    pub sound: Tell,
}

impl Outside for Real {
    fn open(&mut self, number: u64, service: Service, answer: Vec<Prop>, args: Value) {
        peers::open(number, service, answer, args, self.news.clone());
    }

    fn serve(&mut self, service: Service, answer: Vec<Prop>) {
        peers::serve(service, answer, self.news.clone());
    }

    fn start(&mut self, config: &Config) -> io::Result<Box<dyn Program>> {
        Ok(Box::new(Running::start(config, self.sound.clone())?))
    }

    fn sound_problem(&self) -> Option<&'static str> {
        run::problem()
    }
}

/// Streams that we have asked for a pass for
#[derive(Default)]
pub struct Passes {
    next: u64,
    asked: HashMap<u64, (u64, Service, Value)>,
}

impl Passes {
    /// Ask for a stream to a device. Returns its number.
    pub fn ask(&mut self, device: &str, service: Service, kind: &str, page: &mut Page) -> u64 {
        let number = peers::number();
        let seq = self.next;
        self.next += 1;
        let props = pass_props(device, service.feature(), service.name());
        page.write(|em| em.request("pass", seq, LINK, &props));
        self.asked.insert(seq, (number, service, peers::args(kind)));
        number
    }

    pub fn answer(&mut self, seq: u64, props: &[Prop], outside: &mut dyn Outside) {
        if let Some((number, service, args)) = self.asked.remove(&seq) {
            outside.open(number, service, props.to_vec(), args);
        }
    }
}

/// What whoever does something needs for it
pub struct With<'a> {
    pub page: &'a mut Page,
    pub world: &'a crate::world::World,
    pub passes: &'a mut Passes,
    pub outside: &'a mut dyn Outside,
    pub now: u64,
}
