//! Those in space

use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use super::{About, Ask, Group, Now, Saver};
use crate::draw::{Color, Sheet, add, hex, hsv, mix, scale, smooth};
use crate::logo;
use crate::noise::{Chance, at, rough, soft};
use crate::solid::{Mesh, Place, V3, View, along, dot, less, unit};

pub const ALL: &[About] = &[
    About {
        id: "pipes",
        // Translators: The name of a screen saver with pipes
        label: tr_later!("Plumbing"),
        group: Group::Classic,
        note: tr_later!("Pipes that grow until there is no space left."),
        themes: &["redmond-classic", "redmond-vintage"],
        lines: 800,
        make: |ask| Box::new(Pipes::new(ask)),
    },
    About {
        id: "maze",
        label: tr_later!("Brick Maze"),
        group: Group::Classic,
        note: tr_later!("Somebody looks for the way out. Don’t touch the gray stones."),
        themes: &["redmond-classic", "redmond-vintage"],
        lines: 540,
        make: |ask| Box::new(Maze::new(ask)),
    },
    About {
        id: "flower-box",
        label: tr_later!("Flower Box"),
        group: Group::Classic,
        note: tr_later!("A cube that would rather be a ball, or a flower."),
        themes: &["redmond-classic", "workstation-classic"],
        lines: 720,
        make: |ask| Box::new(FlowerBox::new(ask)),
    },
    About {
        id: "solid-logo",
        label: tr_later!("Solid Logo"),
        group: Group::Classic,
        note: tr_later!("Our letters in shiny metal."),
        themes: &["workstation-classic", "redmond-classic"],
        lines: 720,
        make: |ask| Box::new(Solid(View::new(&ask.sheet(), 2), letters())),
    },
    About {
        id: "bouncing-ball",
        label: tr_later!("Checkered Ball"),
        group: Group::Classic,
        note: tr_later!("The ball that once showed what a home computer could do."),
        themes: &["workstation-classic", "menlo-classic"],
        lines: 720,
        make: |_| {
            Box::new(Checkered {
                at: 0.5,
                way: 0.16,
                turn: 0.0,
            })
        },
    },
    About {
        id: "ribbons",
        label: tr_later!("Ribbons"),
        group: Group::Classic,
        note: tr_later!("Ribbons of colored silk that fly through the dark."),
        themes: &["redmond-glass"],
        lines: 800,
        make: |ask| Box::new(Ribbons::new(ask)),
    },
    About {
        id: "wings",
        label: tr_later!("Painted Wings"),
        group: Group::Classic,
        note: tr_later!("Turning sheets of color, as on the workstations of the nineties."),
        themes: &["redwood-classic", "workstation-classic"],
        lines: 720,
        make: |ask| Box::new(Wings::new(ask)),
    },
];

// Pipes

const GRID: [i32; 3] = [17, 11, 9];

struct Pipe {
    cell: [i32; 3],
    way: [i32; 3],
    color: Color,
    left: u32,
    grown: f32,
    is_striped: bool,
}

struct Pipes {
    view: View,
    chance: Chance,
    used: Vec<bool>,
    pipes: Vec<Pipe>,
    made: u32,
    /// Since there was no more space
    done: f32,
    ball: Mesh,
    tube: Mesh,
}

const THICK: f32 = 0.30;

fn cell_at(cell: [i32; 3]) -> V3 {
    [0, 1, 2].map(|i| cell[i] as f32 - (GRID[i] - 1) as f32 / 2.0)
}

impl Pipes {
    fn new(ask: &Ask) -> Self {
        let mut pipes = Self {
            view: View::new(&ask.sheet(), 2),
            chance: Chance::new(ask.seed),
            used: Vec::new(),
            pipes: Vec::new(),
            made: 0,
            done: 0.0,
            ball: Mesh::ball(28),
            tube: Mesh::tube(24),
        };
        pipes.restart();
        pipes
    }

    fn restart(&mut self) {
        self.used = vec![false; GRID.iter().product::<i32>() as usize];
        (self.made, self.done) = (0, 0.0);
        self.pipes.clear();
        self.view.clear(|_, _| [0.0; 3]);
        self.view.long = 1.75;
        let side = self.chance.range(-0.55, 0.55);
        let up = self.chance.range(-0.25, 0.35);
        let far = 15.5;
        let from = [side.sin() * far, up.sin() * far, side.cos() * far];
        self.view.look(from, [0.0; 3]);
    }

    fn index(cell: [i32; 3]) -> Option<usize> {
        let is_in = (0..3).all(|i| (0..GRID[i]).contains(&cell[i]));
        is_in.then(|| ((cell[2] * GRID[1] + cell[1]) * GRID[0] + cell[0]) as usize)
    }

