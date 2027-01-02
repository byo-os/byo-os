//! Who gets what a controller says: a game, an app that knows nothing of us, or everything else, which one goes through with it.

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use byo::screens::Screens;
use byo::tree::ObjectTree;
use byo::{Command, Prop};
use byo_kit::objects::{is, text};
use byo_kit::out::{SharedOut, flag, val};
use byo_kit::own_pointer;
use byo_kit::page::flag_if;
use byo_kit::plain;
use byo_kit::props::{get, number};
use byo_pads::draw::{self, Look};
use byo_pads::layout::{Edges, Place};
use byo_pads::names::{Button, Lettering};
use byo_pads::state::{State, length};
use byo_pads::wants::{Kind, Wants};
use tracing::{info, warn};

use crate::Input;
use crate::foreign::{self, Made, Press};
use crate::games::{self, Game, Heard, MOST_PLAYERS};
use crate::navigate::{self, Do, Key, Navigation};
use crate::pointer::{self, Pointer};
use crate::real::{self, Handle, Info, News};
use crate::screen::{Done, OnScreen, Wish};
use crate::setup::{Options, Others, SETTINGS, Show, StickUse};

/// The keyboard that stands for the cross
const KEYS: &str = "keys";
/// Another one for apps that only know keys, whose arrows are only arrows
const PLAIN_KEYS: &str = "plain-keys";
const MANAGER: &str = "windows:manager";
/// How often we look whether an app has our controller open, and how full batteries are
const LOOKS: Duration = Duration::from_secs(2);
const BATTERY: Duration = Duration::from_secs(60);
/// A game that is so slow that it hasn't answered gets no more than what is pressed.
const PATIENCE: Duration = Duration::from_millis(250);
const MOUSE: Duration = Duration::from_millis(16);
/// Another device has to say so often that something is still held.
const SILENCE: Duration = Duration::from_millis(1200);
/// Rumbling ends by itself after so long.
const MOST_RUMBLE: f64 = 5000.0;

/// A controller that someone has
struct Pad {
    info: Info,
    handle: Option<Handle>,
    state: State,
    battery: Option<(u8, bool)>,
    /// What others know of it
    told: Vec<Prop>,
    number: usize,
    /// It is only ours now, as an app should get something else from it.
    is_grabbed: bool,
    /// One of another device, and when it has last said something
    heard_at: Option<Instant>,
}

/// Who gets everything
#[derive(Debug, Clone, PartialEq, Default)]
enum Target {
    /// Everything that isn't a game
    #[default]
    Desktop,
    /// The ID of a `game-controls`
    Game(String),
    /// An app that doesn't know us, and its process
    Foreign(String, Option<u32>),
}

/// One who plays
#[derive(Default)]
struct Player {
    heard: Heard,
    /// What was held as this began. It doesn't count until it is released.
    held: Vec<Button>,
    /// The same for its sticks
    has_moved: bool,
    state: State,
}

/// What the game knows about where everything is
#[derive(Default)]
struct Told {
    layout: Option<Vec<Prop>>,
    /// The question for where its view is that isn't answered yet
    asked: Option<u64>,
    /// Where that is: x, y, width and height
    view: Option<[f64; 4]>,
    /// When to ask again, as it may have another size soon
    asks_at: Option<Instant>,
}

pub struct Service {
    out: SharedOut,
    sender: Sender<Input>,
    pub options: Options,
    tree: ObjectTree,
    screens: Screens,
    is_phone: bool,
    is_touched: bool,
    pads: Vec<Pad>,
    pub screen: OnScreen,
    navigation: Navigation,
    pointer: Pointer,
    /// Someone has closed the one on the screen for this game.
    is_closed: bool,
    target: Target,
    game: Option<Game>,
    players: Vec<Player>,
    told: Told,
    /// The lettering of the controller that was used last
    lettering: Option<Lettering>,
    /// What others were told that the game wants
    wants: Option<String>,
    seq: u64,
    layouts: u64,
    measures: u64,
    /// Events that the game hasn't answered, and since when
    waiting: Option<(u64, Instant)>,
    /// For apps that don't know us
    made: Option<Made>,
    cannot_make: bool,
    is_read: bool,
    looks_at: Option<Instant>,
    battery_at: Option<Instant>,
    presses: Vec<Press>,
    moved_at: Option<Instant>,
    #[cfg(target_os = "linux")]
    sensors: Option<byo_pads::sensors::Reading>,
    motion: [Option<[f32; 3]>; 2],
    now: Instant,
}

impl Service {
    pub fn new(out: SharedOut, sender: Sender<Input>) -> Self {
        Self {
            out,
            sender,
            options: Options::default(),
            tree: ObjectTree::new(),
            screens: Screens::default(),
            is_phone: false,
            is_touched: false,
            pads: Vec::new(),
            screen: OnScreen::default(),
            navigation: Navigation::default(),
            pointer: Pointer::default(),
            is_closed: false,
            target: Target::Desktop,
            game: None,
            players: Vec::new(),
            told: Told::default(),
            lettering: None,
            wants: None,
            seq: 0,
            layouts: 0,
            measures: 0,
            waiting: None,
            made: None,
            cannot_make: false,
            is_read: false,
            looks_at: None,
            battery_at: None,
            presses: Vec::new(),
            moved_at: None,
            #[cfg(target_os = "linux")]
            sensors: None,
            motion: [None; 2],
            now: Instant::now(),
        }
    }

