//! Font discovery, cell metrics, per-cell shaping and glyph rasterization.
//!
//! Built on cosmic-text, which provides system font discovery (fontdb),
//! automatic font fallback, HarfBuzz-compatible shaping and swash rasterization.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::FxHashMap as HashMap;
use std::sync::{LazyLock, Mutex};

use cosmic_text::{
    Attrs, Buffer, CacheKey, Family, FontSystem, Metrics, Shaping, Style, SwashCache,
    SwashContent, Weight, Wrap,
};

/// Preferred monospace families, in order. The first one installed wins.
const PREFERRED_FAMILIES: &[&str] = &[
    "JetBrains Mono",
    "JetBrainsMono Nerd Font",
    "Fira Code",
    "Cascadia Code",
    "Hack",
    "Source Code Pro",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Liberation Mono",
    "Ubuntu Mono",
];

/// Default font size in points (KDE's standard monospace size).
pub(crate) const DEFAULT_FONT_SIZE: f32 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FontStyle {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl FontStyle {
    pub(crate) fn new(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Self::Regular,
            (true, false) => Self::Bold,
            (false, true) => Self::Italic,
            (true, true) => Self::BoldItalic,
        }
    }
}

/// A shaped glyph, positioned relative to the cell origin's baseline.
#[derive(Clone)]
pub(crate) struct ShapedGlyph {
    /// The glyph as laid out relative to the cell's origin on the baseline. Its exact on-screen
    /// position (and so the sub-pixel variant to rasterize) is resolved when drawing.
    pub glyph: cosmic_text::LayoutGlyph,
}

impl ShapedGlyph {
    /// Rasterization key and whole-pixel position for this glyph with the cell's baseline origin
    /// at (`x`, `y`): the fractional part of `x` selects a sub-pixel-shifted rasterization.
    pub(crate) fn place(&self, x: f32, y: f32) -> (CacheKey, i32, i32) {
        let physical = self.glyph.physical((x, y), 1.0);
        (physical.cache_key, physical.x, physical.y)
    }
}

/// The glyphs drawn in one cell, each with the x offset to draw it with.
pub(crate) type CellGlyphs = Vec<(ShapedGlyph, f32)>;

/// A rasterized glyph bitmap in RGBA8 (premultiplied).
pub(crate) struct RasterGlyph {
    pub width: u32,
    pub height: u32,
    pub left: i32,
    pub top: i32,
    pub is_color: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct CellMetrics {
    pub width: f32,
    pub height: f32,
    /// Distance from the top of the cell to the baseline.
    pub baseline: f32,
    /// Distance below the baseline to the underline's top edge.
    pub underline_offset: f32,
    pub stroke: f32,
    /// Distance above the baseline to the strikeout's top edge.
    pub strikeout_offset: f32,
}

/// The system font database, shared by every terminal tab (loading it is expensive).
struct SharedFonts {
    system: Mutex<FontSystem>,
    family: String,
    emoji_family: Option<String>,
}

static SHARED: LazyLock<SharedFonts> = LazyLock::new(|| {
    let system = FontSystem::new();
    let family = pick_family(&system);
    let emoji_family =
        EMOJI_FAMILIES.iter().find(|n| is_installed(&system, n)).map(|n| (*n).to_owned());
    log::info!("using font family: {family} (emoji: {emoji_family:?})");
    SharedFonts { system: Mutex::new(system), family, emoji_family }
});

/// Font metrics from the GUI toolkit for a font at a pixel size.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ReferenceMetrics {
    pub advance: f32,
    pub ascent: f32,
    pub descent: f32,
    pub leading: f32,
}

type ReferenceMetricsFn = fn(&str, f32) -> Option<ReferenceMetrics>;
static REFERENCE_METRICS: std::sync::OnceLock<ReferenceMetricsFn> = std::sync::OnceLock::new();

