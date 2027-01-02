//! What a `text` can have besides words in one style: `spans` in others, and `marks`, which are drawn
//! behind or over it without changing where words are, such as carets and selections. Others can
//! also ask where something is in it. See `TEXT.md`.

use std::ops::Range;

use bevy::math::Affine2;
use bevy::prelude::*;
use bevy::text::{ComputedTextBlock, PositionedGlyph, RunGeometry, TextBrush, TextLayoutInfo};
use bevy::ui::{UiGlobalTransform, UiSystems};
#[cfg(feature = "gpu")]
use bevy::{
    render::{Extract, ExtractSchedule, RenderApp},
    ui::{CalculatedClip, ComputedStackIndex, ComputedUiTargetCamera, ResolvedBorderRadius},
    ui_render::{
        ExtractedUiItem, ExtractedUiNode, ExtractedUiNodes, NodeType, RenderUiSystems, UiCameraMap,
        stack_z_offsets,
    },
};
use parley::{Affinity, BoundingBox, Cursor, Layout, Selection};

use crate::id_map::IdMap;
use crate::io::StdoutEmitter;
use crate::props::text::TextProps;
use crate::props::types::{ByoColor, ByoRect};
use crate::props::view::ViewFields;
use crate::render::group::aabb;
use crate::style::tailwind;
use crate::tree::ByoNode;

pub mod sharp;

pub struct MarksPlugin;

impl Plugin for MarksPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TextRequest>()
            .init_resource::<sharp::Pictures>()
            .add_systems(
                PostUpdate,
                (
                    (shorten, sharp::sharpen).chain(),
                    place_marks,
                    answer_requests,
                )
                    .after(UiSystems::PostLayout),
            );
        #[cfg(feature = "gpu")]
        if let Some(render_app) = app.get_sub_app_mut(RenderApp) {
            render_app.add_systems(
                ExtractSchedule,
                (
                    extract_marks.in_set(RenderUiSystems::ExtractTextBackgrounds),
                    sharp::extract
                        .after(RenderUiSystems::ExtractText)
                        .before(RenderUiSystems::ExtractCursor),
                ),
            );
        }
    }
}

// -- What is where ---------------------------------------------------------------

/// Ranges with classes, such as `0-5 font-bold, 7 bg-fg`. A single number is a place between two
/// characters. What isn't understood is left out.
pub fn parse_ranges(text: &str) -> impl Iterator<Item = (Range<usize>, &str)> {
    text.split(',').filter_map(|part| {
        let part = part.trim();
        let (range, classes) = part.split_once(char::is_whitespace).unwrap_or((part, ""));
        let (start, end) = range.split_once('-').unwrap_or((range, range));
        let (start, end) = (start.parse().ok()?, end.parse().ok()?);
        (start <= end).then_some((start..end, classes.trim()))
    })
}

/// Where the character with a number starts, in bytes
fn byte_of(text: &str, index: usize) -> usize {
    let mut starts = text.char_indices().map(|(i, _)| i);
    starts.nth(index).unwrap_or(text.len())
}

/// The text in parts that have the same classes. There is always one. Emoji are a part of their own, as
/// some fonts for text have drawings of them without colors. If the text has a font of its own, that is
/// asked first for all but those that have to be emoji.
pub fn split(text: &str, spans: &str, has_own_font: bool) -> Vec<(Range<usize>, String)> {
    let all: Vec<_> = parse_ranges(spans)
        .map(|(r, classes)| (byte_of(text, r.start)..byte_of(text, r.end), classes))
        .filter(|(r, _)| !r.is_empty())
        .collect();
    let mut ends: Vec<usize> = all.iter().flat_map(|(r, _)| [r.start, r.end]).collect();
    ends.extend([0, text.len()]);
    ends.sort_unstable();
    ends.dedup();
    let mut parts: Vec<(Range<usize>, String)> = Vec::new();
    for pair in ends.windows(2) {
        let range = pair[0]..pair[1];
        let covering = all.iter().filter(|(r, _)| r.contains(&range.start));
        let classes = covering.map(|(_, c)| *c).collect::<Vec<_>>().join(" ");
        match parts.last_mut() {
            Some((last, same)) if *same == classes => last.end = range.end,
            _ => parts.push((range, classes)),
        }
    }
    if parts.is_empty() {
        parts.push((0..0, String::new()));
    }
    let is_emoji = |c: char| c == AS_EMOJI || !has_own_font && is_usually_emoji(c);
    if !text.is_ascii() && text.contains(is_emoji) {
        let split = |part| emoji(text, part, is_emoji);
        parts = parts.into_iter().flat_map(split).collect();
    }
    parts
}

/// What follows a character that is to be shown as an emoji, even if fonts for text have it: ❤️
const AS_EMOJI: char = '\u{fe0f}';

/// What follows a character that isn't to be shown as an emoji
const AS_TEXT: char = '\u{fe0e}';

