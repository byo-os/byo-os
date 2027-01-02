//! Font store — TOML-based font registry with CSS Fonts Level 4 matching.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, sync_channel};

use bevy::asset::io::file::FileAssetReader;
use bevy::prelude::*;
use bevy::text::hard::HardCx;
use bevy::text::tuned::Tuned;
use bevy::text::{
    FontAtlasSet, FontCx, FontSmoothing, FontVariationTag, FontVariations, LayoutCx, ScaleCx,
};
use byo::FromProps;
use parley::GenericFamily;
use parley::fontique::{Blob, Collection, FontInfoOverride};
use serde::Deserialize;

use crate::tree::ByoNode;

// ---------------------------------------------------------------------------
// Serde types for TOML deserialization
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct FontRegistry {
    defaults: FontDefaults,
    fallback: FontFallback,
    presets: HashMap<String, String>,
    tailwind: HashMap<String, String>,
    family: Vec<FontFamilyDef>,
}

#[derive(Deserialize)]
struct FontDefaults {
    text: String,
    tty: String,
}

/// Where characters come from that a font doesn't have.
#[derive(Debug, Clone, Default, Deserialize)]
struct FontFallback {
    /// Before the others, for a tty.
    mono: Vec<String>,
    families: Vec<String>,
    han: Vec<HanFont>,
    /// After all others
    last: Vec<String>,
}

/// A font for a language that writes the characters which it shares with others in its
/// own way.
#[derive(Debug, Clone, Deserialize)]
struct HanFont {
    lang: String,
    /// What it is called here, and by others who have the same one. All that are there count, in this order.
    families: Vec<String>,
    /// The same for text in a font with serifs
    serif: Vec<String>,
}

#[derive(Deserialize)]
struct FontFamilyDef {
    name: String,
    #[serde(rename = "pixel-size")]
    pixel_size: Option<f32>,
    #[serde(default)]
    aliases: Vec<String>,
    variant: Vec<FontVariantDef>,
}

#[derive(Deserialize)]
struct FontVariantDef {
    file: String,
    #[serde(default = "default_weight")]
    weight: u16,
    /// For a variable font, which has all weights from `weight` to this.
    #[serde(rename = "max-weight")]
    max_weight: Option<u16>,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    slant: f32,
    #[serde(default = "default_stretch")]
    stretch: f32,
}

fn default_weight() -> u16 {
    400
}
fn default_stretch() -> f32 {
    100.0
}

// ---------------------------------------------------------------------------
// Public types
// ---------------------------------------------------------------------------

/// A requested font style (from CSS font-style property).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum FontStyleRequest {
    #[default]
    Normal,
    Italic,
    Oblique(f32),
}

/// Axes for a single font variant.
#[derive(Debug, Clone)]
struct FontAxes {
    weight: u16,
    max_weight: u16,
    italic: bool,
    slant: f32,
    stretch: f32,
    file: String,
}

/// A font family with its variants.
#[derive(Debug, Clone)]
struct FontFamily {
    name: String,
    /// The size that its pixels are whole ones at, if it is made of pixels
    pixel_size: Option<f32>,
    variants: Vec<FontAxes>,
}

/// Cache key for loaded fonts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FontKey(String); // asset path

// ---------------------------------------------------------------------------
// FontStore resource
// ---------------------------------------------------------------------------

#[derive(Resource)]
pub struct FontStore {
    families: HashMap<String, FontFamily>,
    aliases: HashMap<String, String>,
    tailwind_map: HashMap<String, String>,
    pub default_text_family: String,
    pub default_tty_family: String,
    fallback: FontFallback,
    /// The language of the user, for [`Self::fallback`].
    lang: String,
    loaded: HashMap<FontKey, Handle<Font>>,
    /// See [`Self::digit_width`].
    digit_widths: HashMap<AssetId<Font>, f32>,
    /// Others have been installed or removed, and are being looked for.
    is_updating: bool,
}

impl FontStore {
    /// Parse the TOML registry and build the store.
    pub fn from_toml(s: &str) -> Self {
        let registry: FontRegistry = toml::from_str(s).expect("failed to parse fonts.toml");

        let mut families = HashMap::new();
        let mut aliases = HashMap::new();

        // Build families
        for fam in &registry.family {
            let canonical = fam.name.to_lowercase();
            let variants: Vec<FontAxes> = fam
                .variant
                .iter()
                .map(|v| FontAxes {
                    weight: v.weight,
                    max_weight: v.max_weight.unwrap_or(v.weight),
                    italic: v.italic,
                    slant: v.slant,
                    stretch: v.stretch,
                    file: v.file.clone(),
                })
                .collect();
            let name = fam.name.clone();
            let family = FontFamily {
                name,
                pixel_size: fam.pixel_size,
                variants,
            };
            families.insert(canonical.clone(), family);

            // Register aliases
            for alias in &fam.aliases {
                aliases.insert(alias.to_lowercase(), canonical.clone());
            }
        }

        // Register presets as aliases
        for (preset_name, target) in &registry.presets {
            aliases.insert(preset_name.to_lowercase(), target.to_lowercase());
        }

        // Tailwind map: class name -> preset/family name
        let mut tailwind_map = HashMap::new();
        for (tw_class, preset) in &registry.tailwind {
            tailwind_map.insert(tw_class.clone(), preset.to_lowercase());
        }

        // Resolve defaults
        let default_text_family =
            Self::resolve_chain(&registry.defaults.text.to_lowercase(), &families, &aliases)
                .unwrap_or_default();

        let default_tty_family =
            Self::resolve_chain(&registry.defaults.tty.to_lowercase(), &families, &aliases)
                .unwrap_or_default();

        Self {
            families,
            aliases,
            tailwind_map,
            default_text_family,
            default_tty_family,
            fallback: registry.fallback,
            lang: String::new(),
            loaded: HashMap::new(),
            digit_widths: HashMap::new(),
            is_updating: false,
        }
    }

    /// Width of a digit in em, which is that of all characters in a monospace font.
    /// `None` while the font isn't loaded.
    pub fn digit_width(&mut self, font: &Handle<Font>, fonts: &Assets<Font>) -> Option<f32> {
        if let Some(width) = self.digit_widths.get(&font.id()) {
            return Some(*width);
        }
        let data = &fonts.get(font)?.data;
        let face = ttf_parser::Face::parse(data.as_ref(), 0).ok()?;
        let advance = face.glyph_hor_advance(face.glyph_index('0')?)?;
        let width = f32::from(advance) / f32::from(face.units_per_em());
        if width <= 0.0 {
            return None;
        }
        self.digit_widths.insert(font.id(), width);
        Some(width)
    }

    /// Whether a font that something uses isn't there yet, but may come.
    pub fn is_loading(&self, assets: &AssetServer) -> bool {
        self.is_updating
            || self
                .loaded
                .values()
                .any(|font| assets.get_load_state(font).is_some_and(|s| s.is_loading()))
    }

