//! Apps that want a controller: what they get, and when. See `CONTROLLERS.md`.

use byo::Prop;
use byo::tree::ObjectTree;
use byo_kit::objects::{is, text};
use byo_kit::out::val;
use byo_pads::layout::Place;
use byo_pads::names::{Button, Input, Lettering};
use byo_pads::state::State;
use byo_pads::wants::{Shape, Value, Wants};

/// As many can play together.
pub const MOST_PLAYERS: usize = 8;

/// A `game-controls` object
#[derive(Debug, Clone, PartialEq)]
pub struct Game {
    pub id: String,
    pub wants: Wants,
    /// What it is played in, whose size is the one that matters
    pub view: Option<String>,
    pub window: Option<String>,
    pub place: Option<Place>,
    /// It is there, but there is nothing to play now, such as while a menu is shown.
    pub is_paused: bool,
    /// One can do without, such as with fingers, so there is no need for one on the screen.
    pub is_optional: bool,
    /// It wants to know what is pressed, not what people have made of it, as the settings do.
    pub is_raw: bool,
}

impl Game {
    pub fn all(tree: &ObjectTree) -> Vec<Self> {
        let all = tree.objects_of_type("game-controls").into_iter();
        let all = all.map(|object| {
            let children = object.children.iter().filter_map(|id| tree.get(id));
            let children = children.filter(|c| c.kind.as_type() == Some("game-control"));
            let controls: Vec<(String, Vec<Prop>)> = children
                .map(|c| (local(&c.id).to_owned(), byo::tree::map_to_props(&c.props)))
                .collect();
            let props = byo::tree::map_to_props(&object.props);
            let some = |name: &str| Some(text(object, name)).filter(|t| !t.is_empty());
            let full = |id: &str| match id.contains(':') {
                true => id.to_owned(),
                false => format!("{}:{id}", owner(&object.id)),
            };
            Self {
                id: object.id.clone(),
                wants: Wants::parse(&props, controls.iter().map(|(id, props)| (&**id, &**props))),
                view: some("for").map(full),
                window: some("window").map(full),
                place: some("place").and_then(Place::parse),
                is_paused: is(object, "paused"),
                is_optional: is(object, "optional"),
                is_raw: is(object, "raw"),
            }
        });
        all.collect()
    }

    pub fn app(&self) -> &str {
        owner(&self.id)
    }
}

pub fn local(id: &str) -> &str {
    byo_kit::objects::local(id)
}

pub fn owner(id: &str) -> &str {
    byo_kit::objects::owner(id)
}

/// What a game has heard from one player
#[derive(Debug, Clone, Default)]
pub struct Heard {
    /// For each of its controls
    last: Vec<Value>,
    /// How far the ball was rolled when it last heard of it
    ball: [f32; 2],
}

/// So small a difference isn't worth telling.
const LEAST: f32 = 0.004;

fn is_same(a: Value, b: Value) -> bool {
    let is_near = |a: f32, b: f32| (a - b).abs() < LEAST;
    match (a, b) {
        (Value::One(a), Value::One(b)) => is_near(a, b),
        (Value::Two(a), Value::Two(b)) => is_near(a[0], b[0]) && is_near(a[1], b[1]),
        (Value::Three(a), Value::Three(b)) => a.iter().zip(b).all(|(a, b)| is_near(*a, b)),
        _ => false,
    }
}

