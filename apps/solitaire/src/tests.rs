use byo::parser::parse;
use byo_kit::out::test_out;

use super::*;
use crate::game::Rules;
use crate::game::tests::{almost_won, cards as named};

struct Test {
    app: App,
    take: Box<dyn Fn() -> String>,
    goes_on: bool,
}

impl Test {
    fn new() -> Self {
        let (out, take) = test_out();
        let app = App::new(out, Files::default(), None, 1);
        let mut test = Self {
            app,
            take: Box::new(take),
            goes_on: true,
        };
        test.send("!resize 0 table width=680.0 height=428.0 scale=1");
        test
    }

    /// Without the pictures, which aren't commands
    fn output(&self) -> String {
        let out = (self.take)();
        let parts = out.split('\u{1b}').filter(|p| p.starts_with("_B"));
        parts.collect()
    }

    fn send(&mut self, text: &str) -> String {
        for command in parse(text).unwrap() {
            let now = self.app.now;
            self.goes_on &= self.app.update(command, now);
        }
        self.output()
    }

    /// Let time go by.
    fn wait(&mut self, milliseconds: u64) -> String {
        let end = self.app.now + Duration::from_millis(milliseconds);
        while let Some(due) = self.app.due().filter(|d| *d <= end) {
            self.app.tick(due);
        }
        self.app.now = end;
        self.output()
    }

    fn middle(&self, pile: Pile) -> (f64, f64) {
        let rect = self.app.layout().top(&self.app.game.table, pile);
        (rect.x + rect.width / 2.0, rect.y + rect.height / 2.0)
    }

    fn click(&mut self, pile: Pile, button: u8) -> String {
        let (x, y) = self.middle(pile);
        self.send(&format!(
            "!pointerdown 0 table x={x} y={y} button={button}
             !pointerup 0 table x={x} y={y} button={button}"
        ))
    }

    fn drag(&mut self, from: Pile, to: Pile) -> String {
        let ((x, y), (a, b)) = (self.middle(from), self.middle(to));
        self.send(&format!(
            "!pointerdown 0 table x={x} y={y} button=0 !pointermove 0 table x={a} y={b}
             !pointerup 0 table x={a} y={b} button=0"
        ))
    }

    fn keys(&mut self, keys: &str) -> String {
        let events = keys.split(' ').map(|key| {
            let key = if key == "Space" { " " } else { key };
            format!("!keydown 0 body key=\"{key}\" ")
        });
        let events: String = events.collect();
        self.send(&events)
    }

    /// A game with few cards, of which one can go everywhere
    fn small(&mut self) {
        let table = &mut self.app.game.table;
        table.columns = Default::default();
        table.columns[0].cards = named("clubs-9 hearts-8");
        table.columns[0].hidden = 1;
        table.columns[1].cards = named("spades-9");
        table.columns[2].cards = named("diamonds-a");
        table.waste = named("spades-7");
        table.fan = 1;
        // Each card is only there once, or it would be drawn in two places.
        let used = named("clubs-9 hearts-8 spades-9 diamonds-a spades-7");
        table.stock.retain(|card| !used.contains(card));
        self.app.draw(false);
        self.output();
    }

    fn count(&self, pile: Pile) -> usize {
        self.app.game.table.cards(pile).len()
    }
}

#[test]
fn a_window() {
    let (out, take) = test_out();
    let app = App::new(out, Files::default(), None, 1);
    let out = take();
    assert!(out.contains("+app main app-id=org.byo.Solitaire"), "{out}");
    assert!(out.contains("+setting preference-draw domain=solitaire key=draw default=3"));
    assert!(out.contains("+view card-51") && out.contains("+view slot-11"));
    assert!(out.contains("\"Score: 0\""), "{out}");
    // Seven cards, a back and two kinds of slots
    assert_eq!(out.matches("a=t,").count(), 10);
    assert!(app.due().is_none());

    let mut t = Test::new();
    assert!(!t.send("!pointermove 0 table x=5 y=5").contains("+view"));
    t.send("!close 0 w");
    assert!(!t.goes_on);
}

