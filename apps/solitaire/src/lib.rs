//! Klondike, as everyone knows it from old computers.
//!
//! The rules, the scoring and where things are on the table are in modules that know nothing of
//! windows. This is about what is pressed, dragged and typed.

mod backs;
mod cards;
mod draw;
mod fall;
mod game;
mod layout;
mod options;
// It is shared with Minefield, which needs more of it.
#[allow(dead_code)]
mod saved;
mod settings;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use backs::Back;
use byo::pipes::Io;
use byo::{Command, Prop};
use byo_kit::alert::Answer;
use byo_kit::cards::art;
use byo_kit::icons::Picture;
use byo_kit::out::{SharedOut, val};
use byo_kit::page::{Page, Parts};
use byo_kit::phobias::Avoided;
use byo_kit::pieces::{Files, Look, Pieces};
use byo_kit::props::{get, has, number};
use byo_kit::settings::{Heard, OWN, Settings};
use byo_kit::tr;
use fall::{Canvas, Fall};
use game::{Game, Move, Pile, Scoring};
use layout::{Cursor, Layout, Place, Rect};
use options::Options;

const APP: &str = "org.byo.Solitaire";

/// How far the pointer moves before it is dragging
const NEAR: f64 = 4.0;

const SECOND: Duration = Duration::from_secs(1);
const TENTH: Duration = Duration::from_millis(100);
const HINT: Duration = Duration::from_millis(1800);

/// Pictures are drawn in their new size once the window has kept it for so long.
const SETTLED: Duration = Duration::from_millis(200);

/// The last card should have arrived before all of them fall.
const PAUSE: Duration = Duration::from_millis(400);

/// How far cards fall in each frame
const STEPS: usize = 3;

/// What was last sent about a card
struct Shown {
    props: Vec<Prop>,
    spot: (f64, f64),
    is_lifted: bool,
    /// It goes there, rather than being there at once.
    moves: bool,
}

/// The last cards of a pile, in someone's hand
#[derive(Clone, Copy, PartialEq)]
struct Carried {
    pile: Pile,
    count: usize,
}

struct Drag {
    cards: Carried,
    start: (f64, f64),
    now: (f64, f64),
    has_moved: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Sheet {
    /// After someone has won
    Again,
    Help,
}

/// Cards that fall, after someone has won
struct Party {
    fall: Fall,
    canvas: Canvas,
    pictures: HashMap<usize, Picture>,
}

#[derive(Default)]
struct Drawn {
    slots: Parts,
    marks: Parts,
    bar: Parts,
    status: Parts,
    status_look: &'static str,
    menus: Parts,
    items: Parts,
    tones: Parts,
}

struct App {
    out: SharedOut,
    pieces: Pieces,
    /// How high the pictures of cards are, in pixels
    piece: u32,
    game: Game,
    /// What other games have won or cost
    bank: i32,
    settings: Settings,
    /// What they mean
    options: Options,
    /// Where to keep things, if they are kept
    path: Option<PathBuf>,
    stored: String,

    /// Of the table
    size: (f64, f64),
    scale: f64,
    /// The window has said these.
    is_placed: bool,
    is_minimized: bool,
    has_motion: bool,

    drag: Option<Drag>,
    /// What the keyboard is at, once someone uses it
    cursor: Option<Cursor>,
    carried: Option<Carried>,
    /// What is suggested, and until when
    hint: Option<(Move, Instant)>,
    hints: usize,
    note: Option<String>,
    sheet: Option<Sheet>,
    /// All that there are, and those that someone wants to see
    all_backs: Vec<Back>,
    backs: Vec<Back>,
    /// The backs that the grid wants
    range: (usize, usize),
    /// The back shows its second picture.
    is_second: bool,
    party: Option<Party>,
    requests: u64,

    now: Instant,
    next_second: Option<Instant>,
    next_back: Option<Instant>,
    /// When to draw all pictures again
    settles: Option<Instant>,
    falls: Option<Instant>,