/// Characters that are emoji unless something says otherwise (`Emoji_Presentation` in Unicode)
#[rustfmt::skip]
fn is_usually_emoji(char: char) -> bool {
    match char {
        '\0'..='\u{2319}' => false,
        '\u{231a}'..='\u{2b55}' => matches!(char as u32,
            0x231a..=0x231b | 0x23e9..=0x23ec | 0x23f0 | 0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615
            | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab | 0x26bd..=0x26be
            | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd
            | 0x2705 | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757
            | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55),
        '\u{1f004}'..='\u{1faff}' => matches!(char as u32,
            0x1f004 | 0x1f0cf | 0x1f18e | 0x1f191..=0x1f19a | 0x1f1e6..=0x1f1ff | 0x1f201 | 0x1f21a
            | 0x1f22f | 0x1f232..=0x1f236 | 0x1f238..=0x1f23a | 0x1f250..=0x1f251
            | 0x1f300..=0x1f320 | 0x1f32d..=0x1f335 | 0x1f337..=0x1f37c | 0x1f37e..=0x1f393
            | 0x1f3a0..=0x1f3ca | 0x1f3cf..=0x1f3d3 | 0x1f3e0..=0x1f3f0 | 0x1f3f4
            | 0x1f3f8..=0x1f43e | 0x1f440 | 0x1f442..=0x1f4fc | 0x1f4ff..=0x1f53d
            | 0x1f54b..=0x1f54e | 0x1f550..=0x1f567 | 0x1f57a | 0x1f595..=0x1f596 | 0x1f5a4
            | 0x1f5fb..=0x1f64f | 0x1f680..=0x1f6c5 | 0x1f6cc | 0x1f6d0..=0x1f6d2
            | 0x1f6d5..=0x1f6d8 | 0x1f6dc..=0x1f6df | 0x1f6eb..=0x1f6ec | 0x1f6f4..=0x1f6fc
            | 0x1f7e0..=0x1f7eb | 0x1f7f0 | 0x1f90c..=0x1f93a | 0x1f93c..=0x1f945
            | 0x1f947..=0x1f9ff | 0x1fa70..=0x1faff),
        _ => false,
    }
}

/// Take emoji out of a part, as those need another font.
fn emoji(
    text: &str,
    (range, classes): (Range<usize>, String),
    is_emoji: impl Fn(char) -> bool,
) -> Vec<(Range<usize>, String)> {
    let chars: Vec<(usize, char)> = text[range.clone()].char_indices().collect();
    // Several can be one: with something around them, a color, or joined to others
    let is_joined = |i: usize| {
        let (before, char) = (chars[i - 1].1, chars[i].1);
        before == '\u{200d}'
            || matches!(
                char,
                AS_EMOJI | AS_TEXT | '\u{200d}' | '\u{20e3}' | '\u{1f3fb}'..='\u{1f3ff}'
                    // Of the flags of parts of countries
                    | '\u{e0020}'..='\u{e007f}'
            )
    };
    let mut parts: Vec<(Range<usize>, String)> = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = (start + 1..chars.len()).find(|i| !is_joined(*i));
        let end = end.unwrap_or(chars.len());
        let all = &chars[start..end];
        let is_text = all.get(1).is_some_and(|(_, c)| *c == AS_TEXT);
        let look = match !is_text && all.iter().any(|(_, c)| is_emoji(*c)) {
            true => format!("{classes} font-emoji").trim_start().to_owned(),
            false => classes.clone(),
        };
        let stop = chars.get(end).map_or(range.end, |(i, _)| range.start + i);
        match parts.last_mut() {
            Some((last, same)) if *same == look => last.end = stop,
            _ => parts.push((range.start + chars[start].0..stop, look)),
        }
        start = end;
    }
    parts
}

/// The box of a caret between two characters, in the text
fn caret_box(layout: &Layout<TextBrush>, byte: usize) -> Rect {
    caret_box_at(layout, byte, false)
}

/// The same, at the character before it if `is_upstream`. Where text changes its direction, or wraps, that is
/// somewhere else.
fn caret_box_at(layout: &Layout<TextBrush>, byte: usize, is_upstream: bool) -> Rect {
    let cursor = Cursor::from_byte_index(layout, byte, affinity(is_upstream));
    rect_of(cursor.geometry(layout, 0.0))
}

fn affinity(is_upstream: bool) -> Affinity {
    match is_upstream {
        true => Affinity::Upstream,
        false => Affinity::Downstream,
    }
}

/// Whether a caret is at the character before it, and that is a place of its own in the same line
fn is_upstream(layout: &Layout<TextBrush>, cursor: Cursor) -> bool {
    let at = |is_upstream| caret_box_at(layout, cursor.index(), is_upstream);
    let (up, down) = (at(true), at(false));
    let is_same_line = (up.center().y - down.center().y).abs() < 1.0;
    cursor.affinity() == Affinity::Upstream && is_same_line && (up.min.x - down.min.x).abs() > 0.5
}

fn rect_of(b: BoundingBox) -> Rect {
    Rect::new(b.x0 as f32, b.y0 as f32, b.x1 as f32, b.y1 as f32)
}

/// As high as the line that it is in, without what letters from other fonts add to that
fn in_line(block: &ComputedTextBlock, rect: Rect) -> Rect {
    let y = rect.center().y;
    let is_after = |l: &parley::Line<TextBrush>| l.metrics().block_max_coord > y;
    let line = block.buffer().lines().position(|l| is_after(&l));
    match line.and_then(|line| block.line_box(line)) {
        Some(line) => Rect::new(rect.min.x, line.min, rect.max.x, line.max),
        None => rect,
    }
}