#[test]
fn the_stock() {
    let mut t = Test::new();
    let out = t.click(Pile::Stock, 0);
    assert_eq!(t.count(Pile::Waste), 3);
    assert!(out.contains("transition-transform"), "{out}");
    assert!(!out.contains("capture="), "{out}");
    let out = t.keys("d");
    assert!(out.contains("!ack keydown 0 handled=true"), "{out}");
    assert_eq!(t.count(Pile::Waste), 6);
    t.send("!keydown 0 body key=z mod-meta");
    assert_eq!(t.count(Pile::Waste), 3);
    t.send("!press 0 do-undo !press 1 do-redo");
    assert_eq!(t.count(Pile::Waste), 3);
}

#[test]
fn dragging() {
    let mut t = Test::new();
    t.small();
    let (x, y) = t.middle(Pile::Column(0));
    let out = t.send(&format!("!pointerdown 0 table x={x} y={y} button=0"));
    assert!(
        out.contains("!ack pointerdown 0 handled=true capture=true"),
        "{out}"
    );
    // The card is held above all others.
    let out = t.send(&format!("!pointermove 0 table x={} y={y}", x + 20.0));
    assert!(out.contains("order=401"), "{out}");
    assert_eq!(out.matches("+view card-").count(), 1);
    let out = t.send(&format!("!pointerup 0 table x={} y={y} button=0", x + 20.0));
    // It goes back.
    assert!(out.contains("transition-transform"), "{out}");
    assert_eq!(t.count(Pile::Column(0)), 2);

    let out = t.drag(Pile::Column(0), Pile::Column(1));
    assert_eq!(t.count(Pile::Column(1)), 2);
    // The one below it was turned over.
    assert_eq!(t.app.game.table.columns[0].shown(), 1);
    assert!(out.contains("\"Score: 5\""), "{out}");
    t.drag(Pile::Waste, Pile::Column(1));
    assert_eq!(t.count(Pile::Column(1)), 3);
    assert_eq!(t.app.game.points, 10);
    t.drag(Pile::Column(2), Pile::Foundation(2));
    assert_eq!(t.count(Pile::Foundation(2)), 1);
}

#[test]
fn outlines() {
    let mut t = Test::new();
    t.small();
    t.send("!change 0 preference-outline value=true");
    let (x, y) = t.middle(Pile::Column(0));
    let out = t.send(&format!(
        "!pointerdown 0 table x={x} y={y} button=0 !pointermove 0 table x={} y={y}",
        x + 20.0
    ));
    assert!(
        out.contains("+view outline") && !out.contains("+view card-"),
        "{out}"
    );
    let out = t.send("!lostpointercapture 0 table");
    assert!(out.contains("-view outline"), "{out}");
}

#[test]
fn sending_home() {
    let mut t = Test::new();
    t.small();
    let (x, y) = t.middle(Pile::Column(2));
    let out = t.send(&format!("!dblclick 0 table x={x} y={y} button=0"));
    assert!(out.contains("!ack dblclick 0 handled=true"), "{out}");
    assert_eq!(t.count(Pile::Foundation(0)), 1);
    t.send("!press 0 do-undo");
    assert_eq!(t.count(Pile::Foundation(0)), 0);
}

#[test]
fn the_right_button() {
    let mut t = Test::new();
    // Undoing deals the cards of the seed again, so this is only for going forward.
    t.small();
    t.click(Pile::Column(1), 2);
    assert_eq!(t.count(Pile::Foundation(0)), 1);
}

#[test]
fn the_keyboard() {
    let mut t = Test::new();
    t.small();
    let out = t.keys("ArrowRight");
    assert!(out.contains("+view cursor"), "{out}");
    // From the stock to the first column, and up again
    t.keys("ArrowDown");
    let out = t.keys("Space");
    assert!(out.contains("+view carried"), "{out}");
    t.keys("ArrowRight Enter");
    assert_eq!(t.count(Pile::Column(1)), 2);
    assert!(t.app.carried.is_none());
    let out = t.keys("ArrowLeft Space ArrowRight ArrowRight Space");
    assert!(out.contains("can’t go there"), "{out}");
    assert!(t.app.carried.is_some());
    t.keys("Escape");
    assert!(t.app.carried.is_none() && t.app.cursor.is_some());
    t.keys("f");
    assert_eq!(t.count(Pile::Foundation(0)), 1);
    assert!(t.keys("x").contains("handled=false"));
    let out = t.keys("Escape");
    assert!(out.contains("-view cursor"), "{out}");
}