    /// Whether the fonts of the system are being looked for again
    #[cfg(test)]
    pub fn is_updating(&self) -> bool {
        self.is_updating
    }

    /// Resolve a specifier to a canonical family name (case-insensitive).
    /// Follows alias chains (preset -> family name -> canonical).
    pub fn resolve_family(&self, specifier: &str) -> Option<String> {
        Self::resolve_chain(&specifier.to_lowercase(), &self.families, &self.aliases)
    }

    /// What a family is called in what others read. We don't care for upper case.
    pub fn name_of(&self, family: &str) -> String {
        let found = self.families.get(family);
        found.map_or_else(|| family.to_owned(), |f| f.name.clone())
    }

    /// Internal chain resolution.
    fn resolve_chain(
        key: &str,
        families: &HashMap<String, FontFamily>,
        aliases: &HashMap<String, String>,
    ) -> Option<String> {
        // Direct family match
        if families.contains_key(key) {
            return Some(key.to_string());
        }
        // Alias chain (max 5 hops to prevent cycles)
        let mut current = key.to_string();
        for _ in 0..5 {
            let target_lower = aliases.get(&current)?.to_lowercase();
            if families.contains_key(&target_lower) {
                return Some(target_lower);
            }
            current = target_lower;
        }
        None
    }

    /// Resolve a tailwind class name (e.g. "font-mono") to a canonical family name.
    pub fn resolve_tailwind_class(&self, class: &str) -> Option<String> {
        let preset = self.tailwind_map.get(class)?;
        Self::resolve_chain(preset, &self.families, &self.aliases)
    }

    /// Parse a CSS font-family list (e.g. `"Fira Code", monospace, sans-serif`). Names
    /// that aren't in the registry stay as they are, since the system may know them.
    pub fn parse_font_family_list(&self, css: &str) -> Vec<String> {
        let parse = |part: &str| {
            let trimmed = part.trim();
            // Strip quotes
            let name = ['"', '\'']
                .iter()
                .find_map(|q| trimmed.strip_prefix(*q)?.strip_suffix(*q))
                .unwrap_or(trimmed);
            let family = self.resolve_family(name);
            (!name.is_empty()).then(|| family.unwrap_or_else(|| name.to_owned()))
        };
        css.split(',').filter_map(parse).collect()
    }

    /// The families for a `font-family`, which may be a tailwind class, and then
    /// the default.
    pub fn families(&self, spec: Option<&str>, default: &str) -> Vec<String> {
        let mut families = spec.map_or_else(Vec::new, |spec| {
            let class = self.resolve_tailwind_class(spec);
            class.map_or_else(|| self.parse_font_family_list(spec), |family| vec![family])
        });
        if !families.iter().any(|f| f == default) {
            families.push(default.to_owned());
        }
        families
    }

    /// The nearest size at which the pixels of a font are whole ones on a display, or `None` if it
    /// isn't made of pixels, or all of those are too different.
    pub fn pixel_size(&self, family: &str, size: f32, density: f32) -> Option<f32> {
        let new = self.whole_size(family, size, density)?;
        // Small headings are only bold, as they were with such fonts, instead of in another one.
        let is_heading = new < size && size <= new * 1.4;
        (is_heading || (new - size).abs() <= size * 0.15).then_some(new)
    }

    /// The same for a font that someone has asked for, which is better in another size than blurred.
    pub fn whole_size(&self, family: &str, size: f32, density: f32) -> Option<f32> {
        let unit = self.families.get(family)?.pixel_size?;
        Some((size * density / unit).round().max(1.0) * unit / density)
    }

    /// The language that a text is in, as far as that says what its characters look like: what its `lang` says, or what its
    /// characters are only used in, or else what the user has chosen, or what the system has.
    pub fn language_of(&self, text: &str, lang: Option<&str>) -> Option<String> {
        if let Some(lang) = lang.filter(|l| !l.is_empty()) {
            return Some(tag(lang));
        }
        let guessed = guess_lang(text).map(str::to_owned);
        let chosen = || crate::style::theme::current().language.as_deref().map(tag);
        let system = || Some(tag(&self.lang)).filter(|l| l.len() > 1);
        guessed.or_else(chosen).or_else(system)
    }

    /// Where characters of a text come from that its font doesn't have.
    fn fallback(&self, language: Option<&str>, has_serifs: bool) -> Vec<FontSource> {
        let lang = language.and_then(han_lang).unwrap_or_default();
        // Hong Kong has its own forms of some characters. Without them, those of Taiwan are the closest.
        let order = |h: &&HanFont| match &*h.lang {
            of if of == lang => 0,
            "zh-Hant" if lang == "zh-Hant-HK" => 1,
            "zh-Hant-HK" if lang != "zh-Hant" => 3,
            _ => 2,
        };
        let mut all: Vec<_> = self.fallback.han.iter().collect();
        all.sort_by_key(order);
        let han = all.into_iter().flat_map(|h| {
            let serif = h.serif.iter().filter(move |_| has_serifs);
            serif.chain(&h.families)
        });
        let families = self.fallback.families.iter().chain(han);
        let families = families.chain(&self.fallback.last);
        families.map(FontSource::family).collect()
    }

    /// The fonts for a text: of each family, the one that matches best, and then the
    /// fallback.
    pub fn font_source(
        &mut self,
        families: &[String],
        query: &FontQuery,
        text: &str,
        lang: Option<&str>,
        asset_server: &AssetServer,
    ) -> FontSource {
        let mut sources = Vec::new();
        for family in families {
            if family == "font-emoji" {
                let emoji = self.fallback.families.iter();
                sources.extend(
                    emoji
                        .filter(|f| f.contains("Emoji"))
                        .map(FontSource::family),
                );
            } else if !self.families.contains_key(family) {
                sources.push(FontSource::family(family));
            } else if let Some(font) = self.resolve_font(family, query, asset_server) {
                sources.push(font.into());
            }
        }
        // This space decides about the letters after it, which only works if it is from the same font as these.
        let is_mongolian = |c: char| ('\u{1820}'..='\u{18aa}').contains(&c);
        if text.contains('\u{202f}') && text.contains(is_mongolian) {
            let first = self.fallback.last.iter().map(FontSource::family);
            sources.splice(0..0, first);
        }
        // All fonts have these.
        if !text.is_ascii() {
            let language = self.language_of(text, lang);
            let has_serifs = families.first().is_some_and(|f| has_serifs(f));
            sources.extend(self.fallback(language.as_deref(), has_serifs));
        }
        FontSource::List(sources)
    }

    /// Like [`Self::font_source`], for text in a tty that isn't ASCII.
    pub fn tty_font_source(
        &mut self,
        font: Handle<Font>,
        asset_server: &AssetServer,
    ) -> FontSource {
        let mut sources = vec![font.into()];
        for family in self.fallback.mono.clone() {
            let family = family.to_lowercase();
            let font = self.resolve_font(&family, &FontQuery::default(), asset_server);
            sources.extend(font.map(FontSource::from));
        }
        let language = self.language_of("", None);
        sources.extend(self.fallback(language.as_deref(), false));
        FontSource::List(sources)
    }

