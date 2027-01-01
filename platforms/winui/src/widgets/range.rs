//! `slider` and `progress-bar`, with a line of text above them

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use byo_compositor::engine::NodeId;
use byo_host_win32::widgets::Props;
use byo_winui_bindings::*;
use windows_core::{EventRevoker, Interface, Result};

use super::{Env, Kind, Words, colors, tell};
use crate::host::host;
use crate::values::{Drag, between_ticks, filled, way_to};
use crate::xaml::{Xaml, brush, corners, edges, hear_pointer};

const WIDTH: f32 = 160.0;
const SLIDER: f32 = 32.0;
/// The bar itself, and what is between it and the text
const BAR: f32 = 4.0;
const GAP: f32 = 4.0;

/// One text at the start, and one at the end
struct Line {
    grid: Grid,
    texts: [TextBlock; 2],
}

pub fn column(kind: GridUnitType) -> Result<ColumnDefinition> {
    let column = ColumnDefinition::new()?;
    column.SetWidth(GridLength {
        value: 1.0,
        grid_unit_type: kind,
    })?;
    Ok(column)
}

pub fn words() -> Result<TextBlock> {
    let words = TextBlock::new()?;
    words.SetTextTrimming(TextTrimming::CharacterEllipsis)?;
    words
        .framework()?
        .SetVerticalAlignment(VerticalAlignment::Center)?;
    Ok(words)
}

impl Line {
    fn new() -> Result<Self> {
        let grid = Grid::new()?;
        grid.SetColumnSpacing(8.0)?;
        let columns = grid.ColumnDefinitions()?;
        columns.Append(&column(GridUnitType::Star)?)?;
        columns.Append(&column(GridUnitType::Auto)?)?;
        let texts = [words()?, words()?];
        for (i, text) in texts.iter().enumerate() {
            Grid::SetColumn(&text.cast::<FrameworkElement>()?, i as i32)?;
            grid.children()?.Append(&text.element()?)?;
        }
        Ok(Self { grid, texts })
    }

    fn set(&self, texts: [&str; 2]) -> Result<()> {
        for (shown, text) in self.texts.iter().zip(texts) {
            shown.SetText(text)?;
        }
        let is_shown = texts.iter().any(|text| !text.is_empty());
        self.grid.ui()?.SetVisibility(match is_shown {
            true => Visibility::Visible,
            false => Visibility::Collapsed,
        })
    }
}

/// How high a line with these is
fn above(texts: [&str; 2], words: Words) -> f32 {
    let heights = texts.map(|text| words(text)[1]);
    heights[0].max(heights[1])
}

/// Both of them, one below the other
fn below(line: &Line, control: &UIElement) -> Result<StackPanel> {
    let stack = StackPanel::new()?;
    let children = stack.children()?;
    children.Append(&line.grid.element()?)?;
    children.Append(control)?;
    Ok(stack)
}

/// The value, which the control and those who listen to it share
#[derive(Clone)]
struct Value {
    node: NodeId,
    now: Arc<Mutex<Drag>>,
}

impl Value {
    /// It is never locked while XAML is called, as that may call back.
    fn lock(&self) -> MutexGuard<'_, Drag> {
        self.now.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, event: &str, value: f64) {
        let value = vec![("value".to_owned(), value.to_string())];
        tell(self.node, event, value);
    }

    fn moved(&self, value: f64) {
        if !self.lock().moved(value) {
            return;
        }
        self.tell("input", value);
        // It can move before we hear that it is held, and a screen reader never holds it.
        if let Some(host) = host() {
            let this = self.clone();
            host.later(move || this.settle());
        }
    }

    fn settle(&self) {
        let value = self.lock().settle();
        if let Some(value) = value {
            self.tell("change", value);
        }
    }
}

/// How wide the thumb of a slider is. Its middle is at the value, so there is half of it at both ends.
const THUMB: f64 = 18.0;
/// Lines at a value are as long as those of WinUI, and as far from the track.
const TICK: f64 = 4.0;
const LINE: f64 = 1.0;

/// What a `Slider` can't show: that it is filled from some value, and a line at one. Both are behind it, and its own track is invisible
/// then. Columns say where things are, so that they stay right in any width.
struct Behind {
    grid: Grid,
    /// Before the filled part, that, and after it
    fill: Option<(Border, Border, [ColumnDefinition; 3])>,
    /// Before the line, and after it
    mark: Option<([Border; 2], [ColumnDefinition; 2])>,
    is_dark: bool,
}

/// Which of both it needs, and their colors
pub fn style(props: Props, env: &Env) -> String {
    let names = ["from", "mark"].into_iter();
    let has: Vec<&str> = names.filter(|name| props.number(name).is_some()).collect();
    match has.is_empty() {
        true => String::new(),
        false => format!("{} {}", has.join(" "), colors::style(env)),
    }
}

fn bar(height: f64, radius: f64) -> Result<Border> {
    let bar = Border::new()?;
    bar.SetCornerRadius(corners(radius))?;
    let place = bar.framework()?;
    place.SetHeight(height)?;
    place.SetVerticalAlignment(VerticalAlignment::Center)?;
    Ok(bar)
}

