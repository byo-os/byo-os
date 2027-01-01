//! What is drawn of a run, as an element of XAML between others

use std::collections::HashMap;

use byo_winui_bindings::*;
use windows_core::{Interface, Result};
use windows_numerics::{Vector2, Vector3};

use crate::ink::{Ink, Subject};
use crate::look::Changed;
use crate::plan::{Frame, Rect, Run};
use crate::tiles::{self, Drawn, Pixels};
use crate::xaml::{Xaml, canvas, nothing};

struct Tile {
    place: Pixels,
    surface: CompositionDrawingSurface,
    sprite: SpriteVisual,
}

pub struct Sheet {
    pub host: Canvas,
    /// What all tiles are in
    holder: ContainerVisual,
    drawn: Option<Drawn>,
    tiles: HashMap<tiles::Key, Tile>,
    at: Option<[f32; 2]>,
    plates: Vec<Rect>,
}

impl Sheet {
    pub fn new(ink: &Ink) -> Result<Self> {
        let host = canvas()?;
        host.ui()?.SetIsHitTestVisible(false)?;
        let holder = ink.compositor.CreateContainerVisual()?;
        ElementCompositionPreview::SetElementChildVisual(
            &host.element()?,
            &holder.cast::<Visual>()?,
        )?;
        Ok(Self {
            host,
            holder,
            drawn: None,
            tiles: HashMap::new(),
            at: None,
            plates: Vec::new(),
        })
    }

    /// Whether this was the picture of some of these before
    pub fn is_of(&self, run: &Run) -> bool {
        match &self.drawn {
            Some(drawn) => {
                drawn.has_any(&run.items) || drawn.items.is_empty() && run.items.is_empty()
            }
            None => false,
        }
    }

    /// Show a run, which is in `frame`. `visible` is what one can see there.
    pub fn show(
        &mut self,
        run: &Run,
        frame: &Frame,
        visible: Rect,
        ink: &mut Ink,
        subject: &Subject,
        changed: &Changed,
    ) -> Result<()> {
        if self.plates != run.plates {
            self.plates.clone_from(&run.plates);
            self.put_plates()?;
        }
        if self.drawn.is_none() && !self.tiles.is_empty() {
            // Something went wrong in the middle of it.
            self.lose()?;
        }
        let next = tiles::next(
            self.drawn.as_ref(),
            &run.items,
            &frame.to_window,
            visible,
            subject.scale,
            &|item| changed.has(item),
        );
        // If something doesn't work, all of it is new the next time.
        self.drawn = None;
        let children = self.holder.Children()?;
        for key in next.gone {
            if let Some(tile) = self.tiles.remove(&key) {
                children.Remove(&tile.sprite.cast::<Visual>()?)?;
            }
        }
        for key in next.draw {
            let Some(place) = next.drawn.tiles.get(&key).copied() else {
                continue;
            };
            let [x, y, width, height] = place;
            let size = [width, height];
            let old = self.tiles.remove(&key);
            let tile = match old {
                Some(tile) if tile.place[2..] == size => Tile { place, ..tile },
                old => {
                    if let Some(old) = old {
                        children.Remove(&old.sprite.cast::<Visual>()?)?;
                    }
                    let surface = ink.surface(size)?;
                    let sprite = ink.sprite(&surface)?;
                    children.InsertAtTop(&sprite.cast::<Visual>()?)?;
                    Tile {
                        place,
                        surface,
                        sprite,
                    }
                }
            };
            let px = |v: i32| v as f32 / subject.scale;
            let visual = tile.sprite.visual()?;
            visual.SetOffset(Vector3 {
                x: px(x),
                y: px(y),
                z: 0.0,
            })?;
            visual.SetSize(Vector2 {
                x: px(width),
                y: px(height),
            })?;
            ink.draw(&tile.surface, size, subject, &next.drawn.inside(place))?;
            self.tiles.insert(key, tile);
        }
        if self.at != Some(next.at) {
            let [x, y] = next.at;
            self.holder.visual()?.SetOffset(Vector3 { x, y, z: 0.0 })?;
            self.at = Some(next.at);
        }
        self.drawn = Some(next.drawn);
        Ok(())
    }

    /// All pictures are gone.
    pub fn lose(&mut self) -> Result<()> {
        self.drawn = None;
        self.tiles.clear();
        self.holder.Children()?.RemoveAll()
    }

    fn put_plates(&self) -> Result<()> {
        let children = self.host.children()?;
        children.Clear()?;
        for [x, y, w, h] in &self.plates {
            let plate = canvas()?;
            plate.cast::<IPanel>()?.SetBackground(&nothing()?)?;
            let size = plate.framework()?;
            size.SetWidth(f64::from(*w))?;
            size.SetHeight(f64::from(*h))?;
            let element = plate.element()?;
            Canvas::SetLeft(&element, f64::from(*x))?;
            Canvas::SetTop(&element, f64::from(*y))?;
            children.Append(&element)?;
        }
        self.host.ui()?.SetIsHitTestVisible(!self.plates.is_empty())
    }
}
