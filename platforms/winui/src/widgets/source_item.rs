//! `source-item`: a row of a sidebar. `NavigationViewItem` only shows which one is chosen in a `NavigationView`, which wants to have all
//! of the page, so this is put together from the same parts. Our layout has boxes in it for the symbol and the texts.

use std::cell::Cell;

use byo_host_win32::widgets::{Props, can_close};
use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use super::range::{column, words};
use super::{Boxes, Env, Kind, Words, button, colors};
use crate::values::{Back, Row};
use crate::xaml::{OrSay, Xaml, brush, corners, edges};

const HEIGHT: f32 = 32.0;
const RADIUS: f64 = 4.0;
/// The bar at the start of the one that is chosen
const MARK: [f64; 2] = [3.0, 16.0];
const GAP: f64 = 8.0;
const DETAIL: f64 = 12.0;
/// As in `InfoBadge`
const BADGE: f64 = 16.0;
const BADGE_TEXT: f64 = 11.0;
const BOLD: u16 = 600;
const ARROW: f32 = 12.0;
const OPEN: &str = "\u{e70d}";
const CLOSED: &str = "\u{e76c}";

pub struct SourceItem {
    grid: Grid,
    back: Border,
    mark: Border,
    start: Border,
    icon: FontIcon,
    label: Grid,
    name: TextBlock,
    detail: TextBlock,
    arrow: FontIcon,
    count: TextBlock,
    badge: Border,
    badge_text: TextBlock,
    row: Cell<Row>,
    shown: Cell<Option<Back>>,
    /// Whether there is a symbol, and whether there are words
    has: Cell<[bool; 2]>,
    is_dark: bool,
}

fn show(element: &impl Xaml, is_shown: bool) -> Result<()> {
    element.ui()?.SetVisibility(match is_shown {
        true => Visibility::Visible,
        false => Visibility::Collapsed,
    })
}

fn block(color: Color, radius: f64) -> Result<Border> {
    let border = Border::new()?;
    border.SetBackground(&brush(color)?)?;
    border.SetCornerRadius(corners(radius))?;
    Ok(border)
}

fn small(size: f64, color: Color) -> Result<TextBlock> {
    let text = words()?;
    text.SetFontSize(size)?;
    text.SetForeground(&brush(color)?)?;
    Ok(text)
}

impl SourceItem {
    pub fn new(env: &Env) -> Result<Self> {
        let is_dark = env.is_dark;
        let [_, faint, _] = colors::ink(is_dark);
        let accent = colors::solid(env.accent);
        let grid = Grid::new()?;
        let back = block(Color::default(), RADIUS)?;
        back.framework()?.SetMargin(edges([0.0, 1.0, 0.0, 1.0]))?;
        let mark = block(accent, MARK[0] / 2.0)?;
        let framework = mark.framework()?;
        framework.SetWidth(MARK[0])?;
        framework.SetHeight(MARK[1])?;
        framework.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        framework.SetVerticalAlignment(VerticalAlignment::Center)?;
        let start = Border::new()?;
        let icon = FontIcon::new()?;
        icon.SetFontSize(f64::from(button::ICON))?;
        start.SetChild(&icon.element()?)?;

        // The name with an arrow after it, and what is at the end
        let label = Grid::new()?;
        label.SetColumnSpacing(GAP)?;
        let columns = label.ColumnDefinitions()?;
        columns.Append(&column(GridUnitType::Star)?)?;
        columns.Append(&column(GridUnitType::Auto)?)?;
        columns.Append(&column(GridUnitType::Auto)?)?;
        let first = StackPanel::new()?;
        first.SetOrientation(Orientation::Horizontal)?;
        first.SetSpacing(GAP)?;
        let texts = StackPanel::new()?;
        texts
            .framework()?
            .SetVerticalAlignment(VerticalAlignment::Center)?;
        let (name, detail) = (words()?, small(DETAIL, faint)?);
        texts.children()?.Append(&name.element()?)?;
        texts.children()?.Append(&detail.element()?)?;
        let arrow = FontIcon::new()?;
        arrow.SetFontSize(f64::from(ARROW))?;
        first.children()?.Append(&texts.element()?)?;
        first.children()?.Append(&arrow.element()?)?;
        let count = small(DETAIL, faint)?;
        let badge = block(accent, BADGE / 2.0)?;
        badge.SetPadding(edges([4.0, 0.0, 4.0, 0.0]))?;
        let framework = badge.framework()?;
        framework.SetMinWidth(BADGE)?;
        framework.SetHeight(BADGE)?;
        framework.SetVerticalAlignment(VerticalAlignment::Center)?;
        let badge_text = small(BADGE_TEXT, colors::on_accent(is_dark))?;
        badge_text
            .framework()?
            .SetHorizontalAlignment(HorizontalAlignment::Center)?;
        badge.SetChild(&badge_text.element()?)?;
        for (i, part) in [first.element()?, count.element()?, badge.element()?]
            .iter()
            .enumerate()
        {
            Grid::SetColumn(&part.cast::<FrameworkElement>()?, i as i32)?;
            label.children()?.Append(part)?;
        }

        for part in [&start.framework()?, &label.framework()?] {
            part.SetHorizontalAlignment(HorizontalAlignment::Left)?;
            part.SetVerticalAlignment(VerticalAlignment::Top)?;
        }
        for part in [
            back.element()?,
            mark.element()?,
            start.element()?,
            label.element()?,
        ] {
            grid.children()?.Append(&part)?;
        }
        Ok(Self {
            grid,
            back,
            mark,
            start,
            icon,
            label,
            name,
            detail,
            arrow,
            count,
            badge,
            badge_text,
            row: Cell::default(),
            shown: Cell::new(None),
            has: Cell::default(),
            is_dark,
        })
    }