/// Some columns, as wide as the track is
fn columns<const N: usize>(around: &Grid) -> Result<(Grid, [ColumnDefinition; N])> {
    let grid = Grid::new()?;
    let place = grid.framework()?;
    place.SetMargin(edges([THUMB / 2.0, 0.0, THUMB / 2.0, 0.0]))?;
    let all = grid.ColumnDefinitions()?;
    let mut made = Vec::with_capacity(N);
    for _ in 0..N {
        let column = column(GridUnitType::Star)?;
        all.Append(&column)?;
        made.push(column);
    }
    around.children()?.Append(&grid.element()?)?;
    let made = made.try_into();
    Ok((grid, made.map_err(|_| windows_core::Error::empty())?))
}

fn share(columns: &[ColumnDefinition], parts: &[f64]) -> Result<()> {
    for (column, part) in columns.iter().zip(parts) {
        column.SetWidth(GridLength {
            value: *part,
            grid_unit_type: GridUnitType::Star,
        })?;
    }
    Ok(())
}

impl Behind {
    fn new(style: &str, slider: &Slider, env: &Env) -> Result<Self> {
        let has = |name: &str| style.split(' ').any(|word| word == name);
        let grid = Grid::new()?;
        grid.ui()?.SetIsHitTestVisible(false)?;
        let mut fill = None;
        if has("from") {
            let none = Color::default();
            let states = ["", "PointerOver", "Pressed", "Disabled"];
            let names = ["SliderTrackFill", "SliderTrackValueFill"].into_iter();
            let own = names.flat_map(|name| states.map(|state| (format!("{name}{state}"), none)));
            colors::recolor(&slider.element()?, &own.collect())?;
            let track = bar(f64::from(BAR), f64::from(BAR) / 2.0)?;
            grid.children()?.Append(&track.element()?)?;
            let (inner, parts) = columns::<3>(&grid)?;
            let filled = bar(f64::from(BAR), 0.0)?;
            Grid::SetColumn(&filled.cast::<FrameworkElement>()?, 1)?;
            inner.children()?.Append(&filled.element()?)?;
            fill = Some((track, filled, parts));
        }
        let mut mark = None;
        if has("mark") {
            let (inner, [before, line, after]) = columns::<3>(&grid)?;
            line.SetWidth(GridLength {
                value: LINE,
                grid_unit_type: GridUnitType::Pixel,
            })?;
            // So that the middle of the line is at the value
            let around = (THUMB - LINE) / 2.0;
            inner
                .framework()?
                .SetMargin(edges([around, 0.0, around, 0.0]))?;
            let make = |above: f64, below: f64| {
                let line = bar(TICK, 0.0)?;
                // It is moved by half of that.
                let edges = edges([0.0, above, 0.0, below]);
                line.framework()?.SetMargin(edges)?;
                Grid::SetColumn(&line.cast::<FrameworkElement>()?, 1)?;
                inner.children()?.Append(&line.element()?)?;
                Ok::<_, windows_core::Error>(line)
            };
            // Above and below the track
            let lines = [make(0.0, 4.0 * TICK)?, make(4.0 * TICK, 0.0)?];
            mark = Some((lines, [before, after]));
        }
        Ok(Self {
            grid,
            fill,
            mark,
            is_dark: env.is_dark,
        })
    }

    fn set(&self, props: Props, [min, value, max]: [f64; 3], env: &Env) -> Result<()> {
        let is_disabled = props.has("disabled");
        let line = brush(colors::line(self.is_dark, is_disabled))?;
        if let Some((track, filled_part, parts)) = &self.fill {
            track.SetBackground(&line)?;
            filled_part.SetBackground(&brush(match is_disabled {
                true => colors::off(self.is_dark),
                false => colors::solid(env.accent),
            })?)?;
            let from = props.number("from").unwrap_or(min);
            share(parts, &filled([min, max], from, value))?;
        }
        if let Some((lines, parts)) = &self.mark {
            for shown in lines {
                shown.SetBackground(&line)?;
            }
            let at = way_to([min, max], props.number("mark").unwrap_or(min));
            share(parts, &[at, 1.0 - at])?;
        }
        Ok(())
    }
}

pub struct Slide {
    stack: StackPanel,
    behind: Option<Behind>,
    line: Line,
    slider: Slider,
    value: Value,
    _changed: EventRevoker,
}

/// Without steps, it still goes in steps of this part of all.
const FINE: f64 = 1000.0;