    fn is_free(&self, cell: [i32; 3]) -> bool {
        Self::index(cell).is_some_and(|i| !self.used[i])
    }

    fn draw(view: &mut View, mesh: &Mesh, place: Place, pipe: (Color, bool)) {
        let (color, is_striped) = pipe;
        view.draw(&mesh.clone().placed(&place), |hit| {
            let band = (hit.at[0] + hit.at[1] + hit.at[2]) * 2.4;
            let color = match is_striped && band.rem_euclid(1.0) < 0.5 {
                true => [0.95; 3],
                false => color,
            };
            // Those far behind are a bit darker.
            let fog = smooth(-9.0, 5.0, hit.at[2]) * 0.55 + 0.45;
            scale(hit.lit(color, 0.75), fog)
        });
    }

    fn begin(&mut self) {
        let cell = [0, 1, 2].map(|i| self.chance.below(GRID[i] as usize) as i32);
        if !self.is_free(cell) {
            return;
        }
        let hue = self.chance.one();
        let color = match self.chance.below(5) {
            0 => [0.82; 3],
            _ => hsv(
                hue,
                self.chance.range(0.65, 0.95),
                self.chance.range(0.75, 1.0),
            ),
        };
        let pipe = Pipe {
            cell,
            way: *self.chance.pick(&WAYS),
            color,
            left: 40 + self.chance.below(90) as u32,
            grown: 1.0,
            is_striped: self.chance.is(0.06),
        };
        self.used[Self::index(cell).unwrap_or(0)] = true;
        let look = (pipe.color, pipe.is_striped);
        Self::draw(
            &mut self.view,
            &self.ball,
            Place::at(cell_at(cell)).all(THICK * 1.5),
            look,
        );
        self.pipes.push(pipe);
    }
}

const WAYS: [[i32; 3]; 6] = [
    [1, 0, 0],
    [-1, 0, 0],
    [0, 1, 0],
    [0, -1, 0],
    [0, 0, 1],
    [0, 0, -1],
];

fn next(cell: [i32; 3], way: [i32; 3]) -> [i32; 3] {
    [0, 1, 2].map(|i| cell[i] + way[i])
}

impl Saver for Pipes {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        if self.done > 0.0 {
            self.done += now.step;
            // It stays for a moment, and dissolves then.
            let t = smooth(3.0, 5.0, self.done);
            self.view.onto(sheet);
            sheet.change(
                |x, y, color| match at((x / 6.0) as i32, (y / 6.0) as i32, 5) < t {
                    true => [0.0; 3],
                    false => color,
                },
            );
            if self.done > 5.2 {
                self.restart();
            }
            return;
        }
        if self.pipes.len() < 3 && self.made < 24 && (self.pipes.is_empty() || self.chance.is(0.05))
        {
            self.begin();
            self.made += 1;
        }
        let mut pipes = std::mem::take(&mut self.pipes);
        pipes.retain_mut(|pipe| {
            let mut more = now.step.min(0.25) * 13.0;
            let look = (pipe.color, pipe.is_striped);
            while more > 0.0 {
                if pipe.grown >= 1.0 {
                    if pipe.left == 0 {
                        let ball = Place::at(cell_at(pipe.cell)).all(THICK * 1.5);
                        Self::draw(&mut self.view, &self.ball, ball, look);
                        return false;
                    }
                    pipe.left -= 1;
                    let is_open = self.is_free(next(pipe.cell, pipe.way));
                    if !is_open || self.chance.is(0.30) {
                        let free = WAYS.iter().filter(|w| self.is_free(next(pipe.cell, **w)));
                        let free: Vec<_> = free.copied().collect();
                        if free.is_empty() {
                            pipe.left = 0;
                            continue;
                        }
                        let way = *self.chance.pick(&free);
                        if way != pipe.way {
                            let is_large = self.chance.is(0.25);
                            let size = THICK * if is_large { 1.5 } else { 1.0 };
                            let ball = Place::at(cell_at(pipe.cell)).all(size);
                            Self::draw(&mut self.view, &self.ball, ball, look);
                        }
                        pipe.way = way;
                    }
                    pipe.cell = next(pipe.cell, pipe.way);
                    if let Some(i) = Self::index(pipe.cell) {
                        self.used[i] = true;
                    }
                    pipe.grown = 0.0;
                }
                let part = more.min(1.0 - pipe.grown);
                (pipe.grown, more) = (pipe.grown + part, more - part);
                let to = cell_at(pipe.cell);
                let from = along(to, pipe.way.map(|w| w as f32), -1.0);
                let end = along(from, pipe.way.map(|w| w as f32), pipe.grown);
                let tube = Place::from_to(from, end).size([THICK, THICK, pipe.grown.max(0.01)]);
                Self::draw(&mut self.view, &self.tube, tube, look);
            }
            true
        });
        self.pipes = pipes;
        if self.pipes.is_empty() && self.made >= 24 {
            self.done = 0.001;
        }
        self.view.onto(sheet);
    }
}

