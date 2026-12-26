//! What is still there the next time: the field, how large it should be, and the best times.

use std::io::{self, Write};
use std::path::{Path, PathBuf};

use crate::board::{Board, Cell, LONGEST, Level, Mark, Size, State};

/// Whoever hasn't said a name
pub const NOBODY: &str = "Anonymous";
const LONGEST_NAME: usize = 31;

pub fn path() -> PathBuf {
    let data = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from);
    let data = data.filter(|d| d.is_absolute());
    let data = data.unwrap_or_else(|| byo_kit::folders::home().join(".local/share"));
    data.join("byo-os/minefield/game.txt")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Best {
    pub seconds: u32,
    pub name: String,
}

impl Default for Best {
    /// Whoever is faster than that has the best time.
    fn default() -> Self {
        Self {
            seconds: LONGEST,
            name: NOBODY.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Saved {
    pub level: Level,
    /// What people have chosen
    pub custom: Size,
    /// In the order of `Level::TIMED`
    pub best: [Best; 3],
    /// Who was the last one to say a name
    pub name: String,
    pub board: Option<Board>,
}

impl Default for Saved {
    fn default() -> Self {
        Self {
            level: Level::default(),
            custom: Size::new(20, 16, 50),
            best: Default::default(),
            name: String::new(),
            board: None,
        }
    }
}

/// Without anything that a line can't have
pub fn clean_name(name: &str) -> String {
    let name = name.trim().chars().filter(|c| !c.is_control());
    name.take(LONGEST_NAME).collect()
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Ready => "ready",
        State::Playing => "playing",
        State::Won => "won",
        State::Lost => "lost",
    }
}

fn write_size(size: Size) -> String {
    format!("{} {} {}", size.width, size.height, size.mines)
}

fn read_size(text: &str) -> Option<Size> {
    let numbers = text.split(' ').map(|n| n.parse().ok());
    let numbers: Vec<usize> = numbers.collect::<Option<_>>()?;
    let [width, height, mines] = numbers.try_into().ok()?;
    let size = Size::new(width, height, mines);
    (size
        == Size {
            width,
            height,
            mines,
        })
    .then_some(size)
}

/// Each cell is a digit: 1 for a mine, 2 if it is uncovered, and 4 or 8 for a mark
fn write_cell(cell: &Cell) -> char {
    let mark = match cell.mark {
        Mark::None => 0,
        Mark::Flag => 4,
        Mark::Question => 8,
    };
    let number = u32::from(cell.has_mine) + 2 * u32::from(cell.is_open) + mark;
    char::from_digit(number, 16).unwrap_or('0')
}

fn read_cell(letter: char) -> Option<Cell> {
    let number = letter.to_digit(16)?;
    Some(Cell {
        has_mine: number & 1 > 0,
        is_open: number & 2 > 0,
        mark: match number >> 2 {
            0 => Mark::None,
            1 => Mark::Flag,
            2 => Mark::Question,
            _ => return None,
        },
    })
}

fn read_board(get: impl Fn(&str) -> Option<String>) -> Option<Board> {
    let size = read_size(&get("size")?)?;
    let cells = get("cells")?
        .chars()
        .map(read_cell)
        .collect::<Option<Vec<_>>>()?;
    let mines = cells.iter().filter(|c| c.has_mine).count();
    if cells.len() != size.count() || mines != size.mines {
        return None;
    }
    let state = get("state")?;
    let states = [State::Ready, State::Playing, State::Won, State::Lost];
    Some(Board {
        size,
        cells,
        state: states.into_iter().find(|s| state_name(*s) == state)?,
        seconds: get("seconds")?.parse().ok().filter(|s| *s <= LONGEST)?,
    })
}

impl Saved {
    pub fn write(&self) -> String {
        let mut text = format!(
            "level {}\ncustom {}\nname {}\n",
            self.level.name(),
            write_size(self.custom),
            self.name
        );
        for (level, best) in Level::TIMED.iter().zip(&self.best) {
            text += &format!("best-{} {} {}\n", level.name(), best.seconds, best.name);
        }
        if let Some(board) = &self.board {
            let cells: String = board.cells.iter().map(write_cell).collect();
            text += &format!(
                "size {}\nstate {}\nseconds {}\ncells {cells}\n",
                write_size(board.size),
                state_name(board.state),
                board.seconds
            );
        }
        text
    }

    /// What can't be read is as it was at first.
    pub fn read(text: &str) -> Self {
        let get = |name: &str| {
            let mut lines = text.lines().filter_map(|l| l.split_once(' '));
            let line = lines.find(|(n, _)| *n == name);
            line.map(|(_, value)| value.to_owned())
        };
        let old = Self::default();
        let best = Level::TIMED.map(|level| {
            let line = get(&format!("best-{}", level.name()))?;
            let (seconds, name) = line.split_once(' ')?;
            Some(Best {
                seconds: seconds.parse().ok()?,
                name: clean_name(name),
            })
        });
        Self {
            level: get("level")
                .and_then(|l| Level::by_name(&l))
                .unwrap_or_default(),
            custom: get("custom")
                .and_then(|c| read_size(&c))
                .unwrap_or(old.custom),
            best: best.map(Option::unwrap_or_default),
            name: get("name").map_or(old.name, |n| clean_name(&n)),
            board: read_board(get),
        }
    }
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
        let mut saved = Saved::default();
        assert_eq!(Saved::read(&saved.write()), saved);
        assert_eq!(Saved::read(""), saved);
        saved.level = Level::Custom;
        saved.custom = Size::new(30, 24, 100);
        saved.name = "Ana Maria".into();
        saved.best[1] = Best {
            seconds: 77,
            name: saved.name.clone(),
        };
        let mut board = Board::new(saved.custom, 3);
        board.mark(5, true);
        board.mark(6, true);
        board.mark(6, true);
        board.open(300);
        board.tick();
        saved.board = Some(board);
        assert_eq!(Saved::read(&saved.write()), saved);
    }

    #[test]
    fn what_is_wrong_is_left_out() {
        let board = Board::new(Size::new(9, 9, 10), 3);
        let saved = Saved {
            board: Some(board),
            ..Saved::default()
        };
        let text = saved.write();
        for (old, new) in [
            ("size 9 9 10", "size 9 9 11"),
            ("size 9 9 10", "size 9 10 10"),
            ("size 9 9 10", "size 2 2 1"),
            ("state ready", "state bored"),
            ("seconds 0", "seconds 1000"),
            ("cells ", "cells x"),
            ("cells ", "cells f"),
        ] {
            assert!(text.contains(old), "{old}");
            assert_eq!(Saved::read(&text.replace(old, new)).board, None, "{new}");
        }
        let text = text.replace("best-expert 999", "best-expert soon");
        assert_eq!(Saved::read(&text), saved);
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Ana\nMaria "), "AnaMaria");
        assert_eq!(clean_name(&"x".repeat(99)).len(), LONGEST_NAME);
    }

    #[test]
    fn files() {
        let folder = std::env::temp_dir().join(format!("byo-minefield-{}", std::process::id()));
        let path = folder.join("a/game.txt");
        store(&path, "one").unwrap();
        store(&path, "two").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
        assert_eq!(std::fs::read_dir(folder.join("a")).unwrap().count(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