fn short(value: f32) -> String {
    let text = format!("{value:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn shown(value: Value) -> String {
    let all = |all: &[f32]| all.iter().map(|v| short(*v)).collect::<Vec<_>>().join(",");
    match value {
        Value::One(value) => short(value),
        Value::Two(value) => all(&value),
        Value::Three(value) => all(&value),
    }
}

/// What a game should be told
pub struct Told {
    pub values: String,
    /// Something was pressed or released, which has to be told for itself and at once.
    pub is_step: bool,
}

impl Heard {
    /// What is different from what the game knows. Nothing of it is known before [`Self::told`].
    pub fn news(&self, state: &State, wants: &Wants) -> Option<Told> {
        let new = wants.read(state);
        let (mut all, mut is_step) = (Vec::new(), false);
        for (i, (control, value)) in wants.controls.iter().zip(new).enumerate() {
            let value = match control.shape {
                Shape::Ball => {
                    Value::Two([state.ball[0] - self.ball[0], state.ball[1] - self.ball[1]])
                }
                _ => value,
            };
            let rest = match value {
                Value::One(_) => Value::One(0.0),
                Value::Two(_) => Value::Two([0.0, 0.0]),
                // Nobody has heard of it before, so it has to be told.
                Value::Three(_) => Value::Three([f32::NAN; 3]),
            };
            let old = match control.shape {
                Shape::Ball => rest,
                _ => self.last.get(i).copied().unwrap_or(rest),
            };
            if is_same(old, value) {
                continue;
            }
            is_step |= match (control.shape, old, value) {
                (_, Value::One(a), Value::One(b)) => (a >= 0.5) != (b >= 0.5),
                (Shape::Dpad | Shape::Buttons, ..) => true,
                _ => false,
            };
            all.push(format!("{}={}", control.id, shown(value)));
        }
        (!all.is_empty()).then(|| Told {
            values: all.join(" "),
            is_step,
        })
    }

    pub fn told(&mut self, state: &State, wants: &Wants) {
        self.last = wants.read(state);
        self.ball = state.ball;
    }

    /// Its controls are other ones now. Whoever plays goes on, so nothing is told for what has the same name.
    pub fn change(&mut self, old: &Wants, new: &Wants) {
        let of = |id: &str| old.controls.iter().position(|c| c.id == id);
        let read = new.read(&State::default());
        let last = new.controls.iter().zip(read).map(|(control, rest)| {
            let known = of(&control.id).and_then(|i| self.last.get(i).copied());
            let is_fit = |v: &Value| std::mem::discriminant(v) == std::mem::discriminant(&rest);
            known.filter(is_fit).unwrap_or(rest)
        });
        self.last = last.collect();
    }
}

/// What is written on the buttons that someone has, so a game can say “Press A”: `south="A"` and so on, for what it uses
pub fn labels(wants: &Wants, lettering: Lettering) -> Vec<Prop> {
    let mut all: Vec<Button> = Vec::new();
    for control in &wants.controls {
        for input in &control.on {
            if let Input::Button(button) = input {
                all.push(*button);
            }
        }
    }
    all.sort();
    all.dedup();
    let all = all.iter().map(|b| format!("{b}={}", lettering.label(*b)));
    let all: Vec<String> = all.collect();
    vec![
        val("lettering", lettering.name()),
        val("labels", all.join("\n")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use byo::parser::parse;

    fn game(text: &str) -> Game {
        let mut tree = ObjectTree::new();
        tree.apply(&parse(text).unwrap(), |id| id.to_owned(), |_, _| ());
        Game::all(&tree).remove(0)
    }

    #[test]
    fn only_what_is_different() {
        let game = game(
            "+game-controls chess:pad for=board window=w {
                +game-control chess:jump on=\"south\"
                +game-control chess:move on=\"left-stick\"
                +game-control chess:roll on=\"trackball\"
             }",
        );
        assert_eq!(
            (game.app(), game.view.as_deref()),
            ("chess", Some("chess:board"))
        );
        let (mut heard, mut state) = (Heard::default(), State::default());
        assert!(heard.news(&state, &game.wants).is_none());
        state.set(Button::South, 1.0);
        state.left = [0.5, -0.25];
        state.ball = [10.0, 0.0];
        let told = heard.news(&state, &game.wants).unwrap();
        assert_eq!(told.values, "jump=1 move=0.5,-0.25 roll=10,0");
        assert!(told.is_step);
        heard.told(&state, &game.wants);
        assert!(heard.news(&state, &game.wants).is_none());
        state.ball = [13.0, 4.0];
        let told = heard.news(&state, &game.wants).unwrap();
        assert_eq!((&*told.values, told.is_step), ("roll=3,4", false));
    }

    #[test]
    fn controls_that_change_while_someone_plays() {
        let one = game(
            "+game-controls a:p { +game-control a:jump on=south +game-control a:run on=east }",
        );
        let two = game("+game-controls a:p { +game-control a:run on=east label=Sneak }");
        let mut state = State::default();
        state.set(Button::East, 1.0);
        let mut heard = Heard::default();
        heard.told(&state, &one.wants);
        heard.change(&one.wants, &two.wants);
        assert!(heard.news(&state, &two.wants).is_none());
    }

    #[test]
    fn what_to_press() {
        let game = game("+game-controls a:p { +game-control a:jump on=\"south east\" }");
        let text = format!("{:?}", labels(&game.wants, Lettering::Kyoto));
        assert!(
            text.contains("south=B") && text.contains("east=A"),
            "{text}"
        );
    }
}