    shown: Vec<Option<Shown>>,
    parts: Drawn,
}

impl App {
    fn new(out: SharedOut, files: Files, path: Option<PathBuf>, seed: u64) -> Self {
        let names = files.names();
        let mut backs = backs::all(names.iter().map(String::as_str));
        if backs.is_empty() {
            backs = backs::all(art::BACKS);
        }
        let stored = path.as_ref().and_then(|p| std::fs::read_to_string(p).ok());
        let stored = stored.unwrap_or_default();
        let (game, mut bank) = saved::read(&stored);
        if let Some(game) = game.as_ref().filter(|g| g.is_won)
            && game.rules.scoring == Scoring::Vegas
        {
            bank = bank.saturating_add(game.points);
        }
        let options = Options::default();
        let game = game.filter(|g| !g.is_won);
        let game = game.unwrap_or_else(|| Game::new(seed, options.rules));
        byo_kit::formats::observe(&out);
        out.batch(|em| {
            em.observe("appearance")?;
            let back = [
                val("domain", options::DOMAIN),
                val("key", "back"),
                val("default", ""),
            ];
            em.upsert("setting", "back", &back)?;
            em.upsert("app", "main", &[val("app-id", APP)])
        });
        let settings = Settings::new(
            byo_kit::here!(),
            options::DOMAIN,
            APP,
            byo_kit::tr_later!("Solitaire"),
            &settings::CARDS,
        );
        let settings = settings.with_own(draw::space_of_backs(backs.len()));
        settings.start(&out);
        let mut pieces = Pieces::new(files, art::draw).with_dark(art::dark);
        // It is dark until someone says otherwise.
        pieces.set_look(Look {
            is_dark: true,
            ..Look::default()
        });
        let mut app = Self {
            out,
            pieces,
            piece: 0,
            game,
            bank,
            settings,
            options,
            path,
            stored,
            size: (draw::SIZE.0, draw::SIZE.1 - draw::BAR - draw::STATUS),
            // Until the window says how it is
            scale: 1.0,
            is_placed: false,
            is_minimized: false,
            has_motion: true,
            drag: None,
            cursor: None,
            carried: None,
            hint: None,
            hints: 0,
            note: None,
            sheet: None,
            all_backs: backs.clone(),
            backs,
            range: (0, 0),
            is_second: false,
            party: None,
            requests: 0,
            now: Instant::now(),
            next_second: None,
            next_back: None,
            settles: None,
            falls: None,
            shown: (0..cards::COUNT).map(|_| None).collect(),
            parts: Drawn::default(),
        };
        app.piece = app.wanted_piece();
        app.page(draw::window);
        app.draw(false);
        app
    }

    fn page(&self, f: impl FnOnce(&mut Page)) {
        self.out.page(f);
    }

    fn draw(&mut self, is_smooth: bool) {
        let mut page = Page::new(());
        draw::all(self, &mut page, is_smooth);
        page.send(&self.out);
        self.pieces.clean(&self.out);
        self.store();
    }

    /// Everything in another language
    fn translate(&mut self) {
        let title = [val("title", tr!("Solitaire"))];
        self.page(|page| page.patch("app-window", "w", &title));
        self.draw(false);
    }

    /// After something has happened in the game. The clock alone isn't worth writing a file each second.
    fn store(&mut self) {
        let without_clock = |text: &str| -> String {
            let lines = text.lines().filter(|l| !l.starts_with("seconds "));
            lines.collect::<Vec<_>>().join("\n")
        };
        if self.path.is_none() {
            return;
        }
        let text = saved::write(&self.game, self.bank);
        let has_changed = without_clock(&text) != without_clock(&self.stored);
        if has_changed || self.game.seconds.is_multiple_of(10) {
            self.store_now();
        }
    }

    fn store_now(&mut self) {
        let Some(path) = &self.path else {
            return;
        };
        let text = saved::write(&self.game, self.bank);
        if text == self.stored {
            return;
        }
        if let Err(e) = byo_kit::files::store(path, &text) {
            tracing::warn!("can't write to {}: {e}", path.display());
        }
        self.stored = text;
    }

    fn layout(&self) -> Layout {
        Layout::new(self.size.0, self.size.1)
    }

    fn wanted_piece(&self) -> u32 {
        (self.layout().card.1 * self.scale)
            .round()
            .clamp(8.0, 2048.0) as u32
    }

    // What `draw` asks

    /// How far a card is from its place, if someone holds it
    fn held(&self, place: &Place) -> Option<(f64, f64)> {
        let drag = self.drag.as_ref()?;
        let count = self.game.table.cards(place.pile).len();
        let is_held = drag.cards.pile == place.pile && place.index + drag.cards.count >= count;
        let is_shown = drag.has_moved && !self.options.has_outline;
        (is_held && is_shown).then(|| drag.way())
    }