/// Use the GUI toolkit's metrics (when available) for cell width, baseline and line height, so the
/// terminal's text is sized and spaced exactly like the same font elsewhere on the desktop.
pub(crate) fn set_reference_metrics(provider: ReferenceMetricsFn) {
    let _ = REFERENCE_METRICS.set(provider);
}

/// Load the system font database ahead of time (e.g. on a background thread at startup).
pub(crate) fn preload() {
    LazyLock::force(&SHARED);
}

fn system() -> std::sync::MutexGuard<'static, FontSystem> {
    SHARED.system.lock().unwrap_or_else(|e| e.into_inner())
}

/// The family used when none is configured (or the configured one isn't installed).
pub(crate) fn default_family() -> String {
    SHARED.family.clone()
}

/// Installed monospaced font families that can display text, sorted and deduplicated.
pub(crate) fn monospace_families() -> Vec<String> {
    let mut system = system();
    let candidates: Vec<(cosmic_text::fontdb::ID, String)> = system
        .db()
        .faces()
        .filter(|f| f.monospaced)
        .filter_map(|f| f.families.first().map(|(name, _)| (f.id, name.clone())))
        .collect();
    // Skip symbol/emoji fonts flagged as monospaced (e.g. Noto Color Emoji): they have no letters.
    let mut families: Vec<String> = candidates
        .into_iter()
        .filter(|(id, _)| {
            system.get_font(*id, Weight::NORMAL).is_some_and(|font| {
                let charmap = font.as_swash().charmap();
                charmap.map('M') != 0 && charmap.map('a') != 0
            })
        })
        .map(|(_, name)| name)
        .collect();
    families.sort_by_key(|f| f.to_lowercase());
    families.dedup();
    families
}

pub(crate) struct Fonts {
    swash: SwashCache,
    family: String,
    /// Extra space between lines, in device pixels (setting "line spacing").
    line_spacing: f32,
    /// Actual weights of the family's regular and bold faces (see `family_weights`).
    regular_weight: Weight,
    bold_weight: Weight,
    size: f32,
    pub metrics: CellMetrics,
    char_cache: HashMap<(char, FontStyle), Vec<ShapedGlyph>>,
    /// ASCII characters (most of what terminals show) by style and code, without hashing.
    ascii_cache: Vec<Option<Vec<ShapedGlyph>>>,
    shape_cache: HashMap<(String, FontStyle), Vec<ShapedGlyph>>,
    /// Ligatures of symbol runs (see `ligatures`); None when the font has none for the run.
    run_cache: HashMap<(String, FontStyle), Option<Vec<CellGlyphs>>>,
}

impl Fonts {
    /// `family` may be empty or uninstalled, in which case the default family is used.
    pub(crate) fn new(family: &str, size: f32) -> Self {
        let mut fonts = Self {
            swash: SwashCache::new(),
            family: String::new(),
            line_spacing: 0.0,
            regular_weight: Weight::NORMAL,
            bold_weight: Weight::BOLD,
            size,
            metrics: CellMetrics {
                width: 1.0,
                height: 1.0,
                baseline: 1.0,
                underline_offset: 1.0,
                stroke: 1.0,
                strikeout_offset: 1.0,
            },
            char_cache: HashMap::default(),
            ascii_cache: vec![None; 4 * 128],
            shape_cache: HashMap::default(),
            run_cache: HashMap::default(),
        };
        fonts.set_font(family, size);
        fonts
    }

    /// Change the font family and pixel size.
    pub(crate) fn set_font(&mut self, family: &str, size: f32) {
        self.family = resolve_family(family);
        (self.regular_weight, self.bold_weight) = family_weights(&self.family);
        self.set_size(size);
    }

    /// Extra space between lines in device pixels; the text stays vertically centered.
    pub(crate) fn set_line_spacing(&mut self, px: f32) {
        let px = px.clamp(0.0, 200.0).round();
        if px != self.line_spacing {
            self.line_spacing = px;
            self.metrics = self.compute_metrics();
        }
    }