/// Where something in a line is in the text: somewhere else if its lines go from top to bottom
fn on_page(block: &ComputedTextBlock, rect: Rect) -> Rect {
    if !block.place.writing.is_vertical() {
        return rect;
    }
    let y = rect.center().y;
    let is_after = |i: usize| block.line_box(i).is_some_and(|l| l.max > y);
    let count = block.buffer().len();
    let line = (0..count).find(|i| is_after(*i));
    block.to_page(line.unwrap_or(count.saturating_sub(1)), rect)
}

/// The line that is closest to a point in a text with vertical lines, and where in that it is
fn line_at(block: &ComputedTextBlock, point: Vec2) -> (usize, f32) {
    let distance = |i: usize| {
        let line = block.line_box(i)?;
        let rect = Rect::new(0.0, line.min, 0.0, line.max);
        Some((block.to_page(i, rect).center().x - point.x).abs())
    };
    let all = (0..block.buffer().len()).filter_map(|i| Some((i, distance(i)?)));
    let closest = all.min_by(|a, b| a.1.total_cmp(&b.1));
    (closest.map_or(0, |(i, _)| i), point.y)
}

/// Everything about a text that has been laid out
type Laid = (
    &'static ByoNode,
    &'static TextProps,
    &'static ComputedTextBlock,
    &'static ComputedNode,
    &'static UiGlobalTransform,
);

type LaidItem<'a> = (
    &'a ByoNode,
    &'a TextProps,
    &'a ComputedTextBlock,
    &'a ComputedNode,
    &'a UiGlobalTransform,
);

fn content<'a>((_, props, ..): &LaidItem<'a>) -> &'a str {
    props.content.as_deref().unwrap_or_default()
}

/// From the text to the window, in physical pixels
fn to_window((_, _, _, node, transform): &LaidItem) -> Affine2 {
    Affine2::from(**transform) * Affine2::from_translation(node.content_box().min)
}

/// Where the caret would be before a character, in the window
pub fn caret_in_window(
    content: &str,
    block: &ComputedTextBlock,
    node: &ComputedNode,
    transform: &UiGlobalTransform,
    (index, is_upstream): Caret,
) -> Rect {
    let caret = caret_box_at(block.buffer(), byte_of(content, index), is_upstream);
    let rect = in_line(block, caret);
    let rect = on_page(block, rect);
    let to = Affine2::from(*transform) * Affine2::from_translation(node.content_box().min);
    Rect::from_corners(to.transform_point2(rect.min), to.transform_point2(rect.max))
}

/// The first caret that is drawn in something, in the window
pub fn caret_inside(world: &World, outer: Entity) -> Option<Rect> {
    let mut left = vec![outer];
    while let Some(entity) = left.pop() {
        if let Some(children) = world.get::<Children>(entity) {
            left.extend(children.iter().rev());
        }
        let Some(marks) = world.get::<Marks>(entity) else {
            continue;
        };
        let caret = |m: &&Mark| m.range.is_empty() && m.color.is_some();
        let Some(caret) = marks.0.iter().find(caret) else {
            continue;
        };
        let text = world.get::<TextProps>(entity)?;
        return Some(caret_in_window(
            text.content.as_deref().unwrap_or_default(),
            world.get(entity)?,
            world.get(entity)?,
            world.get(entity)?,
            (caret.range.start, caret.is_upstream),
        ));
    }
    None
}

// -- Marks -----------------------------------------------------------------------

/// What marks look like, from their classes
#[derive(Component, Default, Clone, PartialEq, Debug)]
#[require(DrawnMarks)]
pub struct Marks(Vec<Mark>);

#[derive(Clone, PartialEq, Debug)]
struct Mark {
    /// In characters
    range: Range<usize>,
    color: Option<Color>,
    /// A line below it, how thick that is, and whether it is made of dots
    line: Option<(Color, f32, bool)>,
    radius: f32,
    /// How wide it is if it is a place, and not a range
    width: f32,
    /// It is at the character before it, which matters where text changes its direction.
    is_upstream: bool,
}

impl Marks {
    pub fn new(text: &TextProps) -> Self {
        let marks = parse_ranges(text.marks.as_deref().unwrap_or_default());
        let marks = marks.map(|(range, classes)| Mark::new(range, classes, text));
        Self(marks.collect())
    }
}

fn pixels(val: Option<Val>) -> Option<f32> {
    match val {
        Some(Val::Px(px)) => Some(px),
        _ => None,
    }
}

impl Mark {
    fn new(range: Range<usize>, classes: &str, text: &TextProps) -> Self {
        let mut props = ViewFields {
            around: text.around,
            ink: text.ink,
            ..default()
        };
        tailwind::apply_classes(&mut props, classes);
        let color = |c: &Option<ByoColor>| c.as_ref().map(|c| c.0);
        let below = |rect: &ByoRect| pixels(Some(rect.0.bottom)).filter(|w| *w > 0.0);
        let line = props.border_width.as_ref().and_then(below).map(|width| {
            let is_dotted = classes.split_whitespace().any(|c| c == "border-dotted");
            let color = color(&props.border_color).unwrap_or(Color::WHITE);
            (color, width, is_dotted)
        });
        Self {
            range,
            color: color(&props.background_color),
            line,
            radius: props
                .border_radius
                .as_ref()
                .and_then(|r| pixels(Some(r.radius.top_left.x)))
                .unwrap_or(0.0),
            width: pixels(props.width.as_ref().map(|w| w.0))
                .or_else(|| crate::style::theme::current().size("caret"))
                .unwrap_or(2.0),
            is_upstream: classes.split_whitespace().any(|c| c == "upstream"),
        }
    }
}