    /// How far the outline is from the cards that it is for
    fn outline(&self) -> Option<(f64, f64)> {
        let drag = self.drag.as_ref().filter(|d| d.has_moved)?;
        self.options.has_outline.then(|| drag.way())
    }

    /// It has fallen off the table.
    fn is_gone(&self, place: &Place) -> bool {
        let waiting = |p: &Party| p.fall.waiting(place.card.suit);
        self.party
            .as_ref()
            .is_some_and(|p| place.index >= waiting(p))
    }

    fn shown_bank(&self) -> i32 {
        if self.options.is_cumulative {
            self.bank
        } else {
            0
        }
    }

    fn split_back<'a>(&self, name: &'a str) -> (&'a str, &'a str) {
        backs::split(name, |start| {
            self.backs.iter().any(|b| b.has_tones && b.name == start)
        })
    }

    /// The one that is chosen, or the first if there is no such back
    fn back(&self) -> String {
        let (name, _) = self.split_back(&self.options.back);
        match self.backs.iter().any(|b| b.name == name) {
            true => self.options.back.clone(),
            false => self.backs.first().map_or(String::new(), |b| b.name.clone()),
        }
    }

    /// Without the pictures of what someone can't bear to see. There is always one left.
    fn avoid(&mut self, avoided: &Avoided) {
        let all = self.all_backs.iter().cloned();
        let mut backs: Vec<_> = all.filter(|b| !avoided.is_about(&b.name)).collect();
        if backs.is_empty() {
            backs = backs::all(art::BACKS);
        }
        if backs != self.backs {
            self.backs = backs;
            self.draw(false);
            self.draw_backs();
        }
    }

    fn back_index(&self) -> Option<usize> {
        let back = self.back();
        let (name, _) = self.split_back(&back);
        self.backs.iter().position(|b| b.name == name)
    }

    // The game

    fn deal(&mut self, seed: u64) {
        self.close_sheet("");
        let old = &self.game;
        let rules = self.options.rules;
        let goes_on = self.options.is_cumulative && rules.scoring == Scoring::Vegas;
        let was_played = old.rules.scoring == Scoring::Vegas && !old.is_new();
        self.bank = match (goes_on, was_played) {
            (true, true) => self.bank.saturating_add(old.points),
            (true, false) => self.bank,
            (false, _) => 0,
        };
        self.game = Game::new(seed, rules);
        self.end_party();
        self.let_go();
        self.cursor = None;
        self.note = None;
        self.next_second = None;
        self.draw(true);
    }

    fn let_go(&mut self) {
        self.drag = None;
        self.carried = None;
        self.hint = None;
    }

    fn play(&mut self, one: Move) -> bool {
        let is_done = self.game.play(one, self.options.turns);
        self.after(is_done)
    }

    /// Show what has changed, if something has.
    fn after(&mut self, is_done: bool) -> bool {
        self.let_go();
        if is_done {
            self.note = None;
            self.hints = 0;
            self.cursor = self.cursor.map(|c| c.valid(&self.game.table));
        }
        if !self.game.is_won {
            self.end_party();
        } else if is_done {
            self.falls = Some(self.now + PAUSE);
        }
        self.draw(true);
        is_done
    }

    fn give_hint(&mut self) {
        let hints = self.game.hints();
        if hints.is_empty() {
            self.hint = None;
            self.note = Some(tr!("No moves left. Deal again, or undo a move.").into());
        } else {
            self.hint = Some((hints[self.hints % hints.len()], self.now + HINT));
            self.hints += 1;
            self.note = None;
        }
        self.draw(false);
    }

    // After winning

    fn celebrate(&mut self) {
        let layout = self.layout();
        let (width, height) = self.size;
        let pixels = |length: f64| (length * self.scale).round().max(0.0) as u32;
        let canvas = Canvas::new(pixels(width), pixels(height));
        let canvas = canvas.inspect_err(|e| tracing::warn!("no memory for falling cards: {e}"));
        let Some(canvas) = canvas.ok().filter(|_| self.has_motion) else {
            return self.open(Sheet::Again);
        };
        let suits = (0..game::FOUNDATIONS).filter_map(|i| {
            let pile = Pile::Foundation(i);
            let suit = self.game.table.cards(pile).first()?.suit;
            let rect = layout.top(&self.game.table, pile);
            Some((suit, rect.x, rect.y))
        });
        let suits: Vec<_> = suits.collect();
        let fall = Fall::new(&suits, self.size, layout.card, self.game.seed);
        self.page(|page| {
            page.put("buffer", "traces", &canvas.props());
            page.patch_with("view", "table", |page| {
                let props = [
                    val("class", "absolute inset-0 pointer-events-none"),
                    val("background-image", "$buf(traces)"),
                ];
                page.put("view", "fall", &props);
            });
        });
        self.party = Some(Party {
            fall,
            canvas,
            pictures: HashMap::new(),
        });
        self.ask_frame();
    }