    pub fn start(&mut self) {
        self.out.batch(|em| {
            em.observe_many(&[
                "screen",
                "appearance",
                "window-info",
                "game-controls",
                "game-control",
                "keyboard",
            ])?;
            em.handle_many(&[
                "game-controls?rumble",
                "controller-system?hold,controller-system?leave",
            ])?;
            em.upsert("controller-system", "all", &[] as &[Prop])?;
            // Not translated
            let keys = [val("name", "Controller"), flag("directional")];
            em.upsert("keyboard", KEYS, &keys)?;
            // Not translated
            em.upsert("keyboard", PLAIN_KEYS, &[val("name", "Controller")])?;
            for (key, default) in SETTINGS {
                let props = [
                    val("domain", "controllers"),
                    val("key", key),
                    val("default", default),
                ];
                em.upsert("setting", &format!("set-{key}"), &props)?;
            }
            Ok(())
        });
    }

    pub fn end(&mut self) {
        self.leave();
        for pad in &mut self.pads {
            if let Some(handle) = &mut pad.handle {
                handle.rumble(0.0, 0.0, 0);
            }
        }
    }

    pub fn update(&mut self, input: Input, now: Instant) {
        self.now = now;
        match input {
            Input::Commands(commands) => self.commands(commands),
            Input::Real(news) => self.hear(news),
            #[cfg(target_os = "linux")]
            Input::Motion(motion) => {
                let turned = |v: [f32; 3]| self.as_held(v);
                self.motion = [motion.gyro.map(turned), motion.accelerometer.map(turned)];
            }
            Input::End => {}
        }
    }

    // -- Controllers ---------------------------------------------------------------

    fn pad(&mut self, key: &str) -> Option<&mut Pad> {
        self.pads.iter_mut().find(|p| p.info.key == key)
    }

    fn hear(&mut self, news: News) {
        match news {
            News::Added(info, handle) => self.add(info, handle, None),
            News::Changed(key, state) => {
                let Some(pad) = self.pad(&key) else {
                    return;
                };
                pad.state = *state;
                let lettering = pad.info.lettering;
                if !state.is_at_rest() {
                    self.lettering = Some(lettering);
                }
            }
            News::Moved(key, gyro, accelerometer) => {
                if let Some(pad) = self.pad(&key) {
                    pad.state.gyro = Some(gyro);
                    pad.state.accelerometer = Some(accelerometer);
                }
            }
            News::Removed(key) => self.remove(&key),
        }
    }

    fn add(&mut self, info: Info, handle: Option<Handle>, heard_at: Option<Instant>) {
        info!("{} ({})", info.name, info.kind);
        self.remove(&info.key);
        // The lowest number that nobody has, so whoever connects theirs again is the same player.
        let number = (0..).find(|n| self.pads.iter().all(|p| p.number != *n));
        self.pads.push(Pad {
            battery: info.path.as_deref().and_then(real::battery),
            info,
            handle,
            state: State::default(),
            told: Vec::new(),
            number: number.unwrap_or(0),
            is_grabbed: false,
            heard_at,
        });
        self.pads.sort_by_key(|p| p.number);
        self.battery_at = Some(self.now + BATTERY);
        self.tell_pads();
    }

    fn remove(&mut self, key: &str) {
        let Some(index) = self.pads.iter().position(|p| p.info.key == key) else {
            return;
        };
        let pad = self.pads.remove(index);
        if !pad.told.is_empty() {
            let id = format!("controller-{}", pad.number + 1);
            self.out.batch(|em| em.destroy("game-controller", &id));
        }
    }

    /// Say which ones there are, for the settings and for games with several players.
    fn tell_pads(&mut self) {
        let mut all = Vec::new();
        for pad in &mut self.pads {
            let info = &pad.info;
            let buttons: Vec<&str> = info.buttons.iter().map(|b| b.name()).collect();
            let mut props = vec![
                val("name", plain::line(&info.name, 80)),
                val("lettering", info.lettering.name()),
                val("kind", &*info.kind),
                val("player", (pad.number + 1).to_string()),
                val("buttons", buttons.join(" ")),
                val("sticks", info.sticks.to_string()),
            ];
            flag_if(&mut props, "rumble", info.can_rumble);
            flag_if(&mut props, "motion", pad.state.gyro.is_some());
            flag_if(&mut props, "from-device", pad.heard_at.is_some());
            if let Some((charge, is_charging)) = pad.battery {
                props.push(val("battery", charge.to_string()));
                flag_if(&mut props, "charging", is_charging);
            }
            if pad.told != props {
                pad.told.clone_from(&props);
                all.push((format!("controller-{}", pad.number + 1), props));
            }
        }
        if !all.is_empty() {
            self.out.batch(|em| {
                all.iter()
                    .try_for_each(|(id, props)| em.upsert("game-controller", id, props))
            });
        }
    }

