//! From another device to here: who may control this one, and who does right now. Only one can at a time.

use std::collections::BTreeMap;

use byo_kit::page::Page;

use crate::hands::Hands;
use crate::messages::{About, Entry, Say, Why, encode};
use crate::outside::With;
use crate::pad::Pads;
use crate::peers::{Link, Who};
use crate::receiver::{Act, Receiver};
use crate::side::Track;
use crate::wire::PadState;

/// Whoever hasn't done anything for so long, in milliseconds, has to make way for others.
const RESTING: u64 = 5000;
/// Without any news for so long, a pointer that came over an edge is at home again.
const GONE: u64 = 1000;

struct Visitor {
    who: Who,
    link: Link,
    about: About,
}

struct Guest {
    stream: u64,
    receiver: Receiver,
    hands: Hands,
    /// The pointer came over an edge.
    is_over: bool,
    used: u64,
}

#[derive(Default)]
pub struct Guests {
    visitors: BTreeMap<u64, Visitor>,
    guest: Option<Guest>,
    pads: Pads,
    /// What the game wants, as controllers know it
    game: String,
}

impl Visitor {
    fn say(&self, say: &Say) {
        self.link.send(encode(say));
    }
}

impl Guests {
    pub fn has(&self, stream: u64) -> bool {
        self.visitors.contains_key(&stream)
    }

    /// Who controls this device now
    pub fn who(&self) -> Option<&Who> {
        let guest = self.guest.as_ref()?;
        self.visitors.get(&guest.stream).map(|v| &v.who)
    }

    pub fn incoming(&mut self, stream: u64, who: Who, link: Link, about: About) {
        let visitor = Visitor {
            who,
            link,
            about: About::default(),
        };
        visitor.say(&Say::About(about));
        self.visitors.insert(stream, visitor);
    }

    /// Those who are controllers of a game here
    pub fn players(&self) -> impl Iterator<Item = &str> {
        self.pads.names()
    }

    /// Nobody else should hold a controller here now.
    pub fn stop_pads(&mut self, page: &mut Page) {
        for stream in self.pads.streams() {
            let session = self.pads.stop(stream, page);
            if let (Some(session), Some(visitor)) = (session, self.visitors.get(&stream)) {
                let why = Why::Stopped;
                visitor.say(&Say::Ended { session, why });
            }
        }
    }

    /// Another game is played, or it wants something else.
    pub fn set_game(&mut self, wants: String) {
        if wants != self.game {
            self.game = wants;
            for stream in self.pads.streams() {
                self.tell_game(stream);
            }
        }
    }

    fn tell_game(&self, stream: u64) {
        if let Some(visitor) = self.visitors.get(&stream) {
            let wants = self.game.clone();
            visitor.say(&Say::Game { wants });
        }
    }

    fn pad(&mut self, stream: u64, state: PadState, with: &mut With) {
        let Some(visitor) = self.visitors.get(&stream) else {
            return;
        };
        if with.world.is_locked() {
            return;
        }
        let name = &visitor.who.name;
        let heard = (self.pads).hear(stream, name, state, with.now, with.page);
        if let Some(echo) = heard.echo {
            visitor.link.send_datagram(echo.encode());
        }
        if heard.is_new {
            self.tell_game(stream);
        }
    }

    pub fn gone(&mut self, stream: u64, page: &mut Page) {
        self.pads.gone(stream, page);
        self.end_if(stream, None, page);
        self.visitors.remove(&stream);
    }

    fn end_if(&mut self, stream: u64, why: Option<Why>, page: &mut Page) {
        if self.guest.as_ref().is_some_and(|g| g.stream == stream) {
            self.end(why, page);
        }
    }

    /// Nobody controls it any more. They hear why, unless they know.
    pub fn end(&mut self, why: Option<Why>, page: &mut Page) {
        let Some(mut guest) = self.guest.take() else {
            return;
        };
        guest.hands.stop(page);
        if let (Some(why), Some(visitor)) = (why, self.visitors.get(&guest.stream)) {
            let session = guest.receiver.session();
            visitor.say(&Say::Ended { session, why });
        }
    }

    /// This device is different now: it was locked, or has other screens.
    pub fn changed(&mut self, about: &About, with: &mut With) {
        for visitor in self.visitors.values() {
            visitor.say(&Say::About(about.clone()));
        }
        if about.locked {
            for stream in self.pads.streams() {
                self.pads.leave(stream, with.page);
            }
            return self.end(Some(Why::Locked), with.page);
        }
        if let Some(guest) = &mut self.guest {
            guest.hands.set_screens(with.world.reachable());
            guest.hands.set_pointer(&with.world.pointer());
        }
    }

