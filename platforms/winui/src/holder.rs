//! What the content of a window is in: a title and a menu bar can be above it, and menus open next to something in it.

use byo_compositor::engine::NodeId;
use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use crate::access::Area;
use crate::title::Title;
use crate::writer::Writer;
use crate::xaml::{Xaml, brush, edges};

/// The height of a `MenuBar`, as its own style has it
pub const BAR: f32 = 40.0;

pub struct Holder {
    pub grid: Grid,
    pub title: Title,
    /// Menus open next to this. Nobody sees it.
    anchor: Border,
    /// What takes text from Windows
    pub writer: Writer,
    bar: Option<MenuBar>,
    /// On top of the title and the menu bar while a dialog in the content has to be answered first
    shade: Border,
}

/// As much as `window-scrim` in `look.toml`, which is on the content
const SHADE: Color = Color {
    a: 0x4d,
    r: 0,
    g: 0,
    b: 0,
};

impl Holder {
    pub fn new(root: &Canvas, window: NodeId) -> Result<Self> {
        // It says what is in all of it.
        let grid = Grid::compose(Area(window))?;
        let rows = grid.RowDefinitions()?;
        for grid_unit_type in [GridUnitType::Auto, GridUnitType::Auto, GridUnitType::Star] {
            let row = RowDefinition::new()?;
            row.SetHeight(GridLength {
                value: 1.0,
                grid_unit_type,
            })?;
            rows.Append(&row)?;
        }
        let anchor = Border::new()?;
        anchor.ui()?.SetIsHitTestVisible(false)?;
        let place = anchor.framework()?;
        place.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        place.SetVerticalAlignment(VerticalAlignment::Top)?;
        let writer = Writer::new(window)?;
        let children = grid.children()?;
        for child in [anchor.element()?, writer.element()?, root.element()?] {
            Grid::SetRow(&child.cast::<FrameworkElement>()?, 2)?;
            children.Append(&child)?;
        }
        let title = Title::new()?;
        children.Append(&title.row.element()?)?;
        let shade = Border::new()?;
        shade.SetBackground(&brush(SHADE)?)?;
        Grid::SetRowSpan(&shade.cast::<FrameworkElement>()?, 2)?;
        // Also above the menu bar, which comes later
        Canvas::SetZIndex(&shade.element()?, 1)?;
        children.Append(&shade.element()?)?;
        Ok(Self {
            grid,
            title,
            anchor,
            writer,
            bar: None,
            shade,
        })
    }

    /// What screen readers have before the content
    pub fn above(&self) -> Result<Vec<UIElement>> {
        let bar = self.bar.iter().map(Xaml::element);
        std::iter::once(self.title.row.element())
            .chain(bar)
            .collect()
    }

    pub fn has_bar(&self) -> bool {
        self.bar.is_some()
    }

    pub fn set_bar(&mut self, bar: Option<&MenuBar>) -> Result<()> {
        let children = self.grid.children()?;
        if let Some(old) = self.bar.take() {
            let mut at = 0;
            if children.IndexOf(&old.element()?, &mut at)? {
                children.RemoveAt(at)?;
            }
        }
        if let Some(bar) = bar {
            bar.framework()?.SetHeight(f64::from(BAR))?;
            Grid::SetRow(&bar.cast::<FrameworkElement>()?, 1)?;
            // It is the last one, so that nothing of the content is on top of it.
            children.Append(&bar.element()?)?;
            self.bar = Some(bar.clone());
        }
        Ok(())
    }

    /// Show what there is above the content. Windows that fill the screen have none of it.
    pub fn show(&self, has_title: bool, has_bar: bool, is_waiting: bool) -> Result<()> {
        let visibility = |is_shown: bool| match is_shown {
            true => Visibility::Visible,
            false => Visibility::Collapsed,
        };
        let title = self.title.row.ui()?;
        title.SetVisibility(visibility(has_title))?;
        self.shade.ui()?.SetVisibility(visibility(is_waiting))?;
        match &self.bar {
            Some(bar) => bar.ui()?.SetVisibility(visibility(has_bar)),
            None => Ok(()),
        }
    }

    /// Whether a menu of the bar is open. XAML says so here before anybody hears of it.
    pub fn has_open_menu(&self) -> Result<bool> {
        let Some(bar) = &self.bar else {
            return Ok(false);
        };
        let popups = VisualTreeHelper::GetOpenPopupsForXamlRoot(&bar.ui()?.XamlRoot()?)?;
        let is_menu = |popup: Popup| popup.Child()?.cast::<MenuFlyoutPresenter>();
        Ok(popups.into_iter().any(|popup| is_menu(popup).is_ok()))
    }

    /// What a menu next to this (`x y width height` in the content) opens at
    pub fn anchor(&self, [x, y, width, height]: [f32; 4]) -> Result<FrameworkElement> {
        let place = self.anchor.framework()?;
        place.SetMargin(edges([f64::from(x), f64::from(y), 0.0, 0.0]))?;
        place.SetWidth(f64::from(width.max(0.0)))?;
        place.SetHeight(f64::from(height.max(0.0)))?;
        // The menu asks where it is right now.
        self.anchor.ui()?.UpdateLayout()?;
        self.anchor.cast()
    }
}