    /// Something from a controller of another device, or of a phone that is one
    /// Other devices that are controllers can look like what the game wants.
    fn tell_wants(&mut self) {
        let wants = self.game.as_ref().map(|game| game.wants.text());
        if wants != self.wants {
            let props: Vec<Prop> = wants.iter().map(|w| val("wants", w.as_str())).collect();
            self.out
                .batch(|em| em.upsert("controller-system", "all", &props));
            self.wants = wants;
        }
    }

    fn hear_remote(&mut self, kind: &str, props: &[Prop]) {
        let Some(from) = get(props, "from") else {
            return;
        };
        let key = format!("remote:{from}");
        if kind == "leave" {
            return self.remove(&key);
        }
        let Some(state) = get(props, "state").and_then(State::parse) else {
            return;
        };
        if self.pad(&key).is_none() {
            let info = Info {
                key: key.clone(),
                name: get(props, "name").unwrap_or_default().to_owned(),
                lettering: get(props, "lettering")
                    .and_then(Lettering::parse)
                    .unwrap_or(Lettering::Generic),
                buttons: Button::ALL.to_vec(),
                sticks: 2,
                can_rumble: false,
                kind: "remote".to_owned(),
                path: None,
            };
            self.add(info, None, Some(self.now));
        }
        let now = self.now;
        if let Some(pad) = self.pad(&key) {
            (pad.state, pad.heard_at) = (state, Some(now));
        }
    }

    fn rumble(&mut self, target: &str, props: &[Prop]) {
        // Only the game that someone plays can do that.
        if self.game.as_ref().is_none_or(|g| g.id != target) {
            return;
        }
        let of = |name: &str| number(props, name).unwrap_or(0.0).clamp(0.0, 1.0) as f32;
        let time = number(props, "time")
            .unwrap_or(200.0)
            .clamp(0.0, MOST_RUMBLE) as u16;
        let player = number(props, "player").map(|p| p as usize);
        self.shake(of("strong"), of("weak"), time, player);
    }

    fn shake(&mut self, strong: f32, weak: f32, time: u16, player: Option<usize>) {
        let much = self.options.rumble;
        let is_alone = self.game.as_ref().is_none_or(|g| g.wants.players == 1);
        let all = self.pads.iter_mut();
        let all = all.filter(|p| is_alone || player.is_none_or(|n| n == p.number + 1));
        for handle in all.filter_map(|p| p.handle.as_mut()) {
            handle.rumble(strong * much, weak * much, time);
        }
    }

    /// What a sensor says, as one holds the device now
    #[cfg(target_os = "linux")]
    fn as_held(&self, [x, y, z]: [f32; 3]) -> [f32; 3] {
        let screen = self.screens.main();
        let quarters = screen.and_then(|s| {
            let is_wide = s.pixels.0 > s.pixels.1;
            byo::screens::quarters(s.orientation.as_deref()?, is_wide)
        });
        match quarters.unwrap_or(0) {
            1 => [-y, x, z],
            2 => [-x, -y, z],
            3 => [y, -x, z],
            _ => [x, y, z],
        }
    }

    // -- What others say -----------------------------------------------------------

    fn commands(&mut self, commands: Vec<Command>) {
        for command in &commands {
            self.screens.apply(command);
            match command {
                Command::Event {
                    kind,
                    seq,
                    id,
                    props,
                } => {
                    let (kind, id) = (kind.as_str(), games::local(id));
                    let is_handled = self.event(kind, id, props);
                    let mut answer = vec![val("handled", is_handled.to_string())];
                    flag_if(&mut answer, "capture", is_handled && kind == "pointerdown");
                    self.out.batch(|em| em.ack(kind, *seq, &answer));
                }
                Command::Ack { kind, seq, .. } if kind.as_str() == "game-input" => {
                    if self.waiting.is_some_and(|(last, _)| *seq >= last) {
                        self.waiting = None;
                    }
                }
                Command::Response {
                    kind, seq, props, ..
                } if kind.as_str() == "measure" && self.told.asked == Some(*seq) => {
                    self.told.asked = None;
                    let of = |name| number(props, name);
                    let all = [of("x"), of("y"), of("width"), of("height")];
                    self.told.view = match all {
                        [Some(x), Some(y), Some(w), Some(h)] => Some([x, y, w, h]),
                        _ => None,
                    };
                    self.tell_layout();
                }
                Command::Message {
                    kind,
                    target,
                    props,
                    ..
                } => match kind.as_str() {
                    "rumble" => self.rumble(target, props),
                    kind @ ("hold" | "leave") => self.hear_remote(kind, props),
                    _ => {}
                },
                Command::Request { kind, seq, .. } => {
                    let error = [val("error", "unhandled")];
                    self.out
                        .batch(|em| em.response(kind.as_str(), *seq, &error));
                }
                Command::Upsert { kind, props, .. } | Command::Patch { kind, props, .. }
                    if *kind == "appearance"
                        && (get(props, "device").is_some()
                            || matches!(command, Command::Upsert { .. })) =>
                {
                    self.is_phone = get(props, "device") == Some("phone");
                }
                _ => {}
            }
        }
        self.tree.apply(&commands, str::to_owned, |_, _| ());
        // Answers and events don't change what there is.
        let is_object = |c: &Command| {
            matches!(
                c,
                Command::Upsert { .. } | Command::Patch { .. } | Command::Destroy { .. }
            )
        };
        if commands.iter().any(is_object) {
            self.find_target();
        }
    }

    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> bool {
        if let ("change", Some(key)) = (kind, id.strip_prefix("set-")) {
            if self
                .options
                .set(key, get(props, "value").unwrap_or_default())
            {
                self.told.layout = None;
            }
            return true;
        }
        // What it moves itself is no finger on it.
        if own_pointer::is_from_here(props) {
            return false;
        }
        if get(props, "pointer-type") == Some("touch") {
            self.is_touched = true;
        }
        if let Some(done) = self.screen.carry(kind, props) {
            done.into_iter().for_each(|d| self.changed_panel(d));
            return true;
        }
        self.screen.touch(kind, props, self.now)
    }

