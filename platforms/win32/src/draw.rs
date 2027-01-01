//! Draws a window from the back to the front: boxes, text and pictures, with widgets among them

use std::collections::{HashMap, HashSet};
use std::hash::Hash;
use std::mem::ManuallyDrop;
use std::rc::Rc;

use byo_compositor::engine::{
    BoxLook, Element, Gradient, GradientShape, ImageId, ImageLook, Look, Mark, NodeId, Rgba,
    Shadow, Text,
};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

use crate::blur;
use crate::geometry::{Affine, Rounded, nine};
use crate::gpu::{DPI, Gpu, format};
use crate::scene::{Scene, background, is_dark};
use crate::text::Fonts;
use crate::theme::{Piece, Pixels, Theme};
use crate::widgets::{Boxes, Canvas, Widgets};

/// Pictures that a target can draw. They stay as long as something uses them.
#[derive(Default)]
pub struct Cache {
    images: HashMap<(ImageId, [u8; 3]), Kept<ID2D1Bitmap>>,
    shades: HashMap<ShadeKey, Kept<(ID2D1Bitmap, Shape)>>,
    pieces: HashMap<Piece, Kept<ID2D1Bitmap>>,
    brush: Option<ID2D1SolidColorBrush>,
    /// Counts what was drawn
    turn: u64,
}

struct Kept<T> {
    value: T,
    used: u64,
}

/// What hasn't been used for so many turns goes.
const TURNS: u64 = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ShadeKey {
    size: [usize; 2],
    radii: [u32; 4],
    sigma: u32,
    color: [u8; 4],
    /// Where the box is that has to be free, in quarters of a pixel
    hole: Option<([i32; 4], [u32; 4])>,
}

#[derive(Clone, Copy)]
struct Shape {
    size: [f32; 2],
    around: f32,
    corner: f32,
}

fn kept<K: Hash + Eq, T: Clone>(
    all: &mut HashMap<K, Kept<T>>,
    turn: u64,
    key: K,
    make: impl FnOnce() -> Option<T>,
) -> Option<T> {
    if let Some(known) = all.get_mut(&key) {
        known.used = turn;
        return Some(known.value.clone());
    }
    let value = make()?;
    let new = Kept {
        value: value.clone(),
        used: turn,
    };
    all.insert(key, new);
    Some(value)
}

impl Cache {
    /// Once for all that is drawn together
    pub fn next_turn(&mut self) {
        self.turn += 1;
        if self.turn.is_multiple_of(TURNS) {
            let least = self.turn - TURNS;
            self.images.retain(|_, k| k.used >= least);
            self.shades.retain(|_, k| k.used >= least);
            self.pieces.retain(|_, k| k.used >= least);
        }
    }

    pub fn forget(&mut self, image: ImageId) {
        self.images.retain(|(id, _), _| *id != image);
    }

    /// The theme has changed.
    pub fn forget_widgets(&mut self) {
        self.pieces.clear();
    }
}

fn bytes(color: Rgba) -> [u8; 4] {
    color.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8)
}

pub fn color_f([r, g, b, a]: Rgba) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r, g, b, a }
}

fn rect_f([x, y, w, h]: [f32; 4]) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}

fn matrix(to: &Affine) -> Matrix3x2 {
    Matrix3x2 {
        m11: to.m[0],
        m12: to.m[1],
        m21: to.m[2],
        m22: to.m[3],
        m31: to.x,
        m32: to.y,
    }
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { x, y }
}

/// Blue, green, red and alpha, which is multiplied in
fn bitmap(target: &ID2D1RenderTarget, size: [u32; 2], pixels: &[u8]) -> Option<ID2D1Bitmap> {
    let [width, height] = size;
    let length = width as usize * height as usize * 4;
    if length == 0 || pixels.len() < length {
        return None;
    }
    let properties = D2D1_BITMAP_PROPERTIES {
        pixelFormat: format(D2D1_ALPHA_MODE_PREMULTIPLIED),
        dpiX: DPI,
        dpiY: DPI,
    };
    let size = D2D_SIZE_U { width, height };
    // SAFETY: there are as many pixels as it says.
    let made =
        unsafe { target.CreateBitmap(size, Some(pixels.as_ptr().cast()), width * 4, &properties) };
    made.inspect_err(|e| eprintln!("no picture of {width}×{height}: {e}"))
        .ok()
}

/// All that it takes to draw a window
pub struct Painter<'a> {
    pub gpu: &'a Gpu,
    pub scene: &'a Scene,
    pub fonts: &'a Fonts,
    /// What draws widgets. Without it, they are left out, as something else shows them.
    pub native: Option<Native<'a>>,
    /// Boxes whose background is left out, so that one sees what the system has behind the window
    pub clear: Option<&'a HashSet<NodeId>>,
    pub cache: &'a mut Cache,
    pub target: ID2D1RenderTarget,
    pub size: [u32; 2],
    /// How many pixels there are for a logical one
    pub scale: f32,
    /// The color behind what is drawn now. `window` begins with that of the window.
    pub behind: Rgba,
}

