//! Filters for all that is on a screen: a matrix for colors as they are in files (so with the curve of sRGB), as that is
//! what people mean by inverted or gray.

/// Three rows for red, green and blue: what each of them counts, and what is added
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matrix(pub [[f32; 4]; 3]);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Filter {
    Grayscale,
    /// Red and green look alike, because red is missing
    Protanopia,
    /// The same, because green is missing. It is the most common one.
    Deuteranopia,
    /// Blue and yellow look alike.
    Tritanopia,
    /// Everything in one color
    Tint([u8; 3]),
    Invert,
}

/// How bright each of them seems
const LIGHT: [f32; 3] = [0.2126, 0.7152, 0.0722];

/// How people see who have only two kinds of cones, from Machado, Oliveira and Fernandes, 2009
const SEEN: [[[f32; 3]; 3]; 3] = [
    [
        [0.152_286, 1.052_583, -0.204_868],
        [0.114_503, 0.786_281, 0.099_216],
        [-0.003_882, -0.048_116, 1.051_998],
    ],
    [
        [0.367_322, 0.860_646, -0.227_968],
        [0.280_085, 0.672_501, 0.047_413],
        [-0.011_820, 0.042_940, 0.968_881],
    ],
    [
        [1.255_528, -0.076_749, -0.178_779],
        [-0.078_411, 0.930_809, 0.147_602],
        [0.004_733, 0.691_367, 0.303_900],
    ],
];

/// Where what can't be seen goes instead: to green and blue, or to red and green
const INSTEAD: [[[f32; 3]; 3]; 2] = [
    [[0.0, 0.0, 0.0], [0.7, 1.0, 0.0], [0.7, 0.0, 1.0]],
    [[1.0, 0.0, 0.7], [0.0, 1.0, 0.7], [0.0, 0.0, 0.0]],
];

impl Filter {
    /// By the name in the settings. `color` is for a tint, such as `#ffb000`.
    pub fn named(name: &str, color: &str) -> Option<Self> {
        Some(match name {
            "grayscale" => Self::Grayscale,
            "protanopia" => Self::Protanopia,
            "deuteranopia" => Self::Deuteranopia,
            "tritanopia" => Self::Tritanopia,
            "tint" => Self::Tint(hex(color)?),
            "invert" => Self::Invert,
            _ => return None,
        })
    }

    fn whole(self) -> Matrix {
        let for_eyes = |which: usize| {
            let (seen, instead) = (SEEN[which], INSTEAD[usize::from(which == 2)]);
            let one = |r: usize, c: usize| f32::from(u8::from(r == c));
            let mut rows = [[0.0; 4]; 3];
            for (r, row) in rows.iter_mut().enumerate() {
                for c in 0..3 {
                    let missing = |k: usize| one(k, c) - seen[k][c];
                    let moved: f32 = (0..3).map(|k| instead[r][k] * missing(k)).sum();
                    row[c] = one(r, c) + moved;
                }
            }
            Matrix(rows)
        };
        let [r, g, b] = LIGHT;
        match self {
            Self::Grayscale => Matrix([[r, g, b, 0.0]; 3]),
            Self::Protanopia => for_eyes(0),
            Self::Deuteranopia => for_eyes(1),
            Self::Tritanopia => for_eyes(2),
            Self::Tint(color) => Matrix(color.map(|c| {
                let c = f32::from(c) / 255.0;
                [r * c, g * c, b * c, 0.0]
            })),
            Self::Invert => Matrix([
                [-1.0, 0.0, 0.0, 1.0],
                [0.0, -1.0, 0.0, 1.0],
                [0.0, 0.0, -1.0, 1.0],
            ]),
        }
    }

    /// `intensity` is from 0 to 1.
    pub fn matrix(self, intensity: f32) -> Matrix {
        let part = intensity.clamp(0.0, 1.0);
        let (none, all) = (Matrix::NONE.0, self.whole().0);
        Matrix(std::array::from_fn(|r| {
            std::array::from_fn(|c| none[r][c] + (all[r][c] - none[r][c]) * part)
        }))
    }
}

fn hex(color: &str) -> Option<[u8; 3]> {
    let digits = color.strip_prefix('#').filter(|d| d.len() == 6)?;
    let all = u32::from_str_radix(digits, 16).ok()?;
    Some([(all >> 16) as u8, (all >> 8) as u8, all as u8])
}

impl Matrix {
    pub const NONE: Self = Self([
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, 0.0],
        [0.0, 0.0, 1.0, 0.0],
    ]);

    /// Make white less bright: `most` is from 0 to 1.
    pub fn dimmed(most: f32) -> Self {
        let mut all = Self::NONE;
        (0..3).for_each(|i| all.0[i][i] = most.clamp(0.0, 1.0));
        all
    }

    /// This one first, and then `next`
    pub fn then(self, next: Self) -> Self {
        let (a, b) = (self.0, next.0);
        Self(std::array::from_fn(|r| {
            std::array::from_fn(|c| {
                let sum: f32 = (0..3).map(|k| b[r][k] * a[k][c]).sum();
                sum + if c == 3 { b[r][3] } else { 0.0 }
            })
        }))
    }

    pub fn apply(self, color: [f32; 3]) -> [f32; 3] {
        self.0
            .map(|[r, g, b, add]| (r * color[0] + g * color[1] + b * color[2] + add).max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 2e-3)
    }

    #[test]
    fn white_and_black_stay() {
        for name in ["grayscale", "protanopia", "deuteranopia", "tritanopia"] {
            let matrix = Filter::named(name, "").unwrap().matrix(1.0);
            assert!(near(matrix.apply([1.0; 3]), [1.0; 3]), "{name}");
            assert!(near(matrix.apply([0.0; 3]), [0.0; 3]), "{name}");
        }
        let invert = Filter::Invert.matrix(1.0);
        assert!(near(invert.apply([1.0, 0.5, 0.0]), [0.0, 0.5, 1.0]));
        assert!(near(
            invert.then(invert).apply([0.2, 0.5, 0.7]),
            [0.2, 0.5, 0.7]
        ));
    }

    /// Red and green that look the same to someone are further apart afterwards.
    #[test]
    fn colors_can_be_told_apart() {
        for (i, [a, b]) in [
            [[0.8, 0.3, 0.2], [0.3, 0.5, 0.2]],
            [[0.8, 0.3, 0.2], [0.35, 0.55, 0.2]],
        ]
        .into_iter()
        .enumerate()
        {
            let seen =
                |color: [f32; 3]| SEEN[i].map(|r| (0..3).map(|k| r[k] * color[k]).sum::<f32>());
            let far = |a: [f32; 3], b: [f32; 3]| {
                (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f32>().sqrt()
            };
            let filter = [Filter::Protanopia, Filter::Deuteranopia][i].matrix(1.0);
            let after = far(seen(filter.apply(a)), seen(filter.apply(b)));
            assert!(after > far(seen(a), seen(b)) * 1.2, "{i}");
        }
    }

    #[test]
    fn parts_of_a_filter() {
        assert_eq!(Filter::Grayscale.matrix(0.0), Matrix::NONE);
        let half = Filter::Invert.matrix(0.5);
        assert!(near(half.apply([1.0, 0.0, 0.3]), [0.5; 3]));
        assert!(near(Matrix::dimmed(0.6).apply([1.0; 3]), [0.6; 3]));
        assert_eq!(Filter::named("tint", "red"), None);
    }
}