    /// Someone has moved the floating one and so on. It is the same the next time.
    fn changed_panel(&mut self, done: Done) {
        let is_always = self.options.show == Show::Always;
        let mut choose = |key: &str, value: &str| {
            self.options.set(key, value);
            let id = format!("set-{key}");
            self.out
                .batch(|em| em.message("set", &id, &[val("value", value)]));
        };
        match done {
            Done::Moved(x, y) => choose("moved", &format!("{x:.0} {y:.0}")),
            Done::Resized(size) => choose("size", &format!("{size:.2}")),
            Done::Closed if is_always => choose("show", "auto"),
            Done::Closed => self.is_closed = true,
        }
        self.told.layout = None;
    }

    // -- Who gets it -----------------------------------------------------------------

    fn find_target(&mut self) {
        let games = Game::all(&self.tree);
        let infos = self.tree.objects_of_type("window-info");
        let active = infos.into_iter().find(|i| is(i, "active"));
        let window = active.map(|i| text(i, "window").to_owned());
        let game = window.as_ref().and_then(|window| {
            let fits = |g: &&Game| match &g.window {
                Some(own) => own == window,
                None => g.app() == games::owner(window),
            };
            games.iter().filter(|g| !g.is_paused).find(fits)
        });
        // What has no windows, such as a game on a console of its own
        let alone = || match window {
            None => games.iter().find(|g| !g.is_paused && g.window.is_none()),
            Some(_) => None,
        };
        let new = match (game.or_else(alone), active) {
            (Some(game), _) => Target::Game(game.id.clone()),
            (None, Some(info)) if games::owner(text(info, "window")) == "wayland" => {
                let pid = text(info, "pid").parse().ok();
                let app = Some(text(info, "app-id")).filter(|a| !a.is_empty());
                Target::Foreign(app.unwrap_or("wayland").to_owned(), pid)
            }
            _ => Target::Desktop,
        };
        let game = match &new {
            Target::Game(id) => games.iter().find(|g| g.id == *id).cloned(),
            _ => None,
        };
        if new != self.target {
            self.leave();
            self.target = new;
            self.game = game;
            self.begin();
        } else if game != self.game {
            if let (Some(old), Some(new)) = (&self.game, &game) {
                for player in &mut self.players {
                    player.heard.change(&old.wants, &new.wants);
                }
            }
            self.game = game;
            self.told.layout = None;
            self.measure();
        } else if self.game.is_some() {
            // Its window may have another size.
            self.told.asks_at = Some(self.now + Duration::from_millis(300));
        }
    }

    /// Nothing is held any more for whoever had it until now.
    fn leave(&mut self) {
        self.waiting = None;
        match &self.target {
            Target::Game(_) => {
                for player in 0..self.players.len() {
                    self.players[player].state = State {
                        ball: self.players[player].state.ball,
                        ..State::default()
                    };
                    self.tell_game(player);
                }
            }
            Target::Foreign(..) => {
                if let Some(made) = &mut self.made {
                    made.hold(&State::default());
                }
                self.press(Vec::new());
                self.choose_pointer(false);
            }
            Target::Desktop => {
                let all = self.navigation.leave();
                self.act(all);
            }
        }
        self.waiting = None;
    }

