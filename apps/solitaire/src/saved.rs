//! What is still there the next time: the game, with all moves, and what Vegas has won or cost so far.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::game::{Game, Move, Pile, Rules, Scoring, Step};

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/solitaire/game.txt")
}

fn pile_name(pile: Pile) -> String {
    match pile {
        Pile::Stock => "s".into(),
        Pile::Waste => "w".into(),
        Pile::Foundation(i) => format!("f{i}"),
        Pile::Column(i) => format!("c{i}"),
    }
}

fn read_pile(text: &str) -> Option<Pile> {
    match text {
        "s" => Some(Pile::Stock),
        "w" => Some(Pile::Waste),
        _ => match text.split_at_checked(1)? {
            ("f", i) => Some(Pile::Foundation(i.parse().ok()?)),
            ("c", i) => Some(Pile::Column(i.parse().ok()?)),
            _ => None,
        },
    }
}

fn move_name(one: Move) -> String {
    match one {
        Move::Deal => "d".into(),
        Move::Recycle => "r".into(),
        Move::Turn(i) => format!("t{i}"),
        Move::Shift { from, count, to } => {
            format!("{}.{count}>{}", pile_name(from), pile_name(to))
        }
    }
}

fn read_move(text: &str) -> Option<Move> {
    match text {
        "d" => return Some(Move::Deal),
        "r" => return Some(Move::Recycle),
        _ => {}
    }
    if let Some(i) = text.strip_prefix('t') {
        return Some(Move::Turn(i.parse().ok()?));
    }
    let (from, rest) = text.split_once('.')?;
    let (count, to) = rest.split_once('>')?;
    Some(Move::Shift {
        from: read_pile(from)?,
        count: count.parse().ok()?,
        to: read_pile(to)?,
    })
}

fn read_step(text: &str) -> Option<Step> {
    let (moves, gain) = text.split_once('=')?;
    Some(Step {
        moves: moves.split(',').map(read_move).collect::<Option<_>>()?,
        gain: gain.parse().ok()?,
    })
}

/// `bank` is what other games have won or cost.
pub fn write(game: &Game, bank: i32) -> String {
    let rules = game.rules;
    let steps = game.history.iter().map(|step| {
        let moves: Vec<_> = step.moves.iter().map(|m| move_name(*m)).collect();
        format!("{}={}", moves.join(","), step.gain)
    });
    let steps: Vec<_> = steps.collect();
    format!(
        "bank {bank}\nseed {}\ndraw {}\nscoring {}\ntimed {}\nseconds {}\npoints {}\nbonus {}\nmoves {}\n",
        game.seed,
        if rules.draws_three { 3 } else { 1 },
        rules.scoring.name(),
        rules.is_timed,
        game.seconds,
        game.points,
        game.bonus,
        steps.join(" "),
    )
}

/// The game, unless something is wrong with it, and what is in the bank
pub fn read(text: &str) -> (Option<Game>, i32) {
    let get = |name: &str| {
        let mut lines = text.lines().filter_map(|l| l.split_once(' '));
        lines.find(|(n, _)| *n == name).map(|(_, value)| value)
    };
    let bank = get("bank").and_then(|b| b.parse().ok()).unwrap_or(0);
    let read = || {
        let rules = Rules {
            draws_three: get("draw")? == "3",
            scoring: Scoring::by_name(get("scoring")?)?,
            is_timed: get("timed")? == "true",
        };
        let steps = get("moves")?.split_whitespace().map(read_step);
        let mut game = Game::new(get("seed")?.parse().ok()?, rules);
        if !game.replay(steps.collect::<Option<_>>()?) {
            return None;
        }
        game.seconds = get("seconds")?.parse().ok()?;
        game.points = get("points")?.parse().ok()?;
        game.bonus = get("bonus")?.parse().ok()?;
        Some(game)
    };
    (read(), bank)
}

/// Either all of it is there, or what was there before.
pub fn store(path: &Path, text: &str) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("/"));
    std::fs::create_dir_all(folder)?;
    let new = path.with_extension("new");
    let mut file = std::fs::File::create(&new)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    std::fs::rename(new, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_and_back() {
        for seed in 0..20 {
            let rules = Rules {
                draws_three: seed % 2 == 0,
                scoring: Scoring::ALL[seed as usize % 3],
                is_timed: seed % 5 != 0,
            };
            let mut game = Game::new(seed, rules);
            assert_eq!(read(&write(&game, -5)), (Some(game.clone()), -5));
            for i in 0..60 {
                let Some(one) = game.hints().first().copied() else {
                    break;
                };
                game.play(one, i % 3 > 0);
                game.tick();
            }
            game.undone.clear();
            assert_eq!(read(&write(&game, 7)), (Some(game), 7));
        }
    }

    #[test]
    fn what_is_wrong_is_left_out() {
        let text = write(&Game::new(1, Rules::default()), 12);
        for (old, new) in [
            ("moves ", "moves r=0"),
            ("moves ", "moves d"),
            ("moves ", "moves c0.1>f9=0"),
            ("moves ", "moves t99=0"),
            ("moves ", "moves é=0"),
            ("seed 1", "seed one"),
            ("scoring standard", "scoring else"),
        ] {
            assert_eq!(read(&text.replace(old, new)), (None, 12), "{new}");
        }
        assert!(read(&text.replace("moves ", "moves d=0")).0.is_some());
        assert_eq!(read(""), (None, 0));
    }

    #[test]
    fn files() {
        let folder = std::env::temp_dir().join(format!("byo-solitaire-{}", std::process::id()));
        let path = folder.join("a/game.txt");
        store(&path, "one").unwrap();
        store(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(folder.join("a")).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