// Maze

const SIDE: usize = 11;

struct Maze {
    view: View,
    chance: Chance,
    /// Whether there is a wall to the right of a cell, and below it
    right: Vec<bool>,
    below: Vec<bool>,
    walls: Mesh,
    floor: Mesh,
    roof: Mesh,
    stones: Vec<(usize, usize)>,
    cell: (i32, i32),
    /// 0 is +X, and then clockwise as seen from above
    way: i32,
    step: Step,
    gone: f32,
    /// How much all is turned upside down, and how much it should be
    roll: (f32, f32),
    since: f32,
    won: f32,
}

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Go,
    Turn(i32),
}

const MOVES: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

impl Maze {
    fn new(ask: &Ask) -> Self {
        let view = View::new(&ask.sheet(), 1);
        let mut maze = Self {
            view,
            chance: Chance::new(ask.seed),
            right: Vec::new(),
            below: Vec::new(),
            walls: Mesh::default(),
            floor: Mesh::default(),
            roof: Mesh::default(),
            stones: Vec::new(),
            cell: (0, 0),
            way: 0,
            step: Step::Go,
            gone: 0.0,
            roll: (0.0, 0.0),
            since: 0.0,
            won: 0.0,
        };
        maze.build();
        maze
    }

    fn is_wall(&self, (x, y): (i32, i32), way: i32) -> bool {
        let (dx, dy) = MOVES[way.rem_euclid(4) as usize];
        let (nx, ny) = (x + dx, y + dy);
        let side = SIDE as i32;
        if nx < 0 || ny < 0 || nx >= side || ny >= side {
            return true;
        }
        let i = (y.min(ny) * side + x.min(nx)) as usize;
        if dx != 0 {
            self.right[i]
        } else {
            self.below[i]
        }
    }

    fn build(&mut self) {
        (self.right, self.below) = (vec![true; SIDE * SIDE], vec![true; SIDE * SIDE]);
        let mut seen = [false; SIDE * SIDE];
        let mut path = vec![(0i32, 0i32)];
        seen[0] = true;
        while let Some(&(x, y)) = path.last() {
            let free: Vec<_> = MOVES
                .iter()
                .map(|(dx, dy)| (x + dx, y + dy))
                .filter(|(a, b)| {
                    let side = 0..SIDE as i32;
                    side.contains(a) && side.contains(b) && !seen[*b as usize * SIDE + *a as usize]
                })
                .collect();
            if free.is_empty() {
                path.pop();
                continue;
            }
            let (a, b) = *self.chance.pick(&free);
            let i = y.min(b) as usize * SIDE + x.min(a) as usize;
            let open = if a != x {
                &mut self.right
            } else {
                &mut self.below
            };
            open[i] = false;
            seen[b as usize * SIDE + a as usize] = true;
            path.push((a, b));
        }
        self.walls = Mesh::default();
        let mut wall = |a: (f32, f32), b: (f32, f32), normal: V3| {
            let corner = |p: (f32, f32), y: f32| [p.0, y, p.1];
            let at = [
                corner(a, 0.0),
                corner(b, 0.0),
                corner(b, 1.0),
                corner(a, 1.0),
            ];
            let uv = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];
            self.walls.add(Mesh::quad(at, normal, uv));
        };
        let long = SIDE as f32;
        wall((0.0, 0.0), (long, 0.0), [0.0, 0.0, 1.0]);
        wall((0.0, 0.0), (0.0, long), [1.0, 0.0, 0.0]);
        for y in 0..SIDE {
            for x in 0..SIDE {
                let (fx, fy) = (x as f32, y as f32);
                if self.right[y * SIDE + x] {
                    wall((fx + 1.0, fy), (fx + 1.0, fy + 1.0), [1.0, 0.0, 0.0]);
                }
                if self.below[y * SIDE + x] {
                    wall((fx, fy + 1.0), (fx + 1.0, fy + 1.0), [0.0, 0.0, 1.0]);
                }
            }
        }
        let flat = |y: f32| {
            let at = [
                [0.0, y, 0.0],
                [long, y, 0.0],
                [long, y, long],
                [0.0, y, long],
            ];
            Mesh::quad(at, [0.0, 1.0, 0.0], [[0.0; 2]; 4])
        };
        (self.floor, self.roof) = (flat(0.0), flat(1.0));
        self.stones = (0..5)
            .map(|_| (self.chance.below(SIDE), self.chance.below(SIDE)))
            .filter(|s| *s != (0, 0) && *s != (SIDE - 1, SIDE - 1))
            .collect();
        self.cell = (0, 0);
        self.way = (0..4).find(|w| !self.is_wall((0, 0), *w)).unwrap_or(0);
        (self.step, self.gone) = (Step::Go, 0.0);
        (self.since, self.won) = (0.0, 0.0);
        self.roll = (0.0, 0.0);
    }

    /// What to do next, with a hand on the wall to the right
    fn decide(&mut self) {
        self.gone = 0.0;
        let open = [1, 0, -1]
            .into_iter()
            .find(|t| !self.is_wall(self.cell, self.way + t));
        self.step = match (self.step, open) {
            // After a turn to the right, it has to go on, or it would turn forever.
            (Step::Turn(_), _) if !self.is_wall(self.cell, self.way) => Step::Go,
            (_, Some(0)) => Step::Go,
            (_, Some(turn)) => Step::Turn(turn),
            (_, None) => Step::Turn(1),
        };
    }
}