impl Slide {
    pub fn new(node: NodeId, style: &str, env: &Env) -> Result<Self> {
        let slider = Slider::new()?;
        let line = Line::new()?;
        let behind = match style {
            "" => None,
            style => Some(Behind::new(style, &slider, env)?),
        };
        let stack = match &behind {
            Some(behind) => {
                let both = Grid::new()?;
                both.children()?.Append(&behind.grid.element()?)?;
                both.children()?.Append(&slider.element()?)?;
                below(&line, &both.element()?)?
            }
            None => below(&line, &slider.element()?)?,
        };
        let value = Value {
            node,
            now: Arc::default(),
        };
        let changed = slider.cast::<IRangeBase>()?.ValueChanged({
            let value = value.clone();
            move |sender, _| {
                let range = sender.as_ref().and_then(|s| s.cast::<IRangeBase>().ok());
                if let Some(Ok(now)) = range.map(|range| range.Value()) {
                    value.moved(now);
                }
            }
        })?;
        let ui = slider.ui()?;
        let held = value.clone();
        hear_pointer(&ui, &UIElement::PointerPressedEvent()?, move |_, _| {
            held.lock().hold();
        })?;
        for event in [
            UIElement::PointerReleasedEvent()?,
            UIElement::PointerCaptureLostEvent()?,
            UIElement::PointerCanceledEvent()?,
        ] {
            let value = value.clone();
            hear_pointer(&ui, &event, move |_, _| {
                value.lock().release();
                value.settle();
            })?;
        }
        Ok(Self {
            stack,
            behind,
            line,
            slider,
            value,
            _changed: changed,
        })
    }
}

impl Slide {
    fn limit(&self, props: Props, [min, value, max]: [f64; 3]) -> Result<()> {
        let range = self.slider.cast::<IRangeBase>()?;
        let fine = ((max - min) / FINE).max(f64::EPSILON);
        self.slider
            .SetStepFrequency(step_of(props).unwrap_or(fine))?;
        range.SetMinimum(min)?;
        range.SetMaximum(max)?;
        range.SetValue(value)
    }
}

fn step_of(props: Props) -> Option<f64> {
    props.number("step").filter(|step| *step > 0.0)
}

fn slider_texts(props: Props<'_>) -> [&str; 2] {
    [props.label(), props.get("text").unwrap_or_default()]
}

impl Kind for Slide {
    fn element(&self) -> Result<UIElement> {
        self.stack.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.slider.element()?])
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        self.line.set(slider_texts(props))?;
        let (min, max) = props.range();
        let value = props.number("value").unwrap_or(min).clamp(min, max);
        if let Some(behind) = &self.behind {
            behind.set(props, [min, value, max], env)?;
        }
        let range = self.slider.cast::<IRangeBase>()?;
        if self.value.lock().begin() {
            // It changes its value by itself if that doesn't fit its limits or steps.
            let done = self.limit(props, [min, value, max]);
            let shown = range.Value();
            self.value.lock().set(shown.unwrap_or(value));
            done?;
        }
        let step = step_of(props);
        // The value is above it already, and a part of a whole number would only be 0 there.
        let has_hint = props.get("text").is_none() && step.is_some_and(|step| step >= 1.0);
        self.slider.SetIsThumbToolTipEnabled(has_hint)?;
        let ticks = between_ticks(min, max, props.number("ticks").unwrap_or(0.0));
        self.slider.SetTickFrequency(ticks.unwrap_or(0.0))?;
        self.slider.SetTickPlacement(match ticks {
            Some(_) => TickPlacement::Outside,
            None => TickPlacement::None,
        })
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        [WIDTH, above(slider_texts(props), words) + SLIDER]
    }

    /// It takes all the space that there is.
    fn is_measured(&self) -> bool {
        false
    }
}

pub struct Progress {
    stack: StackPanel,
    line: Line,
    bar: ProgressBar,
}

impl Progress {
    pub fn new() -> Result<Self> {
        let bar = ProgressBar::new()?;
        let range = bar.cast::<IRangeBase>()?;
        range.SetMinimum(0.0)?;
        range.SetMaximum(1.0)?;
        bar.framework()?.SetMinHeight(f64::from(BAR))?;
        let line = Line::new()?;
        let stack = below(&line, &bar.element()?)?;
        stack.SetSpacing(f64::from(GAP))?;
        Ok(Self { stack, line, bar })
    }
}

fn progress_texts(props: Props<'_>) -> [&str; 2] {
    [props.label(), props.get("detail").unwrap_or_default()]
}

impl Kind for Progress {
    fn element(&self) -> Result<UIElement> {
        self.stack.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(vec![self.bar.element()?])
    }

    fn set(&self, props: Props, _env: &Env) -> Result<()> {
        self.line.set(progress_texts(props))?;
        let value = props.number("value");
        let state = props.get("state");
        self.bar.SetIsIndeterminate(value.is_none())?;
        self.bar.SetShowPaused(state == Some("paused"))?;
        self.bar.SetShowError(state == Some("error"))?;
        let value = value.unwrap_or(0.0).clamp(0.0, 1.0);
        self.bar.cast::<IRangeBase>()?.SetValue(value)
    }

    fn usual(&self, props: Props, _env: &Env, words: Words) -> [f32; 2] {
        let above = above(progress_texts(props), words);
        let gap = if above > 0.0 { GAP } else { 0.0 };
        [WIDTH, above + gap + BAR]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