/// A rectangle to draw for a text, in physical pixels from its corner
#[derive(Clone, PartialEq, Debug)]
pub struct Drawn {
    pub rect: Rect,
    pub color: Color,
    pub radius: f32,
    /// Lines and carets are over the text.
    pub is_over: bool,
}

#[derive(Component, Default, Debug)]
pub struct DrawnMarks(pub Vec<Drawn>);

/// Text that ends with an ellipsis if there isn't enough space, with `truncate`
#[derive(Component)]
#[component(storage = "SparseSet")]
#[require(Dots)]
pub struct Cut;

/// Text on a single line where lines begin at the right. Bevy has it begin at the left, whatever is said about that.
#[derive(Component)]
#[require(Dots)]
pub struct Alone;

/// The ellipsis, which isn't there if it fits
#[derive(Component, Default, Debug)]
#[component(storage = "SparseSet")]
pub struct Dots(pub Vec<Drawn>);

/// PostUpdate system: leave out letters that don't fit, and draw three dots instead.
///
/// The layout is still that of the whole text, so the space that it would like to have is known.
/// It gets all letters again if its size changes.
#[allow(clippy::type_complexity)]
fn shorten(
    mut texts: Query<
        (
            &TextLayout,
            &ComputedTextBlock,
            &ComputedNode,
            &mut TextLayoutInfo,
            &mut Dots,
            &mut TextColor,
            Has<Cut>,
        ),
        (
            Or<(With<Cut>, With<Alone>)>,
            Or<(
                Changed<TextLayoutInfo>,
                Changed<TextColor>,
                Added<Cut>,
                Added<Alone>,
            )>,
        ),
    >,
) {
    for (layout, block, node, mut info, mut dots, mut color, is_cut) in &mut texts {
        let is_vertical = layout.writing.is_vertical();
        // How much space there is for the line, and where something is along it
        let along = |v: Vec2| if is_vertical { v.y } else { v.x };
        let width = along(node.content_box().size());
        // On a single line, Bevy doesn't look at how much space there is, so it is always at the left.
        let is_new = info.is_changed();
        let info = info.bypass_change_detection();
        let mut new = Vec::new();
        for (i, line) in block.buffer().lines().enumerate() {
            let metrics = line.metrics();
            // The lines below or through these letters
            let place = block.line_box(i).map(|l| {
                let line = Rect::new(0.0, l.min, 1.0, l.max);
                match is_vertical {
                    true => block.to_page(i, line),
                    false => line,
                }
            });
            let is_here = |run: &RunGeometry| {
                place.is_none_or(|p| match is_vertical {
                    true => (p.min.x..=p.max.x).contains(&run.strikethrough_y),
                    false => (p.min.y..=p.max.y).contains(&run.strikethrough_y),
                })
            };
            let long = metrics.advance - metrics.trailing_whitespace;
            let letters = info
                .glyphs
                .iter_mut()
                .filter(|g| g.line_index as usize == i);
            if long <= width + 0.5 {
                let shift = match layout.justify {
                    Justify::Center => (width - long) / 2.0,
                    Justify::Right | Justify::End => width - long,
                    _ => 0.0,
                };
                if is_new && shift > 0.0 {
                    let shift = match is_vertical {
                        true => Vec2::Y * shift.round(),
                        false => Vec2::X * shift.round(),
                    };
                    letters.for_each(|g| g.position += shift);
                    for run in info.run_geometry.iter_mut().filter(|r| is_here(r)) {
                        run.bounds.min += shift;
                        run.bounds.max += shift;
                    }
                }
                continue;
            }
            let size = metrics.ascent;
            let (dot, step) = ((size * 0.13).max(1.0), (size * 0.29).max(2.0));
            let is_rtl = block.buffer().is_rtl();
            if is_rtl && is_new {
                // Its start is at the right.
                let shift = (width - long).round();
                letters.for_each(|g| g.position.x += shift);
                for run in info.run_geometry.iter_mut().filter(|r| is_here(r)) {
                    run.bounds.min.x += shift;
                    run.bounds.max.x += shift;
                }
            }
            if !is_cut {
                continue;
            }
            // How far the end of a letter is from where the line begins
            let end_of = |g: &PositionedGlyph| {
                let half = along(g.atlas_info.rect.size()) / 2.0;
                half + if is_rtl {
                    width - along(g.position)
                } else {
                    along(g.position)
                }
            };
            let most = width - 3.0 * step;
            info.glyphs
                .retain(|g| g.line_index as usize != i || end_of(g) <= most);
            let left = info.glyphs.iter().filter(|g| g.line_index as usize == i);
            let end = left.map(end_of).fold(0.0, f32::max);
            // They end with the dots.
            let whole = end + 3.0 * step;
            for run in info.run_geometry.iter_mut().filter(|r| is_here(r)) {
                let bounds = &mut run.bounds;
                match (is_vertical, is_rtl) {
                    (true, _) => bounds.max.y = bounds.max.y.min(whole).max(bounds.min.y),
                    (_, true) => bounds.min.x = bounds.min.x.max(width - whole).min(bounds.max.x),
                    _ => bounds.max.x = bounds.max.x.min(whole).max(bounds.min.x),
                }
            }
            for n in 0..3 {
                let at = end + step * n as f32 + (step - dot) / 2.0 + 1.0;
                let min = Vec2::new(
                    if is_rtl { width - at - dot } else { at },
                    block.line_box(i).map_or(metrics.baseline, |b| b.baseline) - dot,
                );
                let mut rect = Rect::from_corners(min, min + Vec2::splat(dot));
                if is_vertical {
                    // In the middle of the line
                    let line = block.line_box(i).map_or(0.0, |l| (l.min + l.max) / 2.0);
                    (rect.min.y, rect.max.y) = (line - dot / 2.0, line + dot / 2.0);
                    rect = block.to_page(i, rect);
                }
                new.push(Drawn {
                    rect,
                    color: color.0,
                    radius: dot / 2.0,
                    is_over: true,
                });
            }
        }
        if new != dots.0 {
            dots.0 = new;
            color.set_changed();
        }
    }
}

