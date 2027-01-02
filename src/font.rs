//! Font discovery, cell metrics, per-cell shaping and glyph rasterization.
//!
//! Built on cosmic-text, which provides system font discovery (fontdb),
//! automatic font fallback, HarfBuzz-compatible shaping and swash rasterization.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};
#[cfg(windows)]
use std::path::PathBuf;
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

use cosmic_text::skrifa::{FontRef, MetadataProvider};
use cosmic_text::{
    Attrs, Buffer, CacheKey, CacheKeyFlags, Family, FontSystem, LayoutGlyph, Metrics, Shaping,
    Style, SwashCache, SwashContent, Weight, Wrap,
};

/// Preferred monospace families, in order. The first one installed wins.
const PREFERRED_FAMILIES: &[&str] = &[
    "JetBrains Mono",
    "JetBrainsMono Nerd Font",
    "Fira Code",
    "Cascadia Code",
    "Cascadia Mono",
    "Consolas",
    "Hack",
    "Source Code Pro",
    "DejaVu Sans Mono",
    "Noto Sans Mono",
    "Liberation Mono",
    "Ubuntu Mono",
];

/// Default font size in points (KDE's standard monospace size).
pub(crate) const DEFAULT_FONT_SIZE: f32 = 10.0;

/// Upper bound on non-ASCII / combining / ligature shaping cache entries per terminal tab.
const MAX_SHAPING_CACHE: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum FontStyle {
    Regular = 0,
    Bold = 1,
    Italic = 2,
    BoldItalic = 3,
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

/// Compact shaped glyph storing only the fields required to compute `CacheKey` and screen position
/// (much smaller than `cosmic_text::LayoutGlyph`).
#[derive(Clone, Copy)]
pub(crate) struct ShapedGlyph {
    pub font_id: cosmic_text::fontdb::ID,
    pub glyph_id: u16,
    pub font_size: f32,
    pub x: f32,
    pub y: f32,
    pub x_offset: f32,
    pub y_offset: f32,
    pub font_weight: Weight,
    pub cache_key_flags: CacheKeyFlags,
    pub start: usize,
}

impl ShapedGlyph {
    fn from_layout(g: &LayoutGlyph) -> Self {
        Self {
            font_id: g.font_id,
            glyph_id: g.glyph_id,
            font_size: g.font_size,
            x: g.x,
            y: g.y,
            x_offset: g.x_offset,
            y_offset: g.y_offset,
            font_weight: g.font_weight,
            cache_key_flags: g.cache_key_flags,
            start: g.start,
        }
    }

    /// Rasterization key and whole-pixel position for this glyph with the cell's baseline origin
    /// at (`x`, `y`): the fractional part of `x` selects a sub-pixel-shifted rasterization.
    pub(crate) fn place(&self, x: f32, y: f32) -> (CacheKey, i32, i32) {
        let x_offset = self.font_size * self.x_offset;
        let y_offset = self.font_size * self.y_offset;
        CacheKey::new(
            self.font_id,
            self.glyph_id,
            self.font_size,
            (self.x + x_offset + x, (self.y - y_offset + y).trunc()),
            self.font_weight,
            self.cache_key_flags,
        )
    }
}

/// Inline storage for a cell's shaped glyphs: avoids heap allocation in the 99% single-glyph case.
#[derive(Clone)]
pub(crate) enum GlyphList {
    Empty,
    One(ShapedGlyph),
    Many(Box<[ShapedGlyph]>),
}

impl GlyphList {
    fn from_vec(v: Vec<ShapedGlyph>) -> Self {
        match v.len() {
            0 => Self::Empty,
            1 => Self::One(v[0]),
            _ => Self::Many(v.into_boxed_slice()),
        }
    }

    pub(crate) fn as_slice(&self) -> &[ShapedGlyph] {
        match self {
            Self::Empty => &[],
            Self::One(g) => std::slice::from_ref(g),
            Self::Many(s) => s,
        }
    }
}

/// The glyphs drawn in one ligature cell, each with the x offset to draw it with.
pub(crate) type CellGlyphs = Vec<(ShapedGlyph, f32)>;

/// A rasterized glyph bitmap: R8 alpha mask (`!is_color`) or premultiplied RGBA8 (`is_color`).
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

/// Global font system + swash rasterizer cache shared by every terminal tab.
/// Sharing `SwashCache` avoids duplicating swash `ScaleContext` scratch buffers per pane/tab,
/// with zero extra locking since rasterization already holds this mutex.
pub(crate) struct FontEngine {
    pub(crate) system: FontSystem,
    pub(crate) swash: SwashCache,
}

impl std::ops::Deref for FontEngine {
    type Target = FontSystem;
    fn deref(&self) -> &Self::Target {
        &self.system
    }
}

impl std::ops::DerefMut for FontEngine {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.system
    }
}

