//! What something is made of, as in `matter="clay rough 3px, #c49a6c #a87c50, white black"`: it is there instead of a
//! background, and can have another outline than a box with round corners. `render/matter.rs` draws it.

use bevy::prelude::*;
use byo_raster::matter::{Grain, MOST_RINGS, MOST_STOPS, Outline, RAMP_FILL};

use super::shadow::{split_respecting_parens, tokenize_shadow};
use super::tailwind::any_color;
use crate::gpu::MaterialNode;
use crate::render::matter::MatterMaterial;

/// What `render/matter.rs` draws for a node that has it
#[derive(Component, Debug, Clone, PartialEq)]
#[component(storage = "SparseSet")]
pub struct MatterLook {
    pub grain: Grain,
    pub outline: Outline,
    /// How far it is raised, or pressed in if negative, in logical pixels
    pub height: f32,
    /// How much one sees of the grain. 1 is usual.
    pub strength: f32,
    /// How wide each line is, and how large the steps are
    pub unit: f32,
    /// At the top and the bottom
    pub fill: [Color; 2],
    /// From the outside in, for the top and left, and the bottom and right
    pub rings: Vec<(Color, Color)>,
    /// Three or more colors from the left to the right, and which lines have them, as in [`byo_raster::matter::Matter`]
    pub ramp: Vec<Color>,
    pub ramped: u32,
    /// How bright the lines are. 1 is usual, and more than white can be.
    pub power: f32,
}

/// The first part says what it is, the second has one or two colors, and each after that is a line around it. Nobody has to
/// know the order of the words.
pub fn parse(value: &str) -> Option<MatterLook> {
    let parts = split_respecting_parens(value);
    let mut parts = parts.into_iter();
    let mut new = MatterLook {
        grain: Grain::Plain,
        outline: Outline::Round,
        height: 0.0,
        strength: 1.0,
        unit: 1.0,
        fill: [Color::NONE; 2],
        rings: Vec::new(),
        ramp: Vec::new(),
        ramped: 0,
        power: 1.0,
    };
    for word in parts.next()?.split_whitespace() {
        let number = |word: &str| word.parse::<f32>().ok().filter(|n| n.is_finite());
        match word {
            "plain" => new.grain = Grain::Plain,
            "clay" => new.grain = Grain::Clay,
            "tablet" => new.grain = Grain::Tablet,
            "parchment" => new.grain = Grain::Parchment,
            "leather" => new.grain = Grain::Leather,
            "stone" => new.grain = Grain::Stone,
            "metal" => new.grain = Grain::Metal,
            "wood" => new.grain = Grain::Wood,
            "round" => new.outline = Outline::Round,
            "cut" => new.outline = Outline::Cut,
            "steps" => new.outline = Outline::Steps,
            "rough" => new.outline = Outline::Rough,
            "slab" => new.outline = Outline::Slab,
            _ => {
                if let Some(power) = word.strip_prefix("lit-") {
                    let power = power.strip_suffix('%').and_then(number)?;
                    new.power = (power / 100.0).clamp(1.0, 10.0);
                } else if let Some(height) = word.strip_suffix("px").and_then(number) {
                    new.height = height.clamp(-12.0, 12.0);
                } else if let Some(strength) = word.strip_suffix('%').and_then(number) {
                    new.strength = (strength / 100.0).clamp(0.0, 3.0);
                } else {
                    // `x2`: lines of 2 pixels
                    let unit = word.strip_prefix('x').and_then(number)?;
                    new.unit = unit.clamp(1.0, 8.0);
                }
            }
        }
    }
    let colors = |part: &str| -> Option<Vec<Color>> {
        let colors: Option<Vec<_>> = tokenize_shadow(part).into_iter().map(any_color).collect();
        colors.filter(|c| (1..=MOST_STOPS).contains(&c.len()))
    };
    let fill = colors(parts.next()?)?;
    let rings = parts.filter_map(colors).take(MOST_RINGS);
    for (i, colors) in std::iter::once(fill).chain(rings).enumerate() {
        let pair = (colors[0], colors[if colors.len() == 2 { 1 } else { 0 }]);
        // There is one ramp for all that have one.
        if colors.len() > 2 {
            new.ramped |= if i == 0 { RAMP_FILL } else { 1 << (i - 1) };
            if new.ramp.is_empty() {
                new.ramp = colors;
            }
        }
        match i {
            0 => new.fill = [pair.0, pair.1],
            _ => new.rings.push(pair),
        }
    }
    Some(new)
}

/// Give a node what its props say.
pub fn mark(
    commands: &mut Commands,
    entity: Entity,
    value: Option<&str>,
    old: Option<&MatterLook>,
) {
    match value.and_then(parse) {
        Some(new) if old != Some(&new) => {
            commands.entity(entity).insert(new);
        }
        None if old.is_some() => {
            let mut entity = commands.entity(entity);
            entity.remove::<(MatterLook, MaterialNode<MatterMaterial>)>();
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::view::ViewFields;
    use crate::style::tailwind::apply_classes;

    #[test]
    fn parts() {
        let all = parse("rough clay -3px 80% x2, #fff #000, white black, red").unwrap();
        assert_eq!((all.grain, all.outline), (Grain::Clay, Outline::Rough));
        assert_eq!((all.height, all.strength, all.unit), (-3.0, 0.8, 2.0));
        for (color, right) in all.fill.iter().zip([Vec4::ONE, Vec4::W]) {
            assert!(color.to_srgba().to_vec4().abs_diff_eq(right, 1e-5));
        }
        assert_eq!(all.rings.len(), 2);
        assert_eq!(all.rings[1].0, all.rings[1].1);
        assert_eq!(
            parse("plain, surface").unwrap().fill[0],
            any_color("surface").unwrap()
        );
        for wrong in ["", "clay", "mud, red", "clay, what", "clay 3, red"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
        assert_eq!(parse("clay 99px, red").unwrap().height, 12.0);
        let ramps = parse("cut, black, red green blue, white, red green blue").unwrap();
        assert_eq!((ramps.ramp.len(), ramps.ramped), (3, 0b101));
        assert_eq!(parse("cut lit-300%, red, blue").unwrap().power, 3.0);
        assert_eq!(parse("cut, red green blue").unwrap().ramped, RAMP_FILL);
    }

    #[test]
    fn classes() {
        let of = |class: &str| {
            let mut props = ViewFields::default();
            apply_classes(&mut props, class);
            props.matter
        };
        assert_eq!(
            of("matter-[clay_3px,#fff_#000]").as_deref(),
            Some("clay 3px,#fff #000")
        );
        assert_eq!(of("matter-[clay,red] matter-none"), None);
    }
}
