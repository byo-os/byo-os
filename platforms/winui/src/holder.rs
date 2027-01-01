//! What the content of a window is in: a menu bar can be above it, and menus open next to something in it.

use byo_compositor::engine::NodeId;
use byo_winui_bindings::*;
use windows_core::{Interface, Result};

use crate::writer::Writer;
use crate::xaml::{Xaml, edges};

/// The height of a `MenuBar`, as its own style has it
pub const BAR: f32 = 40.0;

pub struct Holder {
    pub grid: Grid,
    /// Menus open next to this. Nobody sees it.
    anchor: Border,
    /// What takes text from Windows
    pub writer: Writer,
    bar: Option<MenuBar>,
}

impl Holder {
    pub fn new(root: &Canvas, window: NodeId) -> Result<Self> {
        let grid = Grid::new()?;
        let rows = grid.RowDefinitions()?;
        for (value, grid_unit_type) in [(1.0, GridUnitType::Auto), (1.0, GridUnitType::Star)] {
            let row = RowDefinition::new()?;
            row.SetHeight(GridLength {
                value,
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
            Grid::SetRow(&child.cast::<FrameworkElement>()?, 1)?;
            children.Append(&child)?;
        }
        Ok(Self {
            grid,
            anchor,
            writer,
            bar: None,
        })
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
            // It is the last one, so that nothing of the content is on top of it.
            children.Append(&bar.element()?)?;
            self.bar = Some(bar.clone());
        }
        Ok(())
    }

    /// Windows that fill the screen show none.
    pub fn show_bar(&self, is_shown: bool) -> Result<()> {
        let Some(bar) = &self.bar else {
            return Ok(());
        };
        bar.ui()?.SetVisibility(match is_shown {
            true => Visibility::Visible,
            false => Visibility::Collapsed,
        })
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