/// The system font database, shared by every terminal tab (loading it is expensive).
struct SharedFonts {
    engine: Mutex<FontEngine>,
    family: String,
    emoji_family: Option<String>,
}

/// Shared shaping cache across tabs using the same `(family, px_size)`, hydrated on tab creation
/// and updated only on cache misses (zero locking on hot-path hits).
#[derive(Clone)]
struct SharedShapingCache {
    ascii_cache: Vec<Option<GlyphList>>,
    char_cache: HashMap<(char, FontStyle), GlyphList>,
    run_cache: [HashMap<String, Option<Vec<CellGlyphs>>>; 4],
}

impl Default for SharedShapingCache {
    fn default() -> Self {
        Self {
            ascii_cache: vec![None; 4 * 128],
            char_cache: HashMap::default(),
            run_cache: std::array::from_fn(|_| HashMap::default()),
        }
    }
}

const MAX_SHAPING_POOL_ENTRIES: usize = 16;

static SHAPING_POOL: LazyLock<Mutex<HashMap<(String, u32), SharedShapingCache>>> =
    LazyLock::new(|| Mutex::new(HashMap::default()));

#[cfg(windows)]
static SYSTEM_FONTS_LOADED: AtomicBool = AtomicBool::new(false);
#[cfg(windows)]
static PENDING_FONT_FILES: LazyLock<Mutex<Vec<PathBuf>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

#[cfg(windows)]
fn normalize_font_key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Windows fast-start font seeding: load only the first installed preferred monospace family plus
/// `seguiemj.ttf` (~2–5 ms) so the first frame and shell spawn immediately without blocking on all
/// 500+ files in `C:\Windows\Fonts`. Remaining font files load in small background batches (or on
/// demand when a fallback glyph / custom font / Settings font list needs them).
#[cfg(windows)]
fn build_initial_font_system() -> FontSystem {
    let mut dirs = Vec::with_capacity(2);
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let user_fonts = PathBuf::from(local).join(r"Microsoft\Windows\Fonts");
        if user_fonts.is_dir() {
            dirs.push(user_fonts);
        }
    }
    let system_fonts = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
        .join("Fonts");
    if system_fonts.is_dir() {
        dirs.push(system_fonts);
    }

    let mut all_files: Vec<(String, PathBuf)> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
                continue;
            };
            if !ext.eq_ignore_ascii_case("ttf")
                && !ext.eq_ignore_ascii_case("ttc")
                && !ext.eq_ignore_ascii_case("otf")
            {
                continue;
            }
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .map(normalize_font_key)
                .unwrap_or_default();
            if !stem.is_empty() {
                all_files.push((stem, path));
            }
        }
    }

    // Map each preferred family to its typical Windows filename prefix.
    const SEED_PREFIXES: &[(&str, &str)] = &[
        ("JetBrains Mono", "jetbrainsmono"),
        ("JetBrainsMono Nerd Font", "jetbrainsmononerdfont"),
        ("Fira Code", "firacode"),
        ("Cascadia Code", "cascadiacode"),
        ("Cascadia Mono", "cascadiamono"),
        ("Consolas", "consola"),
        ("Hack", "hack"),
        ("Source Code Pro", "sourcecodepro"),
        ("DejaVu Sans Mono", "dejavusansmono"),
        ("Noto Sans Mono", "notosansmono"),
        ("Liberation Mono", "liberationmono"),
        ("Ubuntu Mono", "ubuntumono"),
    ];

    let chosen_prefix = SEED_PREFIXES
        .iter()
        .find(|(_, prefix)| all_files.iter().any(|(stem, _)| stem.starts_with(prefix)))
        .map(|(_, prefix)| *prefix);

    let Some(prefix) = chosen_prefix else {
        SYSTEM_FONTS_LOADED.store(true, Ordering::Release);
        return FontSystem::new();
    };

    let mut db = cosmic_text::fontdb::Database::new();
    let mut remaining = Vec::with_capacity(all_files.len());
    for (stem, path) in all_files {
        if stem.starts_with(prefix) || stem == "seguiemj" {
            let _ = db.load_font_file(&path);
        } else {
            remaining.push(path);
        }
    }

    if db.is_empty() {
        SYSTEM_FONTS_LOADED.store(true, Ordering::Release);
        return FontSystem::new();
    }

    *PENDING_FONT_FILES
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = remaining;

    // Load remaining system fonts incrementally in the background after initial paint & shell spawn.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_millis(350));
        drain_pending_fonts_in_batches(true);
    });

    FontSystem::new_with_locale_and_db("en-US".to_owned(), db)
}