    fn ask_frame(&mut self) {
        self.requests += 1;
        let (seq, none) = (self.requests, Vec::<Prop>::new());
        self.out.batch(|em| em.request("frame", seq, "fall", &none));
    }

    /// The screen is ready for the next picture.
    fn next_frame(&mut self) {
        let Some(party) = &mut self.party else {
            return;
        };
        let mut areas = Vec::new();
        let mut is_over = false;
        for _ in 0..STEPS {
            let Some(body) = party.fall.step() else {
                is_over = true;
                break;
            };
            let picture = match party.pictures.entry(body.card.index()) {
                std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
                std::collections::hash_map::Entry::Vacant(entry) => {
                    match self.pieces.picture(&body.card.name(), self.piece) {
                        Some(picture) => entry.insert(picture),
                        None => continue,
                    }
                }
            };
            let at = |length: f64| (length * self.scale).round() as i32;
            areas.extend(party.canvas.draw(picture, at(body.x), at(body.y)));
        }
        if is_over {
            self.end_party();
            return self.open(Sheet::Again);
        }
        if !areas.is_empty() {
            let props = party.canvas.update(&areas);
            self.page(|page| page.patch("buffer", "traces", &props));
        }
        self.draw(false);
        self.ask_frame();
    }

    fn end_party(&mut self) {
        self.falls = None;
        if self.party.take().is_some() {
            self.page(|page| {
                page.remove("view", "fall");
                page.remove("buffer", "traces");
            });
        }
    }

    /// Someone doesn't want to wait until all cards are gone. Returns whether the game was over.
    fn interrupt(&mut self) -> bool {
        self.end_party();
        let is_won = self.game.is_won && self.sheet.is_none();
        if is_won {
            self.open(Sheet::Again);
        }
        is_won
    }

    // Sheets

    fn open(&mut self, sheet: Sheet) {
        self.close_sheet("");
        self.let_go();
        self.sheet = Some(sheet);
        self.page(|page| draw::open(self, sheet, page));
        self.draw(false);
    }

    fn close_sheet(&mut self, seat: &str) {
        let (kind, id) = match self.sheet.take() {
            Some(Sheet::Again) => ("alert", "again"),
            Some(Sheet::Help) => ("app-window", "sheet"),
            None => return,
        };
        self.page(|page| {
            page.remove(kind, id);
            page.focus("body", seat);
        });
    }

    // Settings

    /// The backs of the cards are the first thing there.
    fn show_settings(&mut self, seat: &str) {
        let was_open = self.settings.is_open();
        self.settings.show(seat, &self.out);
        if !was_open {
            // What the last window had is gone with it.
            self.range = (0, 0);
            self.parts.items.clear();
            self.parts.tones.clear();
            self.page(|page| {
                page.patch_with("view", OWN, |page| draw::places_of_backs(self, page))
            });
            self.draw_backs();
        }
    }

    fn draw_backs(&mut self) {
        if self.settings.is_open() {
            let mut page = Page::new(());
            draw::backs(self, &mut page);
            page.send(&self.out);
        }
    }

    fn choose_back(&mut self, name: &str) {
        let value = [val("value", name), val("type", "string")];
        self.page(|page| page.message("set", "back", &value));
        self.learn("back", name);
    }

    /// Others can change it, too.
    fn show_chosen_back(&self) {
        if let Some(i) = self.back_index().filter(|_| self.settings.is_open()) {
            let selected = [val("selected", i.to_string())];
            self.page(|page| page.patch("grid-view", "backs", &selected));
        }
    }