/// PostUpdate system: see where marks are, once the text has its place.
#[allow(clippy::type_complexity)]
fn place_marks(
    mut texts: Query<
        (
            &TextProps,
            &Marks,
            &ComputedTextBlock,
            &ComputedNode,
            &mut DrawnMarks,
            &mut TextColor,
        ),
        Or<(
            Changed<Marks>,
            Changed<ComputedTextBlock>,
            Changed<ComputedNode>,
        )>,
    >,
) {
    for (props, marks, block, node, mut drawn, mut color) in &mut texts {
        let text = props.content.as_deref().unwrap_or_default();
        let scale = 1.0 / node.inverse_scale_factor;
        let all = marks.0.iter();
        let new: Vec<_> = all.flat_map(|m| m.draw(text, block, scale)).collect();
        if new != drawn.0 {
            drawn.0 = new;
            // Only what Bevy knows to have changed is drawn again.
            color.set_changed();
        }
    }
}

impl Mark {
    fn draw(&self, text: &str, block: &ComputedTextBlock, scale: f32) -> Vec<Drawn> {
        let layout = block.buffer();
        let (start, end) = (
            byte_of(text, self.range.start),
            byte_of(text, self.range.end),
        );
        let mut drawn = Vec::new();
        let mut draw = |rect: Rect, color, radius, is_over| {
            drawn.push(Drawn {
                rect: on_page(block, rect),
                color,
                radius,
                is_over,
            });
        };
        if start == end {
            if self.range.is_empty()
                && let Some(color) = self.color
            {
                let caret = in_line(block, caret_box_at(layout, start, self.is_upstream));
                let width = (self.width * scale).round().max(1.0);
                // It takes the place of no letter, so it is half in both.
                let x = (caret.min.x - width / 2.0).round();
                let rect = Rect::new(x, caret.min.y, x + width, caret.max.y);
                draw(rect, color, self.radius * scale, true);
            }
            return drawn;
        }
        let at = |byte| Cursor::from_byte_index(layout, byte, Affinity::Downstream);
        for (part, _) in Selection::new(at(start), at(end)).geometry(layout) {
            let rect = in_line(block, rect_of(part));
            if let Some(color) = self.color {
                draw(rect, color, self.radius * scale, false);
            }
            let Some((color, width, is_dotted)) = self.line else {
                continue;
            };
            let width = (width * scale).round().max(1.0);
            let line = Rect::new(rect.min.x, rect.max.y - width, rect.max.x, rect.max.y);
            if !is_dotted {
                draw(line, color, 0.0, true);
                continue;
            }
            let count = (line.width() / (2.0 * width)).round().max(1.0);
            // The dots go from one end to the other.
            let step = (line.width() - width) / (count - 1.0).max(1.0);
            for i in 0..(count as usize).min(1000) {
                let min = line.min + Vec2::new(step * i as f32, 0.0);
                let dot = Rect::from_corners(min, min + Vec2::splat(width));
                draw(dot, color, width / 2.0, true);
            }
        }
        drawn
    }
}

#[cfg(feature = "gpu")]
#[allow(clippy::type_complexity)]
fn extract_marks(
    mut commands: Commands,
    mut extracted: ResMut<ExtractedUiNodes>,
    texts: Extract<
        Query<(
            Option<&DrawnMarks>,
            Option<&Dots>,
            &ComputedNode,
            &ComputedStackIndex,
            &UiGlobalTransform,
            &InheritedVisibility,
            Option<&CalculatedClip>,
            &ComputedUiTargetCamera,
        )>,
    >,
    camera_map: Extract<UiCameraMap>,
) {
    let mut cameras = camera_map.get_mapper();
    let extracted = &mut *extracted;
    for changed in &extracted.changed {
        let Ok((marks, dots, node, stack, transform, visibility, clip, camera)) =
            texts.get(changed.entity())
        else {
            continue;
        };
        let marks = marks.map_or(&[][..], |m| &m.0);
        let dots = dots.map_or(&[][..], |d| &d.0);
        if !visibility.get() || node.is_empty() || (marks.is_empty() && dots.is_empty()) {
            continue;
        }
        let Some(camera) = cameras.map(camera) else {
            continue;
        };
        let to_window =
            Affine2::from(*transform) * Affine2::from_translation(node.content_box().min);
        let (_, nodes) = extracted
            .uinodes
            .entry(*changed)
            .or_insert_with(|| (camera, Default::default()));
        for mark in marks.iter().chain(dots) {
            let offset = match mark.is_over {
                true => stack_z_offsets::TEXT_CURSOR,
                false => stack_z_offsets::TEXT_SELECTION,
            };
            let node = ExtractedUiNode {
                z_order: stack.0 as f32 + offset,
                clip: clip.cloned(),
                image: AssetId::default(),
                transform: to_window * Affine2::from_translation(mark.rect.center()),
                item: ExtractedUiItem::Node {
                    color: mark.color.to_linear(),
                    rect: Rect {
                        min: Vec2::ZERO,
                        max: mark.rect.size(),
                    },
                    atlas_scaling: None,
                    flip_x: false,
                    flip_y: false,
                    border: bevy::sprite::BorderRect::ZERO,
                    border_radius: ResolvedBorderRadius {
                        top_left: Vec2::splat(mark.radius),
                        top_right: Vec2::splat(mark.radius),
                        bottom_right: Vec2::splat(mark.radius),
                        bottom_left: Vec2::splat(mark.radius),
                    },
                    node_type: NodeType::Rect,
                },
            };
            nodes.insert(commands.spawn_empty().id(), node);
        }
    }
}