fn brick(u: f32, v: f32, x: f32, z: f32) -> Color {
    let (u, v) = (u * 4.0, v * 8.0);
    let line = v.floor();
    let u = u + if line.rem_euclid(2.0) < 1.0 { 0.5 } else { 0.0 };
    let (a, b) = (u - u.floor(), v - v.floor());
    let edge = smooth(0.0, 0.05, a.min(1.0 - a)) * smooth(0.0, 0.10, b.min(1.0 - b));
    let one = at(
        u.floor() as i32 + x as i32 * 7,
        line as i32 + z as i32 * 31,
        4,
    );
    let red = mix(hex(0x9c3b26), hex(0xc05a3a), one);
    let red = scale(red, 0.80 + 0.35 * rough(u * 7.0, v * 7.0, 2, 3));
    mix(hex(0xb9ada0), red, edge)
}

impl Saver for Maze {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let step = now.step.min(0.25);
        self.since += step;
        let goal = (SIDE as i32 - 1, SIDE as i32 - 1);
        let mut fade = smooth(0.0, 1.2, self.since);
        if self.cell == goal && self.step == Step::Go && self.gone == 0.0 {
            self.won += step;
            fade = smooth(3.2, 2.2, self.won);
            if self.won > 3.3 {
                self.build();
            }
        } else if self.since > 0.8 {
            let mut more = step * 1.9;
            while more > 0.0 {
                let long = match self.step {
                    Step::Go => 1.0,
                    Step::Turn(_) => 0.9,
                };
                let part = more.min(long - self.gone);
                (self.gone, more) = (self.gone + part, more - part);
                if self.gone < long - 1e-4 {
                    break;
                }
                match self.step {
                    Step::Go => {
                        let (dx, dy) = MOVES[self.way.rem_euclid(4) as usize];
                        self.cell = (self.cell.0 + dx, self.cell.1 + dy);
                        let here = (self.cell.0 as usize, self.cell.1 as usize);
                        if let Some(i) = self.stones.iter().position(|s| *s == here) {
                            self.stones.remove(i);
                            self.roll.1 += PI;
                        }
                    }
                    Step::Turn(turn) => self.way += turn,
                }
                if self.cell == goal {
                    (self.step, self.gone) = (Step::Go, 0.0);
                    break;
                }
                self.decide();
            }
        }
        self.roll.0 += (self.roll.1 - self.roll.0).clamp(-step * 2.4, step * 2.4);