    /// Find the best matching variant using CSS Fonts Level 4 algorithm.
    fn best_match(
        &self,
        family: &str,
        weight: u16,
        style: FontStyleRequest,
        stretch: f32,
    ) -> Option<&FontAxes> {
        let fam = self.families.get(family)?;
        if fam.variants.is_empty() {
            return None;
        }

        let candidates = &fam.variants;

        // Step 1: Filter by closest stretch
        let min_stretch_dist = candidates
            .iter()
            .map(|v| (v.stretch - stretch).abs())
            .fold(f32::INFINITY, f32::min);
        let stretch_filtered: Vec<&FontAxes> = candidates
            .iter()
            .filter(|v| (v.stretch - stretch).abs() - min_stretch_dist < 0.01)
            .collect();

        // Step 2: Filter by style
        let style_filtered = match style {
            FontStyleRequest::Italic => {
                // Prefer italic=true, then highest |slant|, then normal
                let italics: Vec<&&FontAxes> =
                    stretch_filtered.iter().filter(|v| v.italic).collect();
                if !italics.is_empty() {
                    italics.into_iter().copied().collect::<Vec<_>>()
                } else {
                    let max_slant = stretch_filtered
                        .iter()
                        .map(|v| v.slant.abs())
                        .fold(0.0f32, f32::max);
                    if max_slant > 0.0 {
                        stretch_filtered
                            .iter()
                            .filter(|v| (v.slant.abs() - max_slant).abs() < 0.01)
                            .copied()
                            .collect()
                    } else {
                        stretch_filtered
                    }
                }
            }
            FontStyleRequest::Oblique(angle) => {
                // Prefer closest slant to angle, then italic=true, then normal
                let obliques: Vec<&&FontAxes> =
                    stretch_filtered.iter().filter(|v| v.slant != 0.0).collect();
                if !obliques.is_empty() {
                    let min_dist = obliques
                        .iter()
                        .map(|v| (v.slant - angle).abs())
                        .fold(f32::INFINITY, f32::min);
                    obliques
                        .into_iter()
                        .filter(|v| (v.slant - angle).abs() - min_dist < 0.01)
                        .copied()
                        .collect()
                } else {
                    let italics: Vec<&&FontAxes> =
                        stretch_filtered.iter().filter(|v| v.italic).collect();
                    if !italics.is_empty() {
                        italics.into_iter().copied().collect()
                    } else {
                        stretch_filtered
                    }
                }
            }
            FontStyleRequest::Normal => {
                // Prefer !italic && slant==0, then lowest |slant|, then italic
                let normals: Vec<&&FontAxes> = stretch_filtered
                    .iter()
                    .filter(|v| !v.italic && v.slant == 0.0)
                    .collect();
                if !normals.is_empty() {
                    normals.into_iter().copied().collect()
                } else {
                    let min_slant = stretch_filtered
                        .iter()
                        .filter(|v| !v.italic)
                        .map(|v| v.slant.abs())
                        .fold(f32::INFINITY, f32::min);
                    if min_slant < f32::INFINITY {
                        stretch_filtered
                            .iter()
                            .filter(|v| !v.italic && (v.slant.abs() - min_slant).abs() < 0.01)
                            .copied()
                            .collect()
                    } else {
                        stretch_filtered
                    }
                }
            }
        };

        // Step 3: Weight matching
        // Exact match
        if let Some(v) = style_filtered
            .iter()
            .find(|v| (v.weight..=v.max_weight).contains(&weight))
        {
            return Some(v);
        }

        if weight <= 400 {
            // Search down then up
            let mut best_below = None;
            let mut best_above = None;
            for v in &style_filtered {
                if v.weight <= weight {
                    if best_below.is_none_or(|b: &FontAxes| v.weight > b.weight) {
                        best_below = Some(*v);
                    }
                } else if best_above.is_none_or(|b: &FontAxes| v.weight < b.weight) {
                    best_above = Some(*v);
                }
            }
            best_below.or(best_above)
        } else {
            // Search up then down
            let mut best_above = None;
            let mut best_below = None;
            for v in &style_filtered {
                if v.weight >= weight {
                    if best_above.is_none_or(|b: &FontAxes| v.weight < b.weight) {
                        best_above = Some(*v);
                    }
                } else if best_below.is_none_or(|b: &FontAxes| v.weight > b.weight) {
                    best_below = Some(*v);
                }
            }
            best_above.or(best_below)
        }
    }

    /// Get or load a font handle by asset path.
    fn get_or_load(&mut self, path: &str, asset_server: &AssetServer) -> Handle<Font> {
        let key = FontKey(path.to_string());
        if let Some(handle) = self.loaded.get(&key) {
            return handle.clone();
        }
        let handle = asset_server.load::<Font>(path.to_string());
        self.loaded.insert(key, handle.clone());
        handle
    }

    /// The font of a family that matches best, by [`Self::best_match`]. `None` if
    /// the family isn't in the registry.
    pub fn resolve_font(
        &mut self,
        family: &str,
        query: &FontQuery,
        asset_server: &AssetServer,
    ) -> Option<Handle<Font>> {
        let axes = self.best_match(family, query.weight, query.style, query.stretch)?;
        let path = axes.file.clone();
        Some(self.get_or_load(&path, asset_server))
    }

    /// Whether the registry has a family.
    pub fn has(&self, family: &str) -> bool {
        self.families.contains_key(family)
    }
}

/// What a font should be like.
#[derive(Debug, Clone, Copy)]
pub struct FontQuery {
    pub weight: u16,
    pub style: FontStyleRequest,
    pub stretch: f32,
}

impl Default for FontQuery {
    fn default() -> Self {
        Self {
            weight: default_weight(),
            style: FontStyleRequest::Normal,
            stretch: default_stretch(),
        }
    }
}

/// Variable fonts can have shapes for small and for large text.
pub fn optical_size(font_size: f32) -> (FontVariationTag, f32) {
    (FontVariationTag::OPTICAL_SIZE, font_size)
}

/// The most axes that `font-variation-settings` can set. No real font has as many.
const MAX_VARIATIONS: usize = 64;

/// Axes of variable fonts, as in CSS: `"wght" 350, "wdth" 80`. The quotes can be left out. What
/// isn't an axis with a value is ignored. These count more than what `usual` has.
pub fn parse_variations(css: &str, usual: (FontVariationTag, f32)) -> FontVariations {
    let parse = |part: &str| {
        let (tag, value) = part.trim().rsplit_once(char::is_whitespace)?;
        let tag = tag.trim().trim_matches(['"', '\'']);
        let tag: &[u8; 4] = tag.as_bytes().try_into().ok()?;
        let is_tag = tag.iter().all(|b| (0x20..0x7f).contains(b));
        let value = crate::props::types::parse_f32(value)?;
        is_tag.then(|| (FontVariationTag::new(tag), value.clamp(-32768.0, 32767.0)))
    };
    let all = css.split(',').take(MAX_VARIATIONS).filter_map(parse);
    // The last one for an axis counts.
    std::iter::once(usual)
        .chain(all)
        .fold(FontVariations::builder(), |all, (tag, value)| {
            all.set(tag, value)
        })
        .build()
}