// -- Questions ---------------------------------------------------------------------

/// Where one can go from a place in a text
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Way {
    /// Up or down by so many lines
    Lines(isize),
    /// Up or down by what fits into the object that all is in
    Page(isize),
    /// To the start or the end of the line
    Edge(bool),
    /// By one character, to the right or to the left
    Side(bool),
}

/// `?text-hit` and `?text-move`, which wait for the layout.
#[derive(Message)]
pub enum TextRequest {
    /// Where in the text of an object is this point?
    Hit {
        target: String,
        seq: u64,
        /// In logical pixels, relative to the window, like `client-x` in events
        point: Vec2,
    },
    /// Where would the caret be after moving?
    Move {
        /// All texts that one can get to are in it.
        target: String,
        seq: u64,
        /// The text that the caret is in, and where
        text: String,
        index: usize,
        way: Way,
        /// Where it would like to be in the line, relative to the window
        x: Option<f32>,
        /// See [`is_upstream`]
        is_upstream: bool,
    },
}

impl TextRequest {
    /// What a `?text-move` asks for
    pub fn new_move(seq: u64, target: String, props: &[byo::Prop]) -> Option<Self> {
        let get = |name: &str| {
            props.iter().find_map(|p| match p {
                byo::Prop::Value { key, value } if key == name => Some(value.as_ref()),
                _ => None,
            })
        };
        let is_right = get("to") != Some("left");
        let is_down = get("to") != Some("backward");
        let count = get("count").and_then(|c| c.parse().ok()).unwrap_or(1);
        let count = if is_down { count } else { -count };
        Some(Self::Move {
            target,
            seq,
            text: get("text")?.to_owned(),
            index: get("index")?.parse().ok()?,
            way: match get("by").unwrap_or("line") {
                "line" => Way::Lines(count),
                "page" => Way::Page(count),
                "edge" => Way::Edge(is_down),
                "character" => Way::Side(is_right),
                _ => return None,
            },
            x: get("x").and_then(|x| x.parse().ok()),
            is_upstream: props.iter().any(|p| p.key() == "upstream"),
        })
    }
}

/// The texts in an object in the order that they are read, without those that can't be selected
fn texts_in(root: Entity, objects: &Query<&ByoNode>, texts: &Query<Laid>) -> Vec<Entity> {
    let mut found = Vec::new();
    let mut stack = vec![root];
    while let Some(entity) = stack.pop() {
        let Ok(object) = objects.get(entity) else {
            continue;
        };
        stack.extend(object.children.iter().rev());
        if object.id.is_some() && texts.get(entity).is_ok_and(|t| !is_fixed(t.1)) {
            found.push(entity);
        }
    }
    found
}

fn is_fixed(props: &TextProps) -> bool {
    let classes = props.class.as_deref().unwrap_or_default();
    classes.split_whitespace().any(|c| c == "select-none")
}

/// The character at a point in a line. At its end, the one before the space that it ends with, as
/// what follows that is in the next line.
fn index_in_line(text: &LaidItem, line: usize, x: f32) -> Caret {
    let layout = text.2.buffer();
    let content = content(text);
    let Some(line) = layout.get(line) else {
        return (0, false);
    };
    let metrics = line.metrics();
    let y = (metrics.block_min_coord + metrics.block_max_coord) / 2.0;
    let cursor = Cursor::from_point(layout, x, y);
    let at = cursor.index();
    let end = line.text_range().end;
    let at = if at >= end && end < content.len() {
        let before = content[..end].chars().next_back();
        end - before.map_or(0, char::len_utf8)
    } else {
        at
    };
    let is_upstream = at == cursor.index() && is_upstream(layout, cursor);
    (count_to(content, at), is_upstream)
}

fn count_to(content: &str, byte: usize) -> usize {
    content.get(..byte).unwrap_or(content).chars().count()
}

/// Where a caret is: how many characters are before it, and whether it is at the one before it, see [`is_upstream`]
type Caret = (usize, bool);