        let (mut x, mut z) = (self.cell.0 as f32 + 0.5, self.cell.1 as f32 + 0.5);
        let mut angle = self.way as f32 * FRAC_PI_2;
        match self.step {
            Step::Go => {
                let (dx, dy) = MOVES[self.way.rem_euclid(4) as usize];
                (x, z) = (x + dx as f32 * self.gone, z + dy as f32 * self.gone);
            }
            Step::Turn(turn) => angle += turn as f32 * FRAC_PI_2 * smooth(0.0, 0.9, self.gone),
        }
        let (sin, cos) = angle.sin_cos();
        // A bit behind the middle, so that one sees more of the walls beside it
        let eye = [x - cos * 0.30, 0.5, z - sin * 0.30];
        self.view.long = 1.05;
        self.view.look(eye, along(eye, [cos, 0.0, sin], 1.0));
        self.view.eye = self.view.eye.turn(2, self.roll.0);
        self.view.clear(|_, _| [0.0; 3]);
        let fog =
            |far: V3| 1.0 - smooth(0.5, 7.5, dot(less(far, eye), less(far, eye)).sqrt()) * 0.80;
        self.view.draw(&self.floor, |hit| {
            let (x, z) = (hit.at[0] * 5.0, hit.at[2]);
            let plank = x.floor() as i32;
            let end = (z + at(plank, 0, 2) * 3.0).fract();
            let edge = smooth(0.0, 0.04, x.fract().min(1.0 - x.fract())) * smooth(0.0, 0.012, end);
            let grain = soft(x * 9.0, z * 2.0 + at(plank, 1, 2) * 9.0, 6);
            let wood = mix(
                hex(0x6b4a2b),
                hex(0xa97c4c),
                grain * 0.7 + at(plank, 4, 2) * 0.3,
            );
            scale(wood, fog(hit.at) * (0.5 + 0.5 * edge))
        });
        self.view.draw(&self.roof, |hit| {
            let (x, z) = (hit.at[0] * 3.0, hit.at[2] * 3.0);
            let edge = |x: f32| smooth(0.0, 0.05, x.fract().min(1.0 - x.fract()));
            let holes = at((x * 14.0) as i32, (z * 14.0) as i32, 8);
            let tile = scale(hex(0xd9d6cc), 0.86 + 0.14 * smooth(0.0, 0.3, holes));
            scale(mix(hex(0x8b8880), tile, edge(x) * edge(z)), fog(hit.at))
        });
        self.view.draw(&self.walls, |hit| {
            let side = if hit.normal[0].abs() > 0.5 { 0.82 } else { 1.0 };
            let along = if hit.normal[0].abs() > 0.5 {
                hit.at[2]
            } else {
                hit.at[0]
            };
            scale(
                brick(along.fract(), hit.at[1], hit.at[0] + 0.01, hit.at[2] + 0.01),
                side * fog(hit.at),
            )
        });
        // The stones
        for (x, z) in &self.stones {
            let place = Place::at([*x as f32 + 0.5, 0.5, *z as f32 + 0.5]);
            let place = place
                .turn(1, now.time * 1.3)
                .turn(0, now.time * 0.9)
                .all(0.13);
            let stone = Mesh::surface(4, 2, |u, v| {
                let (sin, cos) = (v * PI).sin_cos();
                [(u * TAU).cos() * sin, cos, (u * TAU).sin() * sin]
            });
            self.view.draw(&stone.placed(&place), |hit| {
                scale(hit.lit([0.55; 3], 0.5), fog(hit.at))
            });
        }
        // Who waits at the end
        let end = [goal.0 as f32 + 0.5, 0.5, goal.1 as f32 + 0.5];
        let to = less(eye, end);
        let place = Place::at(end).turn(
            1,
            FRAC_PI_2 - to[2].atan2(to[0]) + (now.time * 1.4).sin() * 0.4,
        );
        let happy = Mesh::ball(32).placed(&place.all(0.24));
        self.view.draw(&happy, |hit| {
            let p = less(hit.at, end).map(|v| v / 0.24);
            let (a, b, c) = (
                dot(p, unit(place.axes[0])),
                p[1],
                dot(p, unit(place.axes[2])),
            );
            let is_eye = ((a.abs() - 0.32) / 0.11).hypot((b - 0.28) / 0.20) < 1.0;
            let far = a.hypot(b);
            let is_mouth = b < -0.12 && (far - 0.58).abs() < 0.065;
            match c > 0.0 && (is_eye || is_mouth) {
                true => hex(0x1c1400),
                false => hit.lit(hex(0xffd21f), 0.6),
            }
        });
        self.view.onto(sheet);
        if fade < 1.0 {
            sheet.change(|_, _, color| scale(color, fade));
        }
    }
}

// Flower box

struct FlowerBox {
    view: View,
    hue: f32,
    shift: f32,
}

impl FlowerBox {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        Self {
            view: View::new(&ask.sheet(), 2),
            hue: chance.one(),
            shift: chance.range(0.0, 9.0),
        }
    }
}