    fn begin(&mut self) {
        self.is_closed = false;
        let count = self.game.as_ref().map_or(1, |g| g.wants.players);
        let mut players: Vec<Player> = Vec::new();
        for index in 0..count {
            let state = self.raw(index, count);
            let pressed = Button::ALL.iter().filter(|b| state.is_pressed(**b));
            players.push(Player {
                held: pressed.copied().collect(),
                has_moved: has_moved(&state),
                ..Player::default()
            });
        }
        self.players = players;
        self.told = Told::default();
        self.is_read = false;
        self.looks_at = matches!(self.target, Target::Foreign(..)).then_some(self.now);
        self.navigation.begin(&State::default());
        self.measure();
    }

    /// The name that the settings have for what is used now
    fn app(&self) -> String {
        match &self.target {
            Target::Game(id) => games::owner(id).to_owned(),
            Target::Foreign(app, _) => app.clone(),
            Target::Desktop => String::new(),
        }
    }

    /// What one player does, on all that is theirs
    fn raw(&self, player: usize, count: usize) -> State {
        let app = self.app();
        let is_raw = self.game.as_ref().is_some_and(|g| g.is_raw);
        let mine = |pad: &&Pad| count == 1 || pad.number == player;
        let mut state = State::default();
        for pad in self.pads.iter().filter(mine) {
            let own = match is_raw {
                true => pad.state,
                false => self.options.apply(&pad.state, &pad.info.kind, &app),
            };
            state = state.with(&own);
        }
        // Whoever has no controller uses the one on the screen.
        let free = (0..count).find(|n| self.pads.iter().all(|p| p.number != *n));
        if count == 1 || free.unwrap_or(0) == player {
            state = state.with(&self.screen.state());
            let [gyro, accelerometer] = self.motion;
            state.gyro = state.gyro.or(gyro);
            state.accelerometer = state.accelerometer.or(accelerometer);
        }
        state
    }

    /// Something may be held differently now.
    fn hold(&mut self) {
        let count = self.players.len().max(1);
        if self.players.is_empty() {
            self.players.push(Player::default());
        }
        let mut is_home = false;
        for index in 0..count {
            let mut state = self.raw(index, count);
            let player = &mut self.players[index];
            player.held.retain(|b| state.is_pressed(*b));
            player.held.iter().for_each(|b| state.set(*b, 0.0));
            player.has_moved &= has_moved(&state);
            if player.has_moved {
                (state.left, state.right) = ([0.0; 2], [0.0; 2]);
            }
            is_home |= state.is_pressed(Button::Mode) && !player.state.is_pressed(Button::Mode);
            player.state = state;
        }
        match self.target.clone() {
            Target::Game(_) => {
                (0..count).for_each(|i| self.tell_game(i));
            }
            Target::Foreign(..) => self.hold_foreign(),
            Target::Desktop => {
                if self.options.navigates {
                    self.use_pointer();
                    let state = self.players[0].state;
                    let around = self.around();
                    let all = self.navigation.update(&state, around, self.now);
                    self.act(all);
                }
                is_home = false;
            }
        }
        if is_home {
            self.act(vec![Do::Home]);
        }
    }

    fn around(&self) -> navigate::Around {
        let lettering = self.options.labels.or(self.lettering);
        let keyboards = self.tree.objects_of_type("keyboard");
        navigate::Around {
            lettering: lettering.unwrap_or(Lettering::Generic),
            is_swapped: self.options.is_swapped,
            types: keyboards.into_iter().any(|k| is(k, "steered")),
            has_pointer: match self.options.stick {
                StickUse::Auto => !self.is_phone,
                StickUse::Pointer => true,
                StickUse::Focus => false,
            },
        }
    }

    fn tell_game(&mut self, index: usize) {
        let (Some(game), Some(player)) = (&self.game, self.players.get_mut(index)) else {
            return;
        };
        let Some(told) = player.heard.news(&player.state, &game.wants) else {
            return;
        };
        let is_late = self.waiting.is_some_and(|(_, at)| self.now < at + PATIENCE);
        if is_late && !told.is_step {
            return;
        }
        player.heard.told(&player.state, &game.wants);
        let props = [
            val("player", (index + 1).to_string()),
            val("values", told.values),
        ];
        let (seq, id) = (self.seq, game.id.clone());
        self.seq += 1;
        self.waiting = Some((seq, self.now));
        self.out
            .batch(|em| em.event("game-input", seq, &id, &props));
    }

    // -- Everything that isn't a game ----------------------------------------------------

    /// Whoever moves a pointer says which one: the controller on the screen has its own.
    fn use_pointer(&mut self) {
        let is_moved = |state: &State| match self.target {
            Target::Desktop => length(state.left) >= 0.05,
            _ => length(state.right) >= 0.05,
        };
        let is_on_screen = match self.target {
            Target::Desktop => is_moved(&self.screen.state()),
            // Games that look around with the mouse want that, unless it is what holds the stick.
            _ => self.screen.is_by_mouse() && is_moved(&self.screen.state()),
        };
        let app = self.app();
        // Some real ones are never quite still.
        let is_by_pad = |p: &Pad| is_moved(&self.options.apply(&p.state, &p.info.kind, &app));
        let is_gone = self.screen.wants().is_none();
        let has_own = match self.pointer.has_own() {
            true => !is_gone && (is_on_screen || !self.pads.iter().any(is_by_pad)),
            false => is_on_screen,
        };
        self.choose_pointer(has_own);
    }

