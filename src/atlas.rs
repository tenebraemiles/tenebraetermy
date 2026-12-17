//! CPU-side bookkeeping for the GPU glyph atlases, using simple shelf packing.
//!
//! Two separate textures live in the Qt RHI renderer (`terminalview.cpp`):
//! - an `R8` mask atlas (1 byte/pixel, nearest-sampled) for monochrome text glyphs,
//! - a lazy `RGBA8` color atlas (4 bytes/pixel, linear-sampled) for color emoji.
//!
//! Splitting monochrome and color glyphs cuts text atlas VRAM and upload bandwidth by 4x and keeps
//! text-only tabs from allocating a large RGBA atlas at all.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::FxHashMap as HashMap;

use cosmic_text::CacheKey;

use crate::font::{FontSystemGuard, Fonts};

/// Mask atlas starts at 1024x1024 R8 (1 MB) and grows up to 2048x2048 (4 MB).
pub(crate) const INITIAL_MASK_SIZE: u32 = 1024;
/// Color atlas starts tiny (16x16 = 1 KB) when unused, jumps to 256x256 on first emoji, and grows
/// up to 2048x2048 if needed.
pub(crate) const INITIAL_COLOR_SIZE: u32 = 16;
const FIRST_COLOR_SIZE: u32 = 256;
pub(crate) const MAX_ATLAS_SIZE: u32 = 2048;
const PADDING: u32 = 1;

#[derive(Clone, Copy)]
pub(crate) struct AtlasGlyph {
    pub uv: [u16; 2],
    pub size: [u16; 2],
    pub left: f32,
    pub top: f32,
    pub is_color: bool,
}

struct Shelf {
    y: u32,
    height: u32,
    x: u32,
}

pub(crate) struct AtlasPlane {
    pub size: u32,
    /// Monotonic counter incremented on every clear/reset so the renderer discards stale uploads
    /// even when the atlas dimensions stay unchanged (e.g. clearing at `MAX_ATLAS_SIZE`).
    pub generation: u64,
    initial_size: u32,
    first_grown_size: u32,
    /// Extra transparent pixels added on all four sides of each uploaded glyph (for linear filtering).
    border: u32,
    shelves: Vec<Shelf>,
    next_y: u32,
    /// Pending uploads as `[x, y, width, height, byte_offset]` into `upload_data`.
    pub uploads: Vec<u32>,
    pub upload_data: Vec<u8>,
}

impl AtlasPlane {
    fn new(initial_size: u32, first_grown_size: u32, border: u32) -> Self {
        Self {
            size: initial_size,
            generation: 1,
            initial_size,
            first_grown_size,
            border,
            shelves: Vec::new(),
            next_y: 0,
            uploads: Vec::new(),
            upload_data: Vec::new(),
        }
    }

    fn clear(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.shelves.clear();
        self.next_y = 0;
        self.clear_uploads();
    }

    fn reset_size(&mut self) {
        self.size = self.initial_size;
        self.clear();
        self.shelves.shrink_to_fit();
    }

    fn grow_or_clear(&mut self) {
        if self.size < self.first_grown_size {
            self.size = self.first_grown_size;
        } else if self.size < MAX_ATLAS_SIZE {
            self.size = (self.size * 2).min(MAX_ATLAS_SIZE);
        }
        self.clear();
    }

    pub(crate) fn clear_uploads(&mut self) {
        self.uploads.clear();
        // Release peak staging capacity after large initial/rebuild batches so steady-state frames
        // don't keep megabytes pinned in CPU RAM.
        if self.upload_data.capacity() > 64 * 1024 {
            self.upload_data = Vec::new();
        } else {
            self.upload_data.clear();
        }
        if self.uploads.capacity() > 1024 {
            self.uploads.shrink_to(256);
        }
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let pad = if self.border > 0 { 0 } else { PADDING };
        let w = width + self.border * 2 + pad;
        let h = height + self.border * 2 + pad;
        let size = self.size;

        // Best-fitting existing shelf.
        let best = self
            .shelves
            .iter_mut()
            .filter(|s| s.height >= h && s.x + w <= size && s.height <= h * 2)
            .min_by_key(|s| s.height);
        if let Some(shelf) = best {
            let pos = (shelf.x, shelf.y);
            shelf.x += w;
            return Some(pos);
        }

        // Open a new shelf.
        if self.next_y + h > self.size || w > self.size {
            return None;
        }
        let shelf = Shelf {
            y: self.next_y,
            height: h,
            x: w,
        };
        self.next_y += h;
        let pos = (0, shelf.y);
        self.shelves.push(shelf);
        Some(pos)
    }
}