impl Saver for FlowerBox {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let t = now.time + self.shift;
        self.view.clear(|_, _| [0.0; 3]);
        self.view.long = 1.7;
        self.view.look([0.0, 0.0, 5.4], [0.0; 3]);
        let at = [(t * 0.37).sin() * 1.5, (t * 0.53).sin() * 0.6, 0.0];
        let place = Place::at(at)
            .turn(0, t * 0.7)
            .turn(1, t * 0.9)
            .turn(2, t * 0.31);
        // From a cube over a ball to a flower, and back
        let grow = (t * 0.85).sin() * 1.75 + 0.75;
        let shape = |p: V3| {
            let far = dot(p, p).sqrt();
            let much = 1.0 + (1.25 / far - 1.0) * grow;
            p.map(|x| x * much)
        };
        for side in 0..6 {
            let axis = side % 3;
            let front = if side < 3 { 1.0 } else { -1.0 };
            let mesh = Mesh::surface(18, 18, |u, v| {
                let (a, b) = (u * 2.0 - 1.0, v * 2.0 - 1.0);
                let mut p = [0.0; 3];
                (p[axis], p[(axis + 1) % 3], p[(axis + 2) % 3]) = (front, a * front, b);
                shape(p)
            });
            let one = hsv(self.hue + side as f32 / 6.0, 0.80, 1.0);
            let other = hsv(self.hue + side as f32 / 6.0 + 0.42, 0.65, 0.95);
            self.view.draw(&mesh.placed(&place), |hit| {
                let is_odd = ((hit.uv[0] * 8.0) as i32 + (hit.uv[1] * 8.0) as i32) % 2 == 1;
                hit.lit(if is_odd { one } else { other }, 0.8)
            });
        }
        self.view.onto(sheet);
    }
}

// Our logo

fn letters() -> Vec<Mesh> {
    let middle = Place::at([-logo::WIDTH / 2.0, 0.5, 0.0]).size([1.0, 1.0, 0.16]);
    logo::letters()
        .iter()
        .map(|l| Mesh::thick(l).placed(&middle))
        .collect()
}

struct Solid(View, Vec<Mesh>);

/// What is around shiny things: a bright sky above, and a dark floor
fn studio(way: V3, time: f32) -> Color {
    let up = way[1];
    let sky = mix(hex(0xbcd3ff), hex(0x3a4f8a), smooth(0.0, 0.9, up));
    let floor = mix(hex(0x3c3040), hex(0x0b0a12), smooth(0.0, -0.7, up));
    let color = mix(
        floor,
        sky,
        smooth(-0.04, 0.05, up + 0.05 * (way[0] * 5.0 + time).sin()),
    );
    let lamp = (way[0] * 3.0 + way[2] * 2.0 + time * 0.6).sin();
    add(color, [1.0, 0.96, 0.9], smooth(0.90, 1.0, lamp) * 0.7)
}

impl Saver for Solid {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let t = now.time;
        let view = &mut self.0;
        view.clear(|x, y| {
            let far = (x - 0.5).hypot(y - 0.55);
            mix(hex(0x1b1d33), hex(0x04040a), smooth(0.0, 0.75, far))
        });
        view.long = 1.8;
        view.look([0.0, 0.4, 3.9], [0.0; 3]);
        let at = [(t * 0.31).sin() * 0.5, (t * 0.43).sin() * 0.25, 0.0];
        let place = Place::at(at)
            .turn(1, t * 0.8)
            .turn(0, (t * 0.5).sin() * 0.35);
        for (i, mesh) in self.1.iter().enumerate() {
            let base = logo::COLORS[i];
            view.draw(&mesh.clone().placed(&place), |hit| {
                let around = studio(hit.mirror(), t);
                let edge = (1.0 - dot(hit.normal, hit.eye).abs()).powi(3);
                let metal = [0, 1, 2].map(|i| base[i] * (around[i] * 1.25 + 0.16));
                add(
                    mix(metal, hit.lit(base, 0.9), 0.45),
                    around,
                    0.10 + edge * 0.5,
                )
            });
        }
        view.onto(sheet);
    }
}

// The ball

struct Checkered {
    at: f32,
    way: f32,
    turn: f32,
}