    fn choose_pointer(&mut self, has_own: bool) {
        if has_own == self.pointer.has_own() {
            return;
        }
        let all = self.navigation.leave();
        self.act(all);
        let pointer = &mut self.pointer;
        self.out.batch(|em| pointer.choose(has_own, em));
    }

    /// Where our own pointer begins: in the middle of what isn't covered, as the one of the trackpad
    fn middle(&self) -> Option<pointer::Place> {
        let screen = self.screens.main()?;
        let middle = (screen.place.width / 2.0, screen.place.height / 2.0);
        Some((middle, screen.id.clone()))
    }

    fn act(&mut self, all: Vec<Do>) {
        if all.is_empty() {
            return;
        }
        let start = self.middle();
        let (start, pointer) = (start.as_ref(), &mut self.pointer);
        let seat = [val("seat", "compositor:seat")];
        self.out.batch(|em| {
            for act in all {
                let press = |Key {
                                 key,
                                 code,
                                 has_ctrl,
                                 has_shift,
                             }: Key,
                             repeats: bool| {
                    let mut props = vec![val("key", key), val("code", code)];
                    flag_if(&mut props, "mod-ctrl", has_ctrl);
                    flag_if(&mut props, "mod-shift", has_shift);
                    flag_if(&mut props, "repeat", repeats);
                    props
                };
                match act {
                    Do::Down(key, repeats) => em.message("keydown", KEYS, &press(key, repeats))?,
                    Do::Up(key) => em.message("keyup", KEYS, &press(key, false))?,
                    Do::Scroll(x, y) => {
                        let by = [val("dx", format!("{x:.1}")), val("dy", format!("{y:.1}"))];
                        em.message("scroll-by", KEYS, &by)?;
                    }
                    Do::Move(x, y) => pointer.go((x, y), true, start, em)?,
                    Do::Snap => pointer.snap(em)?,
                    Do::Hide => pointer.hide(em)?,
                    Do::Click(button, is_down) => pointer.press(button, is_down, start, em)?,
                    Do::Switch(is_next) => {
                        let kind = match is_next {
                            true => "switch-next",
                            false => "switch-previous",
                        };
                        em.message(kind, MANAGER, &seat)?;
                    }
                    Do::Switched => em.message("switch-done", MANAGER, &seat)?,
                    Do::Stay => em.message("switch-cancel", MANAGER, &seat)?,
                    Do::Home => {
                        let kind = if self.is_phone {
                            "go-home"
                        } else {
                            "show-windows"
                        };
                        em.message(kind, MANAGER, &seat)?;
                    }
                }
            }
            Ok(())
        });
    }

    // -- Apps that don't know us ------------------------------------------------------

    /// Whether they get keys instead of a controller
    fn gives_keys(&self) -> bool {
        match self.options.others {
            Others::Keys => true,
            Others::Auto => self.made.is_none() && self.cannot_make,
            _ => false,
        }
    }

    fn hold_foreign(&mut self) {
        let state = self.players[0].state;
        if self.gives_keys() {
            self.use_pointer();
            self.press(foreign::as_keys(&state));
            let looks = foreign::looks(&state, 1.0) != (0.0, 0.0);
            self.moved_at = match (looks, self.moved_at) {
                (true, None) => Some(self.now),
                (true, at) => at,
                (false, _) => None,
            };
            return;
        }
        // They read real ones themselves, unless something about those is different for them.
        let app = self.app();
        let mut own = self.screen.state();
        for pad in &mut self.pads {
            let is_changed = self.options.changes_of(&pad.info.kind, &app).is_some();
            let wants = is_changed && self.made.is_some();
            if wants != pad.is_grabbed
                && let Some(handle) = &pad.handle
            {
                pad.is_grabbed = handle.grab(wants) && wants;
            }
            if pad.is_grabbed || pad.heard_at.is_some() {
                own = own.with(&self.options.apply(&pad.state, &pad.info.kind, &app));
            }
        }
        self.players[0].held.iter().for_each(|b| own.set(*b, 0.0));
        if let Some(made) = &mut self.made {
            made.hold(&own);
            if let Some((strong, weak)) = made.rumble() {
                let time = if strong + weak > 0.0 {
                    MOST_RUMBLE as u16
                } else {
                    0
                };
                self.shake(strong, weak, time, None);
            }
        }
    }