    /// Change the pixel size and recompute cell metrics. Invalidates shaping caches.
    pub(crate) fn set_size(&mut self, size: f32) {
        self.size = size.clamp(4.0, 200.0);
        self.char_cache.clear();
        self.ascii_cache.fill(None);
        self.shape_cache.clear();
        self.run_cache.clear();
        self.swash.image_cache.clear();
        self.metrics = self.compute_metrics();
    }

    fn compute_metrics(&mut self) -> CellMetrics {
        let mut metrics = self.compute_font_metrics();
        if let Some(reference) = REFERENCE_METRICS.get().and_then(|f| f(&self.family, self.size)) {
            // The toolkit's own metrics for this font and size; rows stay whole pixels.
            let leading = reference.leading.max(0.0).round();
            metrics.width = reference.advance.max(1.0);
            metrics.height = (reference.ascent + reference.descent + leading).ceil().max(1.0);
            metrics.baseline = reference.ascent.round() + (leading / 2.0).floor();
            metrics.underline_offset = metrics
                .underline_offset
                .min(metrics.height - metrics.baseline - metrics.stroke)
                .max(0.0);
        }
        // Extra line spacing: taller cells with the text centered in them.
        let half = (self.line_spacing / 2.0).floor();
        metrics.height += self.line_spacing;
        metrics.baseline += half;
        metrics
    }

    fn compute_font_metrics(&mut self) -> CellMetrics {
        let size = self.size;
        let query = cosmic_text::fontdb::Query {
            families: &[Family::Name(&self.family)],
            ..Default::default()
        };
        let mut system = system();
        let font = system.db().query(&query).and_then(|id| system.get_font(id, self.regular_weight));
        drop(system);

        let Some(font) = font else {
            // Extremely unlikely: fall back to a guess.
            return CellMetrics {
                width: (size * 0.6).round(),
                height: (size * 1.25).ceil(),
                baseline: (size * 0.95).round(),
                underline_offset: (size * 0.1).round(),
                stroke: (size / 14.0).round().max(1.0),
                strikeout_offset: (size * 0.3).round(),
            };
        };

        let swash = font.as_swash();
        let m = swash.metrics(&[]);
        let scale = size / m.units_per_em as f32;
        let ascent = m.ascent * scale;
        let descent = m.descent.abs() * scale;
        let leading = m.leading * scale;

        let glyph_id = swash.charmap().map('M');
        let advance = swash.glyph_metrics(&[]).scale(size).advance_width(glyph_id);
        let width = if advance > 0.0 { advance } else { size * 0.6 };

        // Line height as Qt computes it (QFontMetrics::height): ascent and descent each rounded up.
        let height = (ascent.ceil() + descent.ceil() + leading.round()).max(1.0);
        let baseline = ascent.ceil() + (leading.round() / 2.0).floor();
        let stroke = (m.stroke_size * scale).round().max(1.0);
        let underline_offset = (-m.underline_offset * scale).round().max(1.0);
        let strikeout_offset = if m.strikeout_offset > 0.0 {
            (m.strikeout_offset * scale).round()
        } else {
            (m.x_height * scale / 2.0).round()
        };

        CellMetrics {
            // The exact advance (not rounded to whole pixels), so lines are as long as Qt's text;
            // glyphs are drawn with sub-pixel positioning to stay sharp.
            width: width.max(1.0),
            height,
            baseline,
            underline_offset: underline_offset.min(height - baseline - stroke).max(0.0),
            stroke,
            strikeout_offset,
        }
    }

