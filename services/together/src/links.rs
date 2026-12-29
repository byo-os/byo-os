//! Which streams there should be, and when to try again. A stream is an ordinary client of the orchestrator of the other
//! device, see `services/devices/CONNECTED.md`. This only knows about `byo-devices` what is in `libs/peers/API.md`.

use std::collections::BTreeMap;
use std::time::Duration;

use byo::Prop;
use byo_peers::{Backoff, Error, LINK, pass_props};

use crate::cx::{Cx, Feature, Link, Work};

/// If someone has said no, or the device there has nothing like it, nobody asks again soon.
const LONG: u64 = 3_600_000;

/// How long `byo-devices` may take to give a pass
const PATIENCE: u64 = 30_000;

/// Opening one can take two minutes, as someone may be asked there.
const OPENING: u64 = 240_000;

#[derive(Debug, Clone, Copy, PartialEq)]
enum State {
    Waiting { until: u64 },
    Asked { seq: u64, at: u64 },
    Opening { at: u64 },
    Open { at: u64 },
}

#[derive(Debug)]
struct One {
    state: State,
    /// Which stream it is, as the last words of an old one may come later.
    number: u64,
    backoff: Backoff,
}

/// Tests say exactly what time it is.
fn backoff() -> Backoff {
    let backoff = Backoff::new();
    if cfg!(test) { backoff.exact() } else { backoff }
}

impl One {
    fn fail(&mut self, now: u64, can_pass: bool) -> u64 {
        let lasted = match self.state {
            State::Open { at } => now.saturating_sub(at),
            _ => 0,
        };
        let pause = self.backoff.ended(Duration::from_millis(lasted));
        let pause = match can_pass {
            true => pause.as_millis() as u64,
            false => LONG,
        };
        let until = now + pause;
        self.state = State::Waiting { until };
        until
    }
}

#[derive(Debug, Default)]
pub struct Links {
    all: BTreeMap<Link, One>,
    /// What was online the last time
    online: Vec<String>,
}

impl Links {
    /// Open and close what has to be. Returns the streams that are closed now.
    pub fn update(&mut self, cx: &mut Cx) -> Vec<Link> {
        let mut closed = Vec::new();
        self.all.retain(|link, one| {
            if cx.may_link(&link.0, link.1) {
                return true;
            }
            cx.work.push(Work::Close(link.clone(), one.number));
            if matches!(one.state, State::Open { .. }) {
                closed.push(link.clone());
            }
            false
        });
        let online = cx.devices.iter().filter(|(_, d)| d.is_online);
        let online: Vec<String> = online.map(|(id, _)| id.clone()).collect();
        for device in &online {
            if !self.online.contains(device) {
                self.try_now(device, cx.now);
            }
        }
        for device in &online {
            for feature in Feature::ALL {
                if cx.may_link(device, feature) {
                    self.step((device.clone(), feature), cx);
                }
            }
        }
        self.online = online;
        closed
    }

    /// Something is new about the device, so a pause makes no sense any more.
    fn try_now(&mut self, device: &str, now: u64) {
        for (_, one) in self.all.iter_mut().filter(|(l, _)| l.0 == device) {
            if let State::Waiting { until } = &mut one.state {
                *until = now;
                one.backoff.reset();
            }
        }
    }

    fn step(&mut self, link: Link, cx: &mut Cx) {
        let now = cx.now;
        let one = self.all.entry(link.clone()).or_insert(One {
            state: State::Waiting { until: now },
            number: 0,
            backoff: backoff(),
        });
        match one.state {
            State::Waiting { until } if until <= now => {
                let props = pass_props(&link.0, link.1.name(), "objects");
                let seq = cx.ask("pass", LINK, &props);
                one.state = State::Asked { seq, at: now };
                cx.wake_at(now + PATIENCE);
            }
            State::Waiting { until } => cx.wake_at(until),
            State::Asked { at, .. } if at + PATIENCE <= now => {
                let until = one.fail(now, true);
                cx.wake_at(until);
            }
            State::Opening { at } if at + OPENING <= now => {
                cx.work.push(Work::Close(link, one.number));
                let until = one.fail(now, true);
                cx.wake_at(until);
            }
            _ => {}
        }
    }

    /// Whether it was an answer to `?pass`
    pub fn answer(&mut self, seq: u64, props: &[Prop], cx: &mut Cx) -> bool {
        let is_it = |one: &One| matches!(one.state, State::Asked { seq: s, .. } if s == seq);
        let Some((link, one)) = self.all.iter_mut().find(|(_, one)| is_it(one)) else {
            return false;
        };
        match byo_kit::props::get(props, "error") {
            Some(word) => {
                let until = one.fail(cx.now, Error::of(word).can_pass());
                cx.wake_at(until);
            }
            None => {
                one.number = cx.number();
                one.state = State::Opening { at: cx.now };
                cx.wake_at(cx.now + OPENING);
                let work = Work::Open(link.clone(), one.number, props.to_vec());
                cx.work.push(work);
            }
        }
        true
    }