#[test]
fn hints() {
    let mut t = Test::new();
    t.small();
    let out = t.keys("h");
    assert!(
        out.contains("+view hint-from") && out.contains("+view hint-to"),
        "{out}"
    );
    let out = t.wait(2000);
    assert!(out.contains("-view hint-from"), "{out}");
    t.app.game.table.columns = Default::default();
    t.app.game.table.stock.clear();
    t.app.game.table.waste.clear();
    t.app.game.table.fan = 0;
    assert!(t.keys("h").contains("nothing left to do"));
}

#[test]
fn the_clock() {
    let mut t = Test::new();
    assert_eq!(t.wait(5000), "");
    t.keys("d");
    let out = t.wait(3000);
    assert!(out.contains("\"Time: 3\""), "{out}");
    t.send("!configure 0 w width=680 height=500 minimized");
    t.wait(5000);
    assert_eq!(t.app.game.seconds, 3);
    t.send("!configure 0 w width=680 height=500");
    t.wait(1000);
    assert_eq!(t.app.game.seconds, 4);
}

#[test]
fn settings() {
    let mut t = Test::new();
    // Nothing has happened yet, so this counts at once.
    t.send("!change 0 preference-scoring value=vegas type=string");
    assert_eq!(t.app.game.points, -52);
    assert!(
        t.send("!change 1 preference-status-bar value=false")
            .contains("hidden")
    );
    t.send("!change 2 preference-status-bar value=true");
    t.keys("d");
    t.send("!change 3 preference-scoring value=none");
    assert_eq!(
        t.app.game.rules.scoring,
        Scoring::Vegas,
        "not during a game"
    );
    t.send("!change 4 preference-scoring value=vegas");

    let out = t.send("!keydown 0 body key=\",\" mod-ctrl");
    assert!(out.contains("title=\"Solitaire Settings\""), "{out}");
    assert!(out.contains("+grid-view backs"), "{out}");
    let out = t.send(
        "!change 0 preference-in-draw value=1 !change 1 preference-in-cumulative checked=true",
    );
    assert!(out.contains(".set preference-draw value=1"), "{out}");
    assert!(
        out.contains(".set preference-cumulative value=true"),
        "{out}"
    );
    assert!(t.app.game.rules.draws_three, "not during a game");
    let out = t.send("!close 0 preferences") + &t.keys("F2");
    assert!(out.contains("-app-window preferences"), "{out}");
    // The game that had begun counts, too.
    assert!(!t.app.game.rules.draws_three);
    assert!(out.contains("\"Score: −$104\""), "{out}");
    t.keys("d");
    let out = t.keys("F2");
    assert!(out.contains("\"Score: −$156\""), "{out}");
    // One that wasn't played costs nothing.
    t.keys("F2");
    assert_eq!(t.app.bank, -104);

    let out = t.send("!activate 0 menu-outline");
    assert!(out.contains(".set preference-outline value=true"), "{out}");
    assert!(t.app.options.has_outline);
}

#[test]
fn card_backs() {
    let mut t = Test::new();
    let out = t.send("!activate 0 menu-backs !range 0 backs first=0 last=9");
    assert!(out.contains("+grid-view backs count=5"), "{out}");
    // Only the window scrolls.
    assert!(out.contains("height=122"), "{out}");
    assert!(out.contains("+list-item back-4") && !out.contains("+list-item back-5"));
    let out = t.send("!select 0 backs selected=1 current=1 !close 0 preferences");
    assert!(out.contains(".set back value=fish"), "{out}");
    // This one moves.
    assert!(t.wait(11_900).is_empty());
    t.wait(200);
    assert!(t.app.is_second);
    t.wait(900);
    assert!(!t.app.is_second);
    t.send("+appearance settings:look reduced-motion");
    assert!(t.app.due().is_none());
}

#[test]
fn light_and_dark() {
    let mut t = Test::new();
    assert!(t.app.pieces.look().is_dark);
    let out = t.send("+appearance settings:look color-scheme=light");
    assert_eq!(out.matches("+view slot-").count(), 12, "{out}");
    assert!(!t.app.pieces.look().is_dark);
    assert_eq!(t.send("@appearance settings:look accent=red"), "");
    t.send("+appearance settings:look");
    assert!(t.app.pieces.look().is_dark);
}