    /// Shape the text of a single cell (a base char plus any combining characters).
    pub(crate) fn shape(&mut self, c: char, zerowidth: Option<&[char]>, style: FontStyle) -> &[ShapedGlyph] {
        match zerowidth {
            None | Some([]) if c.is_ascii() => {
                let slot = style as usize * 128 + c as usize;
                if self.ascii_cache[slot].is_none() {
                    let glyphs = self.shape_uncached(c.encode_utf8(&mut [0; 4]), style, false);
                    self.ascii_cache[slot] = Some(glyphs);
                }
                self.ascii_cache[slot].as_deref().unwrap_or_default()
            },
            None | Some([]) => {
                if !self.char_cache.contains_key(&(c, style)) {
                    let glyphs =
                        self.shape_uncached(c.encode_utf8(&mut [0; 4]), style, is_emoji(c, &[]));
                    self.char_cache.insert((c, style), glyphs);
                }
                &self.char_cache[&(c, style)]
            },
            Some(zw) => {
                let mut text = String::with_capacity(4 * (zw.len() + 1));
                text.push(c);
                text.extend(zw);
                let key = (text, style);
                if !self.shape_cache.contains_key(&key) {
                    let glyphs = self.shape_uncached(&key.0, style, is_emoji(c, zw));
                    self.shape_cache.insert(key.clone(), glyphs);
                }
                &self.shape_cache[&key]
            },
        }
    }

    /// Ligatures for a run of ASCII symbols shown in consecutive cells (e.g. `->`, `!=`): for each
    /// cell, the glyphs to draw there and the x offset to draw them with (so each glyph lands on
    /// its own cell, whatever the font's advances). None if shaping the run as a whole gives the
    /// same glyphs as shaping each cell, i.e. the font has no ligature here.
    pub(crate) fn ligatures(&mut self, run: &str, style: FontStyle) -> Option<&[CellGlyphs]> {
        let key = (run.to_owned(), style);
        if !self.run_cache.contains_key(&key) {
            let shaped = self.ligatures_uncached(run, style);
            // Keep the cache small: runs are usually a handful of operators.
            if self.run_cache.len() > 4096 {
                self.run_cache.clear();
            }
            self.run_cache.insert(key.clone(), shaped);
        }
        self.run_cache[&key].as_deref()
    }

    fn ligatures_uncached(&mut self, run: &str, style: FontStyle) -> Option<Vec<CellGlyphs>> {
        debug_assert!(run.is_ascii());
        let glyphs = self.shape_uncached(run, style, false);
        // The same glyphs as cell by cell: nothing to do.
        let single: Vec<(u16, usize)> = run
            .chars()
            .flat_map(|c| self.shape(c, None, style).iter().map(|g| (g.glyph.glyph_id, g.glyph.start)).collect::<Vec<_>>())
            .collect();
        let same = glyphs.len() == single.len()
            && glyphs.iter().zip(&single).all(|(g, (id, _))| g.glyph.glyph_id == *id);
        if same {
            return None;
        }
        // Each glyph goes to the cell its cluster starts at (ASCII: byte index = cell index), at
        // its offset within the cluster.
        let mut cells: Vec<CellGlyphs> = vec![Vec::new(); run.len()];
        let mut cluster_x = 0.0;
        let mut cluster_start = usize::MAX;
        for glyph in glyphs {
            let start = glyph.glyph.start.min(run.len() - 1);
            if start != cluster_start {
                cluster_start = start;
                cluster_x = glyph.glyph.x;
            }
            cells[start].push((glyph, -cluster_x));
        }
        Some(cells)
    }

    fn shape_uncached(&mut self, text: &str, style: FontStyle, emoji: bool) -> Vec<ShapedGlyph> {
        let (weight, slant) = match style {
            FontStyle::Regular => (self.regular_weight, Style::Normal),
            FontStyle::Bold => (self.bold_weight, Style::Normal),
            FontStyle::Italic => (self.regular_weight, Style::Italic),
            FontStyle::BoldItalic => (self.bold_weight, Style::Italic),
        };
        // Emoji go straight to the color emoji font; everything else uses the primary
        // family, with cosmic-text's automatic fallback for missing glyphs.
        let (family, weight) = match &SHARED.emoji_family {
            Some(name) if emoji => (name.as_str(), Weight::NORMAL),
            _ => (self.family.as_str(), weight),
        };
        let attrs = Attrs::new().family(Family::Name(family)).weight(weight).style(slant);

        let mut system = system();
        let mut buffer = Buffer::new(&mut system, Metrics::new(self.size, self.metrics.height));
        buffer.set_wrap(Wrap::None);
        buffer.set_text(text, &attrs, Shaping::Advanced, None);
        buffer.shape_until_scroll(&mut system, false);

        let mut out = Vec::new();
        for run in buffer.layout_runs() {
            for glyph in run.glyphs {
                out.push(ShapedGlyph { glyph: glyph.clone() });
            }
        }
        out
    }