    /// A setting is that, or has been changed.
    fn learn(&mut self, key: &str, value: &str) {
        let was_cumulative = self.options.is_cumulative;
        self.options.set(key, value);
        if was_cumulative && !self.options.is_cumulative {
            self.bank = 0;
        }
        let rules = self.options.rules;
        // Otherwise it counts for the next one.
        if self.game.is_new() && self.game.rules != rules {
            self.game = Game::new(self.game.seed, rules);
        }
        if key == "back" {
            // Another one moves at other times.
            self.next_back = None;
            self.draw_backs();
        }
        self.draw(false);
    }

    /// Something from the menu, the toolbar or a shortcut. Returns whether there is such a thing.
    fn act(&mut self, name: &str, seat: &str) -> bool {
        match name {
            "deal" => self.deal(cards::new_seed()),
            "same" => self.deal(self.game.seed),
            "undo" => {
                let is_done = self.game.undo();
                self.after(is_done);
            }
            "redo" => {
                let is_done = self.game.redo();
                self.after(is_done);
            }
            "draw" => {
                let is_done = self.game.draw();
                self.after(is_done);
            }
            "home" => {
                let is_done = self.game.send_all(self.options.turns);
                self.after(is_done);
            }
            "hint" => self.give_hint(),
            "backs" | "settings" => self.show_settings(seat),
            "help" => self.open(Sheet::Help),
            "status-bar" | "outline" => {
                let key = if name == "outline" {
                    "outline"
                } else {
                    "status-bar"
                };
                let value = (!self.settings.is(key)).to_string();
                self.settings.set(key, &value, &self.out);
                self.learn(key, &value);
            }
            "toolbar" => {
                let seat = [val("seat", seat)];
                self.page(|page| page.message("customize", "bar", &seat));
            }
            _ => return false,
        }
        true
    }

    // The keyboard

    fn key(&mut self, props: &[Prop], seat: &str) -> bool {
        let found = byo_kit::menus::pressed(&draw::MENUS, props);
        match found {
            Some("close") => {
                self.store_now();
                byo::pipes::exit(0);
            }
            Some(name) => return self.act(name, seat),
            None => {}
        }
        if ["mod-ctrl", "mod-meta", "mod-alt"]
            .iter()
            .any(|m| has(props, m))
        {
            return false;
        }
        let key = get(props, "key").unwrap_or_default();
        if key == "F2" {
            return self.act("deal", seat);
        }
        if self.interrupt() {
            return true;
        }
        match key.to_lowercase().as_str() {
            "d" => self.act("draw", seat),
            "a" => self.act("home", seat),
            "h" => self.act("hint", seat),
            "f" => {
                let home = self.cursor.and_then(|c| self.game.table.way_home(c.pile));
                if let Some(one) = home {
                    self.play(one);
                }
                true
            }
            "escape" => {
                if self.carried.take().is_none() && self.drag.take().is_none() {
                    self.cursor = None;
                }
                self.draw(true);
                true
            }
            " " | "enter" => {
                self.use_cursor();
                true
            }
            _ => {
                let start = self.cursor.unwrap_or(Cursor::new(Pile::Stock));
                let whole = self.carried.is_some();
                let Some(next) = start.go(&self.game.table, key, whole) else {
                    return false;
                };
                // The first arrow shows where it is.
                self.cursor = Some(if self.cursor.is_none() { start } else { next });
                self.hint = None;
                self.draw(false);
                true
            }
        }
    }

    /// Pick up what is there, or put down what was picked up.
    fn use_cursor(&mut self) {
        let Some(Cursor { pile, count }) = self.cursor else {
            self.cursor = Some(Cursor::new(Pile::Stock));
            return self.draw(false);
        };
        if let Some(cards) = self.carried {
            if cards.pile != pile {
                let one = cards.to(pile);
                if !self.game.can(one) {
                    self.note = Some(tr!("These cards can’t go there.").into());
                    return self.draw(false);
                }
                self.play(one);
            }
            self.carried = None;
            return self.draw(true);
        }
        match pile {
            Pile::Stock => {
                self.act("draw", "");
            }
            Pile::Column(i) if self.game.can(Move::Turn(i)) => {
                self.play(Move::Turn(i));
            }
            _ => {
                let count = count.min(self.game.table.movable(pile));
                self.carried = (count > 0).then_some(Carried { pile, count });
                self.draw(false);
            }
        }
    }

    // The pointer