impl Saver for Checkered {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        let (w, h) = sheet.size();
        let step = now.step.min(0.5);
        let r = h.min(w) * 0.215;
        let room = (w - 2.6 * r).max(1.0);
        self.at += self.way * step;
        if self.at < 0.0 || self.at > 1.0 {
            self.way = if self.at < 0.0 {
                self.way.abs()
            } else {
                -self.way.abs()
            };
            self.at = self.at.clamp(0.0, 1.0);
        }
        self.turn += self.way.signum() * step * 2.3;
        let beat = (now.time * 0.62).fract() * 2.0 - 1.0;
        let bottom = h * 0.865;
        let cx = r * 1.3 + self.at * room;
        let cy = bottom - r - (1.0 - beat * beat) * (bottom - 2.25 * r).max(0.0);
        let cell = h / 15.0;
        let (gray, line) = (hex(0xaaaaaa), hex(0xaa00aa));
        let wall = h * 0.80;
        let half = (w * 0.5 / cell).floor() * cell - cell * 0.5;
        let thin = (h / 540.0).max(0.7);
        let on = |x: f32| {
            let near = (x / cell + 0.5).rem_euclid(1.0) - 0.5;
            smooth(thin * 1.5, thin * 0.5, near.abs() * cell)
        };
        let (tilt_sin, tilt_cos) = 0.28f32.sin_cos();
        let turn = self.turn;
        sheet.shade(|x, y| {
            let u = x - w / 2.0;
            let mut much = 0.0f32;
            let top = wall - 13.0 * cell;
            if y <= wall + thin && y > top - thin && u.abs() < half + thin {
                much = on(u - cell * 0.5).max(on(y - wall));
            } else if y > wall {
                // The floor comes closer.
                let deep = (y - wall) / (h * 0.12);
                if deep < 1.0 + thin / 60.0 {
                    let wide = 1.0 + deep * 0.17;
                    let flat = u / wide;
                    if flat.abs() < half + thin {
                        much = on(flat - cell * 0.5);
                    }
                    for k in [0.0, 0.14, 0.34, 0.62, 1.0] {
                        let is_in = u.abs() < half * (1.0 + k * 0.17) + thin;
                        let here = smooth(thin * 1.5, thin * 0.5, (y - wall - k * h * 0.12).abs());
                        much = much.max(if is_in { here } else { 0.0 });
                    }
                }
            }
            let mut color = mix(gray, line, much);
            let (sx, sy) = (x - cx - r * 0.55, y - cy - r * 0.12);
            color = scale(color, 1.0 - 0.40 * smooth(1.0, -1.0, sx.hypot(sy) - r));
            let (dx, dy) = ((x - cx) / r, (y - cy) / r);
            let far = dx * dx + dy * dy;
            if far < 1.03 {
                let z = (1.0 - far).max(0.0).sqrt();
                let (a, b) = (
                    dx * tilt_cos + dy * tilt_sin,
                    -dx * tilt_sin + dy * tilt_cos,
                );
                let east = a.atan2(z) + turn;
                let north = b.clamp(-1.0, 1.0).asin();
                let is_odd =
                    ((east / PI * 8.0).floor() + (north / PI * 8.0).floor()) as i32 & 1 == 1;
                let paint = if is_odd { hex(0xff1a1a) } else { [1.0; 3] };
                let light = 0.62 + 0.45 * (z * 0.7 - dx * 0.35 - dy * 0.45).max(0.0);
                let soft = smooth(1.0, -1.0, (far.sqrt() - 1.0) * r);
                color = mix(color, scale(paint, light.min(1.0)), soft);
            }
            color
        });
    }
}

// Ribbons

struct Ribbon {
    /// Where it was, which way its edge points, and its color
    path: VecDeque<(V3, V3)>,
    at: V3,
    way: V3,
    hue: f32,
    seed: u32,
}

struct Ribbons {
    view: View,
    all: Vec<Ribbon>,
    left: f32,
    age: f32,
}

impl Ribbons {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        let all = (0..7)
            .map(|i| Ribbon {
                path: VecDeque::new(),
                at: [0.0; 3].map(|_: f32| chance.range(-1.5, 1.5)),
                way: unit([0.0; 3].map(|_: f32| chance.range(-1.0, 1.0))),
                hue: i as f32 * 0.137 + chance.one() * 0.1,
                seed: chance.below(1 << 20) as u32,
            })
            .collect();
        let mut ribbons = Self {
            view: View::new(&ask.sheet(), 2),
            all,
            left: 0.0,
            age: 0.0,
        };
        (0..150).for_each(|_| ribbons.go());
        ribbons
    }

    fn go(&mut self) {
        const STEP: f32 = 1.0 / 60.0;
        self.age += STEP;
        for ribbon in &mut self.all {
            let wind = |k: u32| soft(self.age * 0.9, k as f32 * 7.7, ribbon.seed + k) * 2.0 - 1.0;
            let mut push = [wind(0), wind(1), wind(2)];
            // Back to the middle if it is far away
            let [x, y, z] = ribbon.at;
            push = along(push, [x / 3.0, y / 1.7, z / 2.0], -0.55);
            ribbon.way = unit(along(ribbon.way, push, STEP * 4.5));
            ribbon.at = along(ribbon.at, ribbon.way, STEP * 2.1);
            let (sin, cos) = (wind(3) * 3.4).sin_cos();
            let side = Place::from_to([0.0; 3], ribbon.way);
            let edge = along(side.axes[0].map(|v| v * cos), side.axes[1], sin);
            ribbon.path.push_back((ribbon.at, edge));
            if ribbon.path.len() > 150 {
                ribbon.path.pop_front();
            }
        }
    }
}