    fn press(&mut self, new: Vec<Press>) {
        let old = std::mem::replace(&mut self.presses, new);
        let new = &self.presses;
        if old == *new {
            return;
        }
        let steps = |from: &[Press], than: &[Press]| -> Vec<Press> {
            from.iter().filter(|p| !than.contains(p)).copied().collect()
        };
        let all = { steps(&old, new).into_iter().map(|p| (p, false)) }
            .chain(steps(new, &old).into_iter().map(|p| (p, true)));
        let start = self.middle();
        let (start, pointer) = (start.as_ref(), &mut self.pointer);
        let has_shift = new.contains(&Press::Key("Shift", "ShiftLeft"));
        let has_ctrl = new.contains(&Press::Key("Control", "ControlLeft"));
        self.out.batch(|em| {
            for (press, is_down) in all {
                match press {
                    Press::Key(key, code) => {
                        let mut props = vec![val("key", key), val("code", code)];
                        flag_if(&mut props, "mod-shift", has_shift);
                        flag_if(&mut props, "mod-ctrl", has_ctrl);
                        let kind = if is_down { "keydown" } else { "keyup" };
                        em.message(kind, PLAIN_KEYS, &props)?;
                    }
                    Press::Mouse(button) => pointer.press(button, is_down, start, em)?,
                }
            }
            Ok(())
        });
    }

    /// Whether the kernel should have a controller of ours: one that games find when they start
    fn update_made(&mut self) {
        let is_foreign = matches!(self.target, Target::Foreign(..));
        let may = matches!(self.options.others, Others::Auto | Others::Controller);
        if !may {
            self.made = None;
            return;
        }
        // Once there, it stays, as games don't all notice new ones.
        let has_changes = !self.options.changes.is_empty() && !self.pads.is_empty();
        let has_remote = self.pads.iter().any(|p| p.heard_at.is_some());
        let is_useful = self.is_phone
            || self.is_touched
            || has_changes
            || has_remote
            || self.options.show == Show::Always;
        if is_foreign && is_useful && self.made.is_none() && !self.cannot_make {
            match Made::new(1) {
                Ok(made) => {
                    info!("made a controller at {:?}", made.path());
                    self.made = Some(made);
                }
                Err(error) => {
                    warn!("can't make a controller for other apps: {error}");
                    self.cannot_make = true;
                }
            }
        }
    }

    /// Whether the app in front has our controller open, so it wants one
    fn look(&mut self) {
        let Target::Foreign(_, pid) = &self.target else {
            self.looks_at = None;
            return;
        };
        let made = self.made.as_ref().and_then(Made::path).map(PathBuf::from);
        self.is_read = match (pid, &made) {
            (Some(pid), Some(path)) => foreign::is_read_by(*pid, &[Path::new(path)]),
            _ => false,
        };
        self.looks_at = Some(self.now + LOOKS);
    }

    // -- The controller on the screen ----------------------------------------------------

    fn wish(&self) -> Option<Wish> {
        let has_real = !self.pads.is_empty();
        let show = match self.options.show {
            Show::Never => false,
            Show::Always => true,
            Show::Auto => {
                let needs_one = |game: &Game| !game.is_optional && !game.is_raw;
                let is_wanted = self.game.as_ref().is_some_and(needs_one) || self.is_read;
                is_wanted && !has_real && (self.is_phone || self.is_touched)
            }
        };
        if !show || self.is_closed {
            return None;
        }
        let game = self.game.as_ref();
        let wants = game.map_or_else(|| Wants::new(Kind::Gamepad), |g| g.wants.clone());
        let place = self.options.place.or(game.and_then(|g| g.place));
        let place = place.unwrap_or(Place::Docked);
        Some(Wish {
            wants,
            place,
            size: self.options.size,
            opacity: self.options.opacity,
            moved: self.options.moved,
            look: Look {
                lettering: self.shown_lettering(),
                is_over: place == Place::Overlay,
            },
        })
    }

    fn shown_lettering(&self) -> Lettering {
        self.options
            .labels
            .or(self.lettering)
            .unwrap_or(Lettering::Generic)
    }

    /// Ask where the game is, as what covers it is said from there.
    fn measure(&mut self) {
        self.told.asks_at = None;
        let Some(view) = self.game.as_ref().and_then(|g| g.view.clone()) else {
            return self.tell_layout();
        };
        self.measures += 1;
        let seq = self.measures;
        self.told.asked = Some(seq);
        self.out
            .batch(|em| em.request("measure", seq, &view, &[] as &[Prop]));
    }

