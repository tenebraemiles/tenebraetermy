//! CPU-side bookkeeping for the GPU glyph atlas, using simple shelf packing.
//!
//! The texture itself lives in the Qt RHI renderer (`terminalview.cpp`). This module decides where
//! each glyph goes and queues pixel uploads, which the renderer copies to the GPU every frame.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::FxHashMap as HashMap;

use cosmic_text::CacheKey;

use crate::font::Fonts;

/// The atlas starts this big (4 MB of RGBA), enough for a font's usual characters, and doubles
/// when it fills up (more sizes, scripts or emoji), up to MAX_ATLAS_SIZE.
const INITIAL_ATLAS_SIZE: u32 = 1024;
pub(crate) const MAX_ATLAS_SIZE: u32 = 2048;
const PADDING: u32 = 1;

#[derive(Clone, Copy)]
pub(crate) struct AtlasGlyph {
    pub uv: [f32; 2],
    pub size: [f32; 2],
    pub left: f32,
    pub top: f32,
    pub is_color: bool,
}

struct Shelf {
    y: u32,
    height: u32,
    x: u32,
}

pub(crate) struct Atlas {
    /// Width and height of the texture, in pixels.
    pub size: u32,
    shelves: Vec<Shelf>,
    next_y: u32,
    glyphs: HashMap<CacheKey, Option<AtlasGlyph>>,
    /// Pending uploads as `[x, y, width, height, byte_offset]` into `upload_data`.
    pub uploads: Vec<u32>,
    pub upload_data: Vec<u8>,
}

impl Default for Atlas {
    fn default() -> Self {
        Self {
            size: INITIAL_ATLAS_SIZE,
            shelves: Vec::new(),
            next_y: 0,
            glyphs: HashMap::default(),
            uploads: Vec::new(),
            upload_data: Vec::new(),
        }
    }
}

/// Returned when the atlas has no room left; the caller should clear and rebuild.
pub(crate) struct AtlasFull;

impl Atlas {
    /// Forget every glyph, e.g. because the GPU texture was recreated or the atlas filled up.
    pub(crate) fn clear(&mut self) {
        self.shelves.clear();
        self.next_y = 0;
        self.glyphs.clear();
        self.clear_uploads();
    }

    /// The atlas filled up: double it if it can grow (the renderer makes a texture of the new size)
    /// and start over in either case.
    pub(crate) fn grow_or_clear(&mut self) {
        if self.size < MAX_ATLAS_SIZE {
            self.size *= 2;
            log::debug!("glyph atlas grows to {0}x{0}", self.size);
        }
        self.clear();
    }

    pub(crate) fn clear_uploads(&mut self) {
        self.uploads.clear();
        self.upload_data.clear();
    }

    pub(crate) fn get(&mut self, key: CacheKey, fonts: &mut Fonts) -> Result<Option<AtlasGlyph>, AtlasFull> {
        if let Some(glyph) = self.glyphs.get(&key) {
            return Ok(*glyph);
        }

        let Some(raster) = fonts.rasterize(key) else {
            self.glyphs.insert(key, None);
            return Ok(None);
        };

        // Glyphs bigger than the whole atlas are never going to fit.
        if raster.width + PADDING > MAX_ATLAS_SIZE || raster.height + PADDING > MAX_ATLAS_SIZE {
            self.glyphs.insert(key, None);
            return Ok(None);
        }

        let (x, y) = self.allocate(raster.width, raster.height).ok_or(AtlasFull)?;
        self.uploads.extend([x, y, raster.width, raster.height, self.upload_data.len() as u32]);
        self.upload_data.extend_from_slice(&raster.data);

        let glyph = AtlasGlyph {
            uv: [x as f32, y as f32],
            size: [raster.width as f32, raster.height as f32],
            left: raster.left as f32,
            top: raster.top as f32,
            is_color: raster.is_color,
        };
        self.glyphs.insert(key, Some(glyph));
        Ok(Some(glyph))
    }

    fn allocate(&mut self, width: u32, height: u32) -> Option<(u32, u32)> {
        let (w, h, size) = (width + PADDING, height + PADDING, self.size);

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
        let shelf = Shelf { y: self.next_y, height: h, x: w };
        self.next_y += h;
        let pos = (0, shelf.y);
        self.shelves.push(shelf);
        Some(pos)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fill the atlas with `size`-pixel squares until it reports it is full.
    fn fill(atlas: &mut Atlas, size: u32) -> usize {
        std::iter::from_fn(|| atlas.allocate(size, size)).take(1_000_000).count()
    }

    #[test]
    fn packs_glyphs_without_overlap() {
        let mut atlas = Atlas::default();
        let a = atlas.allocate(10, 20).unwrap();
        let b = atlas.allocate(10, 20).unwrap();
        let c = atlas.allocate(10, 40).unwrap();
        assert_eq!(a, (0, 0));
        assert_eq!(b, (10 + PADDING, 0));
        assert_eq!(c, (0, 20 + PADDING), "taller glyphs get a new shelf");
    }

    #[test]
    fn grows_up_to_the_maximum_then_only_clears() {
        let mut atlas = Atlas::default();
        assert_eq!(atlas.size, INITIAL_ATLAS_SIZE);
        let per_side = (INITIAL_ATLAS_SIZE / 64) as usize;
        assert_eq!(fill(&mut atlas, 63), per_side * per_side);

        atlas.grow_or_clear();
        assert_eq!(atlas.size, INITIAL_ATLAS_SIZE * 2);
        assert_eq!(fill(&mut atlas, 63), 4 * per_side * per_side, "twice the side holds four times as much");

        while atlas.size < MAX_ATLAS_SIZE {
            atlas.grow_or_clear();
        }
        atlas.grow_or_clear();
        assert_eq!(atlas.size, MAX_ATLAS_SIZE);
        assert!(atlas.allocate(1, 1).is_some(), "clearing makes room again");
    }

    #[test]
    fn glyph_wider_than_the_atlas_asks_for_growth() {
        let mut atlas = Atlas::default();
        assert!(atlas.allocate(INITIAL_ATLAS_SIZE + 10, 10).is_none());
        atlas.grow_or_clear();
        assert!(atlas.allocate(INITIAL_ATLAS_SIZE + 10, 10).is_some());
    }
}