/// What it takes to draw widgets as Windows does
pub struct Native<'a> {
    pub theme: &'a Theme,
    pub widgets: &'a mut Widgets,
}

/// What of an element is drawn
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Portion {
    /// All of it, with what is in it
    Whole,
    /// Its own look, without what goes above its children
    Below,
    /// Only what goes above them
    Above,
}

pub const WHITE: Rgba = [1.0; 4];

/// More than any window
const FAR: f32 = 1.0e6;

impl Painter<'_> {
    /// Draw all of a window. `glass` stays free for what Windows draws itself, in pixels.
    pub fn window(&mut self, id: NodeId, glass: Option<[f32; 4]>) -> Result<()> {
        self.cache.next_turn();
        let empty = match &mut self.native {
            Some(native) => {
                native.widgets.begin(id);
                native.theme.window_color()
            }
            None => [0.0; 4],
        };
        self.behind = self.scene.color_of(id).unwrap_or(empty);
        // SAFETY: from here on to `EndDraw`, all is drawn into this target.
        unsafe {
            let target = self.target.clone();
            target.SetDpi(DPI * self.scale, DPI * self.scale);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.BeginDraw();
            target.SetTransform(&Matrix3x2::identity());
            target.Clear(Some(&color_f(empty)));
            if let Some(root) = self.scene.get(id) {
                self.element(root, &Affine::IDENTITY);
            }
            if let Some(glass) = glass {
                target.SetTransform(&Matrix3x2::identity());
                let glass = rect_f(glass.map(|v| v / self.scale));
                target.PushAxisAlignedClip(&glass, D2D1_ANTIALIAS_MODE_ALIASED);
                target.Clear(Some(&D2D1_COLOR_F::default()));
                target.PopAxisAlignedClip();
            }
            target.EndDraw(None, None)
        }
    }

    /// Draw elements into a part of a picture, without `BeginDraw` and `EndDraw`. `area` is where in the picture, in its pixels, and
    /// all that was there goes. Each place is in logical pixels from the corner of that area.
    pub fn parts(&mut self, area: [i32; 4], all: &[(NodeId, Affine, Portion)]) {
        let scene = self.scene;
        let [x, y, w, h] = area.map(|v| v as f32 / self.scale);
        let corner = Affine {
            x,
            y,
            ..Affine::IDENTITY
        };
        // SAFETY: the clip is popped in the same target.
        unsafe {
            let target = self.target.clone();
            target.SetDpi(DPI * self.scale, DPI * self.scale);
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            target.SetTransform(&Matrix3x2::identity());
            target.PushAxisAlignedClip(&rect_f([x, y, w, h]), D2D1_ANTIALIAS_MODE_ALIASED);
            target.Clear(Some(&D2D1_COLOR_F::default()));
            for (id, place, portion) in all {
                let Some(element) = scene.get(*id) else {
                    continue;
                };
                let to = corner.then_inner(place);
                match portion {
                    Portion::Whole => self.element(element, &to),
                    Portion::Below => self.below(element, &to),
                    Portion::Above => self.above(element, &to),
                }
            }
            target.SetTransform(&Matrix3x2::identity());
            target.PopAxisAlignedClip();
        }
    }

    fn element(&mut self, element: &Element, to: &Affine) {
        if element.opacity <= 0.0 {
            return;
        }
        let [_, _, w, h] = element.rect;
        if element.opacity < 1.0 {
            // What is around it, such as a shadow, is part of it.
            let all = [-FAR, -FAR, 2.0 * FAR, 2.0 * FAR];
            self.group(to, all, None, element.opacity, &mut |me| {
                me.content(element, to, [w, h]);
            });
        } else {
            self.content(element, to, [w, h]);
        }
    }

    fn content(&mut self, element: &Element, to: &Affine, [w, h]: [f32; 2]) {
        let behind = self.behind;
        self.below(element, to);
        if let Some(color) = background(&element.look) {
            self.behind = color;
        }
        if !element.children.is_empty() {
            let border = match &element.look {
                Look::Box(look) => look.border,
                _ => [0.0; 4],
            };
            let own = Rounded::new([0.0, 0.0, w, h], element.radii);
            self.children(element, to, &own.inset(border));
        }
        self.behind = behind;
        self.above(element, to);
    }

    /// What an element itself looks like, behind all that is in it
    fn below(&mut self, element: &Element, to: &Affine) {
        self.transform(to);
        let [_, _, w, h] = element.rect;
        match &element.look {
            Look::Nothing => {}
            Look::Box(look) => {
                let own = Rounded::new([0.0, 0.0, w, h], element.radii);
                let is_clear = self.clear.is_some_and(|all| all.contains(&element.id));
                self.boxed(look, &own, to, is_clear);
            }
            Look::Text(text) => self.text(text),
            Look::Widget(widget) if widget.name == "toolbar" => self.bar([w, h]),
            Look::Widget(_) => self.widget(element.id, to, [w, h]),
        }
    }

    fn above(&mut self, element: &Element, to: &Affine) {
        if let Look::Box(look) = &element.look
            && !look.outlines.is_empty()
        {
            self.transform(to);
            let [_, _, w, h] = element.rect;
            let own = Rounded::new([0.0, 0.0, w, h], element.radii);
            for line in &look.outlines {
                let width = line.width;
                let ring = match line.is_inside {
                    true => (own, own.inset([width; 4])),
                    false => (own.inset([-width; 4]), own),
                };
                self.ring(&ring.0, &ring.1, line.color);
            }
        }
    }

    fn children(&mut self, element: &Element, to: &Affine, inner: &Rounded) {
        let scene = self.scene;
        let mut draw = |me: &mut Self| {
            for child in element.children.iter().filter_map(|id| scene.get(*id)) {
                let own = to.then_inner(&Affine::of(child.rect, child.transform));
                me.element(child, &own);
            }
        };
        let [across, down] = element.clips;
        if !across && !down {
            return draw(self);
        }
        let is_round = element.clips_corners && across && down && inner.radius() != Some(0.0);
        let mut rect = inner.rect();
        if !across {
            (rect[0], rect[2]) = (-FAR, 2.0 * FAR);
        }
        if !down {
            (rect[1], rect[3]) = (-FAR, 2.0 * FAR);
        }
        if rect[2] <= 0.0 || rect[3] <= 0.0 {
            return;
        }
        if is_round || !to.is_straight() {
            let mask = self.geometry(&match is_round {
                true => *inner,
                false => Rounded::new(rect, [0.0; 4]),
            });
            return self.group(to, rect, mask, 1.0, &mut draw);
        }
        // SAFETY: each clip is popped in the same target.
        unsafe {
            self.target
                .PushAxisAlignedClip(&rect_f(rect), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
            draw(self);
            self.target.PopAxisAlignedClip();
        }
    }

    fn transform(&self, to: &Affine) {
        // SAFETY: the matrix is copied.
        unsafe { self.target.SetTransform(&matrix(to)) };
    }

    /// Draw several things as one: only where the mask is, and with one opacity.
    fn group(
        &mut self,
        to: &Affine,
        bounds: [f32; 4],
        mask: Option<ID2D1Geometry>,
        opacity: f32,
        draw: &mut dyn FnMut(&mut Self),
    ) {
        self.transform(to);
        if !self.gpu.has_layers {
            return self.group_apart(to, mask, opacity, draw);
        }
        let mut layer = D2D1_LAYER_PARAMETERS {
            contentBounds: rect_f(bounds),
            geometricMask: ManuallyDrop::new(mask),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        // SAFETY: each layer is popped in the same target, which keeps the mask itself.
        unsafe {
            self.target.PushLayer(&layer, None::<&ID2D1Layer>);
            draw(self);
            self.target.PopLayer();
            ManuallyDrop::drop(&mut layer.geometricMask);
        }
    }

    /// The same without layers: draw it into a picture of its own first.
    fn group_apart(
        &mut self,
        to: &Affine,
        mask: Option<ID2D1Geometry>,
        opacity: f32,
        draw: &mut dyn FnMut(&mut Self),
    ) {
        if let Err(e) = self.try_group_apart(to, mask, opacity, draw) {
            eprintln!("Direct2D couldn’t draw a group: {e}");
        }
    }

    fn try_group_apart(
        &mut self,
        to: &Affine,
        mask: Option<ID2D1Geometry>,
        opacity: f32,
        draw: &mut dyn FnMut(&mut Self),
    ) -> Result<()> {
        let none = D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE;
        // SAFETY: only calls with values that live long enough. The picture is only used after `EndDraw`.
        unsafe {
            let part = self
                .target
                .CreateCompatibleRenderTarget(None, None, None, none)?;
            let own = std::mem::replace(&mut self.target, part.cast()?);
            part.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            part.BeginDraw();
            part.Clear(Some(&D2D1_COLOR_F::default()));
            draw(self);
            let drawn = part.EndDraw(None, None);
            self.target = own;
            drawn?;
            let picture = part.GetBitmap()?;
            let Some(back) = to.inverse() else {
                return Ok(());
            };
            let look = D2D1_BRUSH_PROPERTIES {
                opacity,
                transform: matrix(&back),
            };
            let brush = self.target.CreateBitmapBrush(&picture, None, Some(&look))?;
            self.transform(to);
            if let Some(mask) = mask {
                self.target.FillGeometry(&mask, &brush, None::<&ID2D1Brush>);
            } else {
                let [w, h] = self.size.map(|v| v as f32 / self.scale);
                let all = back.bounds([0.0, 0.0, w, h]);
                self.target.FillRectangle(&rect_f(all), &brush);
            }
        }
        Ok(())
    }

    fn brush(&mut self, color: Rgba) -> Option<ID2D1SolidColorBrush> {
        // SAFETY: the color is copied.
        unsafe {
            if let Some(brush) = &self.cache.brush {
                brush.SetColor(&color_f(color));
                return Some(brush.clone());
            }
            let new = self
                .target
                .CreateSolidColorBrush(&color_f(color), None)
                .ok();
            self.cache.brush.clone_from(&new);
            new
        }
    }

    fn fill(&mut self, shape: &Rounded, brush: &ID2D1Brush) {
        if shape.is_empty() {
            return;
        }
        let rect = rect_f(shape.rect());
        // SAFETY: only calls with values that live long enough
        unsafe {
            match shape.radius() {
                Some(0.0) => self.target.FillRectangle(&rect, brush),
                Some(radius) => {
                    let rounded = D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: radius,
                        radiusY: radius,
                    };
                    self.target.FillRoundedRectangle(&rounded, brush);
                }
                None => {
                    if let Some(shape) = self.geometry(shape) {
                        self.target.FillGeometry(&shape, brush, None::<&ID2D1Brush>);
                    }
                }
            }
        }
    }

    fn fill_color(&mut self, shape: &Rounded, color: Rgba) {
        if color[3] > 0.0
            && let Some(brush) = self.brush(color)
        {
            self.fill(shape, &brush);
        }
    }

    /// Several shapes as one. What is in two of them isn't part of it.
    fn path(&self, draw: impl FnOnce(&ID2D1GeometrySink)) -> Option<ID2D1Geometry> {
        // SAFETY: the sink is closed before the path is used.
        let made = unsafe {
            self.gpu.factory.cast::<ID2D1Factory>().and_then(|factory| {
                let path = factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.SetFillMode(D2D1_FILL_MODE_ALTERNATE);
                draw(&sink);
                sink.Close()?;
                path.cast()
            })
        };
        made.inspect_err(|e| eprintln!("Direct2D couldn’t make a shape: {e}"))
            .ok()
    }

    fn geometry(&self, shape: &Rounded) -> Option<ID2D1Geometry> {
        self.path(|sink| outline(sink, shape))
    }

    /// What is between two shapes
    fn ring(&mut self, outer: &Rounded, inner: &Rounded, color: Rgba) {
        if color[3] <= 0.0 || outer.is_empty() {
            return;
        }
        let Some(brush) = self.brush(color) else {
            return;
        };
        let width = inner.edges[0] - outer.edges[0];
        let is_even =
            (0..4).all(|i| ((inner.edges[i] - outer.edges[i]).abs() - width).abs() < 0.01);
        if inner.is_empty() {
            return self.fill(outer, &brush);
        }
        // A corner that is less round than the line is wide has a hard one inside.
        if let Some(radius) = outer
            .radius()
            .filter(|r| is_even && (*r == 0.0 || *r > width))
        {
            let half = width / 2.0;
            let rect = rect_f(outer.inset([half; 4]).rect());
            // SAFETY: only calls with values that live long enough
            unsafe {
                if radius == 0.0 {
                    let none = None::<&ID2D1StrokeStyle>;
                    self.target.DrawRectangle(&rect, &brush, width, none);
                } else {
                    let rounded = D2D1_ROUNDED_RECT {
                        rect,
                        radiusX: radius - half,
                        radiusY: radius - half,
                    };
                    let none = None::<&ID2D1StrokeStyle>;
                    self.target
                        .DrawRoundedRectangle(&rounded, &brush, width, none);
                }
            }
            return;
        }
        let ring = self.path(|sink| {
            outline(sink, outer);
            outline(sink, inner);
        });
        if let Some(ring) = ring {
            // SAFETY: only calls with values that live long enough
            unsafe { self.target.FillGeometry(&ring, &brush, None::<&ID2D1Brush>) };
        }
    }

    fn boxed(&mut self, look: &BoxLook, own: &Rounded, to: &Affine, is_clear: bool) {
        if own.is_empty() {
            return;
        }
        for shadow in look.shadows.iter().rev() {
            self.shadow(shadow, own, is_clear || look.background[3] < 1.0);
        }
        if !is_clear {
            self.fill_color(own, look.background);
        }
        for gradient in &look.gradients {
            if let Some(brush) = self.gradient(gradient) {
                self.fill(own, &brush);
            }
        }
        if let Some(image) = &look.image {
            self.image(image, own, to);
        }
        self.rings(&look.rings, own);
        self.border(look, own, to);
    }

    fn shadow(&mut self, shadow: &Shadow, own: &Rounded, has_hole: bool) {
        let scale = self.scale;
        let shape = own.inset([-shadow.spread; 4]);
        if shape.is_empty() {
            return;
        }
        let [x, y, w, h] = shape.rect().map(|v| v * scale);
        let size = [w, h].map(|v| v.round().max(1.0) as usize);
        let radii = shape.radii.map(|r| r[0] * scale);
        let sigma = shadow.blur / 2.0 * scale;
        let color = bytes(shadow.color);
        let quarter = |v: f32| (v * 4.0).round();
        // The box in its shadow
        let hole = has_hole.then(|| {
            let [bx, by, bw, bh] = own.rect().map(|v| v * scale);
            let at = [bx - x - shadow.x * scale, by - y - shadow.y * scale, bw, bh];
            let radii = own.radii.map(|r| quarter(r[0] * scale) as u32);
            (at.map(|v| quarter(v) as i32), radii)
        });
        let key = ShadeKey {
            size,
            radii: radii.map(|r| quarter(r) as u32),
            sigma: quarter(sigma) as u32,
            color,
            hole,
        };
        // All that look the same share one, however large they are.
        let key = match hole {
            Some(_) => key,
            None => ShadeKey {
                size: size.map(|v| v.min(2 * ((3.0 * sigma).ceil() as usize + most(radii)) + 3)),
                ..key
            },
        };
        let target = self.target.clone();
        let made = kept(&mut self.cache.shades, self.cache.turn, key, || {
            let shade = blur::shade(size, radii, sigma);
            let around = shade.around as f32;
            let (alpha, width) = match hole {
                None => (shade.alpha, shade.width),
                Some((at, radii)) => {
                    let (mut alpha, width) = blur::stretched(&shade, size);
                    let mut at = at.map(|v| v as f32 / 4.0);
                    at[0] += around;
                    at[1] += around;
                    blur::cut_out(&mut alpha, width, at, radii.map(|r| r as f32 / 4.0));
                    (alpha, width)
                }
            };
            let height = alpha.len() / width.max(1);
            let pixels = colored(&alpha, color);
            let made = bitmap(&target, [width as u32, height as u32], &pixels)?;
            let shape = Shape {
                size: [width as f32, height as f32],
                around,
                corner: shade.corner as f32,
            };
            Some((made, shape))
        });
        let Some((picture, shape)) = made else {
            return;
        };
        let around = shape.around;
        let all = [size[0] as f32 + 2.0 * around, size[1] as f32 + 2.0 * around];
        let origin = [x + shadow.x * scale - around, y + shadow.y * scale - around];
        for (from, [px, py, pw, ph]) in nine(shape.size, all, [shape.corner; 2]) {
            let at = [origin[0] + px, origin[1] + py, pw, ph].map(|v| v / scale);
            self.picture(&picture, from, at, 1.0);
        }
    }

    fn picture(&self, picture: &ID2D1Bitmap, from: [f32; 4], at: [f32; 4], opacity: f32) {
        let linear = D2D1_BITMAP_INTERPOLATION_MODE_LINEAR;
        // SAFETY: only calls with values that live long enough
        unsafe {
            self.target.DrawBitmap(
                picture,
                Some(&rect_f(at)),
                opacity,
                linear,
                Some(&rect_f(from)),
            );
        }
    }

    fn gradient(&self, gradient: &Gradient) -> Option<ID2D1Brush> {
        let stops: Vec<D2D1_GRADIENT_STOP> = gradient
            .stops
            .iter()
            .map(|(at, color)| D2D1_GRADIENT_STOP {
                position: *at,
                color: color_f(*color),
            })
            .collect();
        if stops.is_empty() {
            return None;
        }
        let extend = match gradient.repeats {
            true => D2D1_EXTEND_MODE_WRAP,
            false => D2D1_EXTEND_MODE_CLAMP,
        };
        // SAFETY: only calls with values that live long enough
        let made: Result<ID2D1Brush> = unsafe {
            self.target
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, extend)
                .and_then(|stops| match gradient.shape {
                    GradientShape::Linear { from, to } => {
                        let shape = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: point(from[0], from[1]),
                            endPoint: point(to[0], to[1]),
                        };
                        self.target
                            .CreateLinearGradientBrush(&shape, None, &stops)?
                            .cast()
                    }
                    GradientShape::Radial { center, radius } => {
                        let shape = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                            center: point(center[0], center[1]),
                            gradientOriginOffset: point(0.0, 0.0),
                            radiusX: radius[0].max(0.001),
                            radiusY: radius[1].max(0.001),
                        };
                        self.target
                            .CreateRadialGradientBrush(&shape, None, &stops)?
                            .cast()
                    }
                })
        };
        made.inspect_err(|e| eprintln!("Direct2D couldn’t make a gradient: {e}"))
            .ok()
    }

    /// A picture of the engine with a color in it
    fn image_of(&mut self, id: ImageId, tint: Rgba) -> Option<ID2D1Bitmap> {
        let [r, g, b, _] = bytes(tint);
        let picture = self.scene.images.get(&id)?;
        let target = &self.target;
        let turn = self.cache.turn;
        kept(&mut self.cache.images, turn, (id, [r, g, b]), || {
            let part = |a: u8, b: u8| (u32::from(a) * u32::from(b) + 127) / 255;
            let pixels: Vec<u8> = picture
                .pixels
                .chunks_exact(4)
                .flat_map(|p| {
                    let of = |c: u8, tint: u8| part(part(c, tint) as u8, p[3]) as u8;
                    [of(p[2], b), of(p[1], g), of(p[0], r), p[3]]
                })
                .collect();
            bitmap(target, [picture.width, picture.height], &pixels)
        })
    }

    fn image(&mut self, look: &ImageLook, own: &Rounded, to: &Affine) {
        let opacity = look.tint[3];
        let Some(picture) = self.image_of(look.id, look.tint).filter(|_| opacity > 0.0) else {
            return;
        };
        if own.radius() == Some(0.0) {
            for (from, at) in &look.parts {
                self.image_part(&picture, *from, *at, opacity, to);
            }
            return;
        }
        // One that only has round corners doesn't need a group.
        if let [(from, at)] = look.parts[..]
            && at == own.rect()
            && from[2] != 0.0
            && from[3] != 0.0
        {
            let (sx, sy) = (at[2] / from[2], at[3] / from[3]);
            let place = Affine {
                m: [sx, 0.0, 0.0, sy],
                x: at[0] - from[0] * sx,
                y: at[1] - from[1] * sy,
            };
            let properties = D2D1_BRUSH_PROPERTIES {
                opacity,
                transform: matrix(&place),
            };
            let smooth = D2D1_BITMAP_BRUSH_PROPERTIES {
                extendModeX: D2D1_EXTEND_MODE_CLAMP,
                extendModeY: D2D1_EXTEND_MODE_CLAMP,
                interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
            };
            // SAFETY: both structures live as long as the call.
            let brush = unsafe {
                self.target
                    .CreateBitmapBrush(&picture, Some(&smooth), Some(&properties))
            };
            if let Ok(brush) = brush {
                self.fill(own, &brush);
            }
            return;
        }
        let mask = self.geometry(own);
        self.group(to, own.rect(), mask, 1.0, &mut |me| {
            me.transform(to);
            for (from, at) in &look.parts {
                me.image_part(&picture, *from, *at, opacity, to);
            }
        });
        self.transform(to);
    }

    /// `from` can go backwards, for a picture that is turned over.
    fn image_part(
        &self,
        picture: &ID2D1Bitmap,
        from: [f32; 4],
        at: [f32; 4],
        opacity: f32,
        to: &Affine,
    ) {
        let [mut fx, mut fy, mut fw, mut fh] = from;
        let flip = [fw < 0.0, fh < 0.0];
        if flip == [false; 2] {
            return self.scaled(picture, from, at, opacity);
        }
        if flip[0] {
            (fx, fw) = (fx + fw, -fw);
        }
        if flip[1] {
            (fy, fh) = (fy + fh, -fh);
        }
        let sign = flip.map(|f| if f { -1.0 } else { 1.0 });
        let over = Affine::of(at, Some([sign[0], 0.0, 0.0, sign[1]]));
        self.transform(&to.then_inner(&over));
        self.scaled(picture, [fx, fy, fw, fh], [0.0, 0.0, at[2], at[3]], opacity);
        self.transform(to);
    }

    /// What gets much smaller needs more than the four closest pixels.
    fn scaled(&self, picture: &ID2D1Bitmap, from: [f32; 4], at: [f32; 4], opacity: f32) {
        let is_small = at[2] * self.scale * 2.0 < from[2] || at[3] * self.scale * 2.0 < from[3];
        if is_small
            && self.gpu.has_layers
            && let Ok(context) = self.target.cast::<ID2D1DeviceContext>()
        {
            let best = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
            let (at, from) = (rect_f(at), rect_f(from));
            // SAFETY: both rectangles live as long as the call.
            unsafe { context.DrawBitmap(picture, Some(&at), opacity, best, Some(&from), None) };
            return;
        }
        self.picture(picture, from, at, opacity);
    }

    /// Hard lines, each inside of the one before it
    fn rings(&mut self, rings: &[(Rgba, Rgba, bool)], own: &Rounded) {
        let line = self.scale.round().max(1.0) / self.scale;
        let mut outer = *own;
        for (start, end, is_dotted) in rings {
            let inner = outer.inset([line; 4]);
            if outer.is_empty() || inner.is_empty() {
                break;
            }
            if *is_dotted {
                self.dots(&outer, line, *start);
            } else if start == end {
                self.ring(&outer, &inner, *start);
            } else {
                let [left, top, right, bottom] = outer.edges;
                // The bottom and right have the corners that both could have.
                let parts = [
                    ([left, top, right - left - line, line], start),
                    ([left, top + line, line, bottom - top - 2.0 * line], start),
                    ([left, bottom - line, right - left, line], end),
                    ([right - line, top, line, bottom - top - line], end),
                ];
                for (rect, color) in parts {
                    self.fill_color(&Rounded::new(rect, [0.0; 4]), *color);
                }
            }
            outer = inner;
        }
    }

    /// Every other pixel of a line
    fn dots(&mut self, outer: &Rounded, line: f32, color: Rgba) {
        let [left, top, right, bottom] = outer.edges;
        let count = |length: f32| (length / line).round() as i32;
        let (across, down) = (count(right - left), count(bottom - top));
        let Some(brush) = self.brush(color).filter(|_| color[3] > 0.0) else {
            return;
        };
        let dot = |x: i32, y: i32| {
            if (x + y) % 2 == 0 {
                let at = [left + x as f32 * line, top + y as f32 * line, line, line];
                // SAFETY: only calls with values that live long enough
                unsafe { self.target.FillRectangle(&rect_f(at), &brush) };
            }
        };
        for x in 0..across {
            dot(x, 0);
            dot(x, down - 1);
        }
        for y in 1..down - 1 {
            dot(0, y);
            dot(across - 1, y);
        }
    }

    fn border(&mut self, look: &BoxLook, own: &Rounded, to: &Affine) {
        let (widths, colors) = (look.border, look.border_colors);
        let mut shown = (0..4).filter(|i| widths[*i] > 0.0);
        let Some(first) = shown.next() else {
            return;
        };
        let inner = own.inset(widths);
        if shown.all(|i| colors[i] == colors[first]) {
            return self.ring(own, &inner, colors[first]);
        }
        let ([l, t, r, b], [il, it, ir, ib]) = (own.edges, inner.edges);
        // Each side ends where it meets the next one.
        let sides = [
            [(l, t), (r, t), (ir, it), (il, it)],
            [(r, t), (r, b), (ir, ib), (ir, it)],
            [(r, b), (l, b), (il, ib), (ir, ib)],
            [(l, b), (l, t), (il, it), (il, ib)],
        ];
        let is_round = own.radius() != Some(0.0);
        for (i, side) in sides.into_iter().enumerate() {
            if widths[i] <= 0.0 || colors[i][3] <= 0.0 {
                continue;
            }
            // SAFETY: only calls between those of the figure
            let shape = self.path(|sink| unsafe {
                sink.BeginFigure(point(side[0].0, side[0].1), D2D1_FIGURE_BEGIN_FILLED);
                let more = [1, 2, 3].map(|i: usize| point(side[i].0, side[i].1));
                sink.AddLines(&more);
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            });
            let Some(shape) = shape else {
                continue;
            };
            if is_round {
                let color = colors[i];
                self.group(to, own.rect(), Some(shape), 1.0, &mut |me| {
                    me.transform(to);
                    me.ring(own, &inner, color);
                });
                self.transform(to);
            } else if let Some(brush) = self.brush(colors[i]) {
                // SAFETY: only calls with values that live long enough
                unsafe {
                    self.target
                        .FillGeometry(&shape, &brush, None::<&ID2D1Brush>);
                }
            }
        }
    }

    fn marks(&mut self, marks: &[Mark]) {
        for mark in marks {
            self.fill_color(&Rounded::new(mark.rect, [mark.radius; 4]), mark.color);
        }
    }

    fn text(&mut self, text: &Text) {
        self.marks(&text.below);
        if let Some(([x, y], color)) = text.shadow {
            for run in &text.runs {
                let mut run = run.clone();
                for glyph in &mut run.glyphs {
                    glyph.1 += x;
                    glyph.2 += y;
                }
                if let Some(brush) = self.brush(color) {
                    self.fonts.draw(&self.target, &run, &brush);
                }
            }
        }
        for run in &text.runs {
            if let Some(brush) = self.brush(run.color) {
                self.fonts.draw(&self.target, run, &brush);
            }
        }
        for (id, from, at) in &text.pictures {
            if let Some(picture) = self.image_of(*id, WHITE) {
                self.picture(&picture, *from, *at, 1.0);
            }
        }
        self.marks(&text.above);
    }

    /// The background of a toolbar, with a line below it
    fn bar(&mut self, [w, h]: [f32; 2]) {
        let Some(native) = &self.native else {
            return;
        };
        let said = native.widgets.is_dark;
        let (color, line) = Theme::bar(said.unwrap_or_else(|| is_dark(self.behind)));
        let width = self.scale.round().max(1.0) / self.scale;
        self.fill_color(&Rounded::new([0.0, 0.0, w, h], [0.0; 4]), color);
        self.fill_color(&Rounded::new([0.0, h - width, w, width], [0.0; 4]), line);
        self.behind = color;
    }

    /// Where there is space in a widget for what it draws
    fn boxes(&self, id: NodeId) -> Boxes {
        let place = |element: &Element| {
            let [x, y, w, h] = element.rect;
            let px = |v: f32| (v * self.scale).round() as i32;
            let (left, top) = (px(x), px(y));
            [left, top, px(x + w) - left, px(y + h) - top]
        };
        // The app can have something of its own there instead.
        let free = |name: &str| {
            let slot = self.scene.slot(id, name);
            slot.filter(|e| e.children.is_empty()).map(place)
        };
        Boxes {
            start: free("start"),
            label: free("label"),
        }
    }

    /// Widgets are drawn by Windows, in whole pixels.
    fn widget(&mut self, id: NodeId, to: &Affine, size: [f32; 2]) {
        let boxes = self.boxes(id);
        let (Some(widget), Some(native)) = (self.scene.widget(id), &mut self.native) else {
            return;
        };
        let theme = native.theme;
        let scale = self.scale;
        let mut at = *to;
        if to.is_plain() {
            at.x = (to.x * scale).round() / scale;
            at.y = (to.y * scale).round() / scale;
        }
        let size = size.map(|v| (v * scale).round() as i32);
        let canvas = Canvas {
            size,
            scale,
            behind: self.behind,
            theme,
            boxes,
        };
        let placed = native.widgets.draw(id, widget, &canvas);
        self.transform(&at);
        for part in placed {
            let picture = match &part.fade {
                // It is only like this for one frame.
                Some((before, by)) => {
                    let pixels = theme.pixels(&part.piece);
                    let mixed = theme.pixels(before).mixed(&pixels, *by);
                    self.pixels(&mixed)
                }
                None => {
                    let target = self.target.clone();
                    let turn = self.cache.turn;
                    kept(&mut self.cache.pieces, turn, part.piece.clone(), || {
                        let pixels: Rc<Pixels> = theme.pixels(&part.piece);
                        bitmap(&target, pixels.size(), &pixels.data)
                    })
                }
            };
            let Some(picture) = picture else {
                continue;
            };
            let [w, h] = [part.piece.width, part.piece.height].map(|v| v as f32);
            let place = [part.x as f32, part.y as f32, w, h].map(|v| v / scale);
            self.picture(&picture, [0.0, 0.0, w, h], place, 1.0);
        }
        self.transform(to);
    }

    fn pixels(&self, pixels: &Pixels) -> Option<ID2D1Bitmap> {
        bitmap(&self.target, pixels.size(), &pixels.data)
    }
}