    /// Tell the game where everything is, and what is written on it.
    fn tell_layout(&mut self) {
        let Some(game) = &self.game else {
            return;
        };
        if self.told.asked.is_some() {
            return;
        }
        let lettering = self.shown_lettering();
        let mut props = games::labels(&game.wants, lettering);
        if let Some(wants) = self.screen.wants() {
            let screen = self.screens.main().map(|s| s.whole());
            let size = screen.map_or((0.0, 0.0), |s| (s.width, s.height));
            let corner = screen.map_or((0.0, 0.0), |s| (s.x, s.y));
            // Without a view, it is the whole screen.
            let view = self
                .told
                .view
                .map(|[x, y, w, h]| [x - corner.0, y - corner.1, w, h]);
            let [x, y, w, h] = view.unwrap_or([0.0, 0.0, size.0, size.1]);
            let Edges {
                top,
                right,
                bottom,
                left,
            } = self.screen.takes();
            let safe = [
                top - y,
                right - (size.0 - x - w),
                bottom - (size.1 - y - h),
                left - x,
            ];
            let safe = safe.map(|v| format!("{:.0}", v.max(0.0)));
            props.push(flag("on-screen"));
            let place = match self.screen.is_over() {
                true => "overlay",
                false if self.screen.layout.panel.is_some() => "floating",
                false if left + right > 0.0 => "split",
                false => "docked",
            };
            props.push(val("place", place));
            props.push(val("safe-area", safe.join(" ")));
            props.push(val(
                "shapes",
                draw::geometry(&self.screen.layout, wants, (x, y)),
            ));
        }
        let count = match game.wants.players {
            1 => 1,
            _ => self.pads.len().clamp(1, MOST_PLAYERS),
        };
        props.push(val("players", count.to_string()));
        if self.told.layout.as_ref() == Some(&props) {
            return;
        }
        let (seq, id) = (self.layouts, game.id.clone());
        self.layouts += 1;
        self.out
            .batch(|em| em.event("game-layout", seq, &id, &props));
        self.told.layout = Some(props);
    }

    #[cfg(target_os = "linux")]
    fn update_sensors(&mut self) {
        let wants = self.game.as_ref().is_some_and(|g| g.wants.has_motion());
        let has_own = self.pads.iter().any(|p| p.state.gyro.is_some());
        if !wants || has_own {
            self.sensors = None;
            self.motion = [None; 2];
        } else if self.sensors.is_none() {
            let sensors = byo_pads::sensors::Sensors::find();
            if !sensors.is_empty() {
                let sender = self.sender.clone();
                self.sensors = Some(byo_pads::sensors::start(sensors, sender, Input::Motion));
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn update_sensors(&mut self) {
        let _ = &self.sender;
    }

    // -- Time ------------------------------------------------------------------------

    pub fn next(&self) -> Option<Instant> {
        let rolls = self.screen.hands.is_rolling().then(|| self.now + MOUSE);
        let waits = self.waiting.map(|(_, at)| at + PATIENCE);
        let silent = self
            .pads
            .iter()
            .filter_map(|p| p.heard_at)
            .map(|at| at + SILENCE);
        let navigation = match self.target {
            Target::Desktop => self.navigation.next(),
            _ => None,
        };
        [
            rolls,
            waits,
            navigation,
            self.looks_at,
            self.battery_at,
            self.told.asks_at,
            self.moved_at.map(|at| at + MOUSE),
        ]
        .into_iter()
        .flatten()
        .chain(silent)
        .min()
    }

    pub fn wait(&mut self, now: Instant) {
        self.now = now;
        let is_due = |at: Option<Instant>| at.is_some_and(|at| at <= now);
        self.screen.hands.roll(now);
        if self.waiting.is_some_and(|(_, at)| now >= at + PATIENCE) {
            self.waiting = None;
        }
        if self.target == Target::Desktop {
            let all = self
                .navigation
                .wait((self.options.speed, self.options.pointer_speed), now);
            self.act(all);
        }
        if is_due(self.looks_at) {
            self.look();
        }
        if is_due(self.told.asks_at) {
            self.measure();
        }
        if is_due(self.battery_at) {
            for pad in &mut self.pads {
                pad.battery = pad.info.path.as_deref().and_then(real::battery);
            }
            self.battery_at = (!self.pads.is_empty()).then(|| now + BATTERY);
        }
        // A phone that was a controller has gone, or has lost the network.
        let is_silent = |p: &&Pad| p.heard_at.is_some_and(|at| now >= at + SILENCE);
        let silent = self.pads.iter().filter(is_silent);
        let silent: Vec<String> = silent.map(|p| p.info.key.clone()).collect();
        silent.iter().for_each(|key| self.remove(key));
        if let Some(at) = self.moved_at
            && now >= at + MOUSE
            && let Some(player) = self.players.first()
        {
            let (x, y) = foreign::looks(&player.state, (now - at).as_secs_f32().min(0.1));
            self.moved_at = Some(now);
            let by = (f64::from(x), f64::from(y));
            let start = self.middle();
            let pointer = &mut self.pointer;
            self.out
                .batch(|em| pointer.go(by, false, start.as_ref(), em));
        }
    }

    /// Everything that follows from what has been heard
    pub fn draw(&mut self) {
        self.update_sensors();
        self.update_made();
        self.tell_pads();
        self.tell_wants();
        if self.screen.update(self.wish(), &self.screens) {
            // Windows get another size because of it in a moment.
            self.told.asks_at = Some(self.now + Duration::from_millis(300));
        }
        self.hold();
        if self.game.is_some() {
            self.tell_layout();
        }
        self.screen.draw(&self.out);
    }
}

fn has_moved(state: &State) -> bool {
    length(state.left).max(length(state.right)) > 0.3
}

#[cfg(test)]
mod tests;