    fn color(&self) -> Result<()> {
        let back = self.row.get().back();
        if self.shown.replace(Some(back)) == Some(back) {
            return Ok(());
        }
        let color = match back {
            Back::Nothing => Color::default(),
            Back::Faint => colors::faint_tone(self.is_dark),
            Back::Clear => colors::clear_tone(self.is_dark),
        };
        self.back.SetBackground(&brush(color)?)
    }

    fn lay_out(&self, boxes: &Boxes) -> Result<()> {
        let [has_icon, has_label] = self.has.get();
        let parts = [
            (self.start.element()?, boxes.start, has_icon),
            (self.label.element()?, boxes.label, has_label),
        ];
        for (part, space, is_wanted) in parts {
            let space = space.filter(|[_, _, w, h]| is_wanted && *w > 0.0 && *h > 0.0);
            show(&part, space.is_some())?;
            if let Some([x, y, w, h]) = space.map(|space| space.map(f64::from)) {
                let framework = part.framework()?;
                framework.SetMargin(edges([x, y, 0.0, 0.0]))?;
                framework.SetWidth(w)?;
                framework.SetHeight(h)?;
            }
        }
        // So that the name is cut off before the arrow
        if let Some([_, _, width, _]) = boxes.label {
            let arrow = match self.arrow.ui()?.Visibility()? {
                Visibility::Visible => f64::from(ARROW) + GAP,
                _ => 0.0,
            };
            let most = (f64::from(width) - arrow - self.end_width()?).max(0.0);
            self.name.framework()?.SetMaxWidth(most)?;
            self.detail.framework()?.SetMaxWidth(most)?;
        }
        Ok(())
    }

    /// How much space the count and the badge take
    fn end_width(&self) -> Result<f64> {
        let mut width = 2.0 * GAP;
        for part in [self.count.ui()?, self.badge.ui()?] {
            part.Measure(Size {
                width: f32::INFINITY,
                height: f32::INFINITY,
            })?;
            width += f64::from(part.DesiredSize()?.width);
        }
        Ok(width)
    }
}

/// Set a text, which only takes space if there is one.
fn set_text(block: &TextBlock, around: &impl Xaml, text: Option<&str>) -> Result<()> {
    let text = text.unwrap_or_default();
    block.SetText(text)?;
    show(around, !text.is_empty())
}

impl Kind for SourceItem {
    fn element(&self) -> Result<UIElement> {
        self.grid.element()
    }

    fn controls(&self) -> Result<Vec<UIElement>> {
        Ok(Vec::new())
    }

    fn set(&self, props: Props, env: &Env) -> Result<()> {
        let is_heading = props.has("heading");
        let can_close = can_close(props);
        let is_disabled = props.has("disabled");
        let is_edited = props.has("editing");
        let is_selected = props.has("selected") && !is_edited && !is_heading;
        self.row.set(Row {
            is_useful: !is_disabled && (!is_heading || can_close),
            is_selected,
            is_highlighted: props.has("highlighted"),
            is_hovered: self.row.get().is_hovered,
        });
        self.color()?;
        show(&self.mark, is_selected)?;

        let sign = props.get("icon").and_then(|icon| env.theme.sign(icon, 96));
        // One of ours is there instead.
        let sign = sign.filter(|_| !props.has("drawn-icon"));
        if let Some(sign) = sign {
            self.icon.SetGlyph(&sign.to_string())?;
            self.icon
                .SetMirroredWhenRightToLeft(props.has("mirrored-icon"))?;
        }
        let [ink, _, weak] = colors::ink(self.is_dark);
        let ink = brush(if is_disabled { weak } else { ink })?;
        self.icon.cast::<IIconElement>()?.SetForeground(&ink)?;
        self.name.SetForeground(&ink)?;
        self.name.SetFontWeight(FontWeight {
            weight: if is_heading { BOLD } else { 400 },
        })?;
        self.name.SetText(props.label())?;
        let more = |name: &str| props.get(name).filter(|_| !is_heading);
        set_text(&self.detail, &self.detail, more("detail"))?;
        set_text(&self.count, &self.count, more("count"))?;
        set_text(&self.badge_text, &self.badge, more("badge"))?;
        show(&self.arrow, can_close)?;
        self.arrow.SetGlyph(match props.has("collapsed") {
            true => CLOSED,
            false => OPEN,
        })?;
        self.has.set([sign.is_some(), !is_edited]);
        Ok(())
    }

    fn place(&self, boxes: &Boxes) {
        self.lay_out(boxes).or_say("lay out a row");
    }

    fn hover(&self, is_over: bool) -> Result<()> {
        self.row.set(Row {
            is_hovered: is_over,
            ..self.row.get()
        });
        self.color()
    }

    /// Its width is up to the list, and its height is in its classes.
    fn usual(&self, _props: Props, _env: &Env, _words: Words) -> [f32; 2] {
        [0.0, HEIGHT]
    }

    fn is_measured(&self) -> bool {
        false
    }
}