#[cfg(windows)]
fn drain_pending_fonts_in_batches(yield_between: bool) {
    const BATCH_SIZE: usize = 24;
    loop {
        let batch: Vec<PathBuf> = {
            let mut pending = PENDING_FONT_FILES
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if pending.is_empty() {
                SYSTEM_FONTS_LOADED.store(true, Ordering::Release);
                return;
            }
            let take = pending.len().min(BATCH_SIZE);
            pending.drain(..take).collect()
        };
        {
            let mut engine = lock_system();
            let db = engine.db_mut();
            for path in &batch {
                let _ = db.load_font_file(path);
            }
        }
        if yield_between {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

/// Try loading only the pending font files whose filename matches `family` (~2 ms), avoiding a
/// full system font scan when a profile uses a custom font (e.g. Iosevka, Cascadia, Hack).
#[cfg(windows)]
fn try_load_matching_pending_fonts(family: &str) -> bool {
    if SYSTEM_FONTS_LOADED.load(Ordering::Acquire) {
        return false;
    }
    let key = normalize_font_key(family);
    if key.is_empty() {
        return false;
    }
    let matched: Vec<PathBuf> = {
        let mut pending = PENDING_FONT_FILES
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut found = Vec::new();
        let mut i = 0;
        while i < pending.len() {
            let stem = pending[i]
                .file_stem()
                .and_then(|s| s.to_str())
                .map(normalize_font_key)
                .unwrap_or_default();
            if stem.starts_with(&key) || (key.len() >= 4 && stem.contains(&key)) {
                found.push(pending.swap_remove(i));
            } else {
                i += 1;
            }
        }
        found
    };
    if matched.is_empty() {
        return false;
    }
    let mut engine = lock_system();
    let db = engine.db_mut();
    for path in &matched {
        let _ = db.load_font_file(path);
    }
    true
}

/// Ensure all system fonts are loaded into `SHARED.engine` (instant no-op once complete).
fn ensure_system_fonts_loaded() {
    #[cfg(windows)]
    {
        if SYSTEM_FONTS_LOADED.load(Ordering::Acquire) {
            return;
        }
        drain_pending_fonts_in_batches(false);
    }
}

static SHARED: LazyLock<SharedFonts> = LazyLock::new(|| {
    #[cfg(windows)]
    let system = build_initial_font_system();
    #[cfg(not(windows))]
    let system = FontSystem::new();
    let family = pick_family(&system);
    let emoji_family = EMOJI_FAMILIES
        .iter()
        .find(|n| is_installed(&system, n))
        .map(|n| (*n).to_owned());
    log::info!("using font family: {family} (emoji: {emoji_family:?})");
    SharedFonts {
        engine: Mutex::new(FontEngine {
            system,
            swash: SwashCache::new(),
        }),
        family,
        emoji_family,
    }
});

pub(crate) type FontSystemGuard = MutexGuard<'static, FontEngine>;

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

pub(crate) fn lock_system() -> FontSystemGuard {
    SHARED.engine.lock().unwrap_or_else(|e| e.into_inner())
}

/// The family used when none is configured (or the configured one isn't installed).
pub(crate) fn default_family() -> String {
    SHARED.family.clone()
}

/// Cached list of installed monospaced font families that can display Latin text.
///
/// Inspected via `fontdb::Database::with_face_data` + `skrifa::FontRef` without calling
/// `FontSystem::get_font`, so unused fonts are never permanently pinned in `FontSystem::font_cache`
/// and large font collections (e.g. 30+ MB CJK `.ttc` files on Windows) are inspected via
/// `fontdb`'s memory mapping instead of copying entire files into heap RAM.
static MONOSPACE_FAMILIES: LazyLock<Vec<String>> = LazyLock::new(|| {
    ensure_system_fonts_loaded();
    let has_letters = |data: &[u8], index: u32| -> bool {
        FontRef::from_index(data, index).ok().is_some_and(|font| {
            let cm = font.charmap();
            cm.map('M').is_some_and(|g| g.to_u32() != 0)
                && cm.map('a').is_some_and(|g| g.to_u32() != 0)
        })
    };

    let system = lock_system();
    let db = system.db();
    let mut seen: HashSet<String> = HashSet::default();
    let mut candidates = Vec::new();
    for face in db.faces().filter(|f| f.monospaced) {
        let Some((name, _)) = face.families.first() else {
            continue;
        };
        let key = name.to_lowercase();
        if seen.insert(key) {
            candidates.push((face.id, name.clone()));
        }
    }

    // Skip symbol/emoji fonts flagged as monospaced (e.g. Noto Color Emoji): they have no letters.
    let mut families: Vec<String> = candidates
        .into_iter()
        .filter(|(id, _)| db.with_face_data(*id, has_letters).unwrap_or(false))
        .map(|(_, name)| name)
        .collect();
    families.sort_by_key(|f| f.to_lowercase());
    families.dedup();
    families
});

/// Installed monospaced font families that can display text, sorted and deduplicated.
pub(crate) fn monospace_families() -> Vec<String> {
    MONOSPACE_FAMILIES.clone()
}

pub(crate) struct Fonts {
    /// Scratch shaping buffer reused across cache misses (avoids per-miss allocations and the
    /// wasted empty-string shaping pass of `Buffer::new`).
    scratch_buffer: Buffer,
    /// Scratch string for combining-character lookup keys without per-call heap allocation.
    scratch_key: String,
    family: String,
    /// Extra space between lines, in device pixels (setting "line spacing").
    line_spacing: f32,
    /// Actual weights of the family's regular and bold faces (see `family_weights`).
    regular_weight: Weight,
    bold_weight: Weight,
    size: f32,
    pub metrics: CellMetrics,
    char_cache: HashMap<(char, FontStyle), GlyphList>,
    /// ASCII characters (most of what terminals show) by style and code, without hashing.
    ascii_cache: Vec<Option<GlyphList>>,
    /// Combining-character clusters per style (nested map allows `&str` lookup without allocating).
    shape_cache: [HashMap<String, GlyphList>; 4],
    /// Ligatures of symbol runs per style (nested map allows `&str` lookup without allocating).
    run_cache: [HashMap<String, Option<Vec<CellGlyphs>>>; 4],
}

impl Fonts {
    /// `family` may be empty or uninstalled, in which case the default family is used.
    pub(crate) fn new(family: &str, size: f32) -> Self {
        let mut scratch_buffer = Buffer::new_empty(Metrics::new(size.clamp(4.0, 200.0), 16.0));
        scratch_buffer.set_wrap(Wrap::None);
        let mut fonts = Self {
            scratch_buffer,
            scratch_key: String::new(),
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
            shape_cache: std::array::from_fn(|_| HashMap::default()),
            run_cache: std::array::from_fn(|_| HashMap::default()),
        };
        fonts.set_font(family, size);
        fonts
    }

    fn reset_scratch_buffer(&mut self) {
        self.scratch_buffer = Buffer::new_empty(Metrics::new(self.size, self.metrics.height));
        self.scratch_buffer.set_wrap(Wrap::None);
    }

    /// Change the font family and pixel size. Returns true if anything changed.
    pub(crate) fn set_font(&mut self, family: &str, size: f32) -> bool {
        let resolved = resolve_family(family);
        let clamped = size.clamp(4.0, 200.0);
        if resolved == self.family && (clamped - self.size).abs() < 0.01 && self.metrics.width > 1.0
        {
            return false;
        }
        self.family = resolved;
        (self.regular_weight, self.bold_weight) = family_weights(&self.family);
        self.set_size(clamped);
        true
    }

    /// Extra space between lines in device pixels; the text stays vertically centered.
    pub(crate) fn set_line_spacing(&mut self, px: f32) {
        let px = px.clamp(0.0, 200.0).round();
        if px != self.line_spacing {
            self.line_spacing = px;
            self.metrics = self.compute_metrics();
            self.reset_scratch_buffer();
        }
    }

    /// Change the pixel size and recompute cell metrics. Hydrates shaping caches from the shared
    /// pool so newly opened tabs render with zero HarfBuzz warm-up.
    pub(crate) fn set_size(&mut self, size: f32) {
        self.size = size.clamp(4.0, 200.0);
        self.clear_caches();
        self.hydrate_from_pool();
        self.metrics = self.compute_metrics();
        self.reset_scratch_buffer();
    }

    fn pool_key(&self) -> (String, u32) {
        (self.family.to_ascii_lowercase(), self.size.to_bits())
    }

    fn hydrate_from_pool(&mut self) {
        if self.family.is_empty() {
            return;
        }
        let key = self.pool_key();
        let pool = SHAPING_POOL.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(cached) = pool.get(&key) {
            self.ascii_cache = cached.ascii_cache.clone();
            self.char_cache = cached.char_cache.clone();
            self.run_cache = cached.run_cache.clone();
        }
    }

    fn record_ascii_in_pool(&self, slot: usize, glyphs: &GlyphList) {
        if self.family.is_empty() {
            return;
        }
        let key = self.pool_key();
        let mut pool = SHAPING_POOL.lock().unwrap_or_else(|e| e.into_inner());
        if !pool.contains_key(&key) && pool.len() >= MAX_SHAPING_POOL_ENTRIES {
            pool.clear();
        }
        pool.entry(key).or_default().ascii_cache[slot] = Some(glyphs.clone());
    }

    fn record_char_in_pool(&self, char_key: (char, FontStyle), glyphs: &GlyphList) {
        if self.family.is_empty() {
            return;
        }
        let key = self.pool_key();
        let mut pool = SHAPING_POOL.lock().unwrap_or_else(|e| e.into_inner());
        if !pool.contains_key(&key) && pool.len() >= MAX_SHAPING_POOL_ENTRIES {
            pool.clear();
        }
        let entry = pool.entry(key).or_default();
        if entry.char_cache.len() >= MAX_SHAPING_CACHE {
            entry.char_cache.clear();
        }
        entry.char_cache.insert(char_key, glyphs.clone());
    }

    fn record_run_in_pool(&self, bucket: usize, run: &str, shaped: &Option<Vec<CellGlyphs>>) {
        if self.family.is_empty() {
            return;
        }
        let key = self.pool_key();
        let mut pool = SHAPING_POOL.lock().unwrap_or_else(|e| e.into_inner());
        if !pool.contains_key(&key) && pool.len() >= MAX_SHAPING_POOL_ENTRIES {
            pool.clear();
        }
        let entry = pool.entry(key).or_default();
        if entry.run_cache[bucket].len() >= MAX_SHAPING_CACHE {
            entry.run_cache[bucket].clear();
        }
        entry.run_cache[bucket].insert(run.to_owned(), shaped.clone());
    }

    pub(crate) fn clear_caches(&mut self) {
        self.char_cache.clear();
        self.ascii_cache.fill(None);
        for map in &mut self.shape_cache {
            map.clear();
        }
        for map in &mut self.run_cache {
            map.clear();
        }
    }

    /// Release non-essential shaping caches when a tab is hidden.
    pub(crate) fn shrink_caches(&mut self) {
        self.char_cache = HashMap::default();
        for map in &mut self.shape_cache {
            *map = HashMap::default();
        }
        for map in &mut self.run_cache {
            *map = HashMap::default();
        }
    }

    fn compute_metrics(&mut self) -> CellMetrics {
        let mut metrics = self.compute_font_metrics();
        if let Some(reference) = REFERENCE_METRICS
            .get()
            .and_then(|f| f(&self.family, self.size))
        {
            // The toolkit's own metrics for this font and size; rows stay whole pixels.
            let leading = reference.leading.max(0.0).round();
            metrics.width = reference.advance.max(1.0);
            metrics.height = (reference.ascent + reference.descent + leading)
                .ceil()
                .max(1.0);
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
            weight: self.regular_weight,
            ..Default::default()
        };
        let mut system = lock_system();
        let font = system
            .db()
            .query(&query)
            .and_then(|id| system.get_font(id, self.regular_weight));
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
    /// `wide` is true when the terminal grid allocated two cells (`Flags::WIDE_CHAR`).
    pub(crate) fn shape(
        &mut self,
        c: char,
        zerowidth: Option<&[char]>,
        style: FontStyle,
        wide: bool,
        system_guard: &mut Option<FontSystemGuard>,
    ) -> &[ShapedGlyph] {
        match zerowidth {
            None | Some([]) if c.is_ascii() => {
                let slot = style as usize * 128 + c as usize;
                if self.ascii_cache[slot].is_none() {
                    let glyphs = self.shape_uncached(
                        c.encode_utf8(&mut [0; 4]),
                        style,
                        false,
                        None,
                        system_guard,
                    );
                    let list = GlyphList::from_vec(glyphs);
                    self.record_ascii_in_pool(slot, &list);
                    self.ascii_cache[slot] = Some(list);
                }
                self.ascii_cache[slot]
                    .as_ref()
                    .map_or(&[], GlyphList::as_slice)
            }
            None | Some([]) => {
                let key = (c, style);
                if !self.char_cache.contains_key(&key) {
                    if self.char_cache.len() >= MAX_SHAPING_CACHE {
                        self.char_cache.clear();
                    }
                    let emoji = is_emoji(c, &[]);
                    let cell_w = if wide {
                        self.metrics.width * 2.0
                    } else {
                        self.metrics.width
                    };
                    let max_fallback_width = (!emoji && !is_private_use(c)).then_some(cell_w);
                    let glyphs = self.shape_uncached(
                        c.encode_utf8(&mut [0; 4]),
                        style,
                        emoji,
                        max_fallback_width,
                        system_guard,
                    );
                    let list = GlyphList::from_vec(glyphs);
                    self.record_char_in_pool(key, &list);
                    self.char_cache.insert(key, list);
                }
                self.char_cache.get(&key).map_or(&[], GlyphList::as_slice)
            }
            Some(zw) => {
                self.scratch_key.clear();
                self.scratch_key.push(c);
                self.scratch_key.extend(zw);
                let bucket = style as usize;
                if !self.shape_cache[bucket].contains_key(self.scratch_key.as_str()) {
                    if self.shape_cache[bucket].len() >= MAX_SHAPING_CACHE {
                        self.shape_cache[bucket].clear();
                    }
                    let owned = self.scratch_key.clone();
                    let emoji = is_emoji(c, zw);
                    let cell_w = if wide {
                        self.metrics.width * 2.0
                    } else {
                        self.metrics.width
                    };
                    let max_fallback_width = (!emoji && !is_private_use(c)).then_some(cell_w);
                    let glyphs = self.shape_uncached(
                        &owned,
                        style,
                        emoji,
                        max_fallback_width,
                        system_guard,
                    );
                    self.shape_cache[bucket].insert(owned, GlyphList::from_vec(glyphs));
                }
                self.shape_cache[bucket]
                    .get(self.scratch_key.as_str())
                    .map_or(&[], GlyphList::as_slice)
            }
        }
    }

    /// Ligatures for a run of ASCII symbols shown in consecutive cells (e.g. `->`, `!=`): for each
    /// cell, the glyphs to draw there and the x offset to draw them with (so each glyph lands on
    /// its own cell, whatever the font's advances). None if shaping the run as a whole gives the
    /// same glyphs as shaping each cell, i.e. the font has no ligature here.
    pub(crate) fn ligatures(
        &mut self,
        run: &str,
        style: FontStyle,
        system_guard: &mut Option<FontSystemGuard>,
    ) -> Option<&[CellGlyphs]> {
        let bucket = style as usize;
        if !self.run_cache[bucket].contains_key(run) {
            let shaped = self.ligatures_uncached(run, style, system_guard);
            if self.run_cache[bucket].len() >= MAX_SHAPING_CACHE {
                self.run_cache[bucket].clear();
            }
            self.record_run_in_pool(bucket, run, &shaped);
            self.run_cache[bucket].insert(run.to_owned(), shaped);
        }
        self.run_cache[bucket].get(run).and_then(|v| v.as_deref())
    }

    fn ligatures_uncached(
        &mut self,
        run: &str,
        style: FontStyle,
        system_guard: &mut Option<FontSystemGuard>,
    ) -> Option<Vec<CellGlyphs>> {
        debug_assert!(run.is_ascii());
        let glyphs = self.shape_uncached(run, style, false, None, system_guard);
        // Check if shaping the run produces the exact same glyph IDs as cell-by-cell shaping.
        let mut same = true;
        let mut idx = 0usize;
        for c in run.chars() {
            let single = self.shape(c, None, style, false, system_guard);
            if idx + single.len() > glyphs.len()
                || single
                    .iter()
                    .enumerate()
                    .any(|(i, s)| glyphs[idx + i].glyph_id != s.glyph_id)
            {
                same = false;
                break;
            }
            idx += single.len();
        }
        if same && idx == glyphs.len() {
            return None;
        }
        // Each glyph goes to the cell its cluster starts at (ASCII: byte index = cell index), at
        // its offset within the cluster.
        let mut cells: Vec<CellGlyphs> = vec![Vec::new(); run.len()];
        let mut cluster_x = 0.0;
        let mut cluster_start = usize::MAX;
        for glyph in glyphs {
            let start = glyph.start.min(run.len() - 1);
            if start != cluster_start {
                cluster_start = start;
                cluster_x = glyph.x;
            }
            cells[start].push((glyph, -cluster_x));
        }
        Some(cells)
    }

    fn shape_uncached(
        &mut self,
        text: &str,
        style: FontStyle,
        emoji: bool,
        max_fallback_width: Option<f32>,
        system_guard: &mut Option<FontSystemGuard>,
    ) -> Vec<ShapedGlyph> {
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
        let attrs = Attrs::new()
            .family(Family::Name(family))
            .weight(weight)
            .style(slant);

        // Ensure full system fallback fonts are loaded before shaping non-ASCII text on Windows
        // so CJK, Nerd Font icons, and rare Unicode symbols never render as missing glyphs.
        #[cfg(windows)]
        if !text.is_ascii()
            && !(emoji && SHARED.emoji_family.is_some())
            && !SYSTEM_FONTS_LOADED.load(Ordering::Acquire)
        {
            *system_guard = None;
            ensure_system_fonts_loaded();
        }

        let system = system_guard.get_or_insert_with(lock_system);
        if system.db().is_empty() || system.get_font_matches(&attrs).is_empty() {
            return Vec::new();
        }
        self.scratch_buffer
            .set_text(text, &attrs, Shaping::Advanced, None);
        self.scratch_buffer.shape_until_scroll(system, false);

        let mut max_fallback_advance = 0.0f32;
        let mut out = Vec::new();
        for run in self.scratch_buffer.layout_runs() {
            for glyph in run.glyphs {
                if max_fallback_width.is_some()
                    && !is_primary_face(system, glyph.font_id, &self.family)
                {
                    max_fallback_advance = max_fallback_advance.max(glyph.w);
                }
                out.push(ShapedGlyph::from_layout(glyph));
            }
        }

        // If a non-PUA fallback symbol is significantly wider than the cell (common with narrow
        // monospace fonts like Terminess falling back to wide symbol fonts), re-shape at a
        // fitted vector size so it stays crisp and never overlaps adjacent cells or the cursor.
        if let Some(max_w) = max_fallback_width
            && max_fallback_advance > max_w * 1.15
        {
            let fitted = (self.size * (max_w / max_fallback_advance)).clamp(4.0, self.size);
            self.scratch_buffer
                .set_metrics(Metrics::new(fitted, self.metrics.height));
            self.scratch_buffer
                .set_text(text, &attrs, Shaping::Advanced, None);
            self.scratch_buffer.shape_until_scroll(system, false);
            out.clear();
            for run in self.scratch_buffer.layout_runs() {
                for glyph in run.glyphs {
                    out.push(ShapedGlyph::from_layout(glyph));
                }
            }
            self.scratch_buffer
                .set_metrics(Metrics::new(self.size, self.metrics.height));
        }

        out
    }

    /// Rasterize a glyph: R8 alpha mask (`!is_color`) or premultiplied RGBA8 (`is_color`).
    /// Oversized color bitmaps (e.g. 136x128 Noto Color Emoji strikes) are downscaled on the CPU
    /// to at most `max_color_px` so they fit cleanly in the color atlas with crisp antialiasing.
    pub(crate) fn rasterize(
        &mut self,
        key: CacheKey,
        system_guard: &mut Option<FontSystemGuard>,
        max_color_px: u32,
    ) -> Option<RasterGlyph> {
        let engine = system_guard.get_or_insert_with(lock_system);
        let FontEngine { system, swash } = &mut **engine;
        let image = swash.get_image_uncached(system, key)?;
        let width = image.placement.width;
        let height = image.placement.height;
        if width == 0 || height == 0 {
            return None;
        }

        let pixels = (width * height) as usize;
        match image.content {
            SwashContent::Mask => Some(RasterGlyph {
                width,
                height,
                left: image.placement.left,
                top: image.placement.top,
                is_color: false,
                data: image.data[..pixels].to_vec(),
            }),
            SwashContent::SubpixelMask => {
                let mut data = Vec::with_capacity(pixels);
                for px in image.data.as_chunks::<4>().0.iter().take(pixels) {
                    let a = ((px[0] as u16 + px[1] as u16 + px[2] as u16) / 3) as u8;
                    data.push(a);
                }
                Some(RasterGlyph {
                    width,
                    height,
                    left: image.placement.left,
                    top: image.placement.top,
                    is_color: false,
                    data,
                })
            }
            SwashContent::Color => {
                let mut data = Vec::with_capacity(pixels * 4);
                for px in image.data.as_chunks::<4>().0.iter().take(pixels) {
                    let a = px[3] as u16;
                    let pm = |c: u8| ((c as u16 * a + 127) / 255) as u8;
                    data.extend_from_slice(&[pm(px[0]), pm(px[1]), pm(px[2]), px[3]]);
                }
                let max_dim = width.max(height);
                let target_max = max_color_px.max(16);
                if max_dim > target_max {
                    let scale = target_max as f32 / max_dim as f32;
                    let dst_w = ((width as f32 * scale).round() as u32).max(1);
                    let dst_h = ((height as f32 * scale).round() as u32).max(1);
                    let scaled = downscale_rgba(&data, width, height, dst_w, dst_h);
                    Some(RasterGlyph {
                        width: dst_w,
                        height: dst_h,
                        left: (image.placement.left as f32 * scale).round() as i32,
                        top: (image.placement.top as f32 * scale).round() as i32,
                        is_color: true,
                        data: scaled,
                    })
                } else {
                    Some(RasterGlyph {
                        width,
                        height,
                        left: image.placement.left,
                        top: image.placement.top,
                        is_color: true,
                        data,
                    })
                }
            }
        }
    }
}

/// Area-averaging box downscaler for premultiplied RGBA8 bitmaps (high quality for large emoji
/// strikes without requiring mipmaps).
fn downscale_rgba(src: &[u8], src_w: u32, src_h: u32, dst_w: u32, dst_h: u32) -> Vec<u8> {
    let mut dst = vec![0u8; (dst_w * dst_h * 4) as usize];
    let sx = src_w as f32 / dst_w as f32;
    let sy = src_h as f32 / dst_h as f32;
    for dy in 0..dst_h {
        let y0 = (dy as f32 * sy).floor() as u32;
        let y1 = (((dy + 1) as f32 * sy).ceil() as u32)
            .min(src_h)
            .max(y0 + 1);
        for dx in 0..dst_w {
            let x0 = (dx as f32 * sx).floor() as u32;
            let x1 = (((dx + 1) as f32 * sx).ceil() as u32)
                .min(src_w)
                .max(x0 + 1);
            let mut acc = [0u32; 4];
            let mut count = 0u32;
            for y in y0..y1 {
                let row = (y * src_w) as usize;
                for x in x0..x1 {
                    let i = (row + x as usize) * 4;
                    acc[0] += src[i] as u32;
                    acc[1] += src[i + 1] as u32;
                    acc[2] += src[i + 2] as u32;
                    acc[3] += src[i + 3] as u32;
                    count += 1;
                }
            }
            let out = ((dy * dst_w + dx) * 4) as usize;
            let half = count / 2;
            for c in 0..4 {
                dst[out + c] = ((acc[c] + half) / count) as u8;
            }
        }
    }
    dst
}

const EMOJI_FAMILIES: &[&str] = &[
    "Segoe UI Emoji",
    "Noto Color Emoji",
    "Twemoji",
    "JoyPixels",
    "Apple Color Emoji",
];

/// Private Use Area code points (Nerd Font icons, Powerline separators, etc.) are intentionally
/// sized to match icon/powerline conventions and should not be shrunk by fallback fitting.
fn is_private_use(c: char) -> bool {
    matches!(
        c as u32,
        0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD
    )
}

fn is_primary_face(system: &FontSystem, font_id: cosmic_text::fontdb::ID, family: &str) -> bool {
    system.db().face(font_id).is_some_and(|face| {
        face.families
            .iter()
            .any(|(name, _)| name.eq_ignore_ascii_case(family))
    })
}

/// Whether a cell should be rendered with the color emoji font.
fn is_emoji(c: char, zerowidth: &[char]) -> bool {
    // Explicit text presentation selector overrides emoji presentation.
    if zerowidth.contains(&'\u{FE0E}') {
        return false;
    }
    if zerowidth.contains(&'\u{FE0F}') {
        return true;
    }
    matches!(
        c as u32,
        0x1F000..=0x1FAFF
            | 0x231A..=0x231B
            | 0x23E9..=0x23EC
            | 0x23F0
            | 0x23F3
            | 0x25FD..=0x25FE
            | 0x2614..=0x2615
            | 0x2648..=0x2653
            | 0x267F
            | 0x2693
            | 0x26A1
            | 0x26AA..=0x26AB
            | 0x26BD..=0x26BE
            | 0x26C4..=0x26C5
            | 0x26CE
            | 0x26D4
            | 0x26EA
            | 0x26F2..=0x26F3
            | 0x26F5
            | 0x26FA
            | 0x26FD
            | 0x2705
            | 0x270A..=0x270B
            | 0x2728
            | 0x274C
            | 0x274E
            | 0x2753..=0x2755
            | 0x2757
            | 0x2795..=0x2797
            | 0x27B0
            | 0x27BF
            | 0x2B1B..=0x2B1C
            | 0x2B50
            | 0x2B55
    )
}

/// The weights to request for regular and bold text in `family`.
///
/// cosmic-text only uses a named family when one of its faces has *exactly* the requested
/// weight; otherwise every character falls back to some other font. Many fonts don't use the
/// standard 400/700 (Terminess's "Regular" is 500, for example), so pick the family's real
/// weights: the face closest to 400 for regular text and closest to 700 for bold.
fn family_weights(family: &str) -> (Weight, Weight) {
    let system = lock_system();
    let weights: Vec<u16> = system
        .db()
        .faces()
        .filter(|f| {
            f.families
                .iter()
                .any(|(n, _)| n.eq_ignore_ascii_case(family))
        })
        .map(|f| f.weight.0)
        .collect();
    let closest = |target: u16| {
        weights
            .iter()
            .copied()
            .min_by_key(|w| (w.abs_diff(target), *w))
            .map_or(Weight(target), Weight)
    };
    let regular = closest(400);
    let bold = closest(700);
    // A family without a real bold face: request a weight that exists rather than losing the family.
    (regular, if bold.0 > regular.0 { bold } else { regular })
}

fn resolve_family(family: &str) -> String {
    if family.is_empty() {
        return default_family();
    }
    if is_installed(&lock_system(), family) {
        return family.to_owned();
    }
    #[cfg(windows)]
    {
        if try_load_matching_pending_fonts(family) && is_installed(&lock_system(), family) {
            return family.to_owned();
        }
        ensure_system_fonts_loaded();
        if is_installed(&lock_system(), family) {
            return family.to_owned();
        }
    }
    default_family()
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_shaping_pool_hydrates_new_tabs() {
        let mut first = Fonts::new("", 16.0);
        let mut guard = None;
        let has_glyphs = !first
            .shape('M', None, FontStyle::Regular, false, &mut guard)
            .is_empty();
        drop(guard);

        // Minimal build containers (e.g. archlinux:base-devel) may have no system fonts installed,
        // so only assert non-empty glyph output when the system font database has faces.
        if lock_system().db().faces().next().is_some() {
            assert!(has_glyphs);
        }

        let slot = FontStyle::Regular as usize * 128 + 'M' as usize;
        assert!(first.ascii_cache[slot].is_some());

        let second = Fonts::new("", 16.0);
        assert!(
            second.ascii_cache[slot].is_some(),
            "new Fonts instance should hydrate ASCII shaping cache from SHAPING_POOL"
        );
    }
}