impl Saver for Ribbons {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        self.left += now.step.min(0.25);
        while self.left > 0.0 {
            self.left -= 1.0 / 60.0;
            self.go();
        }
        let t = now.time;
        self.view.clear(|_, _| [0.0; 3]);
        self.view.long = 1.5;
        self.view.look([(t * 0.1).sin() * 1.5, 0.4, 6.0], [0.0; 3]);
        for ribbon in &self.all {
            let count = ribbon.path.len();
            if count < 3 {
                continue;
            }
            let mesh = Mesh::surface(count - 1, 2, |u, v| {
                // Between two of them, so that its light has no steps
                let along_it = u.clamp(0.0, 1.0) * (count - 1) as f32;
                let i = (along_it as usize).min(count - 2);
                let t = along_it - i as f32;
                let ((a, x), (b, y)) = (ribbon.path[i], ribbon.path[i + 1]);
                let at = along(a, less(b, a), t);
                let edge = along(x, less(y, x), t);
                let thin = smooth(0.0, 0.35, u) * smooth(1.0, 0.93, u);
                along(at, edge, (v - 0.5) * 0.52 * thin)
            });
            let (from, to) = (
                hsv(ribbon.hue + t * 0.01, 0.85, 1.0),
                hsv(ribbon.hue + 0.16 + t * 0.01, 0.75, 1.0),
            );
            self.view.draw(&mesh, |hit| {
                let color = mix(from, to, hit.uv[1]);
                let fade = smooth(0.0, 0.5, hit.uv[0]);
                scale(hit.lit(color, 0.55), fade)
            });
        }
        self.view.onto(sheet);
    }
}

// Wings

struct Wings {
    view: View,
    seed: u32,
    shift: f32,
}

impl Wings {
    fn new(ask: &Ask) -> Self {
        let mut chance = Chance::new(ask.seed);
        Self {
            view: View::new(&ask.sheet(), 2),
            seed: chance.below(1 << 20) as u32,
            shift: chance.range(0.0, 500.0),
        }
    }
}

impl Saver for Wings {
    fn draw(&mut self, sheet: &mut Sheet, now: &Now) {
        self.view.clear(|_, _| [0.0; 3]);
        self.view.long = 1.5;
        self.view.look([0.0, 0.0, 6.0], [0.0; 3]);
        let quad = Mesh::quad(
            [
                [0.0, -1.0, 0.0],
                [2.0, -1.0, 0.0],
                [2.0, 1.0, 0.0],
                [0.0, 1.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
            [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]],
        );
        let (seed, shift) = (self.seed, self.shift);
        // Each is how the first one was some time ago.
        for i in 0..60 {
            let t = now.time * 0.55 + shift - i as f32 * 0.07;
            let wave = |k: u32, speed: f32| soft(t * speed, k as f32 * 9.1, seed + k) * 2.0 - 1.0;
            let place = Place::at([wave(0, 0.5) * 1.5, wave(1, 0.5) * 1.0, -(i as f32) * 0.07])
                .turn(2, wave(2, 0.35) * 7.0 + i as f32 * wave(8, 0.12) * 0.22)
                .then(Place::at([wave(3, 0.6) * 2.2, 0.0, wave(9, 0.3) * 1.4]))
                .turn(1, wave(4, 0.5) * 3.2)
                .turn(0, wave(5, 0.4) * 2.4)
                .size([
                    0.6 + 0.6 * (wave(6, 0.6) + 1.0),
                    0.45 + 0.5 * (wave(7, 0.5) + 1.0),
                    1.0,
                ]);
            let hue = t * 0.10 + i as f32 * 0.008 + wave(10, 0.2) * 0.4;
            let color = hsv(hue, 0.90, 1.0);
            let line = hsv(hue + 0.45, 0.45, 1.0);
            let old = 1.0 - i as f32 / 75.0;
            self.view.draw(&quad.clone().placed(&place), |hit| {
                let [u, v] = hit.uv;
                let edge = u.min(1.0 - u).min(v.min(1.0 - v));
                let fill = scale(
                    mix(color, hsv(hue + 0.16, 0.85, 1.0), v),
                    0.55 + 0.45 * hit.normal[2].abs(),
                );
                scale(mix(line, fill, smooth(0.012, 0.022, edge)), old)
            });
        }
        self.view.onto(sheet);
    }
}
