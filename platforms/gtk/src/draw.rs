//! What an element looks like, as nodes of GSK

use byo_compositor::engine::{BoxLook, Gradient, GradientShape, ImageLook, Mark, Rgba, Text};
use byo_host_gtk::shapes::{self, Area};
use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

use crate::resources;
use crate::text::Piece;

pub fn rgba([r, g, b, a]: Rgba) -> gdk::RGBA {
    gdk::RGBA::new(r, g, b, a)
}

pub fn rect([x, y, w, h]: Area) -> graphene::Rect {
    graphene::Rect::new(x, y, w, h)
}

fn point([x, y]: [f32; 2]) -> graphene::Point {
    graphene::Point::new(x, y)
}

/// `radii` are those of the top left, top right, bottom right and bottom left.
pub fn rounded(area: Area, radii: [f32; 4]) -> gsk::RoundedRect {
    let [a, b, c, d] = radii.map(|r| graphene::Size::new(r, r));
    let mut new = gsk::RoundedRect::new(rect(area), a, b, c, d);
    new.normalize();
    new
}

fn is_round(radii: [f32; 4]) -> bool {
    radii.iter().any(|r| *r > 0.0)
}

/// All of a box that is behind what is in it
pub fn behind(
    snapshot: &gtk::Snapshot,
    look: &BoxLook,
    [w, h]: [f32; 2],
    radii: [f32; 4],
    scale: f32,
) {
    let area = [0.0, 0.0, w, h];
    let outline = rounded(area, radii);
    for s in look.shadows.iter().rev() {
        snapshot.append_outset_shadow(&outline, &rgba(s.color), s.x, s.y, s.spread, s.blur);
    }
    let has_color = look.background[3] > 0.0;
    if has_color || !look.gradients.is_empty() || look.image.is_some() {
        if is_round(radii) {
            snapshot.push_rounded_clip(&outline);
        }
        if has_color {
            snapshot.append_color(&rgba(look.background), &rect(area));
        }
        for g in &look.gradients {
            gradient(snapshot, g, area);
        }
        if let Some(i) = &look.image {
            image(snapshot, i);
        }
        if is_round(radii) {
            snapshot.pop();
        }
    }
    if !look.rings.is_empty() {
        rings(snapshot, look, area, radii, scale);
    }
    if look.border.iter().any(|w| *w > 0.0) {
        snapshot.append_border(&outline, &look.border, &look.border_colors.map(rgba));
    }
}

/// The lines on top of what is in it
pub fn in_front(snapshot: &gtk::Snapshot, look: &BoxLook, [w, h]: [f32; 2], radii: [f32; 4]) {
    for line in &look.outlines {
        let mut outline = rounded([0.0, 0.0, w, h], radii);
        if !line.is_inside {
            let by = -line.width;
            outline.shrink(by, by, by, by);
        }
        snapshot.append_border(&outline, &[line.width; 4], &[rgba(line.color); 4]);
    }
}

fn gradient(snapshot: &gtk::Snapshot, gradient: &Gradient, area: Area) {
    let is_linear = matches!(gradient.shape, GradientShape::Linear { .. });
    let stops = match is_linear {
        true => shapes::stops(&gradient.stops),
        false => shapes::stops_around(&gradient.stops),
    };
    let Some(all) = stops else {
        return;
    };
    let stops: Vec<gsk::ColorStop> = all
        .stops
        .iter()
        .map(|(at, color)| gsk::ColorStop::new(*at, rgba(*color)))
        .collect();
    let bounds = rect(area);
    match gradient.shape {
        GradientShape::Linear { from, to } => {
            let along = |part: f32| std::array::from_fn(|i| from[i] + (to[i] - from[i]) * part);
            let (start, end) = (point(along(all.first)), point(along(all.last)));
            if start == end {
                return;
            }
            match gradient.repeats {
                true => snapshot.append_repeating_linear_gradient(&bounds, &start, &end, &stops),
                false => snapshot.append_linear_gradient(&bounds, &start, &end, &stops),
            }
        }
        GradientShape::Radial { center, radius } => {
            if radius[0] <= 0.0 || radius[1] <= 0.0 {
                return;
            }
            let (center, [w, h]) = (point(center), radius);
            match gradient.repeats {
                true => snapshot.append_repeating_radial_gradient(
                    &bounds, &center, w, h, all.first, all.last, &stops,
                ),
                false => snapshot
                    .append_radial_gradient(&bounds, &center, w, h, all.first, all.last, &stops),
            }
        }
    }
}