    /// Returns whether the pointer is needed until it is released.
    fn press(&mut self, props: &[Prop], point: (f64, f64)) -> bool {
        if self.interrupt() || self.game.is_won || self.drag.is_some() {
            return false;
        }
        self.cursor = None;
        self.let_go();
        match get(props, "button").unwrap_or("0") {
            "0" => {}
            "2" => {
                self.act("home", "");
                return false;
            }
            _ => return false,
        }
        let hit = self.layout().hit(&self.game.table, point);
        match hit {
            Some((Pile::Stock, _)) => {
                self.act("draw", "");
                return false;
            }
            Some((Pile::Column(i), 1)) if self.game.can(Move::Turn(i)) => {
                self.play(Move::Turn(i));
                return false;
            }
            _ => {}
        }
        let movable = |pile| self.game.table.movable(pile);
        let hit = hit.filter(|(pile, count)| (1..=movable(*pile)).contains(count));
        self.drag = hit.map(|(pile, count)| Drag {
            cards: Carried { pile, count },
            start: point,
            now: point,
            has_moved: false,
        });
        self.draw(false);
        self.drag.is_some()
    }

    fn pull(&mut self, point: (f64, f64)) {
        if let Some(drag) = &mut self.drag {
            drag.now = point;
            let (x, y) = drag.way();
            drag.has_moved |= x.hypot(y) >= NEAR;
            self.draw(false);
        }
    }

    fn release(&mut self, point: (f64, f64)) {
        let Some(mut drag) = self.drag.take() else {
            return;
        };
        drag.now = point;
        if !drag.has_moved {
            return self.draw(false);
        }
        let layout = self.layout();
        let mut cards = layout.run(&self.game.table, drag.cards.pile, drag.cards.count);
        let (x, y) = drag.way();
        cards.x += x;
        cards.y += y;
        // The first one of them counts.
        cards.height = layout.card.1;
        let from = Rect {
            x: cards.x - x,
            y: cards.y - y,
            ..cards
        };
        let takes = |pile| self.game.can(drag.cards.to(pile));
        match layout.target(&self.game.table, from, cards, takes) {
            Some(pile) => {
                self.play(drag.cards.to(pile));
            }
            None => self.draw(true),
        }
    }

    // Time

    fn has_moving_back(&self) -> bool {
        let back = self.back();
        let (name, _) = self.split_back(&back);
        let moves = self.backs.iter().any(|b| b.name == name && b.moves);
        moves && self.has_motion && !self.is_minimized && !self.game.table.stock.is_empty()
    }

    /// When something happens without anyone doing something
    fn due(&self) -> Option<Instant> {
        let hint = self.hint.map(|(_, until)| until);
        let all = [
            self.next_second,
            self.next_back,
            self.settles,
            self.falls,
            hint,
        ];
        all.into_iter().flatten().min()
    }

    fn tick(&mut self, now: Instant) {
        self.now = now;
        let is_due = |due: Option<Instant>| due.is_some_and(|due| due <= now);
        let mut has_changed = false;
        if is_due(self.next_second) {
            self.game.tick();
            has_changed = true;
            // It doesn't catch up on what it has missed while the computer slept.
            let next = self.next_second.map(|n| n + SECOND);
            self.next_second = next.filter(|n| *n > now).or(Some(now + SECOND));
        }
        if is_due(self.next_back) {
            self.is_second = !self.is_second;
            has_changed = true;
            self.next_back = None;
        }
        if is_due(self.hint.map(|(_, until)| until)) {
            self.hint = None;
            has_changed = true;
        }
        if is_due(self.settles) {
            self.settles = None;
            self.pieces.start_over();
            self.piece = self.wanted_piece();
            has_changed = true;
        }
        if has_changed {
            self.draw(false);
            self.draw_backs();
        }
        if is_due(self.falls) {
            self.falls = None;
            self.celebrate();
        }
        self.schedule();
    }

    /// Set the clocks that should run, and stop the others.
    fn schedule(&mut self) {
        self.next_second = match self.game.has_clock() && !self.is_minimized {
            true => self.next_second.or(Some(self.now + SECOND)),
            false => None,
        };
        if !self.has_moving_back() {
            self.next_back = None;
            if std::mem::take(&mut self.is_second) {
                self.draw(false);
            }
        } else if self.next_back.is_none() {
            let back = self.back();
            let (rest, second) = backs::rhythm(self.split_back(&back).0);
            let length = if self.is_second { second } else { rest };
            self.next_back = Some(self.now + TENTH * length as u32);
        }
    }

    // What others say