    /// Rasterize a glyph to premultiplied RGBA8. Returns `None` for empty glyphs.
    pub(crate) fn rasterize(&mut self, key: CacheKey) -> Option<RasterGlyph> {
        let image = self.swash.get_image_uncached(&mut system(), key)?;
        let width = image.placement.width;
        let height = image.placement.height;
        if width == 0 || height == 0 {
            return None;
        }

        let pixels = (width * height) as usize;
        let mut data = Vec::with_capacity(pixels * 4);
        let is_color = match image.content {
            SwashContent::Mask => {
                for &a in &image.data[..pixels] {
                    data.extend_from_slice(&[a, a, a, a]);
                }
                false
            },
            SwashContent::SubpixelMask => {
                for px in image.data.as_chunks::<4>().0.iter().take(pixels) {
                    let a = ((px[0] as u16 + px[1] as u16 + px[2] as u16) / 3) as u8;
                    data.extend_from_slice(&[a, a, a, a]);
                }
                false
            },
            SwashContent::Color => {
                for px in image.data.as_chunks::<4>().0.iter().take(pixels) {
                    let a = px[3] as u16;
                    let pm = |c: u8| ((c as u16 * a + 127) / 255) as u8;
                    data.extend_from_slice(&[pm(px[0]), pm(px[1]), pm(px[2]), px[3]]);
                }
                true
            },
        };

        Some(RasterGlyph {
            width,
            height,
            left: image.placement.left,
            top: image.placement.top,
            is_color,
            data,
        })
    }
}

const EMOJI_FAMILIES: &[&str] = &["Noto Color Emoji", "Twemoji", "JoyPixels", "Apple Color Emoji"];

/// Whether a cell should be rendered with the color emoji font.
fn is_emoji(c: char, zerowidth: &[char]) -> bool {
    zerowidth.contains(&'\u{FE0F}') || matches!(c as u32, 0x1F000..=0x1FAFF)
}

/// The weights to request for regular and bold text in `family`.
///
/// cosmic-text only uses a named family when one of its faces has *exactly* the requested
/// weight; otherwise every character falls back to some other font. Many fonts don't use the
/// standard 400/700 (Terminess's "Regular" is 500, for example), so pick the family's real
/// weights: the face closest to 400 for regular text and closest to 700 for bold.
fn family_weights(family: &str) -> (Weight, Weight) {
    let system = system();
    let weights: Vec<u16> = system
        .db()
        .faces()
        .filter(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(family)))
        .map(|f| f.weight.0)
        .collect();
    let closest = |target: u16| {
        weights.iter().copied().min_by_key(|w| (w.abs_diff(target), *w)).map_or(Weight(target), Weight)
    };
    let regular = closest(400);
    let bold = closest(700);
    // A family without a real bold face: request a weight that exists rather than losing the family.
    (regular, if bold.0 > regular.0 { bold } else { regular })
}

fn resolve_family(family: &str) -> String {
    if family.is_empty() || !is_installed(&system(), family) {
        default_family()
    } else {
        family.to_owned()
    }
}

fn is_installed(system: &FontSystem, name: &str) -> bool {
    system
        .db()
        .faces()
        .any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)))
}

fn pick_family(system: &FontSystem) -> String {
    let db = system.db();
    if let Some(name) = PREFERRED_FAMILIES.iter().find(|n| is_installed(system, n)) {
        return (*name).to_owned();
    }

    // Any monospaced face will do.
    db.faces()
        .find(|f| f.monospaced)
        .and_then(|f| f.families.first().map(|(n, _)| n.clone()))
        .unwrap_or_else(|| "monospace".to_owned())
}