pub(crate) struct Atlas {
    pub mask: AtlasPlane,
    pub color: AtlasPlane,
    glyphs: HashMap<CacheKey, Option<AtlasGlyph>>,
}

impl Default for Atlas {
    fn default() -> Self {
        Self {
            mask: AtlasPlane::new(INITIAL_MASK_SIZE, INITIAL_MASK_SIZE * 2, 0),
            color: AtlasPlane::new(INITIAL_COLOR_SIZE, FIRST_COLOR_SIZE, 1),
            glyphs: HashMap::default(),
        }
    }
}

/// Returned when one of the atlases has no room left; the caller should grow/clear and rebuild.
#[derive(Clone, Copy)]
pub(crate) enum AtlasFull {
    Mask,
    Color,
}

impl Atlas {
    /// Forget every glyph, e.g. because the GPU texture was recreated or the font changed.
    pub(crate) fn clear(&mut self) {
        self.mask.clear();
        self.color.clear();
        self.glyphs.clear();
    }

    /// Forget every glyph and shrink sizes/buffers back to defaults (e.g. font change or hidden tab).
    pub(crate) fn clear_and_shrink(&mut self) {
        self.mask.reset_size();
        self.color.reset_size();
        self.glyphs = HashMap::default();
    }

    /// One of the atlases filled up: double it if it can grow (the renderer makes a texture of the
    /// new size) and clear glyphs for that plane (or both, keeping bookkeeping simple).
    pub(crate) fn grow_or_clear(&mut self, which: AtlasFull) {
        match which {
            AtlasFull::Mask => {
                self.mask.grow_or_clear();
                log::debug!("mask glyph atlas size: {0}x{0}", self.mask.size);
                self.glyphs.retain(|_, g| g.is_some_and(|g| g.is_color));
            }
            AtlasFull::Color => {
                self.color.grow_or_clear();
                log::debug!("color glyph atlas size: {0}x{0}", self.color.size);
                self.glyphs.retain(|_, g| g.is_some_and(|g| !g.is_color));
            }
        }
    }

    pub(crate) fn clear_uploads(&mut self) {
        self.mask.clear_uploads();
        self.color.clear_uploads();
    }