    fn set_dark(&mut self, is_dark: bool) {
        let look = Look {
            is_dark,
            ..self.pieces.look()
        };
        if look != self.pieces.look() {
            self.pieces.set_look(look);
            self.draw(false);
            self.draw_backs();
        }
    }

    /// Returns whether to go on.
    fn update(&mut self, command: Command, now: Instant) -> bool {
        self.now = now;
        if let Some(avoided) = byo_kit::phobias::of(&command) {
            self.avoid(&avoided);
        }
        match command {
            Command::Upsert { kind, props, .. } if kind == "appearance" => {
                self.has_motion = !has(&props, "reduced-motion");
                self.set_dark(get(&props, "color-scheme") != Some("light"));
            }
            Command::Patch { kind, props, .. } if kind == "appearance" => {
                if let Some(prop) = props.iter().find(|p| p.key() == "reduced-motion") {
                    self.has_motion = matches!(prop, Prop::Remove { .. });
                }
                if let Some(scheme) = get(&props, "color-scheme") {
                    self.set_dark(scheme != "light");
                }
            }
            Command::Request { kind, seq, .. } => {
                let error = [val("error", "unhandled")];
                self.out.batch(|em| em.response(kind.as_str(), seq, &error));
            }
            Command::Response {
                kind, seq, props, ..
            } if kind.as_str() == "frame" && seq == self.requests => match has(&props, "error") {
                true => {
                    self.interrupt();
                }
                false => self.next_frame(),
            },
            Command::Event {
                kind,
                seq,
                id,
                props,
            } => {
                let (is_handled, captures) = self.event(kind.as_str(), &id, &props);
                let mut answer = vec![val("handled", is_handled.to_string())];
                answer.extend(captures.then(|| val("capture", "true")));
                self.out.batch(|em| em.ack(kind.as_str(), seq, &answer));
                let ends = [("quit", "main"), ("close", "w")];
                if ends.contains(&(kind.as_str(), id.as_ref())) {
                    self.store_now();
                    return false;
                }
            }
            _ => {}
        }
        self.schedule();
        true
    }

    /// Returns whether it was handled, and whether the pointer is needed until it is released.
    fn event(&mut self, kind: &str, id: &str, props: &[Prop]) -> (bool, bool) {
        let seat = get(props, "seat").unwrap_or_default();
        let value = get(props, "value").unwrap_or_default();
        let at = |name| number(props, name).unwrap_or(0.0);
        let point = (at("x"), at("y"));
        match self.settings.event(kind, id, props, &self.out) {
            Heard::Nothing => {}
            Heard::Window => return (true, false),
            Heard::Changed { key, .. } => {
                let value = self.settings.get(key).to_owned();
                self.learn(key, &value);
                return (true, false);
            }
        }
        let (part, rest) = id.split_once('-').unwrap_or((id, ""));
        let is_handled = match (part, kind) {
            ("main", "action") if get(props, "name") == Some("new") => self.act("deal", seat),
            ("main", "action") if get(props, "name") == Some("settings") => {
                self.act("settings", seat)
            }
            ("main", "quit") => true,
            // Its window comes to the front by itself.
            ("main", _) => false,
            ("back", "change") => {
                self.learn("back", value);
                self.show_chosen_back();
                true
            }
            ("table", "pointerdown") => return (true, self.press(props, point)),
            ("table", "pointermove") => {
                self.pull(point);
                true
            }
            ("table", "pointerup") => {
                if get(props, "button").unwrap_or("0") == "0" {
                    self.release(point);
                }
                true
            }
            ("table", "lostpointercapture") => {
                if self.drag.take().is_some() {
                    self.draw(true);
                }
                true
            }
            ("table", "dblclick") => {
                let hit = self.layout().hit(&self.game.table, point);
                let pile = hit.filter(|(_, count)| *count == 1).map(|(pile, _)| pile);
                let home = pile.and_then(|pile| self.game.table.way_home(pile));
                home.is_some_and(|one| self.play(one))
            }
            ("table", "resize") => {
                self.resize((at("width"), at("height")), number(props, "scale"));
                true
            }
            ("body", "keydown") => self.key(props, seat),
            ("do", "press") => {
                let is_there = self.act(rest, seat);
                // Another window has it then.
                if self.sheet.is_none() && !matches!(rest, "backs" | "settings") {
                    self.page(|page| page.focus("body", seat));
                }
                is_there
            }
            ("menu", "activate") if rest == "close" => {
                self.store_now();
                byo::pipes::exit(0);
            }
            ("menu", "activate") => self.act(rest, seat),
            ("backs", "range") => {
                self.range = (at("first") as usize, at("last") as usize + 1);
                self.draw_backs();
                true
            }
            ("backs", "select" | "open") => {
                let key = if kind == "open" { "index" } else { "current" };
                let back = number(props, key).and_then(|i| self.backs.get(i as usize));
                let old = self.back();
                let new = back.filter(|b| self.split_back(&old).0 != b.name);
                if let Some(name) = new.map(|b| b.name.clone()) {
                    self.choose_back(&name);
                }
                true
            }
            ("tone", "change") => {
                let tone = if value == "yellow" { "" } else { value };
                let old = self.back();
                let new = backs::with_tone(self.split_back(&old).0, tone);
                self.choose_back(&new);
                true
            }
            ("w" | "sheet", "configure") => {
                self.page(|page| page.resize(id, props));
                if id == "w" {
                    byo_kit::device::configured("w", props);
                    self.is_minimized = has(props, "minimized");
                }
                true
            }
            ("w", "activate") => {
                let place = match self.sheet {
                    Some(Sheet::Again) => return (true, false),
                    Some(Sheet::Help) => "sheet-body",
                    None => "body",
                };
                self.page(|page| page.focus(place, seat));
                true
            }
            ("sheet", "activate") => {
                self.page(|page| page.focus("sheet-body", seat));
                true
            }
            ("sheet", "close") => {
                self.close_sheet(seat);
                true
            }
            ("again", "press") => {
                self.close_sheet(seat);
                if Answer::of(props).button == "yes" {
                    self.deal(cards::new_seed());
                }
                true
            }
            ("sheet", "press") => {
                self.close_sheet(seat);
                true
            }
            ("sheet", "keydown") => match get(props, "key").unwrap_or_default() {
                "Escape" | "Enter" => {
                    self.close_sheet(seat);
                    true
                }
                _ => false,
            },
            ("w", "close") => true,
            _ => false,
        };
        (is_handled, false)
    }