/// Where a caret is after going to the left or right by one character, as people see it, whichever way the
/// text goes there. At the end of a text, that is the next one.
fn go_aside<'a>(
    all: &[Entity],
    texts: &'a Query<Laid>,
    at: usize,
    (index, was_upstream): Caret,
    is_right: bool,
) -> Option<(&'a str, Caret)> {
    let text = texts.get(all[at]).ok()?;
    let layout = text.2.buffer();
    let byte = byte_of(content(&text), index);
    let old = Cursor::from_byte_index(layout, byte, affinity(was_upstream));
    let new = match is_right {
        true => old.next_visual(layout),
        false => old.previous_visual(layout),
    };
    if new != old {
        let caret = (
            count_to(content(&text), new.index()),
            is_upstream(layout, new),
        );
        return Some((text.0.id.as_deref()?, caret));
    }
    // To the next one in the order that they are read
    let is_forwards = is_right != layout.is_rtl();
    let next = match is_forwards {
        true => at.checked_add(1),
        false => at.checked_sub(1),
    };
    let Some(next) = next.filter(|n| *n < all.len()) else {
        return Some((text.0.id.as_deref()?, (index, was_upstream)));
    };
    let text = texts.get(all[next]).ok()?;
    let index = match is_forwards {
        true => 0,
        false => content(&text).chars().count(),
    };
    Some((text.0.id.as_deref()?, (index, false)))
}

/// Which line of a text a character is in
fn line_of(layout: &Layout<TextBrush>, byte: usize) -> usize {
    let caret = caret_box(layout, byte).center().y;
    let is_after = |l: &parley::Line<TextBrush>| l.metrics().block_max_coord > caret;
    let line = layout.lines().position(|l| is_after(&l));
    line.unwrap_or(layout.len().saturating_sub(1))
}

/// PostUpdate system: answer `?text-hit` and `?text-move`.
fn answer_requests(
    mut requests: MessageReader<TextRequest>,
    id_map: Res<IdMap>,
    objects: Query<&ByoNode>,
    texts: Query<Laid>,
    nodes: Query<&ComputedNode>,
    emitter: Res<StdoutEmitter>,
) {
    for request in requests.read() {
        let (TextRequest::Hit { target, .. } | TextRequest::Move { target, .. }) = request;
        let root = id_map.get_entity(target);
        let all = root.map_or(Vec::new(), |r| texts_in(r, &objects, &texts));
        match request {
            TextRequest::Hit { seq, point, .. } => {
                let found = hit(&all, &texts, *point);
                emitter.frame(|em| match found {
                    Some((id, (index, is_upstream), places)) => byo::byo_write!(em,
                        .text-hit {*seq} target={id} index={index.to_string()}
                            if is_upstream { upstream }
                            caret={places[0].as_str()} text={places[1].as_str()}
                    ),
                    None => byo::byo_write!(em, .text-hit {*seq} error="not-found"),
                });
            }
            TextRequest::Move {
                seq,
                text,
                index,
                way,
                x,
                is_upstream,
                ..
            } => {
                let size = root.and_then(|r| nodes.get(r).ok()).map(|n| n.size());
                let from = id_map.get_entity(text);
                let writing = from.and_then(|f| texts.get(f).ok());
                let writing = writing.map_or_default(|t| t.2.place.writing);
                let height = size.map(|s| writing.exchanged(s).y);
                let from = from.and_then(|e| all.iter().position(|a| *a == e));
                if let Way::Side(is_right) = *way {
                    let found = from.and_then(|from| {
                        go_aside(&all, &texts, from, (*index, *is_upstream), is_right)
                    });
                    emitter.frame(|em| match found {
                        Some((id, (index, is_upstream))) => byo::byo_write!(em,
                            .text-move {*seq} target={id} index={index.to_string()}
                                if is_upstream { upstream }
                        ),
                        None => byo::byo_write!(em, .text-move {*seq} error="not-found"),
                    });
                    continue;
                }
                let found = from.and_then(|from| {
                    let height = height.unwrap_or(0.0);
                    go(&all, &texts, from, *index, *way, *x, height)
                });
                emitter.frame(|em| match found {
                    Some((id, index, x, is_end)) => byo::byo_write!(em,
                        .text-move {*seq} target={id} index={index.to_string()}
                            x={format!("{x:.1}")} if is_end { end }
                    ),
                    None => byo::byo_write!(em, .text-move {*seq} error="not-found"),
                });
            }
        }
    }
}

/// The text that is closest to a point, and the number of characters before it. Clicks next to a
/// line or behind its end count, too.
///
/// It also says where that caret and the text are in the window, each as `x y width height`.
fn hit<'a>(
    all: &[Entity],
    texts: &'a Query<Laid>,
    point: Vec2,
) -> Option<(&'a str, Caret, [String; 2])> {
    let mut closest: Option<(f32, LaidItem, Caret)> = None;
    for text in all.iter().filter_map(|e| texts.get(*e).ok()) {
        let (_, _, block, node, transform) = text;
        let point = point / node.inverse_scale_factor;
        let point = transform.inverse().transform_point2(point);
        let half = node.size() / 2.0;
        let distance = (point.abs() - half).max(Vec2::ZERO);
        // Lines matter more than how far away it is in one.
        let is_vertical = block.place.writing.is_vertical();
        let distance = match is_vertical {
            true => distance.x * 1e4 + distance.y,
            false => distance.y * 1e4 + distance.x,
        };
        if closest.is_some_and(|(d, ..)| d <= distance) {
            continue;
        }
        let point = point - node.content_box().min;
        let layout = block.buffer();
        let lines = layout.lines();
        let line = lines
            .take_while(|l| l.metrics().block_max_coord <= point.y)
            .count();
        let (line, along) = match is_vertical {
            true => line_at(block, point),
            false => (line.min(layout.len().saturating_sub(1)), point.x),
        };
        let caret = index_in_line(&text, line, along);
        closest = Some((distance, text, caret));
    }
    let (_, text, caret) = closest?;
    let (object, _, block, node, transform) = text;
    let places = [
        caret_in_window(content(&text), block, node, transform, caret),
        aabb(transform, node.size() / 2.0),
    ];
    let places = places.map(|rect| {
        let (at, size) = (rect.min, rect.size());
        let all = [at.x, at.y, size.x, size.y].map(|v| v * node.inverse_scale_factor);
        all.map(|v| format!("{v:.1}")).join(" ")
    });
    Some((object.id.as_deref()?, caret, places))
}