fn most(radii: [f32; 4]) -> usize {
    radii.into_iter().fold(0.0, f32::max).ceil() as usize
}

/// A color that is only there as much as `alpha` says
fn colored(alpha: &[f32], [r, g, b, a]: [u8; 4]) -> Vec<u8> {
    let color = [b, g, r, 255].map(|c| f32::from(c) / 255.0 * f32::from(a));
    let pixel = |part: &f32| color.map(|c| (c * part).round() as u8);
    alpha.iter().flat_map(pixel).collect()
}

/// Around a shape with round corners, clockwise
fn outline(sink: &ID2D1GeometrySink, shape: &Rounded) {
    let [left, top, right, bottom] = shape.edges;
    let [tl, tr, br, bl] = shape.radii;
    let corner = |to: Vector2, [w, h]: [f32; 2]| {
        if w <= 0.0 || h <= 0.0 {
            return;
        }
        let arc = D2D1_ARC_SEGMENT {
            point: to,
            size: D2D_SIZE_F {
                width: w,
                height: h,
            },
            rotationAngle: 0.0,
            sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
            arcSize: D2D1_ARC_SIZE_SMALL,
        };
        // SAFETY: the structure lives as long as the call.
        unsafe { sink.AddArc(&arc) };
    };
    // SAFETY: only calls between those of the figure
    unsafe {
        sink.BeginFigure(point(left + tl[0], top), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddLine(point(right - tr[0], top));
        corner(point(right, top + tr[1]), tr);
        sink.AddLine(point(right, bottom - br[1]));
        corner(point(right - br[0], bottom), br);
        sink.AddLine(point(left + bl[0], bottom));
        corner(point(left, bottom - bl[1]), bl);
        sink.AddLine(point(left, top + tl[1]));
        corner(point(left + tl[0], top), tl);
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
    }
}