    /// `is_away` is whether the keyboard and the mouse of this device are with another one right now.
    pub fn said(&mut self, stream: u64, data: &[u8], is_away: bool, with: &mut With) {
        let (Some(visitor), Some(say)) = (self.visitors.get_mut(&stream), Say::decode(data)) else {
            return;
        };
        match say {
            Say::About(about) => {
                let is_swapped = about.mac != with.world.is_mac();
                visitor.about = about;
                if let Some(guest) = self.guest.as_mut().filter(|g| g.stream == stream) {
                    guest.hands.set_swapped(is_swapped);
                }
            }
            Say::Start { session, entry } => self.start(stream, session, entry, is_away, with),
            Say::Leave { session } => {
                self.pads.leave(stream, with.page);
                if let Some(guest) = &self.guest
                    && guest.receiver.session() == session
                {
                    self.end_if(stream, None, with.page);
                }
            }
            Say::Long {
                session,
                number,
                text,
            } => {
                if let Some(guest) = self.guest.as_mut().filter(|g| g.stream == stream)
                    && guest.receiver.session() == session
                {
                    guest.receiver.long(number, text);
                }
            }
            _ => {}
        }
    }

    fn start(
        &mut self,
        stream: u64,
        session: u32,
        entry: Option<Entry>,
        is_away: bool,
        with: &mut With,
    ) {
        let now = with.now;
        let is_busy = |g: &Guest| {
            let is_used = g.used + RESTING > now || g.receiver.holds_button();
            g.stream != stream && is_used
        };
        // Otherwise, the pointer would go round in circles.
        let is_busy = is_away || self.guest.as_ref().is_some_and(is_busy);
        let track = entry.and_then(|e| Track::enter(with.world.reachable(), e.side, e.along));
        let why = match () {
            () if with.world.is_locked() => Some(Why::Locked),
            () if is_busy => Some(Why::Busy),
            () if entry.is_some() && track.is_none() => Some(Why::Other),
            () => None,
        };
        if let Some(why) = why {
            if let Some(visitor) = self.visitors.get(&stream) {
                visitor.say(&Say::Ended { session, why });
            }
            return;
        }
        self.end(Some(Why::Taken), with.page);
        let Some(visitor) = self.visitors.get(&stream) else {
            return;
        };
        let is_swapped = visitor.about.mac != with.world.is_mac();
        let is_over = track.is_some();
        let hands = Hands::start(&with.world.pointer(), is_swapped, track, with.page);
        visitor.say(&Say::Started { session });
        self.guest = Some(Guest {
            stream,
            receiver: Receiver::new(session, now),
            hands,
            is_over,
            used: now,
        });
    }

    pub fn datagram(&mut self, stream: u64, data: &[u8], with: &mut With) {
        if let Some(state) = PadState::decode(data) {
            return self.pad(stream, state, with);
        }
        let Some(guest) = self.guest.as_mut().filter(|g| g.stream == stream) else {
            return;
        };
        let mut acts = Vec::new();
        guest.receiver.hear(data, with.now, &mut acts);
        if !acts.is_empty() {
            guest.used = with.now;
        }
        self.act(&acts, with);
        self.echo(with.now);
    }

    fn act(&mut self, acts: &[Act], with: &mut With) {
        let Some(guest) = &mut self.guest else {
            return;
        };
        let mut out = None;
        for act in acts {
            out = guest.hands.act(act, with.now, with.page).or(out);
        }
        let (session, stream) = (guest.receiver.session(), guest.stream);
        let count = guest.receiver.take_missed();
        let Some(visitor) = self.visitors.get(&stream) else {
            return;
        };
        if count > 0 {
            visitor.say(&Say::Missed { session, count });
        }
        if let Some(along) = out {
            // It goes home by itself, and won't come back until someone pushes it here again.
            visitor.say(&Say::Back { session, along });
            self.end(None, with.page);
        }
    }

    fn echo(&mut self, now: u64) {
        if let Some(guest) = &mut self.guest
            && let Some(visitor) = self.visitors.get(&guest.stream)
            && let Some(echo) = guest.receiver.echo(now)
        {
            visitor.link.send_datagram(echo);
        }
    }

    /// When someone who came over an edge is taken to be gone
    fn gone_at(guest: &Guest) -> Option<u64> {
        let heard = guest.receiver.heard().unwrap_or(guest.used);
        guest.is_over.then_some(heard + GONE)
    }

    pub fn next(&self) -> Option<u64> {
        let guest = self.guest.as_ref();
        let next = guest.map(|g| [g.receiver.next(), Self::gone_at(g)]);
        let next = next.into_iter().flatten().flatten();
        next.chain(self.pads.next()).min()
    }

    pub fn tick(&mut self, with: &mut With) {
        self.pads.tick(with.now, with.page);
        let Some(guest) = &mut self.guest else {
            return;
        };
        let mut acts = Vec::new();
        guest.receiver.tick(with.now, &mut acts);
        let is_gone = Self::gone_at(guest).is_some_and(|at| at <= with.now);
        self.act(&acts, with);
        self.echo(with.now);
        if is_gone {
            self.end(Some(Why::Other), with.page);
        }
    }
}