    pub(crate) fn get(
        &mut self,
        key: CacheKey,
        fonts: &mut Fonts,
        system_guard: &mut Option<FontSystemGuard>,
        max_color_px: u32,
    ) -> Result<Option<AtlasGlyph>, AtlasFull> {
        if let Some(glyph) = self.glyphs.get(&key) {
            return Ok(*glyph);
        }

        let Some(raster) = fonts.rasterize(key, system_guard, max_color_px) else {
            if self.glyphs.len() < 8192 {
                self.glyphs.insert(key, None);
            }
            return Ok(None);
        };

        let border = if raster.is_color {
            self.color.border
        } else {
            self.mask.border
        };
        let extra = if border > 0 { border * 2 } else { PADDING };
        if raster.width + extra > MAX_ATLAS_SIZE || raster.height + extra > MAX_ATLAS_SIZE {
            if self.glyphs.len() < 8192 {
                self.glyphs.insert(key, None);
            }
            return Ok(None);
        }

        let (uv_x, uv_y) = if raster.is_color {
            // If the color atlas is still at its tiny idle size (empty), grow it in place without
            // triggering a full-frame rebuild.
            if self.color.size < FIRST_COLOR_SIZE && self.color.shelves.is_empty() {
                let needed = (raster.width + border * 2).max(raster.height + border * 2);
                let mut target = FIRST_COLOR_SIZE;
                while target < needed && target < MAX_ATLAS_SIZE {
                    target *= 2;
                }
                self.color.size = target;
            }
            let (x, y) = self
                .color
                .allocate(raster.width, raster.height)
                .ok_or(AtlasFull::Color)?;
            let uw = raster.width + border * 2;
            let uh = raster.height + border * 2;
            let offset = self.color.upload_data.len() as u32;
            self.color.uploads.extend([x, y, uw, uh, offset]);
            // Pad with a 1px transparent border on all sides so linear filtering never bleeds
            // stale or uninitialized pixels from neighboring shelves.
            let row_bytes = (raster.width * 4) as usize;
            let padded_row = (uw * 4) as usize;
            let start = self.color.upload_data.len();
            self.color
                .upload_data
                .resize(start + padded_row * uh as usize, 0);
            for row in 0..raster.height as usize {
                let dst = start + (row + border as usize) * padded_row + (border as usize) * 4;
                let src = row * row_bytes;
                self.color.upload_data[dst..dst + row_bytes]
                    .copy_from_slice(&raster.data[src..src + row_bytes]);
            }
            (x + border, y + border)
        } else {
            let (x, y) = self
                .mask
                .allocate(raster.width, raster.height)
                .ok_or(AtlasFull::Mask)?;
            let offset = self.mask.upload_data.len() as u32;
            self.mask
                .uploads
                .extend([x, y, raster.width, raster.height, offset]);
            self.mask.upload_data.extend_from_slice(&raster.data);
            (x, y)
        };

        let glyph = AtlasGlyph {
            uv: [uv_x as u16, uv_y as u16],
            size: [raster.width as u16, raster.height as u16],
            left: raster.left as f32,
            top: raster.top as f32,
            is_color: raster.is_color,
        };
        self.glyphs.insert(key, Some(glyph));
        Ok(Some(glyph))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fill a plane with `size`-pixel squares until it reports it is full.
    fn fill(plane: &mut AtlasPlane, size: u32) -> usize {
        std::iter::from_fn(|| plane.allocate(size, size))
            .take(1_000_000)
            .count()
    }

    #[test]
    fn packs_glyphs_without_overlap() {
        let mut atlas = Atlas::default();
        let a = atlas.mask.allocate(10, 20).unwrap();
        let b = atlas.mask.allocate(10, 20).unwrap();
        let c = atlas.mask.allocate(10, 40).unwrap();
        assert_eq!(a, (0, 0));
        assert_eq!(b, (10 + PADDING, 0));
        assert_eq!(c, (0, 20 + PADDING), "taller glyphs get a new shelf");
    }

    #[test]
    fn grows_up_to_the_maximum_then_only_clears() {
        let mut atlas = Atlas::default();
        assert_eq!(atlas.mask.size, INITIAL_MASK_SIZE);
        let per_side = (INITIAL_MASK_SIZE / 64) as usize;
        assert_eq!(fill(&mut atlas.mask, 63), per_side * per_side);

        atlas.grow_or_clear(AtlasFull::Mask);
        assert_eq!(atlas.mask.size, INITIAL_MASK_SIZE * 2);
        assert_eq!(
            fill(&mut atlas.mask, 63),
            4 * per_side * per_side,
            "twice the side holds four times as much"
        );

        while atlas.mask.size < MAX_ATLAS_SIZE {
            atlas.grow_or_clear(AtlasFull::Mask);
        }
        let gen_before = atlas.mask.generation;
        atlas.grow_or_clear(AtlasFull::Mask);
        assert_eq!(atlas.mask.size, MAX_ATLAS_SIZE);
        assert_ne!(
            atlas.mask.generation, gen_before,
            "same-size clear still advances generation"
        );
        assert!(
            atlas.mask.allocate(1, 1).is_some(),
            "clearing makes room again"
        );
    }

    #[test]
    fn glyph_wider_than_the_atlas_asks_for_growth() {
        let mut atlas = Atlas::default();
        assert!(atlas.mask.allocate(INITIAL_MASK_SIZE + 10, 10).is_none());
        atlas.grow_or_clear(AtlasFull::Mask);
        assert!(atlas.mask.allocate(INITIAL_MASK_SIZE + 10, 10).is_some());
    }

    #[test]
    fn color_atlas_starts_tiny_and_grows() {
        let mut atlas = Atlas::default();
        assert_eq!(atlas.color.size, INITIAL_COLOR_SIZE);
        atlas.grow_or_clear(AtlasFull::Color);
        assert_eq!(atlas.color.size, FIRST_COLOR_SIZE);
        assert!(atlas.color.allocate(32, 32).is_some());
        atlas.clear_and_shrink();
        assert_eq!(atlas.color.size, INITIAL_COLOR_SIZE);
        assert_eq!(atlas.mask.size, INITIAL_MASK_SIZE);
    }
}
