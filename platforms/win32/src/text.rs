//! Letters. The engine has laid them out already, with the bytes of fonts that DirectWrite gets, too.

use std::collections::HashMap;
use std::mem::ManuallyDrop;
use std::sync::Arc;

use byo_compositor::engine::{Font, FontId, GlyphRun};
use windows::Win32::Graphics::Direct2D::{ID2D1RenderTarget, ID2D1SolidColorBrush};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, Interface, Result};
use windows_numerics::Vector2;

type Data = Arc<dyn AsRef<[u8]> + Send + Sync>;

pub struct Fonts {
    factory: IDWriteFactory5,
    loader: IDWriteInMemoryFontFileLoader,
    /// By where their bytes are, which stay there as long as we have them
    files: HashMap<(usize, usize), (Data, IDWriteFontFile)>,
    faces: HashMap<FontId, IDWriteFontFace>,
}

/// From this weight on, letters are bold.
const BOLD: f32 = 600.0;

impl Fonts {
    pub fn new() -> Result<Self> {
        // SAFETY: only calls with values that live long enough
        unsafe {
            let factory: IDWriteFactory5 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let loader = factory.CreateInMemoryFontFileLoader()?;
            factory.RegisterFontFileLoader(&loader)?;
            Ok(Self {
                factory,
                loader,
                files: HashMap::new(),
                faces: HashMap::new(),
            })
        }
    }

    pub fn add(&mut self, id: FontId, font: &Font) {
        match self.face(font) {
            Ok(face) => {
                self.faces.insert(id, face);
            }
            Err(e) => eprintln!("DirectWrite can’t use the font {}: {e}", font.family),
        }
    }

    fn face(&mut self, font: &Font) -> Result<IDWriteFontFace> {
        let file = self.file(&font.data)?;
        if !font.axes.is_empty()
            && let Some(face) = self.varied(&file, font)
        {
            return Ok(face);
        }
        let (mut is_supported, mut count) = (BOOL(0), 0);
        let mut kind = DWRITE_FONT_FILE_TYPE_UNKNOWN;
        let mut face_kind = DWRITE_FONT_FACE_TYPE_UNKNOWN;
        // Without axes, letters can at least be made bold.
        let weight = font.axes.iter().find(|(tag, _)| tag == "wght");
        let simulations = match weight {
            Some((_, weight)) if *weight >= BOLD => DWRITE_FONT_SIMULATIONS_BOLD,
            _ => DWRITE_FONT_SIMULATIONS_NONE,
        };
        // SAFETY: all pointers are to values of ours.
        unsafe {
            file.Analyze(
                &mut is_supported,
                &mut kind,
                Some(&mut face_kind),
                &mut count,
            )?;
            self.factory
                .CreateFontFace(face_kind, &[Some(file)], font.index, simulations)
        }
    }

    /// One at a place on its axes. Only Windows since 2017 can do that, and Wine only says that it can.
    fn varied(&self, file: &IDWriteFontFile, font: &Font) -> Option<IDWriteFontFace> {
        let axes: Vec<DWRITE_FONT_AXIS_VALUE> = font
            .axes
            .iter()
            .filter_map(|(tag, value)| {
                let tag: [u8; 4] = tag.as_bytes().try_into().ok()?;
                Some(DWRITE_FONT_AXIS_VALUE {
                    axisTag: DWRITE_FONT_AXIS_TAG(u32::from_le_bytes(tag)),
                    value: *value,
                })
            })
            .collect();
        let factory: IDWriteFactory6 = self.factory.cast().ok()?;
        // SAFETY: the interfaces live as long as these calls.
        unsafe {
            let resource = factory.CreateFontResource(file, font.index).ok()?;
            let face = resource
                .CreateFontFace(DWRITE_FONT_SIMULATIONS_NONE, &axes)
                .ok()?;
            face.HasVariations().as_bool().then(|| face.cast().ok())?
        }
    }

    fn file(&mut self, data: &Data) -> Result<IDWriteFontFile> {
        let bytes: &[u8] = (**data).as_ref();
        let key = (bytes.as_ptr() as usize, bytes.len());
        if let Some((_, file)) = self.files.get(&key) {
            return Ok(file.clone());
        }
        // SAFETY: without an owner, the bytes are copied.
        let file = unsafe {
            self.loader.CreateInMemoryFontFileReference(
                &self.factory,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                None::<&windows::core::IUnknown>,
            )?
        };
        self.files.insert(key, (data.clone(), file.clone()));
        Ok(file)
    }

    /// Draw letters where they are, on their baselines.
    pub fn draw(&self, target: &ID2D1RenderTarget, run: &GlyphRun, brush: &ID2D1SolidColorBrush) {
        let (Some(face), Some(first)) = (self.faces.get(&run.font), run.glyphs.first()) else {
            return;
        };
        let glyphs: Vec<u16> = run.glyphs.iter().map(|g| g.0).collect();
        // Each is where it is, not after the one before it.
        let advances = vec![0.0f32; glyphs.len()];
        let offsets: Vec<DWRITE_GLYPH_OFFSET> = run
            .glyphs
            .iter()
            .map(|(_, x, y)| DWRITE_GLYPH_OFFSET {
                advanceOffset: x - first.1,
                ascenderOffset: first.2 - y,
            })
            .collect();
        let mut all = DWRITE_GLYPH_RUN {
            fontFace: ManuallyDrop::new(Some(face.clone())),
            fontEmSize: run.size,
            glyphCount: glyphs.len() as u32,
            glyphIndices: glyphs.as_ptr(),
            glyphAdvances: advances.as_ptr(),
            glyphOffsets: offsets.as_ptr(),
            isSideways: BOOL(0),
            bidiLevel: 0,
        };
        let origin = Vector2 {
            x: first.1,
            y: first.2,
        };
        // SAFETY: the lists live until the end, and the face is released once.
        unsafe {
            target.DrawGlyphRun(origin, &all, brush, DWRITE_MEASURING_MODE_NATURAL);
            ManuallyDrop::drop(&mut all.fontFace);
        }
    }
}