    fn resize(&mut self, size: (f64, f64), scale: Option<f64>) {
        if size.0 < 1.0 || size.1 < 1.0 {
            return;
        }
        if self.party.is_some() && self.size != size {
            self.interrupt();
        }
        self.size = size;
        self.scale = scale.unwrap_or(self.scale).clamp(0.25, 8.0);
        if self.wanted_piece() == self.piece {
            self.settles = None;
        } else if !self.is_placed {
            // Nobody has seen the others yet.
            self.pieces.start_over();
            self.piece = self.wanted_piece();
        } else {
            self.settles = Some(self.now + SETTLED);
        }
        self.is_placed = true;
        self.drag = None;
        self.draw(false);
    }
}

impl Drag {
    fn way(&self) -> (f64, f64) {
        (self.now.0 - self.start.0, self.now.1 - self.start.1)
    }
}

impl Carried {
    fn to(self, to: Pile) -> Move {
        Move::Shift {
            from: self.pile,
            count: self.count,
            to,
        }
    }
}

enum Input {
    Commands(Vec<Command>),
    End,
}

/// Until its window is closed
pub fn run(io: Io, args: Vec<String>) -> i32 {
    let out = SharedOut::new(io.output);
    let files = Files::find("cards");
    let mut app = App::new(out, files, Some(saved::path()), cards::new_seed());
    if args.iter().any(|a| a == "--settings") {
        app.show_settings("");
    }
    let (sender, inputs) = mpsc::channel();
    std::thread::spawn(move || {
        byo_kit::input::read_from(io.input, |commands| {
            drop(sender.send(Input::Commands(commands)))
        });
        drop(sender.send(Input::End));
    });
    loop {
        let now = Instant::now();
        if app.due().is_some_and(|due| due <= now) {
            app.tick(now);
        }
        let wait = app.due().map_or(Duration::from_secs(3600), |due| {
            due.saturating_duration_since(Instant::now())
        });
        match inputs.recv_timeout(wait) {
            Ok(Input::Commands(commands)) => {
                if byo_kit::formats::is_new(&commands) {
                    app.translate();
                }
                let now = Instant::now();
                if !commands.into_iter().all(|c| app.update(c, now)) {
                    break;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Input::End) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    app.store_now();
    0
}

#[cfg(test)]
mod tests;