/// Returns the text, the character in it, where that should be in the next line, and whether one
/// couldn't go that far.
fn go<'a>(
    all: &[Entity],
    texts: &'a Query<Laid>,
    mut at: usize,
    index: usize,
    way: Way,
    goal: Option<f32>,
    height: f32,
) -> Option<(&'a str, usize, f32, bool)> {
    let mut text = texts.get(all[at]).ok()?;
    let mut layout = text.2.buffer();
    let caret = caret_box(layout, byte_of(content(&text), index));
    let mut line = line_of(layout, byte_of(content(&text), index));
    let scale = text.3.inverse_scale_factor;
    // Where it is along its line: how far down if that goes down
    let is_vertical = text.2.place.writing.is_vertical();
    let along = |v: Vec2| if is_vertical { v.y } else { v.x };
    let center = on_page(text.2, caret).center();
    let here = along(to_window(&text).transform_point2(center)) * scale;
    let id = |text: &LaidItem<'a>| text.0.id.as_deref();
    let count = match way {
        Way::Edge(is_end) => {
            let x = if is_end { f32::MAX } else { f32::MIN };
            let x = x / 4.0;
            return Some((id(&text)?, index_in_line(&text, line, x).0, here, false));
        }
        Way::Side(_) => return None,
        Way::Lines(count) => count,
        Way::Page(count) => {
            let lines = (height / caret.height().max(1.0)).floor() as isize - 1;
            count * lines.max(1)
        }
    };
    let goal = goal.unwrap_or(here);
    let mut is_end = false;
    for _ in 0..count.unsigned_abs().min(100_000) {
        let is_down = count > 0;
        if is_down && line + 1 < layout.len() {
            line += 1;
        } else if !is_down && line > 0 {
            line -= 1;
        } else {
            let next = if is_down {
                at.checked_add(1)
            } else {
                at.checked_sub(1)
            };
            let Some(next) = next.filter(|n| *n < all.len()) else {
                is_end = true;
                break;
            };
            at = next;
            text = texts.get(all[at]).ok()?;
            layout = text.2.buffer();
            line = if is_down {
                0
            } else {
                layout.len().saturating_sub(1)
            };
        }
    }
    let middle = text.4.translation;
    let point = match is_vertical {
        true => Vec2::new(middle.x, goal / scale),
        false => Vec2::new(goal / scale, middle.y),
    };
    let x = along(to_window(&text).inverse().transform_point2(point));
    Some((id(&text)?, index_in_line(&text, line, x).0, goal, is_end))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_of_classes() {
        let all: Vec<_> = parse_ranges("0-2 a b, 4 c,x-3 d, 5-4 e, 1-3").collect();
        assert_eq!(all, [(0..2, "a b"), (4..4, "c"), (1..3, "")]);
    }

    #[test]
    fn parts_with_the_same_classes() {
        let emoji = "font-emoji";
        assert_eq!(
            split("a ❤️ 1️⃣2❤b", "", false),
            [
                (0..2, String::new()),
                (2..8, emoji.to_owned()),
                (8..9, String::new()),
                (9..16, emoji.to_owned()),
                (16..21, String::new()),
            ]
        );
        // One, made of three, and all of it bold
        let family = "👩\u{200d}❤️\u{200d}👨";
        assert_eq!(
            split(family, "0-9 font-bold", false),
            [(0..family.len(), "font-bold font-emoji".to_owned())]
        );
        // Usually in color, unless the text says otherwise or has a font of its own
        let looks = |text, has_own_font| -> Vec<bool> {
            let parts = split(text, "", has_own_font).into_iter();
            parts.map(|(_, c)| c == emoji).collect()
        };
        assert_eq!(looks("a 😀⭐ b", false), [false, true, false]);
        assert_eq!(looks("😀", false), [true]);
        assert_eq!(looks("😀\u{fe0e}", false), [false]);
        assert_eq!(looks("😀 ❤️", true), [false, true]);
        assert_eq!(looks("🏴\u{e0067}\u{e0062}\u{e007f}", false), [true]);
        assert_eq!(looks("→ ✓ ⌘ é 漢", false), [false]);
        let split = |text, spans| -> Vec<(String, String)> {
            let parts = split(text, spans, false).into_iter();
            parts.map(|(r, c)| (text[r].to_owned(), c)).collect()
        };
        let part = |text: &str, class: &str| (text.to_owned(), class.to_owned());
        assert_eq!(split("", "0-3 a"), [part("", "")]);
        assert_eq!(
            split("héllo", "1-3 a, 2-9 b"),
            [
                part("h", ""),
                part("é", "a"),
                part("l", "a b"),
                part("lo", "b")
            ]
        );
        assert_eq!(split("ab", "0-1 a, 1-2 a"), [part("ab", "a")]);
    }
}