#[test]
fn only_places_without_cards_get_darker() {
    let folder = std::env::temp_dir().join(format!("byo-solitaire-dark-{}", std::process::id()));
    std::fs::create_dir_all(folder.join("96")).unwrap();
    let picture = byo_kit::icons::Picture {
        width: 71,
        height: 96,
        rgba: vec![200; 71 * 96 * 4],
    };
    for name in ["slot-empty", "spades-a"] {
        let path = folder.join(format!("96/{name}.png"));
        std::fs::write(path, picture.to_png().unwrap()).unwrap();
    }
    let files = Files::of(&folder);
    let first = |name: &str| art::dark(&files, name, 96).unwrap().rgba[..4].to_vec();
    assert_eq!(first("spades-a"), [200; 4]);
    assert_eq!(first("slot-empty"), [80, 110, 112, 200]);
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn tones_of_backs() {
    let mut t = Test::new();
    let back = |name: &str, has_tones| Back {
        name: name.into(),
        moves: false,
        has_tones,
    };
    t.app.backs = vec![back("robot", false), back("sleeve", true)];
    let out = t.send("!press 0 do-backs");
    assert!(!out.contains("+select tone"), "{out}");
    let out = t.send("!select 0 backs selected=1 current=1");
    assert!(out.contains("+select tone"), "{out}");
    t.send("!change 0 tone value=medium-dark !open 0 backs index=1");
    assert_eq!(t.app.options.back, "sleeve-medium-dark");
    assert_eq!(t.app.back(), "sleeve-medium-dark");
    t.app.options.back = "gone".into();
    assert_eq!(t.app.back(), "robot");
}

#[test]
fn winning() {
    let mut t = Test::new();
    t.app.game = almost_won(Rules::default());
    let out = t.keys("a");
    assert!(t.app.game.is_won && !out.contains("+buffer"));
    let out = t.wait(500);
    assert!(
        out.contains("+buffer traces") && out.contains("?frame 1 fall"),
        "{out}"
    );
    let out = t.send(".frame 1 time=1");
    assert!(out.contains("@buffer traces frame=1 damage="), "{out}");
    assert!(out.contains("?frame 2 fall"), "{out}");
    // The first card is on its way.
    assert_eq!(out.matches("class=hidden").count(), 1, "{out}");
    let out = t.click(Pile::Stock, 0);
    assert!(out.contains("-buffer traces"), "{out}");
    assert!(out.contains("You have won!"), "{out}");
    let out = t.send("!press 0 again button=yes");
    assert!(out.contains("-alert again"), "{out}");
    assert!(t.app.game.is_new());
}

#[test]
fn winning_without_motion() {
    let mut t = Test::new();
    t.send("+appearance settings:look reduced-motion");
    t.app.game = almost_won(Rules::default());
    t.keys("a");
    assert!(t.wait(500).contains("You have won!"));
}

#[test]
fn all_cards_fall() {
    let mut t = Test::new();
    t.app.game = almost_won(Rules::default());
    t.keys("a");
    t.wait(500);
    for frame in 1.. {
        assert!(frame < 20_000);
        if t.send(&format!(".frame {frame}")).contains("You have won!") {
            break;
        }
    }
    assert!(t.app.party.is_none());
}

#[test]
fn another_size() {
    let mut t = Test::new();
    let old = t.app.piece;
    let out = t.send("!resize 1 table width=1360 height=856 scale=1");
    assert_eq!(out.matches("+view card-").count(), 52);
    assert_eq!(t.app.piece, old);
    t.wait(300);
    assert!(t.app.piece > old);
}

#[test]
fn the_next_time() {
    let folder = std::env::temp_dir().join(format!("byo-solitaire-app-{}", std::process::id()));
    let path = folder.join("game.txt");
    let open = |seed| {
        let (out, _) = test_out();
        App::new(out, Files::default(), Some(path.clone()), seed)
    };
    let mut app = open(5);
    app.game.draw();
    app.draw(true);
    let game = app.game.clone();
    drop(app);
    // As if it had crashed
    assert_eq!(open(6).game, game);
    std::fs::remove_dir_all(folder).unwrap();
}
