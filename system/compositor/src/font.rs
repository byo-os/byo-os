//! Font store — TOML-based font registry with CSS Fonts Level 4 matching.

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::asset::io::file::FileAssetReader;
use bevy::prelude::*;
use bevy::text::{FontCx, FontVariationTag, FontVariations};
use serde::Deserialize;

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
}

/// A font for a language that writes the characters which it shares with others in its
/// own way.
#[derive(Debug, Clone, Deserialize)]
struct HanFont {
    lang: String,
    family: String,
}

#[derive(Deserialize)]
struct FontFamilyDef {
    name: String,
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
            families.insert(canonical.clone(), FontFamily { name, variants });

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
        self.loaded
            .values()
            .any(|font| assets.get_load_state(font).is_some_and(|s| s.is_loading()))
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

    /// Where characters of a text come from that its font doesn't have.
    fn fallback(&self, text: &str, lang: Option<&str>) -> Vec<FontSource> {
        let lang = lang.and_then(han_lang).or_else(|| guess_lang(text));
        let lang = lang.or_else(|| han_lang(&self.lang)).unwrap_or_default();
        let (first, rest): (Vec<_>, Vec<_>) =
            self.fallback.han.iter().partition(|h| h.lang == lang);
        let han = first.into_iter().chain(rest).map(|h| &h.family);
        let families = self.fallback.families.iter().chain(han);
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
            if !self.families.contains_key(family) {
                sources.push(FontSource::family(family));
            } else if let Some(font) = self.resolve_font(family, query, asset_server) {
                sources.push(font.into());
            }
        }
        // All fonts have these.
        if !text.is_ascii() {
            sources.extend(self.fallback(text, lang));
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
        sources.extend(self.fallback("", None));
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
pub fn optical_size(font_size: f32) -> FontVariations {
    FontVariations::builder()
        .set(FontVariationTag::new(b"opsz"), font_size)
        .build()
}

/// Which of the languages in `fallback.han` a BCP 47 tag or a POSIX locale means.
fn han_lang(tag: &str) -> Option<&'static str> {
    let tag = tag.split(['.', '@']).next()?.to_lowercase();
    let mut parts = tag.split(['-', '_']);
    match parts.next()? {
        "ja" => Some("ja"),
        "ko" => Some("ko"),
        "yue" => Some("zh-Hant"),
        "zh" => {
            let traditional = parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo"));
            Some(if traditional { "zh-Hant" } else { "zh-Hans" })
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

/// Read and parse `assets/fonts/fonts.toml`, insert `FontStore` resource, and tell the
/// text engine about the fonts to fall back to. It reads those when it needs them.
pub fn setup_font_store(mut commands: Commands, mut font_cx: ResMut<FontCx>) {
    let toml_bytes = include_str!("../../../assets/fonts/fonts.toml");
    let mut store = FontStore::from_toml(toml_bytes);
    let locale = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    store.lang = ["LC_ALL", "LC_CTYPE", "LANG"]
        .into_iter()
        .find_map(locale)
        .unwrap_or_default();

    font_cx
        .collection
        .load_fonts_from_paths(["fonts/noto", "nudge"].map(|f| assets_dir().join(f)));
    // What our own programs need doesn't depend on any file.
    font_cx
        .collection
        .register_fonts(SYMBOLS.to_vec().into(), None);
    let han = store.fallback.han.iter().map(|h| &h.family);
    let missing: Vec<_> = store
        .fallback
        .families
        .iter()
        .chain(han)
        // Noto has the same.
        .filter(|f| *f != "Nudge Emoji" && font_cx.collection.family_id(f).is_none())
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        info!(
            "some scripts depend on the system's fonts, run assets/fonts/fetch.sh to get: {} (not in {})",
            missing.join(", "),
            assets_dir().join("fonts/noto").display()
        );
    }
    // For emoji that aren't in the first font, whatever the text is.
    let is_there = |f: &&String| font_cx.collection.family_id(f).is_some();
    let emoji = store.fallback.families.iter().find(is_there).cloned();
    if let Some(emoji) = emoji.filter(|e| e.contains("Emoji")) {
        let _ = font_cx.set_emoji_family(&emoji);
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
    fn languages_choose_between_han_fonts() {
        let mut store = test_store();
        let first = |store: &FontStore, text, lang| {
            let all = store.fallback(text, lang);
            assert_eq!(all.len(), 29);
            all[25].clone()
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
}
