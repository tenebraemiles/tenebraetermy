//! CPU-side bookkeeping for the GPU glyph atlas, using simple shelf packing.
//!
//! The texture itself lives in the Qt RHI renderer (`terminalview.cpp`). This module decides where
//! each glyph goes and queues pixel uploads, which the renderer copies to the GPU every frame.

// The caches' keys are our own (not attacker-controlled), so a fast hasher is safe.
use rustc_hash::FxHashMap as HashMap;

use cosmic_text::CacheKey;

use crate::font::Fonts;

pub(crate) const ATLAS_SIZE: u32 = 2048;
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

#[derive(Default)]
pub(crate) struct Atlas {
    shelves: Vec<Shelf>,
    next_y: u32,
    glyphs: HashMap<CacheKey, Option<AtlasGlyph>>,
    /// Pending uploads as `[x, y, width, height, byte_offset]` into `upload_data`.
    pub uploads: Vec<u32>,
    pub upload_data: Vec<u8>,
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
        if raster.width + PADDING > ATLAS_SIZE || raster.height + PADDING > ATLAS_SIZE {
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
        let (w, h) = (width + PADDING, height + PADDING);

        // Best-fitting existing shelf.
        let best = self
            .shelves
            .iter_mut()
            .filter(|s| s.height >= h && s.x + w <= ATLAS_SIZE && s.height <= h * 2)
            .min_by_key(|s| s.height);
        if let Some(shelf) = best {
            let pos = (shelf.x, shelf.y);
            shelf.x += w;
            return Some(pos);
        }

        // Open a new shelf.
        if self.next_y + h > ATLAS_SIZE {
            return None;
        }
        let shelf = Shelf { y: self.next_y, height: h, x: w };
        self.next_y += h;
        let pos = (0, shelf.y);
        self.shelves.push(shelf);
        Some(pos)
    }
}