/// `pt-BR` for `pt_BR.UTF-8`
fn tag(locale: &str) -> String {
    let plain = locale.split(['.', '@']).next().unwrap_or_default();
    plain.replace('_', "-")
}

/// Whether the strokes of a family have small ends, so that characters of other scripts should have them, too
fn has_serifs(family: &str) -> bool {
    let family = family.to_lowercase();
    let names = [
        "serif",
        "times",
        "georgia",
        "garamond",
        "palatino",
        "baskerville",
        "didot",
        "mincho",
        "ming",
        "song",
        "batang",
    ];
    !family.contains("sans") && names.iter().any(|n| family.contains(n))
}

/// Which of the languages in `fallback.han` a BCP 47 tag or a POSIX locale means.
fn han_lang(tag: &str) -> Option<&'static str> {
    let tag = tag.split(['.', '@']).next()?.to_lowercase();
    let mut parts = tag.split(['-', '_']);
    match parts.next()? {
        "ja" => Some("ja"),
        "ko" => Some("ko"),
        "yue" => Some("zh-Hant-HK"),
        "zh" => {
            let parts: Vec<_> = parts.collect();
            let has = |names: &[&str]| parts.iter().any(|p| names.contains(p));
            Some(if has(&["hans"]) {
                "zh-Hans"
            } else if has(&["hk", "mo"]) {
                "zh-Hant-HK"
            } else if has(&["hant", "tw"]) {
                "zh-Hant"
            } else {
                "zh-Hans"
            })
        }
        _ => None,
    }
}

/// Guess the language from characters that only one has. Chinese has none, except
/// for those that spell its sounds in Taiwan.
fn guess_lang(text: &str) -> Option<&'static str> {
    text.chars().find_map(|c| match c {
        '\u{3041}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' => Some("ja"),
        '\u{1100}'..='\u{11ff}' | '\u{3131}'..='\u{318e}' | '\u{ac00}'..='\u{d7a3}' => Some("ko"),
        '\u{3105}'..='\u{312f}' => Some("zh-Hant"),
        _ => None,
    })
}

// ---------------------------------------------------------------------------
// Parsing helpers (public for use in props/types.rs)
// ---------------------------------------------------------------------------

/// Parse a CSS font-weight keyword or numeric value.
pub fn parse_font_weight(s: &str) -> Option<u16> {
    match s.to_lowercase().as_str() {
        "thin" | "hairline" => Some(100),
        "extralight" | "ultralight" => Some(200),
        "light" => Some(300),
        "normal" | "regular" => Some(400),
        "medium" => Some(500),
        "semibold" | "demibold" => Some(600),
        "bold" => Some(700),
        "extrabold" | "ultrabold" => Some(800),
        "black" | "heavy" => Some(900),
        "extrablack" | "ultrablack" => Some(950),
        _ => {
            let n = s.parse::<u16>().ok()?;
            (1..=1000).contains(&n).then_some(n)
        }
    }
}

/// Parse a CSS font-stretch keyword or numeric percentage.
pub fn parse_font_stretch(s: &str) -> Option<f32> {
    match s.to_lowercase().as_str() {
        "ultra-condensed" => Some(50.0),
        "extra-condensed" => Some(62.5),
        "condensed" => Some(75.0),
        "semi-condensed" => Some(87.5),
        "normal" => Some(100.0),
        "semi-expanded" => Some(112.5),
        "expanded" => Some(125.0),
        "extra-expanded" => Some(150.0),
        "ultra-expanded" => Some(200.0),
        _ => {
            let n = crate::props::types::parse_f32(s.strip_suffix('%').unwrap_or(s))?;
            (n > 0.0).then_some(n)
        }
    }
}