    /// Whether this is still wanted
    pub fn opened(&mut self, link: &Link, number: u64, now: u64) -> bool {
        match self.all.get_mut(link) {
            Some(one) if one.number == number && matches!(one.state, State::Opening { .. }) => {
                one.state = State::Open { at: now };
                true
            }
            _ => false,
        }
    }

    pub fn is_open(&self, link: &Link, number: u64) -> bool {
        let one = self.all.get(link).filter(|one| one.number == number);
        one.is_some_and(|one| matches!(one.state, State::Open { .. }))
    }

    pub fn number(&self, link: &Link) -> Option<u64> {
        let one = self.all.get(link)?;
        matches!(one.state, State::Open { .. }).then_some(one.number)
    }

    /// Returns whether it was open before.
    pub fn ended(&mut self, link: &Link, number: u64, error: Option<&Error>, cx: &mut Cx) -> bool {
        let Some(one) = self.all.get_mut(link).filter(|o| o.number == number) else {
            return false;
        };
        let was_open = matches!(one.state, State::Open { .. });
        if was_open || matches!(one.state, State::Opening { .. }) {
            let until = one.fail(cx.now, error.is_none_or(Error::can_pass));
            cx.wake_at(until);
        }
        was_open
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cx::Peer;

    fn cx() -> Cx {
        let mut cx = Cx::new("together".into());
        let mut peer = Peer {
            is_own: true,
            is_online: true,
            granted: Feature::ALL.into(),
            ..Peer::default()
        };
        // They don't depend on what is chosen here.
        peer.granted.remove(&Feature::Notifications);
        cx.devices.insert("b".into(), peer);
        for feature in Feature::ALL {
            cx.choices.set(feature, feature == Feature::Clipboard);
        }
        cx
    }

    fn seq(cx: &mut Cx) -> Option<u64> {
        let text = String::from_utf8(std::mem::take(&mut cx.here.commands)).unwrap();
        let rest = text.trim().strip_prefix("?pass ")?;
        assert!(rest.contains("feature=clipboard service=objects"), "{rest}");
        rest.split(' ').next()?.parse().ok()
    }

    #[test]
    fn nobody_is_asked_without_a_reason() {
        let (mut links, mut cx) = (Links::default(), cx());
        cx.devices.get_mut("b").unwrap().granted.clear();
        links.update(&mut cx);
        assert_eq!(seq(&mut cx), None);
        cx.choices.set(Feature::Settings, true);
        assert!(!cx.may_link("b", Feature::Settings));
        // Someone has chosen its settings.
        cx.partners = crate::cx::Partners::Only("b".into());
        assert!(cx.may_link("b", Feature::Settings) && !cx.may_link("b", Feature::Clipboard));
        cx.devices
            .get_mut("b")
            .unwrap()
            .granted
            .insert(Feature::Clipboard);
        links.update(&mut cx);
        assert!(!links.all.is_empty());
    }

    #[test]
    fn it_tries_again_but_not_all_the_time() {
        let (mut links, mut cx) = (Links::default(), cx());
        let link = ("b".to_owned(), Feature::Clipboard);
        let mut tries = Vec::new();
        for now in (0..200_000).step_by(500) {
            cx.now = now;
            links.update(&mut cx);
            if let Some(seq) = seq(&mut cx) {
                tries.push(now);
                assert!(links.answer(seq, &[Prop::val("error", "asleep")], &mut cx));
            }
        }
        assert_eq!(tries[..6], [0, 500, 1500, 3500, 8500, 23_500]);
        assert_eq!(tries.len(), 8);
        // It is there again.
        cx.devices.get_mut("b").unwrap().is_online = false;
        links.update(&mut cx);
        cx.devices.get_mut("b").unwrap().is_online = true;
        links.update(&mut cx);
        let asked = seq(&mut cx).unwrap();
        assert!(links.answer(asked, &[], &mut cx));
        let number = links.all[&link].number;
        assert!(!links.opened(&link, number + 1, cx.now));
        assert!(links.opened(&link, number, cx.now));
        assert!(!links.ended(&link, number + 1, None, &mut cx));
        assert!(links.ended(&link, number, None, &mut cx));
        // Someone has said no.
        links.update(&mut cx);
        let asked = seq(&mut cx).unwrap();
        links.answer(asked, &[Prop::val("error", "denied")], &mut cx);
        cx.now += 100_000;
        links.update(&mut cx);
        assert_eq!(seq(&mut cx), None);
        cx.choices.set(Feature::Clipboard, false);
        assert!(links.update(&mut cx).is_empty() && links.all.is_empty());
    }
}