fn image(snapshot: &gtk::Snapshot, look: &ImageLook) {
    let Some(texture) = resources::image(look.id) else {
        return;
    };
    let is_tinted = look.tint != [1.0; 4];
    if is_tinted {
        let [r, g, b, a] = look.tint;
        let mut all = [0.0; 16];
        for (i, v) in [r, g, b, a].into_iter().enumerate() {
            all[i * 5] = v;
        }
        snapshot.push_color_matrix(
            &graphene::Matrix::from_float(all),
            &graphene::Vec4::new(0.0, 0.0, 0.0, 0.0),
        );
    }
    for (from, to) in &look.parts {
        part(snapshot, &texture, *from, *to);
    }
    if is_tinted {
        snapshot.pop();
    }
}

/// `from` is in pixels of the picture.
fn part(snapshot: &gtk::Snapshot, texture: &gdk::Texture, from: Area, to: Area) {
    let size = [texture.width() as f32, texture.height() as f32];
    let Some(placed) = shapes::placed(from, to, size) else {
        return;
    };
    let [x, y, w, h] = to;
    let is_all = placed.flips == [false; 2] && from == [0.0, 0.0, size[0], size[1]];
    if is_all {
        snapshot.append_texture(texture, &rect(to));
        return;
    }
    let [flips_x, flips_y] = placed.flips;
    snapshot.save();
    snapshot.translate(&point([
        if flips_x { x + w } else { x },
        if flips_y { y + h } else { y },
    ]));
    if flips_x || flips_y {
        let way = |flips: bool| if flips { -1.0 } else { 1.0 };
        snapshot.scale(way(flips_x), way(flips_y));
    }
    snapshot.push_clip(&rect([0.0, 0.0, w, h]));
    snapshot.append_texture(texture, &rect(placed.whole));
    snapshot.pop();
    snapshot.restore();
}

fn rings(
    snapshot: &gtk::Snapshot,
    look: &BoxLook,
    [_, _, w, h]: Area,
    radii: [f32; 4],
    scale: f32,
) {
    // As wide as a whole number of physical pixels
    let width = scale.round().max(1.0) / scale;
    let start = shapes::ring_start(look.border, look.rings.len(), width);
    for (i, (light, dark, is_dotted)) in look.rings.iter().enumerate() {
        let [top, right, bottom, left] = start.map(|s| s + i as f32 * width);
        let area = [left, top, w - left - right, h - top - bottom];
        if area[2] <= 0.0 || area[3] <= 0.0 {
            return;
        }
        if is_round(radii) && !is_dotted {
            let mut outline = rounded([0.0, 0.0, w, h], radii);
            outline.shrink(top, right, bottom, left);
            let colors = [*light, *dark, *dark, *light].map(rgba);
            snapshot.append_border(&outline, &[width; 4], &colors);
            continue;
        }
        let (lit, unlit) = shapes::ring(area, width);
        for (sides, color) in [(lit, light), (unlit, dark)] {
            if color[3] <= 0.0 {
                continue;
            }
            if !is_dotted {
                for side in sides {
                    snapshot.append_color(&rgba(*color), &rect(side));
                }
                continue;
            }
            // One node for all, as there can be hundreds of them.
            let cr = snapshot.append_cairo(&rect(area));
            let [r, g, b, a] = color.map(f64::from);
            cr.set_source_rgba(r, g, b, a);
            for side in sides {
                for dot in shapes::dots(side, [start[3], start[0]], width) {
                    let [x, y, w, h] = dot.map(f64::from);
                    cr.rectangle(x, y, w, h);
                }
            }
            // If that fails, there are no dots.
            let _ = cr.fill();
        }
    }
}

pub fn text(snapshot: &gtk::Snapshot, text: &Text, letters: &[Piece]) {
    let marks = |all: &[Mark]| {
        for mark in all {
            if mark.radius > 0.0 {
                let outline = rounded(mark.rect, [mark.radius; 4]);
                snapshot.push_rounded_clip(&outline);
                snapshot.append_color(&rgba(mark.color), &rect(mark.rect));
                snapshot.pop();
            } else {
                snapshot.append_color(&rgba(mark.color), &rect(mark.rect));
            }
        }
    };
    marks(&text.below);
    for piece in letters {
        snapshot.append_texture(&piece.texture, &piece.rect);
    }
    for (id, from, to) in &text.pictures {
        if let Some(texture) = resources::image(*id) {
            part(snapshot, &texture, *from, *to);
        }
    }
    marks(&text.above);
}