/// Parse a CSS font-style value.
pub fn parse_font_style(s: &str) -> Option<FontStyleRequest> {
    let lower = s.to_lowercase();
    match lower.as_str() {
        "normal" => Some(FontStyleRequest::Normal),
        "italic" => Some(FontStyleRequest::Italic),
        "oblique" => Some(FontStyleRequest::Oblique(14.0)),
        _ => {
            if let Some(rest) = lower.strip_prefix("oblique") {
                let rest = rest.trim();
                let deg_str = rest.strip_suffix("deg").unwrap_or(rest);
                let angle = crate::props::types::parse_f32(deg_str.trim())?;
                Some(FontStyleRequest::Oblique(angle))
            } else {
                None
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Startup system
// ---------------------------------------------------------------------------

/// Where the assets are: `BYO_ASSETS`, or else those in the repository.
pub fn assets_dir() -> PathBuf {
    match std::env::var_os("BYO_ASSETS") {
        Some(dir) => std::path::absolute(&dir).unwrap_or(dir.into()),
        None => FileAssetReader::get_base_path().join("../../assets"),
    }
}

/// The fonts of the system. To be inserted before Bevy does it, because fontique 0.11
/// panics if there is fontconfig, but not a single font. Then it gets ours to find.
///
/// Call this before there are other threads, because it may set a variable.
pub fn system_fonts() -> FontCx {
    std::panic::catch_unwind(FontCx::default).unwrap_or_else(|_| {
        eprintln!("The system seems to have no fonts. Using only those of BYO/OS.");
        let config = assets_dir().join("fonts/fontconfig.conf");
        // SAFETY: There are no other threads yet that could read it.
        unsafe { std::env::set_var("FONTCONFIG_FILE", config) };
        FontCx::default()
    })
}

/// "BYO Symbols", see `make.py` next to it
const SYMBOLS: &[u8] = include_bytes!("../../../assets/fonts/symbols/ByoSymbols.ttf");

/// Where letters drawn by hand are, for screens with few colors: ours, and then those of people. See `TUNED.md` there.
pub fn folders_of_tuned() -> Vec<PathBuf> {
    let own = folder_of_data().map(|d| d.join("byo/tuned"));
    let ours = assets_dir().join("fonts/tuned");
    std::iter::once(ours).chain(own).collect()
}

/// Where fonts are that aren't a part of BYO/OS, but made for something of ours: those of components, and those that a system comes with.
/// See `services/COMPONENTS.md`.
pub fn folders_of_installed() -> Vec<PathBuf> {
    let of_system = std::env::var_os("XDG_DATA_DIRS").filter(|v| !v.is_empty());
    let of_system = of_system.unwrap_or_else(|| "/usr/local/share:/usr/share".into());
    let of_system = std::env::split_paths(&of_system).filter(|p| p.is_absolute());
    let of_system = of_system.map(|d| d.join("byo/fonts"));
    let mut all = folders_of_components();
    for folder in of_system {
        if !all.contains(&folder) {
            all.push(folder);
        }
    }
    all
}

/// All that is known about letters that aren't smooth
fn read_tuned() -> Arc<Tuned> {
    let tuned = Tuned::with_installed(folders_of_tuned(), &folders_of_installed());
    Arc::new(tuned)
}

/// Have letters that aren't smooth look as these say.
pub fn use_tuned(world: &mut World) {
    let tuned = read_tuned();
    world.get_resource_or_init::<ScaleCx>().1.tuned = tuned.clone();
    world.get_resource_or_init::<LayoutCx>().0.whole_advances = Some(tuned);
}

fn folder_of_data() -> Option<PathBuf> {
    let of = |name| std::env::var_os(name).map(PathBuf::from);
    let data = of("XDG_DATA_HOME").filter(|d| d.is_absolute());
    data.or_else(|| Some(of("HOME")?.join(".local/share")))
}

/// Where fonts are that people have installed for something of ours, such as a theme. See `services/COMPONENTS.md`.
fn folders_of_components() -> Vec<PathBuf> {
    let data = folder_of_data().map(|d| d.join("byo"));
    // Those that came with the system, see `shared_folders` in `byo_kit::component::list`
    let assets = std::env::var_os("BYO_ASSETS").map(PathBuf::from);
    let own = assets.and_then(|a| Some(a.ancestors().nth(3)?.join("lib/byo")));
    let shared = ["/usr/local/lib/byo", "/usr/lib/byo"].map(PathBuf::from);
    let mut all: Vec<PathBuf> = data.into_iter().chain(shared).chain(own).collect();
    all.dedup();
    all.into_iter()
        .map(|d| d.join("fonts"))
        .filter(|f| f.is_dir())
        .collect()
}

/// The fonts to fall back to. Those of the registry are assets instead.
fn add_ours(collection: &mut Collection) {
    // All files in a folder are opened, and next to the font for emoji, there are thousands of icons.
    let ours = ["fonts/noto", "nudge/NudgeEmoji.ttf"];
    collection.load_fonts_from_paths(ours.map(|f| assets_dir().join(f)));
    let folders = folders_of_installed().into_iter().filter(|f| f.is_dir());
    collection.load_fonts_from_paths(folders);
    // What our own programs need doesn't depend on any file.
    collection.register_fonts(SYMBOLS.to_vec().into(), None);
}

/// For emoji that aren't in the first font, whatever the text is.
fn choose_emoji(store: &FontStore, font_cx: &mut FontCx) {
    let is_there = |f: &&String| font_cx.collection.family_id(f).is_some();
    let emoji = store.fallback.families.iter().find(is_there).cloned();
    if let Some(emoji) = emoji.filter(|e| e.contains("Emoji")) {
        let _ = font_cx.set_emoji_family(&emoji);
    }
}

/// The font for all that doesn't say one, instead of ours
#[derive(Resource)]
pub struct UsualFont(pub String);

impl UsualFont {
    /// What it is called in the collection, if it is there
    fn find(&self, collection: &mut Collection) -> Option<String> {
        if self.0 != "system-ui" {
            return collection.family_id(&self.0).map(|_| self.0.clone());
        }
        let id = collection
            .generic_families(GenericFamily::SystemUi)
            .next()?;
        collection.family_name(id).map(str::to_owned)
    }
}

/// Read and parse `assets/fonts/fonts.toml`, insert `FontStore` resource, and tell the
/// text engine about the fonts to fall back to. It reads those when it needs them.
pub fn setup_font_store(
    mut commands: Commands,
    mut font_cx: ResMut<FontCx>,
    usual: Option<Res<UsualFont>>,
) {
    let toml_bytes = include_str!("../../../assets/fonts/fonts.toml");
    let mut store = FontStore::from_toml(toml_bytes);
    let locale = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    store.lang = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(locale)
        .unwrap_or_default();

    add_ours(&mut font_cx.collection);
    // One of the same kind is enough, and Hong Kong can do with those of Taiwan.
    let mut is_there = |f: &String| font_cx.collection.family_id(f).is_some();
    let han = store.fallback.han.iter().filter(|h| h.lang != "zh-Hant-HK");
    let han: Vec<_> = han
        .filter(|h| !h.families.iter().any(&mut is_there))
        .filter_map(|h| h.families.first())
        .collect();
    let missing: Vec<_> = store
        .fallback
        .families
        .iter()
        .chain(han)
        .chain(&store.fallback.last)
        // Noto has the same.
        .filter(|f| !matches!(f.as_str(), "Nudge Emoji" | "Apple Color Emoji"))
        .filter(|f| font_cx.collection.family_id(f).is_none())
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        info!(
            "some scripts depend on the system's fonts, run assets/fonts/fetch.sh to get: {} (not in {})",
            missing.join(", "),
            assets_dir().join("fonts/noto").display()
        );
    }
    choose_emoji(&store, &mut font_cx);
    if let Some(usual) = usual.and_then(|u| u.find(&mut font_cx.collection)) {
        store.default_text_family = usual;
    }
    info!(
        "FontStore loaded: {} families, text default={}, tty default={}",
        store.families.len(),
        store.default_text_family,
        store.default_tty_family,
    );
    commands.insert_resource(store);
}

// ---------------------------------------------------------------------------
// Fonts that come and go
// ---------------------------------------------------------------------------

/// A `font` object: a file with a font that isn't installed, or not for others.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct FontProps {
    pub path: Option<String>,
    /// Which one, in a file with several
    pub index: Option<u32>,
}

/// A `font-library` object. The fonts of the system are others when its `version` changes.
#[derive(Component, Debug, Default, Clone, FromProps)]
pub struct FontLibraryProps {
    pub version: Option<String>,
}

/// Larger fonts can't be shown without being installed, as they are read at once.
const MAX_FONT: u64 = 64 * 1024 * 1024;

/// All that `font` objects can have in memory together
const MAX_FONTS: usize = 256 * 1024 * 1024;

/// What `font-family` calls the font of an object
fn family_of(id: &str) -> String {
    format!("$font({id})")
}

/// One of the fonts in a file, as a file of its own. Everything else would have all of them
/// under the same name.
fn single(data: Vec<u8>, index: u32) -> Option<Vec<u8>> {
    if !data.starts_with(b"ttcf") {
        return (index == 0).then_some(data);
    }
    let short = |at: usize| {
        let bytes = data.get(at..at.checked_add(2)?)?;
        Some(usize::from(u16::from_be_bytes(bytes.try_into().ok()?)))
    };
    let long = |at: usize| {
        let bytes = data.get(at..at.checked_add(4)?)?;
        usize::try_from(u32::from_be_bytes(bytes.try_into().ok()?)).ok()
    };
    let index = usize::try_from(index).ok()?;
    if index >= long(8)? {
        return None;
    }
    let start = long(index.checked_mul(4)?.checked_add(12)?)?;
    let count = short(start.checked_add(4)?)?;
    let mut head = data.get(start..start.checked_add(12)?)?.to_vec();
    let mut tables = Vec::new();
    for i in 0..count {
        let record = data.get(start + 12 + 16 * i..start + 28 + 16 * i)?;
        let (at, length) = (long(start + 20 + 16 * i)?, long(start + 24 + 16 * i)?);
        let to = 12 + 16 * count + tables.len();
        head.extend(&record[..8]);
        head.extend(u32::try_from(to).ok()?.to_be_bytes());
        head.extend(&record[12..]);
        tables.extend(data.get(at..at.checked_add(length)?)?);
        tables.resize(tables.len().next_multiple_of(4), 0);
        // A broken one could have the same table thousands of times.
        if tables.len() > data.len() + 4 * count {
            return None;
        }
    }
    head.extend(tables);
    Some(head)
}

/// Read the font of an object. Files of others can have anything in them.
fn read_font(props: &FontProps, limit: u64) -> Result<Vec<u8>, String> {
    let path = props.path.as_deref().unwrap_or_default();
    let data = byo::memory::read(path, limit).map_err(|e| e.to_string())?;
    let data = single(data, props.index.unwrap_or(0));
    let data = data.ok_or("there is no such font in it")?;
    ttf_parser::Face::parse(&data, 0).map_err(|e| e.to_string())?;
    Ok(data)
}

fn add_font(collection: &mut Collection, name: &str, data: &Blob<u8>) {
    let info = FontInfoOverride {
        family_name: Some(name),
        ..default()
    };
    collection.register_fonts(data.clone(), Some(info));
}

fn remove_font(collection: &mut Collection, name: &str) {
    let Some(family) = collection.family_by_name(name) else {
        return;
    };
    for font in family.fonts() {
        let (width, style, weight) = (font.width(), font.style(), font.weight());
        collection.unregister_font(family.id(), width, style, weight);
    }
}

/// Look for the fonts of the system again, in the background, as that takes some time.
fn look_again() -> Option<Receiver<Collection>> {
    let (sender, receiver) = sync_channel(1);
    let look = move || {
        let mut new = Collection::default();
        add_ours(&mut new);
        let _ = sender.send(new);
    };
    // It panics without any fonts, see `system_fonts`. Those from before stay then.
    let thread = std::thread::Builder::new().name("fonts".into()).spawn(look);
    thread.ok().map(|_| receiver)
}

/// A font of a `font` object
pub struct Shown {
    name: String,
    props: (Option<String>, Option<u32>),
    data: Option<Blob<u8>>,
}

/// PostUpdate system: has the text engine know the fonts of `font` objects, and those of the
/// system after some were installed or removed.
///
/// These aren't `Font` assets: when one of those goes, Bevy clears the whole collection, with
/// the fonts to fall back to.
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
pub fn update_fonts(
    objects: Query<(Entity, &ByoNode, &FontProps), Changed<FontProps>>,
    mut gone: RemovedComponents<FontProps>,
    libraries: Query<&FontLibraryProps, Changed<FontLibraryProps>>,
    mut shown: Local<HashMap<Entity, Shown>>,
    mut version: Local<Option<String>>,
    mut new: Local<Option<Receiver<Collection>>>,
    mut store: ResMut<FontStore>,
    mut font_cx: ResMut<FontCx>,
    assets: Res<Assets<Font>>,
    mut atlases: ResMut<FontAtlasSet>,
    (mut scale_cx, mut layout_cx): (ResMut<ScaleCx>, ResMut<LayoutCx>),
    mut texts: Query<&mut TextFont>,
) {
    // Those whose text has to be laid out again. `None` is all.
    let mut changed: Option<Vec<String>> = Some(Vec::new());

    for entity in gone.read() {
        if let Some(old) = shown.remove(&entity) {
            forget(&old, &mut font_cx, &mut atlases);
            changed.get_or_insert_default().push(old.name);
        }
    }
    for (entity, node, props) in &objects {
        let Some(id) = &node.id else {
            continue;
        };
        let wanted = (props.path.clone(), props.index);
        if shown.get(&entity).is_some_and(|s| s.props == wanted) {
            continue;
        }
        if let Some(old) = shown.remove(&entity) {
            forget(&old, &mut font_cx, &mut atlases);
        }
        let used: usize = shown
            .values()
            .filter_map(|s| Some(s.data.as_ref()?.len()))
            .sum();
        let left = MAX_FONTS.saturating_sub(used) as u64;
        let data = read_font(props, MAX_FONT.min(left));
        if let Err(e) = &data {
            warn!("can't show the font {id:?}: {e}");
        }
        let one = Shown {
            name: family_of(id),
            props: wanted,
            data: data.ok().map(Blob::from),
        };
        if let Some(data) = &one.data {
            add_font(&mut font_cx.collection, &one.name, data);
        }
        changed.get_or_insert_default().push(one.name.clone());
        shown.insert(entity, one);
    }

    for library in &libraries {
        // At first, it knows the same fonts as we do.
        let is_other = version.is_some() && *version != library.version;
        version.clone_from(&library.version);
        if is_other {
            // One that is still at it may have missed what is new.
            *new = look_again();
            store.is_updating = new.is_some();
        }
    }
    let answer = new.as_ref().map(Receiver::try_recv);
    match answer {
        Some(Ok(collection)) => {
            font_cx.collection = collection;
            // All that is in it has a new number in the new collection.
            font_cx.source_cache.prune(0, true);
            choose_emoji(&store, &mut font_cx);
            for (_, font) in assets.iter() {
                // Bevy does this itself for those that are new, which have no name yet.
                if !font.alias.is_empty() {
                    font_cx.collection.register_fonts(font.data.clone(), None);
                    add_font(&mut font_cx.collection, &font.alias, &font.data);
                }
            }
            for one in shown.values() {
                if let Some(data) = &one.data {
                    add_font(&mut font_cx.collection, &one.name, data);
                }
            }
            // Some of what was installed can stand in for others in letters that aren't smooth.
            let tuned = read_tuned();
            scale_cx.1 = HardCx::default();
            scale_cx.1.tuned = tuned.clone();
            layout_cx.0.whole_advances = Some(tuned);
            atlases.retain(|key, _| key.font_smoothing != FontSmoothing::None);
            changed = None;
            *new = None;
            store.is_updating = false;
        }
        Some(Err(TryRecvError::Disconnected)) => {
            *new = None;
            store.is_updating = false;
        }
        Some(Err(TryRecvError::Empty)) | None => {}
    }

    if changed.as_ref().is_some_and(Vec::is_empty) {
        return;
    }
    let is_named = |source: &&FontSource| match (source, &changed) {
        (FontSource::Family(family), Some(names)) => names.iter().any(|n| *n == family.as_str()),
        _ => false,
    };
    for mut text in &mut texts {
        if changed.is_none() || text.font.flatten().iter().any(is_named) {
            text.set_changed();
        }
    }
}

fn forget(old: &Shown, font_cx: &mut FontCx, atlases: &mut FontAtlasSet) {
    remove_font(&mut font_cx.collection, &old.name);
    if let Some(data) = &old.data {
        // The pictures of its characters
        atlases.retain(|key, _| key.id != data.id() as u32);
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn test_store() -> FontStore {
        let toml = include_str!("../../../assets/fonts/fonts.toml");
        FontStore::from_toml(toml)
    }

    /// Others may come from the fonts of the system, but those differ.
    #[test]
    fn our_own_symbols_are_always_there() {
        let font = ttf_parser::Face::parse(SYMBOLS, 0).unwrap();
        for symbol in "▸▾☾☀✕❚∕⌘⌥⌃⇧▶◀★✓".chars() {
            assert!(font.glyph_index(symbol).is_some(), "{symbol}");
        }
        let families = test_store().fallback.families;
        assert!(families.iter().any(|f| f == "BYO Symbols"));
    }

    /// Noto Sans Math has Arabic letters, too, which it can't join.
    #[test]
    fn arabic_is_not_from_a_font_for_formulas() {
        let families = test_store().fallback.families;
        let place = |name| families.iter().position(|f| f == name);
        assert!(place("Noto Sans Arabic") < place("Noto Sans Math"));
    }

    #[test]
    fn defaults_resolved() {
        let store = test_store();
        assert_eq!(store.default_text_family, "inter");
        assert_eq!(store.default_tty_family, "geist mono");
    }

    #[test]
    fn resolve_direct_family() {
        let store = test_store();
        assert_eq!(store.resolve_family("Vend Sans"), Some("vend sans".into()));
        assert_eq!(store.resolve_family("vend sans"), Some("vend sans".into()));
        assert_eq!(store.resolve_family("FIRA CODE"), Some("fira code".into()));
    }

    #[test]
    fn resolve_alias() {
        let store = test_store();
        assert_eq!(store.resolve_family("VendSans"), Some("vend sans".into()));
        assert_eq!(store.resolve_family("FiraCode"), Some("fira code".into()));
        assert_eq!(
            store.resolve_family("DMSerifText"),
            Some("dm serif text".into())
        );
    }

    #[test]
    fn resolve_preset() {
        let store = test_store();
        assert_eq!(store.resolve_family("system-ui"), Some("inter".into()));
        assert_eq!(
            store.resolve_family("ui-monospace"),
            Some("geist mono".into())
        );
        assert_eq!(
            store.resolve_family("serif"),
            Some("liberation serif".into())
        );
        assert_eq!(
            store.resolve_family("sans-serif"),
            Some("liberation sans".into())
        );
        assert_eq!(
            store.resolve_family("monospace"),
            Some("liberation mono".into())
        );
        assert_eq!(store.resolve_family("cursive"), Some("felipa".into()));
        assert_eq!(store.resolve_family("fantasy"), Some("tangerine".into()));
        assert_eq!(store.resolve_family("code"), Some("fira code".into()));
    }

    #[test]
    fn resolve_tailwind_class() {
        let store = test_store();
        assert_eq!(
            store.resolve_tailwind_class("font-mono"),
            Some("liberation mono".into())
        );
        assert_eq!(
            store.resolve_tailwind_class("font-sans"),
            Some("liberation sans".into())
        );
        assert_eq!(
            store.resolve_tailwind_class("font-code"),
            Some("fira code".into())
        );
        assert_eq!(
            store.resolve_tailwind_class("font-system"),
            Some("inter".into())
        );
    }

    #[test]
    fn font_family_lists_keep_all_and_end_with_the_default() {
        let store = test_store();
        assert_eq!(
            store.families(Some("\"Fira Code\", 'Unknown Font', serif, "), "inter"),
            ["fira code", "Unknown Font", "liberation serif", "inter"]
        );
        assert_eq!(
            store.families(Some("font-code"), "inter"),
            ["fira code", "inter"]
        );
        assert_eq!(store.families(Some("system-ui"), "inter"), ["inter"]);
        assert_eq!(store.families(None, "inter"), ["inter"]);
    }

    #[test]
    fn pixels_are_whole_ones() {
        let store = FontStore::from_toml(include_str!("../../../assets/fonts/fonts.toml"));
        let size = |size, density| store.pixel_size("byo pixel sans", size, density);
        assert_eq!(size(11.0, 1.0), Some(11.0));
        assert_eq!(size(10.0, 1.0), Some(11.0));
        assert_eq!(size(20.0, 1.0), Some(22.0));
        assert_eq!(size(15.0, 1.0), Some(11.0));
        assert_eq!(size(16.0, 1.0), None);
        // Two pixels of the display for each, or three
        assert_eq!(size(11.0, 2.0), Some(11.0));
        assert_eq!(size(16.0, 2.0), Some(16.5));
        assert_eq!(store.pixel_size("inter", 11.0, 1.0), None);
    }

    #[test]
    fn languages_choose_between_han_fonts() {
        let mut store = test_store();
        let first = |store: &FontStore, text, lang| {
            let language = store.language_of(text, lang);
            store.fallback(language.as_deref(), false)[26].clone()
        };
        assert_eq!(
            first(&store, "漢字", None),
            FontSource::family("Noto Sans SC")
        );
        assert_eq!(
            first(&store, "漢字です", None),
            FontSource::family("Noto Sans JP")
        );
        assert_eq!(
            first(&store, "한자 漢字", None),
            FontSource::family("Noto Sans KR")
        );
        assert_eq!(
            first(&store, "漢字", Some("zh-TW")),
            FontSource::family("Noto Sans TC")
        );
        // What the app says counts more than a guess, and that more than the locale.
        store.lang = "ja_JP.UTF-8".into();
        assert_eq!(
            first(&store, "漢字", None),
            FontSource::family("Noto Sans JP")
        );
        assert_eq!(
            first(&store, "한자", None),
            FontSource::family("Noto Sans KR")
        );
        assert_eq!(
            first(&store, "です", Some("zh")),
            FontSource::family("Noto Sans SC")
        );
        assert_eq!(
            first(&store, "漢字", Some("zh-Hant-HK")),
            FontSource::family("Noto Sans HK")
        );
        // Text with serifs has them in all scripts, if there is such a font.
        let all = store.fallback(Some("ja"), has_serifs("source serif 4"));
        assert_eq!(all[26], FontSource::family("Noto Serif JP"));
        assert!(all.contains(&FontSource::family("Noto Sans JP")) && !has_serifs("Noto Sans"));
        // The one that someone has chosen counts more than that of the system.
        let mut theme = crate::style::theme::current();
        theme.language = Some("zh-TW".into());
        crate::style::theme::set(theme);
        assert_eq!(
            first(&store, "漢字", None),
            FontSource::family("Noto Sans TC")
        );
    }

    #[test]
    fn variable_fonts_have_all_weights() {
        let store = test_store();
        for weight in [100, 450, 900, 1000] {
            let italic = FontStyleRequest::Italic;
            let font = store.best_match("inter", weight, italic, 100.0).unwrap();
            assert_eq!(font.file, "fonts/Inter-Italic.ttf");
        }
    }

    #[test]
    fn fonts_of_the_registry_exist() {
        for family in test_store().families.values() {
            for variant in &family.variants {
                let path = assets_dir().join(&variant.file);
                assert!(path.exists(), "{path:?} is missing");
            }
        }
    }

    #[test]
    fn resolve_unknown_family() {
        let store = test_store();
        assert_eq!(store.resolve_family("Comic Sans MS"), None);
    }

    // ── Weight matching ─────────────────────────────────────────────

    #[test]
    fn best_match_exact_weight() {
        let store = test_store();
        let v = store
            .best_match("vend sans", 400, FontStyleRequest::Normal, 100.0)
            .unwrap();
        assert_eq!(v.weight, 400);
        assert!(!v.italic);
    }

    #[test]
    fn best_match_weight_down_then_up() {
        let store = test_store();
        // Request 350 (<=400) → should go down to 300
        let v = store
            .best_match("vend sans", 350, FontStyleRequest::Normal, 100.0)
            .unwrap();
        assert_eq!(v.weight, 300);
    }

    #[test]
    fn best_match_weight_up_then_down() {
        let store = test_store();
        // Request 550 (>=500) → should go up to 600
        let v = store
            .best_match("vend sans", 550, FontStyleRequest::Normal, 100.0)
            .unwrap();
        assert_eq!(v.weight, 600);
    }

    #[test]
    fn best_match_italic() {
        let store = test_store();
        let v = store
            .best_match("vend sans", 400, FontStyleRequest::Italic, 100.0)
            .unwrap();
        assert!(v.italic);
        assert_eq!(v.weight, 400);
    }

    #[test]
    fn best_match_italic_bold() {
        let store = test_store();
        let v = store
            .best_match("vend sans", 700, FontStyleRequest::Italic, 100.0)
            .unwrap();
        assert!(v.italic);
        assert_eq!(v.weight, 700);
    }

    #[test]
    fn best_match_italic_fallback_to_normal() {
        let store = test_store();
        // Comfortaa has no italic variants
        let v = store
            .best_match("comfortaa", 400, FontStyleRequest::Italic, 100.0)
            .unwrap();
        assert_eq!(v.weight, 400);
    }

    #[test]
    fn best_match_no_such_family() {
        let store = test_store();
        assert!(
            store
                .best_match("nonexistent", 400, FontStyleRequest::Normal, 100.0)
                .is_none()
        );
    }

    // ── Parsing helpers ─────────────────────────────────────────────

    #[test]
    fn parse_font_weight_keywords() {
        assert_eq!(parse_font_weight("thin"), Some(100));
        assert_eq!(parse_font_weight("normal"), Some(400));
        assert_eq!(parse_font_weight("bold"), Some(700));
        assert_eq!(parse_font_weight("black"), Some(900));
        assert_eq!(parse_font_weight("extrablack"), Some(950));
    }

    #[test]
    fn parse_font_weight_numeric() {
        assert_eq!(parse_font_weight("400"), Some(400));
        assert_eq!(parse_font_weight("1"), Some(1));
        assert_eq!(parse_font_weight("1000"), Some(1000));
        assert_eq!(parse_font_weight("0"), None);
        assert_eq!(parse_font_weight("1001"), None);
    }

    #[test]
    fn parse_font_stretch_keywords() {
        assert_eq!(parse_font_stretch("ultra-condensed"), Some(50.0));
        assert_eq!(parse_font_stretch("normal"), Some(100.0));
        assert_eq!(parse_font_stretch("ultra-expanded"), Some(200.0));
    }

    #[test]
    fn parse_font_stretch_numeric() {
        assert_eq!(parse_font_stretch("75"), Some(75.0));
        assert_eq!(parse_font_stretch("125%"), Some(125.0));
    }

    #[test]
    fn parse_font_style_values() {
        assert_eq!(parse_font_style("normal"), Some(FontStyleRequest::Normal));
        assert_eq!(parse_font_style("italic"), Some(FontStyleRequest::Italic));
        assert_eq!(
            parse_font_style("oblique"),
            Some(FontStyleRequest::Oblique(14.0))
        );
        assert_eq!(
            parse_font_style("oblique 20deg"),
            Some(FontStyleRequest::Oblique(20.0))
        );
        assert_eq!(
            parse_font_style("oblique 12"),
            Some(FontStyleRequest::Oblique(12.0))
        );
    }

    #[test]
    fn variations_as_in_css() {
        let all = |css| parse_variations(css, optical_size(12.0));
        let expected = |more: &[(&[u8; 4], f32)]| {
            let all = FontVariations::builder().set(FontVariationTag::OPTICAL_SIZE, 12.0);
            let add = |all: bevy::text::FontVariationsBuilder, (tag, value): &(&[u8; 4], f32)| {
                all.set(FontVariationTag::new(tag), *value)
            };
            more.iter().fold(all, add).build()
        };
        assert_eq!(all(""), expected(&[]));
        assert_eq!(
            all("\"wght\" 350, 'wdth' 80,CASL  -0.5"),
            expected(&[(b"wght", 350.0), (b"wdth", 80.0), (b"CASL", -0.5)])
        );
        assert_eq!(all("weight 3, wght, wght x, wght NaN, é€ 4"), expected(&[]));
    }

    #[test]
    fn one_font_out_of_many() {
        let read = |name: &str| std::fs::read(assets_dir().join("fonts").join(name)).unwrap();
        let fonts = [read("Felipa-Regular.ttf"), read("Tangerine-Bold.ttf")];
        // Both after each other, with a header that says where they are
        let mut both = b"ttcf\0\x01\0\0\0\0\0\x02".to_vec();
        let starts = [20, 20 + fonts[0].len()];
        for start in starts {
            both.extend((start as u32).to_be_bytes());
        }
        for (start, font) in starts.iter().zip(&fonts) {
            let mut font = font.clone();
            let count = usize::from(u16::from_be_bytes([font[4], font[5]]));
            for i in 0..count {
                let at = 12 + 16 * i + 8;
                let old = u32::from_be_bytes(font[at..at + 4].try_into().unwrap());
                font[at..at + 4].copy_from_slice(&(old + *start as u32).to_be_bytes());
            }
            both.extend(font);
        }
        let glyphs = |data: &[u8]| {
            let face = ttf_parser::Face::parse(data, 0).unwrap();
            (face.number_of_glyphs(), face.weight().to_number())
        };
        for (i, font) in fonts.iter().enumerate() {
            let one = single(both.clone(), i as u32).unwrap();
            assert_eq!(glyphs(&one), glyphs(font));
        }
        assert!(single(both.clone(), 2).is_none());
        assert!(single(fonts[0].clone(), 1).is_none());
        // Broken ones are only refused.
        for length in 0..400 {
            let _ = single(both[..length].to_vec(), 1);
        }
    }
}
